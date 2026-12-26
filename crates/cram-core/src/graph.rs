//! The unit graph: cycles, learning order, ancestry, and per-unit status.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::{Card, Clock, CourseView, Gating, Id, Phase, Prereq, Unit, UnitState, UnitStatus, mean};
use contract::Familiarity;

/// Whether adding the edge `from → to` would create a cycle (including a self-loop).
pub fn would_cycle(prereqs: &[Prereq], from: &str, to: &str) -> bool {
    from == to || reachable(prereqs, to, Direction::Down).iter().any(|id| id == from)
}

/// Learning order: topological, ties broken by module order (order of the module's first appearance by
/// `created_at`), then weight desc, then `created_at` (then id). Edges to unknown units are ignored; units on a
/// cycle (which the API never creates) are appended in tie order.
pub fn topo_order(units: &[Unit], prereqs: &[Prereq]) -> Vec<Id> {
    let mut by_age: Vec<&Unit> = units.iter().collect();
    by_age.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    let mut module_rank: HashMap<&str, usize> = HashMap::new();
    for u in &by_age {
        let next = module_rank.len();
        module_rank.entry(u.module.as_str()).or_insert(next);
    }
    let key = |u: &Unit| (module_rank[u.module.as_str()], Reverse(u.weight), u.created_at, u.id.clone());
    order_by(units, prereqs, key)
}

/// Kahn's algorithm picking the smallest `key` among ready units.
pub(crate) fn order_by<K: Ord + Clone>(units: &[Unit], prereqs: &[Prereq], key: impl Fn(&Unit) -> K) -> Vec<Id> {
    let index: HashMap<&str, usize> = units.iter().enumerate().map(|(i, u)| (u.id.as_str(), i)).collect();
    let mut indegree = vec![0usize; units.len()];
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); units.len()];
    let mut seen = HashSet::new();
    for p in prereqs {
        if let (Some(&f), Some(&t)) = (index.get(p.from.as_str()), index.get(p.to.as_str()))
            && f != t
            && seen.insert((f, t))
        {
            indegree[t] += 1;
            out[f].push(t);
        }
    }
    let keys: Vec<K> = units.iter().map(&key).collect();
    let mut ready: BTreeSet<(K, usize)> =
        (0..units.len()).filter(|&i| indegree[i] == 0).map(|i| (keys[i].clone(), i)).collect();
    let mut order = Vec::with_capacity(units.len());
    let mut placed = vec![false; units.len()];
    while let Some((_, i)) = ready.pop_first() {
        placed[i] = true;
        order.push(units[i].id.clone());
        for &t in &out[i] {
            indegree[t] -= 1;
            if indegree[t] == 0 {
                ready.insert((keys[t].clone(), t));
            }
        }
    }
    let mut rest: Vec<usize> = (0..units.len()).filter(|&i| !placed[i]).collect();
    rest.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
    order.extend(rest.into_iter().map(|i| units[i].id.clone()));
    order
}

/// Every unit that must come before `id` (transitively), nearest first.
pub fn ancestors(prereqs: &[Prereq], id: &str) -> Vec<Id> {
    reachable(prereqs, id, Direction::Up)
}

/// Every unit that depends on `id` (transitively), nearest first.
pub fn descendants(prereqs: &[Prereq], id: &str) -> Vec<Id> {
    reachable(prereqs, id, Direction::Down)
}

#[derive(Clone, Copy)]
enum Direction {
    /// Follow edges backwards (`to → from`).
    Up,
    /// Follow edges forwards (`from → to`).
    Down,
}

fn reachable(prereqs: &[Prereq], start: &str, dir: Direction) -> Vec<Id> {
    let mut seen: HashSet<&str> = HashSet::from([start]);
    let mut queue = VecDeque::from([start]);
    let mut found = Vec::new();
    while let Some(cur) = queue.pop_front() {
        for p in prereqs {
            let (here, there) = match dir {
                Direction::Up => (p.to.as_str(), p.from.as_str()),
                Direction::Down => (p.from.as_str(), p.to.as_str()),
            };
            if here == cur && seen.insert(there) {
                found.push(there.to_owned());
                queue.push_back(there);
            }
        }
    }
    found
}

/// Status, mastery and card counts of every unit (in `view.units` order). See "Unit status rules".
///
/// A unit whose prior is Known (and not yet proven) satisfies its dependents' gating and is Known until the Prove it
/// check passes; Partial, New and never-primed units follow the usual rules, and so does every unit while the
/// course's pretest is off, as in the plan.
pub fn unit_states(view: &CourseView, clock: Clock) -> Vec<UnitState> {
    let view = &view.studied();
    let target = view.course.settings.target_retention;
    let exam = view.course.exam_at;
    let p = view.params();
    let mastered = |u: &Unit| u.mastered_at.is_some() || u.tested_out;
    let known = |u: &Unit| view.course.settings.pretest && known_unproven(u);
    let units_by_id: HashMap<&str, &Unit> = view.units.iter().map(|u| (u.id.as_str(), u)).collect();

    view.units
        .iter()
        .map(|unit| {
            let cards: Vec<_> = view.cards.iter().filter(|c| c.unit_id == unit.id && !c.suspended).collect();
            let reviewed: Vec<_> = cards.iter().filter(|c| c.memory.phase != Phase::New).collect();
            let recalled: Vec<_> = reviewed.iter().filter(|c| !seeded(unit, c)).collect();
            let recall = mean(recalled.iter().map(|c| p.recall(&c.memory, clock.now)));
            let recall_at_exam = exam.and_then(|at| mean(recalled.iter().map(|c| p.recall(&c.memory, at))));
            let best_checkpoint = view
                .checkpoints
                .iter()
                .filter(|r| r.unit_id == unit.id)
                .map(|r| r.score)
                .fold(None, |best: Option<f64>, s| Some(best.map_or(s, |b| b.max(s))));
            let blocked_by: Vec<Id> = view
                .prereqs
                .iter()
                .filter(|p| p.to == unit.id)
                .filter_map(|p| units_by_id.get(p.from.as_str()))
                .filter(|from| !mastered(from) && !known(from))
                .map(|from| from.id.clone())
                .collect();

            let status = if mastered(unit) {
                if recall.is_some_and(|r| r < target - 0.1) { UnitStatus::Fading } else { UnitStatus::Mastered }
            } else if known(unit) {
                UnitStatus::Known
            } else if !blocked_by.is_empty() && view.course.settings.gating == Gating::Strict {
                UnitStatus::Locked
            } else if unit.started_at.is_some() || !recalled.is_empty() {
                UnitStatus::Learning
            } else {
                UnitStatus::Ready
            };

            let checkpoint = best_checkpoint.unwrap_or(0.0);
            let mastery = match recall {
                Some(r) => 0.6 * checkpoint + 0.4 * r,
                // Mastered with no reviewed cards: the checkpoint score (a unit marked mastered without a recorded
                // quiz counts as fully mastered).
                None if mastered(unit) => best_checkpoint.unwrap_or(1.0),
                None => 0.6 * checkpoint,
            };

            UnitState {
                unit_id: unit.id.clone(),
                status,
                mastery: mastery.clamp(0.0, 1.0),
                recall,
                recall_at_exam,
                cards_total: count(cards.len()),
                cards_due: count(reviewed.iter().filter(|c| c.memory.due <= clock.now).count()),
                cards_new: count(cards.len() - reviewed.len()),
                blocked_by,
                best_checkpoint,
            }
        })
        .collect()
}

/// Marked Known by priming (or by hand) and not yet confirmed by Prove it.
pub(crate) fn known_unproven(unit: &Unit) -> bool {
    unit.prior.as_ref().is_some_and(|p| p.level == Familiarity::Known) && !unit.tested_out && unit.mastered_at.is_none()
}

/// A card seeded by priming and not reviewed since: in a unit Known and not yet proven, still at the one Good review
/// the seeding gave it (Review, one rep, no lapse). It says nothing about recall. A real first review rated Easy looks
/// the same and counts from the card's next review.
pub(crate) fn seeded(unit: &Unit, card: &Card) -> bool {
    known_unproven(unit) && card.memory.phase == Phase::Review && card.memory.reps == 1 && card.memory.lapses == 0
}

pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::{CheckpointResult, DAY};

    #[test]
    fn cycles() {
        let edges = [edge("a", "b"), edge("b", "c"), edge("x", "c")];
        assert!(would_cycle(&edges, "c", "a"));
        assert!(would_cycle(&edges, "b", "a"));
        assert!(would_cycle(&edges, "a", "a"));
        assert!(!would_cycle(&edges, "a", "c"));
        assert!(!would_cycle(&edges, "c", "y"));
        assert!(!would_cycle(&edges, "x", "a"));
        assert!(!would_cycle(&[], "a", "b"));
    }

    #[test]
    fn ancestry() {
        let edges = [edge("a", "b"), edge("b", "c"), edge("x", "c"), edge("a", "c")];
        let mut up = ancestors(&edges, "c");
        up.sort();
        assert_eq!(up, ["a", "b", "x"]);
        let mut down = descendants(&edges, "a");
        down.sort();
        assert_eq!(down, ["b", "c"]);
        assert!(ancestors(&edges, "a").is_empty());
    }

    #[test]
    fn topo_order_ties() {
        // Module "Vectors" first appears before "Integrals" (by created_at), even though listed later.
        let units = vec![
            unit("int1", "Integrals", 1, NOW + 5),
            unit("int2", "Integrals", 3, NOW + 6),
            unit("vec-light", "Vectors", 1, NOW + 1),
            unit("vec-heavy", "Vectors", 3, NOW + 4),
            unit("vec-old", "Vectors", 1, NOW),
            unit("vec-new", "Vectors", 1, NOW + 2),
        ];
        assert_eq!(topo_order(&units, &[]), ["vec-heavy", "vec-old", "vec-light", "vec-new", "int2", "int1"]);
        // Prerequisites win over ties: vec-old waits for vec-new, vec-heavy waits for int1.
        let edges = [edge("int1", "vec-heavy"), edge("vec-new", "vec-old")];
        let order = topo_order(&units, &edges);
        assert_eq!(order, ["vec-light", "vec-new", "vec-old", "int2", "int1", "vec-heavy"]);
        let pos = |id: &str| order.iter().position(|x| x == id).unwrap();
        for e in &edges {
            assert!(pos(&e.from) < pos(&e.to));
        }
    }

    #[test]
    fn topo_order_survives_cycles_and_unknown_edges() {
        let units = vec![unit("a", "M", 1, NOW), unit("b", "M", 1, NOW + 1), unit("c", "M", 1, NOW + 2)];
        let order = topo_order(&units, &[edge("a", "b"), edge("b", "a"), edge("ghost", "c")]);
        assert_eq!(order, ["c", "a", "b"]);
    }

    fn states(view: &CourseView) -> HashMap<String, UnitState> {
        unit_states(view, clock()).into_iter().map(|s| (s.unit_id.clone(), s)).collect()
    }

    #[test]
    fn status_transitions_strict_and_soft() {
        let mut course = course(None);
        let mut units = vec![unit("a", "M", 2, NOW), unit("b", "M", 2, NOW + 1)];
        let prereqs = [edge("a", "b")];
        let mut cards = vec![new_card("a1", "a"), new_card("b1", "b")];
        let mut checkpoints = vec![];

        macro_rules! view {
            () => {
                CourseView {
                    course: &course,
                    units: &units,
                    prereqs: &prereqs,
                    cards: &cards,
                    checkpoints: &checkpoints,
                    weights: &crate::fsrs::DEFAULT_WEIGHTS,
                }
            };
        }

        let s = states(&view!());
        assert_eq!(s["a"].status, UnitStatus::Ready);
        assert_eq!(s["b"].status, UnitStatus::Locked);
        assert_eq!(s["b"].blocked_by, ["a"]);
        assert_eq!((s["a"].cards_new, s["a"].cards_total, s["a"].recall), (1, 1, None));

        course.settings.gating = Gating::Soft;
        let s = states(&view!());
        assert_eq!(s["b"].status, UnitStatus::Ready);
        assert_eq!(s["b"].blocked_by, ["a"]);
        course.settings.gating = Gating::Strict;

        // Reviewing a card starts learning.
        cards[0] = reviewed_card("a1", "a", 10.0, 1.0);
        let s = states(&view!());
        assert_eq!(s["a"].status, UnitStatus::Learning);
        assert_eq!(s["a"].cards_new, 0);
        let r = s["a"].recall.unwrap();
        assert!(r > 0.9 && r < 1.0);
        assert!((s["a"].mastery - 0.4 * r).abs() < 1e-12);

        // Passing the checkpoint masters it and unlocks b.
        checkpoints.push(CheckpointResult { unit_id: "a".into(), score: 0.6, passed: false, at: NOW - DAY });
        checkpoints.push(CheckpointResult { unit_id: "a".into(), score: 0.9, passed: true, at: NOW });
        units[0].mastered_at = Some(NOW);
        let s = states(&view!());
        assert_eq!(s["a"].status, UnitStatus::Mastered);
        assert_eq!(s["a"].best_checkpoint, Some(0.9));
        assert!((s["a"].mastery - (0.6 * 0.9 + 0.4 * r)).abs() < 1e-12);
        assert_eq!(s["b"].status, UnitStatus::Ready);
        assert!(s["b"].blocked_by.is_empty());

        // Cards decay below target − 0.1 → Fading; a fading prerequisite still unlocks.
        cards[0] = reviewed_card("a1", "a", 2.0, 30.0);
        let s = states(&view!());
        assert!(s["a"].recall.unwrap() < 0.8);
        assert_eq!(s["a"].status, UnitStatus::Fading);
        assert_eq!(s["a"].cards_due, 1);
        assert_eq!(s["b"].status, UnitStatus::Ready);

        // Recall slightly below target but above target − 0.1 stays Mastered.
        cards[0] = reviewed_card("a1", "a", 10.0, 14.0);
        let s = states(&view!());
        let r = s["a"].recall.unwrap();
        assert!(r < 0.9 && r > 0.8, "{r}");
        assert_eq!(s["a"].status, UnitStatus::Mastered);

        // Tested out with no cards: mastery = checkpoint score; suspended cards are ignored.
        units[1].tested_out = true;
        cards[1].suspended = true;
        checkpoints.push(CheckpointResult { unit_id: "b".into(), score: 0.85, passed: true, at: NOW });
        let s = states(&view!());
        assert_eq!(s["b"].status, UnitStatus::Mastered);
        assert_eq!(s["b"].mastery, 0.85);
        assert_eq!(s["b"].cards_total, 0);
    }

    #[test]
    fn started_unit_is_learning_and_exam_recall_is_lower() {
        let course = course(Some(NOW + 20 * DAY));
        let mut units = vec![unit("a", "M", 2, NOW)];
        units[0].started_at = Some(NOW - DAY);
        let cards = vec![reviewed_card("a1", "a", 5.0, 1.0)];
        let view = CourseView {
            course: &course,
            units: &units,
            prereqs: &[],
            cards: &cards,
            checkpoints: &[],
            weights: &crate::fsrs::DEFAULT_WEIGHTS,
        };
        let s = &unit_states(&view, clock())[0];
        assert_eq!(s.status, UnitStatus::Learning);
        assert!(s.recall_at_exam.unwrap() < s.recall.unwrap());
        let open = crate::testutil::course(None);
        let view = CourseView { course: &open, ..view };
        assert_eq!(unit_states(&view, clock())[0].recall_at_exam, None);
    }

    #[test]
    fn known_prior_unlocks_dependents_and_stays_ready_until_proven() {
        let course = course(None);
        let prior = |level| {
            Some(contract::Prior { level, source: contract::PriorSource::Asked, missed_objectives: vec![], at: NOW })
        };
        let mut units = vec![unit("a", "M", 2, NOW), unit("b", "M", 2, NOW + 1)];
        // Its never-reviewed cards were seeded into review: Known, not Learning.
        let cards = vec![reviewed_card("a1", "a", 2.3, 0.0)];
        let prereqs = [edge("a", "b")];
        let with = |units: &[Unit]| {
            states(&CourseView {
                course: &course,
                units,
                prereqs: &prereqs,
                cards: &cards,
                checkpoints: &[],
                weights: &crate::fsrs::DEFAULT_WEIGHTS,
            })
        };
        units[0].prior = prior(Familiarity::Known);
        let s = with(&units);
        assert_eq!(s["a"].status, UnitStatus::Known, "not Ready: there is nothing left to learn in it");
        assert_eq!(s["b"].status, UnitStatus::Ready);
        assert!(s["b"].blocked_by.is_empty());

        // Partial and New gate as before.
        for level in [Familiarity::Partial, Familiarity::New] {
            units[0].prior = prior(level);
            let s = with(&units);
            assert_eq!(s["a"].status, UnitStatus::Learning, "{level:?}");
            assert_eq!(s["b"].status, UnitStatus::Locked, "{level:?}");
        }

        // Prove it passed: tested out, Mastered.
        units[0].prior = prior(Familiarity::Known);
        units[0].tested_out = true;
        assert_eq!(with(&units)["a"].status, UnitStatus::Mastered);
    }

    #[test]
    fn a_known_unit_is_to_learn_while_the_course_has_its_pretest_off() {
        let mut course = course(None);
        course.settings.pretest = false;
        let mut units = vec![unit("a", "M", 2, NOW), unit("b", "M", 2, NOW + 1)];
        units[0].prior = Some(contract::Prior {
            level: Familiarity::Known,
            source: contract::PriorSource::Asked,
            missed_objectives: vec![],
            at: NOW,
        });
        let prereqs = [edge("a", "b")];
        // A card seeded when it was found Known is no study of it.
        let mut seeded = reviewed_card("a1", "a", 2.3, 2.0);
        seeded.memory.reps = 1;
        let s = states(&CourseView {
            course: &course,
            units: &units,
            prereqs: &prereqs,
            cards: &[seeded],
            checkpoints: &[],
            weights: &crate::fsrs::DEFAULT_WEIGHTS,
        });
        assert_eq!(s["a"].status, UnitStatus::Ready, "the plan teaches it, so the map has it to learn");
        assert_eq!(s["b"].status, UnitStatus::Locked);
    }

    #[test]
    fn cards_seeded_by_priming_are_not_recall_until_reviewed() {
        // Find what you know marked it Known: its cards were seeded as one Good review each, which reads as about
        // 88% recall, though the learner never studied it (the Home pane's "holding · 88%").
        let course = course(Some(NOW + 20 * DAY));
        let mut units = vec![unit("a", "M", 2, NOW)];
        units[0].prior = Some(contract::Prior {
            level: Familiarity::Known,
            source: contract::PriorSource::Inferred,
            missed_objectives: vec![],
            at: NOW,
        });
        let seeded = |id: &str| {
            let mut c = reviewed_card(id, "a", 2.3, 2.0);
            c.memory.reps = 1;
            c
        };
        let mut cards = vec![seeded("a1"), seeded("a2")];
        let checkpoints = [CheckpointResult { unit_id: "a".into(), score: 0.4, passed: false, at: NOW - DAY }];
        let with = |units: &[Unit], cards: &[crate::Card]| {
            unit_states(
                &CourseView {
                    course: &course,
                    units,
                    prereqs: &[],
                    cards,
                    checkpoints: &checkpoints,
                    weights: &crate::fsrs::DEFAULT_WEIGHTS,
                },
                clock(),
            )
            .remove(0)
        };
        let s = with(&units, &cards);
        assert_eq!((s.recall, s.recall_at_exam), (None, None));
        assert!((s.mastery - 0.6 * 0.4).abs() < 1e-12, "only the Prove it score: {}", s.mastery);
        assert_eq!(s.status, UnitStatus::Known);

        // A tutor session starts the unit but reviews nothing: still no recall.
        units[0].started_at = Some(NOW - DAY);
        assert_eq!(with(&units, &cards).recall, None);
        // A card reviewed since is recall, alone.
        cards[1] = reviewed_card("a2", "a", 10.0, 1.0);
        let r = with(&units, &cards).recall.expect("one card reviewed");
        assert!((r - crate::fsrs::recall(&cards[1].memory, NOW)).abs() < 1e-12, "{r}");
        // Proven (tested out): its cards are its recall.
        cards[1] = seeded("a2");
        units[0].tested_out = true;
        assert!(with(&units, &cards).recall.is_some());
    }
}
