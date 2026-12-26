//! Priming ("Find what you know"): a short adaptive session on the map that settles what the learner already
//! knows. See docs/priming.md § Core.
//!
//! Each unit is asked Core first, then Recall (after a miss) or Stretch (after an unsure hit). While a unit waits for
//! its follow-up its belief is unsettled with a tentative level: `Partial` waits for Stretch, `New` for Recall.
//! Answers spread through the prerequisite graph: knowing a unit for sure settles its ancestors as Known, not
//! having learned it settles its descendants as New. Inference never overrides a direct answer that contradicts
//! it.
//!
//! A unit mastered or tested out has source `Proven`. A first session leaves it alone; checking again asks about it,
//! and only a miss on its own question speaks against it.

use std::collections::{HashMap, HashSet, VecDeque};

use contract::{Familiarity, PrimingTier, Prior, PriorSource, UnitBelief};

use crate::graph::topo_order;
use crate::plan::{prove_it_minutes, unit_plan_minutes};
use crate::{Confidence, CourseView, Id, Ms, Question, QuestionKind, Unit, quiz};

/// One question of the priming bank, answer included (it stays on the server).
#[derive(Debug, Clone, PartialEq)]
pub struct BankQuestion {
    pub id: Id,
    pub unit_id: Id,
    pub tier: PrimingTier,
    /// Mcq, TrueFalse or Numeric.
    pub kind: QuestionKind,
    pub prompt: String,
    pub choices: Vec<String>,
    /// Mcq/TrueFalse: the choice index as text; Numeric: the number.
    pub answer: String,
    /// Numeric: accepted relative tolerance.
    pub tolerance: f64,
    pub explanation: String,
    /// The unit objective this tests (verbatim).
    pub objective: String,
}

/// One graded answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub question_id: Id,
    pub correct: bool,
    pub confidence: Option<Confidence>,
    /// "I haven't learned this yet".
    pub dont_know: bool,
    /// "Not sure": seen it, can't answer it. Weaker than a wrong answer, stronger than not learned: the unit is
    /// Partial, missing this objective.
    pub not_sure: bool,
}

/// Initial beliefs of a first session over the units in `scope` (empty = the whole course), in learning order.
/// Mastered and tested-out units start settled Known (source Proven), so only the rest is asked; everything else is
/// unknown.
pub fn start(view: &CourseView, scope: &[Id]) -> Vec<UnitBelief> {
    let by_id: HashMap<&str, &Unit> = view.units.iter().map(|u| (u.id.as_str(), u)).collect();
    topo_order(view.units, view.prereqs)
        .into_iter()
        .filter(|id| scope.is_empty() || scope.contains(id))
        .map(|id| {
            let unit = by_id[id.as_str()];
            let proven = unit.mastered_at.is_some() || unit.tested_out;
            UnitBelief {
                unit_id: id,
                level: proven.then_some(Familiarity::Known),
                settled: proven,
                source: if proven { PriorSource::Proven } else { PriorSource::Unreached },
                asked: 0,
                missed_objectives: Vec::new(),
            }
        })
        .collect()
}

/// Initial beliefs for checking again: as [`start`], but a mastered or tested-out unit is Known until its question
/// says otherwise rather than settled, so it is asked about like any other.
pub fn check_again(view: &CourseView, scope: &[Id]) -> Vec<UnitBelief> {
    let mut beliefs = start(view, scope);
    for b in &mut beliefs {
        b.settled = false;
    }
    beliefs
}

/// Grades a bank question instantly with the quiz auto-grader. Only Mcq, TrueFalse and Numeric are gradable here;
/// any other kind (or a malformed key) counts as wrong.
pub fn grade(q: &BankQuestion, response: &str) -> bool {
    if !matches!(q.kind, QuestionKind::Mcq | QuestionKind::TrueFalse | QuestionKind::Numeric) {
        return false;
    }
    let question = Question {
        id: q.id.clone(),
        unit_id: q.unit_id.clone(),
        kind: q.kind,
        prompt: q.prompt.clone(),
        choices: q.choices.clone(),
        answer: q.answer.clone(),
        tolerance: q.tolerance,
        explanation: q.explanation.clone(),
        objective: q.objective.clone(),
        difficulty: 2,
    };
    quiz::auto_grade(&question, response).is_some_and(|score| score >= 1.0)
}

/// The three-level reading of "How sure are you?" on 1–10, asked before the answer is revealed, which every rule
/// uses: 1–4 a guess, 5–7 unsure, 8–10 sure (only sure settles a right answer as Known, and only a sure miss is a
/// confident miss).
pub fn confidence(sure: u8) -> Confidence {
    match sure {
        ..=4 => Confidence::Guess,
        5..=7 => Confidence::Unsure,
        _ => Confidence::Sure,
    }
}

/// A "how sure" rating the learner gave (1–10, or none), checked and read as its level.
pub fn sure_level(sure: Option<u8>) -> Result<Option<Confidence>, &'static str> {
    match sure {
        Some(n) if !(1..=10).contains(&n) => Err("How confident is a number from 1 to 10."),
        s => Ok(s.map(confidence)),
    }
}

/// Where an answer spreads through the graph.
enum Spread {
    Nowhere,
    /// Known for sure: unsettled ancestors are Known too.
    KnownUp,
    /// Not learned: unsettled descendants are New too.
    NewDown,
}

/// Applies one answer to its unit and propagates it through the prerequisite graph.
pub fn update(beliefs: &mut [UnitBelief], view: &CourseView, q: &BankQuestion, o: &Outcome) {
    let Some(b) = beliefs.iter_mut().find(|b| b.unit_id == q.unit_id) else {
        return;
    };
    if b.source == PriorSource::Proven && b.settled {
        return;
    }
    // Mastered or tested out as of this answer, however long ago the session began.
    let proven: HashSet<&str> =
        view.units.iter().filter(|u| u.mastered_at.is_some() || u.tested_out).map(|u| u.id.as_str()).collect();
    // It passed its own quiz already: a right first answer holds it, however sure and whatever the tier.
    let holds = o.correct && b.asked == 0 && proven.contains(q.unit_id.as_str());
    b.asked += 1;
    b.source = if holds { PriorSource::Proven } else { PriorSource::Asked };
    let objective = || (!q.objective.is_empty()).then(|| q.objective.clone()).into_iter().collect::<Vec<_>>();
    let sure = o.confidence == Some(Confidence::Sure);
    let spread = if o.dont_know {
        set(b, Familiarity::New, true, Vec::new());
        Spread::NewDown
    } else if o.not_sure {
        // Seen it but can't answer: some of it, missing this objective (and any missed before), settled here;
        // it says nothing about the units around it.
        let mut missed = std::mem::take(&mut b.missed_objectives);
        for o in objective() {
            if !missed.contains(&o) {
                missed.push(o);
            }
        }
        set(b, Familiarity::Partial, true, missed);
        Spread::Nowhere
    } else {
        match (q.tier, o.correct) {
            (PrimingTier::Core, true) if sure => {
                set(b, Familiarity::Known, true, Vec::new());
                Spread::KnownUp
            }
            _ if holds => {
                set(b, Familiarity::Known, true, Vec::new());
                Spread::Nowhere
            }
            // Right but not sure: a Stretch question decides between Known and Partial.
            (PrimingTier::Core, true) => {
                set(b, Familiarity::Partial, false, Vec::new());
                Spread::Nowhere
            }
            // Missed: a Recall question decides between Partial (missing this objective) and New.
            (PrimingTier::Core, false) => {
                set(b, Familiarity::New, false, objective());
                Spread::Nowhere
            }
            (PrimingTier::Recall, true) => {
                let missed = std::mem::take(&mut b.missed_objectives);
                set(b, Familiarity::Partial, true, missed);
                Spread::Nowhere
            }
            (PrimingTier::Recall, false) => {
                set(b, Familiarity::New, true, Vec::new());
                Spread::NewDown
            }
            (PrimingTier::Stretch, true) => {
                set(b, Familiarity::Known, true, Vec::new());
                Spread::Nowhere
            }
            (PrimingTier::Stretch, false) => {
                set(b, Familiarity::Partial, true, objective());
                Spread::Nowhere
            }
        }
    };

    let graph = Graph::new(view);
    match spread {
        Spread::Nowhere => {}
        Spread::KnownUp => {
            let up: HashSet<&str> = graph.reach(&q.unit_id, Dir::Up).into_iter().collect();
            for b in beliefs.iter_mut().filter(|b| !b.settled && up.contains(b.unit_id.as_str())) {
                // A tentative New is a missed answer on that unit: it can't be Known by inference.
                if b.level != Some(Familiarity::New) {
                    set(b, Familiarity::Known, true, Vec::new());
                    let held = proven.contains(b.unit_id.as_str());
                    b.source = if held { PriorSource::Proven } else { PriorSource::Inferred };
                }
            }
        }
        Spread::NewDown => {
            let down: HashSet<&str> = graph.reach(&q.unit_id, Dir::Down).into_iter().collect();
            for b in beliefs.iter_mut().filter(|b| !b.settled && down.contains(b.unit_id.as_str())) {
                // A tentative Partial is a right answer on that unit, and one mastered or tested out passed its own
                // quiz: neither can be New by inference.
                let held = b.asked == 0 && proven.contains(b.unit_id.as_str());
                if b.level != Some(Familiarity::Partial) && !held {
                    set(b, Familiarity::New, true, Vec::new());
                    b.source = PriorSource::Inferred;
                }
            }
        }
    }
}

fn set(b: &mut UnitBelief, level: Familiarity, settled: bool, missed: Vec<String>) {
    b.level = Some(level);
    b.settled = settled;
    b.missed_objectives = missed;
}

/// The next question to ask, or `None` when every unit in scope is settled, the cap is hit, or nothing in the bank
/// can be asked.
///
/// Among unsettled units with a question for their next tier, picks the one maximizing
/// `weight × (1 + unsettled ancestors + unsettled descendants)`, ties broken by the position nearest the middle of
/// its chain, then id. Units settled by inference are asked only when no unsettled unit can be (their questions
/// are still being written, say).
pub fn next(beliefs: &[UnitBelief], view: &CourseView, bank: &[BankQuestion], asked: &[Id]) -> Option<Id> {
    if beliefs.iter().all(|b| b.settled) || asked.len() >= question_cap(beliefs.len()) {
        return None;
    }
    let asked: HashSet<&str> = asked.iter().map(String::as_str).collect();
    let question_for = |b: &UnitBelief| -> Option<&BankQuestion> {
        let tiers: &[PrimingTier] = match (b.settled, b.level) {
            (false, Some(Familiarity::Partial)) => &[PrimingTier::Stretch],
            (false, Some(Familiarity::New)) => &[PrimingTier::Recall],
            // Untouched, or settled by inference: Core, or whatever tier exists.
            _ => &[PrimingTier::Core, PrimingTier::Recall, PrimingTier::Stretch],
        };
        tiers.iter().find_map(|&tier| {
            bank.iter()
                .filter(|q| q.unit_id == b.unit_id && q.tier == tier && !asked.contains(q.id.as_str()))
                .min_by(|a, b| a.id.cmp(&b.id))
        })
    };

    let graph = Graph::new(view);
    let unsettled: HashSet<&str> = beliefs.iter().filter(|b| !b.settled).map(|b| b.unit_id.as_str()).collect();
    let weight: HashMap<&str, u8> = view.units.iter().map(|u| (u.id.as_str(), u.weight)).collect();
    let best = |candidates: Vec<(&UnitBelief, &BankQuestion)>| {
        candidates
            .into_iter()
            .map(|(b, q)| {
                let count = |dir| graph.reach(&b.unit_id, dir).iter().filter(|id| unsettled.contains(*id)).count();
                let (up, down) = (count(Dir::Up), count(Dir::Down));
                let w = weight.get(b.unit_id.as_str()).copied().unwrap_or(1).max(1);
                let score = usize::from(w) * (1 + up + down);
                ((std::cmp::Reverse(score), up.abs_diff(down), b.unit_id.as_str()), q)
            })
            .min_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, q)| q.id.clone())
    };

    let open: Vec<_> = beliefs.iter().filter(|b| !b.settled).filter_map(|b| question_for(b).map(|q| (b, q))).collect();
    if !open.is_empty() {
        return best(open);
    }
    let inferred: Vec<_> = beliefs
        .iter()
        .filter(|b| b.source == PriorSource::Inferred && b.asked == 0)
        .filter_map(|b| question_for(b).map(|q| (b, q)))
        .collect();
    best(inferred)
}

/// Most questions a session asks: `max(8, ceil(1.6 × √units) × 3)`, never more than two per unit.
fn question_cap(units: usize) -> usize {
    let per_sqrt = (1.6 * (units as f64).sqrt()).ceil() as usize;
    (per_sqrt * 3).max(8).min(2 * units)
}

/// Rough number of questions left, for "about N more". Each unit waiting for a follow-up needs one; each connected
/// group of untouched units needs about a binary search's worth (`1.5 × log₂(n + 1)`). Never more than the cap
/// allows.
pub fn remaining_estimate(beliefs: &[UnitBelief], view: &CourseView) -> u32 {
    let asked: usize = beliefs.iter().map(|b| b.asked as usize).sum();
    let left = question_cap(beliefs.len()).saturating_sub(asked);
    let pending = beliefs.iter().filter(|b| !b.settled && b.asked > 0).count();
    let untouched: HashSet<&str> =
        beliefs.iter().filter(|b| !b.settled && b.asked == 0).map(|b| b.unit_id.as_str()).collect();

    // Connected groups of untouched units (edges between them, either direction).
    let mut neighbours: HashMap<&str, Vec<&str>> = HashMap::new();
    for p in view.prereqs {
        if untouched.contains(p.from.as_str()) && untouched.contains(p.to.as_str()) {
            neighbours.entry(p.from.as_str()).or_default().push(p.to.as_str());
            neighbours.entry(p.to.as_str()).or_default().push(p.from.as_str());
        }
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut estimate = pending;
    let mut ids: Vec<&str> = untouched.iter().copied().collect();
    ids.sort_unstable();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let mut size = 0usize;
        let mut queue = VecDeque::from([id]);
        while let Some(cur) = queue.pop_front() {
            size += 1;
            for &n in neighbours.get(cur).into_iter().flatten() {
                if seen.insert(n) {
                    queue.push_back(n);
                }
            }
        }
        estimate += (1.5 * ((size + 1) as f64).log2()).ceil() as usize;
    }
    u32::try_from(estimate.min(left)).unwrap_or(u32::MAX)
}

/// Final priors for the units in scope, except mastered and tested-out ones no answer spoke against (they keep that).
///
/// Settled units keep their level. A unit still waiting for a follow-up keeps its tentative level, since the answer
/// it gave stands: right on Core (Stretch never asked, or none written) is Partial, wrong on Core is New. Units
/// never reached are New with source Unreached.
pub fn finish(beliefs: &[UnitBelief], now: Ms) -> Vec<(Id, Prior)> {
    beliefs
        .iter()
        .filter(|b| b.source != PriorSource::Proven)
        .map(|b| {
            let (level, source, missed) = match b.level {
                Some(level) => (level, b.source, b.missed_objectives.clone()),
                None => (Familiarity::New, PriorSource::Unreached, Vec::new()),
            };
            let missed = if level == Familiarity::Partial { missed } else { Vec::new() };
            (b.unit_id.clone(), Prior { level, source, missed_objectives: missed, at: now })
        })
        .collect()
}

/// Planned learning minutes (learning and checkpoints, plus one Prove it for the Known units) with the given
/// priors applied; units not listed keep their own prior. Mastered and tested-out units take none, unless they are
/// listed below Known: a session found they are to learn again.
pub fn learning_minutes(view: &CourseView, priors: &[(Id, Option<Familiarity>)]) -> u32 {
    let overrides: HashMap<&str, Option<Familiarity>> = priors.iter().map(|(id, l)| (id.as_str(), *l)).collect();
    let mut known = 0usize;
    let mut minutes = 0u32;
    for unit in view.units {
        let listed = overrides.get(unit.id.as_str()).copied().flatten();
        let proven = unit.mastered_at.is_some() || unit.tested_out;
        if proven && listed.is_none_or(|l| l == Familiarity::Known) {
            continue;
        }
        let level = overrides.get(unit.id.as_str()).copied().unwrap_or_else(|| unit.prior.as_ref().map(|p| p.level));
        if level == Some(Familiarity::Known) {
            known += 1;
        }
        minutes += unit_plan_minutes(unit, level);
    }
    if known > 0 {
        minutes += u32::from(prove_it_minutes(known));
    }
    minutes
}

#[derive(Clone, Copy)]
enum Dir {
    Up,
    Down,
}

/// Adjacency of the prerequisite graph, for repeated reachability queries.
struct Graph<'a> {
    up: HashMap<&'a str, Vec<&'a str>>,
    down: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Graph<'a> {
    fn new(view: &CourseView<'a>) -> Self {
        let mut up: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut down: HashMap<&str, Vec<&str>> = HashMap::new();
        for p in view.prereqs {
            down.entry(p.from.as_str()).or_default().push(p.to.as_str());
            up.entry(p.to.as_str()).or_default().push(p.from.as_str());
        }
        Self { up, down }
    }

    /// Every unit reachable from `start` (excluded) following edges in `dir`.
    fn reach(&self, start: &str, dir: Dir) -> Vec<&'a str> {
        let edges = match dir {
            Dir::Up => &self.up,
            Dir::Down => &self.down,
        };
        let mut seen: HashSet<&str> = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        let mut found = Vec::new();
        while let Some(cur) = queue.pop_front() {
            for &next in edges.get(cur).into_iter().flatten() {
                if seen.insert(next) {
                    found.push(next);
                    queue.push_back(next);
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::{Course, DAY, Prereq};

    struct Fixture {
        course: Course,
        units: Vec<Unit>,
        prereqs: Vec<Prereq>,
    }

    impl Fixture {
        fn new(ids: &[&str], edges: &[(&str, &str)]) -> Self {
            let units = ids.iter().enumerate().map(|(i, id)| unit(id, "M", 2, NOW + i as Ms)).collect();
            let prereqs = edges.iter().map(|(f, t)| edge(f, t)).collect();
            Self { course: course(None), units, prereqs }
        }

        fn view(&self) -> CourseView<'_> {
            CourseView {
                course: &self.course,
                units: &self.units,
                prereqs: &self.prereqs,
                cards: &[],
                checkpoints: &[],
                weights: &crate::fsrs::DEFAULT_WEIGHTS,
            }
        }

        /// Recall, Core and Stretch for every unit; the right answer is choice 0.
        fn bank(&self) -> Vec<BankQuestion> {
            self.units
                .iter()
                .flat_map(|u| {
                    [(PrimingTier::Recall, "recall"), (PrimingTier::Core, "core"), (PrimingTier::Stretch, "stretch")]
                        .map(|(tier, name)| BankQuestion {
                            id: format!("{}-{name}", u.id),
                            unit_id: u.id.clone(),
                            tier,
                            kind: QuestionKind::Mcq,
                            prompt: format!("{name} question on {}", u.title),
                            choices: vec!["right".into(), "wrong".into()],
                            answer: "0".into(),
                            tolerance: 0.0,
                            explanation: String::new(),
                            objective: format!("{} {name} objective", u.id),
                        })
                })
                .collect()
        }
    }

    fn q<'a>(bank: &'a [BankQuestion], id: &str) -> &'a BankQuestion {
        bank.iter().find(|q| q.id == id).unwrap_or_else(|| panic!("no question {id}"))
    }

    #[test]
    fn a_one_to_ten_confidence_reads_as_guess_1_to_4_unsure_5_to_7_sure_8_to_10() {
        let levels: Vec<Confidence> = (1..=10).map(confidence).collect();
        use Confidence::{Guess as G, Sure as S, Unsure as U};
        assert_eq!(levels, [G, G, G, G, U, U, U, S, S, S]);
        // Out of range clamps rather than panicking (the server rejects it before this).
        assert_eq!(confidence(0), G);
        assert_eq!(confidence(11), S);
    }

    #[test]
    fn a_given_rating_must_be_1_to_10() {
        assert_eq!(sure_level(Some(8)), Ok(Some(Confidence::Sure)));
        assert_eq!(sure_level(Some(7)), Ok(Some(Confidence::Unsure)));
        assert_eq!(sure_level(Some(4)), Ok(Some(Confidence::Guess)));
        assert_eq!(sure_level(Some(1)), Ok(Some(Confidence::Guess)));
        assert_eq!(sure_level(None), Ok(None));
        assert!(sure_level(Some(0)).is_err());
        assert!(sure_level(Some(11)).is_err());
    }

    #[test]
    fn a_right_core_answer_at_7_asks_the_stretch_question_while_8_settles_the_unit_known() {
        let f = Fixture::new(&["a"], &[]);
        let (view, bank) = (f.view(), f.bank());
        let at = |sure: u8| {
            let mut beliefs = start(&view, &[]);
            update(&mut beliefs, &view, q(&bank, "a-core"), &answer("a-core", true, Some(confidence(sure))));
            (state(&beliefs, "a"), next(&beliefs, &view, &bank, &["a-core".into()]))
        };
        let (unsure, then) = at(7);
        assert_eq!(unsure, (Some(Familiarity::Partial), false, PriorSource::Asked), "7 is unsure");
        assert_eq!(then.as_deref(), Some("a-stretch"));
        let (sure, then) = at(8);
        assert_eq!(sure, (Some(Familiarity::Known), true, PriorSource::Asked), "8 is sure");
        assert_eq!(then, None);
        let (guess, _) = at(4);
        assert!(!guess.1, "4 is a guess: the unit isn't settled by a right answer");
    }

    fn answer(id: &str, correct: bool, confidence: Option<Confidence>) -> Outcome {
        Outcome { question_id: id.into(), correct, confidence, dont_know: false, not_sure: false }
    }

    fn dont_know(id: &str) -> Outcome {
        Outcome { question_id: id.into(), correct: false, confidence: None, dont_know: true, not_sure: false }
    }

    fn not_sure(id: &str) -> Outcome {
        Outcome { question_id: id.into(), correct: false, confidence: None, dont_know: false, not_sure: true }
    }

    fn b<'a>(beliefs: &'a [UnitBelief], id: &str) -> &'a UnitBelief {
        beliefs.iter().find(|b| b.unit_id == id).unwrap_or_else(|| panic!("no belief {id}"))
    }

    fn state(beliefs: &[UnitBelief], id: &str) -> (Option<Familiarity>, bool, PriorSource) {
        let b = b(beliefs, id);
        (b.level, b.settled, b.source)
    }

    const SURE: Option<Confidence> = Some(Confidence::Sure);
    const UNSURE: Option<Confidence> = Some(Confidence::Unsure);

    #[test]
    fn grades_mcq_true_false_and_numeric_only() {
        let f = Fixture::new(&["a"], &[]);
        let bank = f.bank();
        let mcq = q(&bank, "a-core");
        assert!(grade(mcq, "0"));
        assert!(grade(mcq, "right"));
        assert!(!grade(mcq, "1"));
        let numeric =
            BankQuestion { kind: QuestionKind::Numeric, answer: "9.81".into(), tolerance: 0.01, ..mcq.clone() };
        assert!(grade(&numeric, "9.8 m/s^2"));
        assert!(!grade(&numeric, "10.5"));
        let tf = BankQuestion { kind: QuestionKind::TrueFalse, choices: vec![], answer: "1".into(), ..mcq.clone() };
        assert!(grade(&tf, "False"));
        let short = BankQuestion { kind: QuestionKind::Short, answer: "right".into(), ..mcq.clone() };
        assert!(!grade(&short, "right"), "not instantly gradable in priming");
    }

    #[test]
    fn sure_core_settles_ancestors_and_dont_know_settles_descendants() {
        let f = Fixture::new(&["a", "b", "c", "d", "e"], &[("a", "b"), ("b", "c"), ("c", "d")]);
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        assert!(beliefs.iter().all(|b| !b.settled && b.level.is_none()));

        update(&mut beliefs, &view, q(&bank, "c-core"), &answer("c-core", true, SURE));
        assert_eq!(state(&beliefs, "c"), (Some(Familiarity::Known), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "c").asked, 1);
        for id in ["a", "b"] {
            assert_eq!(state(&beliefs, id), (Some(Familiarity::Known), true, PriorSource::Inferred), "{id}");
            assert_eq!(b(&beliefs, id).asked, 0);
        }
        for id in ["d", "e"] {
            assert!(!b(&beliefs, id).settled, "{id} is not an ancestor");
        }

        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "b-core"), &dont_know("b-core"));
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::New), true, PriorSource::Asked));
        for id in ["c", "d"] {
            assert_eq!(state(&beliefs, id), (Some(Familiarity::New), true, PriorSource::Inferred), "{id}");
        }
        assert!(!b(&beliefs, "a").settled, "an ancestor is not implied by not knowing b");
        assert!(!b(&beliefs, "e").settled);

        // A wrong Recall settles descendants as New too.
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "c-core"), &answer("c-core", false, None));
        update(&mut beliefs, &view, q(&bank, "c-recall"), &answer("c-recall", false, None));
        assert_eq!(state(&beliefs, "c"), (Some(Familiarity::New), true, PriorSource::Asked));
        assert_eq!(state(&beliefs, "d"), (Some(Familiarity::New), true, PriorSource::Inferred));
    }

    #[test]
    fn not_sure_settles_partial_missing_the_objective_and_spreads_nowhere() {
        let f = Fixture::new(&["a", "b", "c", "d"], &[("a", "b"), ("b", "c"), ("c", "d")]);
        let (view, bank) = (f.view(), f.bank());

        // Seen it, can't answer: some of it, not New (a wrong Core would wait for Recall at a tentative New).
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "b-core"), &not_sure("b-core"));
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::Partial), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "b").missed_objectives, ["b core objective"]);
        assert_eq!(b(&beliefs, "b").asked, 1);
        for id in ["a", "c", "d"] {
            assert!(!b(&beliefs, id).settled, "{id}: not sure says nothing about other units");
        }

        // After a wrong Core, not sure on Recall is still Partial (a wrong Recall is New and settles descendants).
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "c-core"), &answer("c-core", false, None));
        update(&mut beliefs, &view, q(&bank, "c-recall"), &not_sure("c-recall"));
        assert_eq!(state(&beliefs, "c"), (Some(Familiarity::Partial), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "c").missed_objectives, ["c core objective", "c recall objective"]);
        assert!(!b(&beliefs, "d").settled);

        // On Stretch, like a miss there: Partial, missing that objective.
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "a-core"), &answer("a-core", true, UNSURE));
        update(&mut beliefs, &view, q(&bank, "a-stretch"), &not_sure("a-stretch"));
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::Partial), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "a").missed_objectives, ["a stretch objective"]);
    }

    #[test]
    fn unsure_core_escalates_to_stretch() {
        let f = Fixture::new(&["a", "b"], &[("a", "b")]);
        let (view, bank) = (f.view(), f.bank());
        let scope = ["b".to_string()];
        let mut beliefs = start(&view, &scope);
        assert_eq!(beliefs.len(), 1);
        let mut asked = vec![next(&beliefs, &view, &bank, &[]).unwrap()];
        assert_eq!(asked, ["b-core"]);
        update(&mut beliefs, &view, q(&bank, "b-core"), &answer("b-core", true, UNSURE));
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::Partial), false, PriorSource::Asked));
        assert_eq!(next(&beliefs, &view, &bank, &asked).as_deref(), Some("b-stretch"));

        let mut known = beliefs.clone();
        update(&mut known, &view, q(&bank, "b-stretch"), &answer("b-stretch", true, None));
        assert_eq!(state(&known, "b"), (Some(Familiarity::Known), true, PriorSource::Asked));
        asked.push("b-stretch".into());
        assert_eq!(next(&known, &view, &bank, &asked), None, "everything settled");

        update(&mut beliefs, &view, q(&bank, "b-stretch"), &answer("b-stretch", false, SURE));
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::Partial), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "b").missed_objectives, ["b stretch objective"]);

        // Guess counts as not sure; without a Stretch question the unit waits, and finishes Partial.
        let no_stretch: Vec<_> = bank.iter().filter(|q| q.tier != PrimingTier::Stretch).cloned().collect();
        let mut beliefs = start(&view, &scope);
        update(&mut beliefs, &view, q(&bank, "b-core"), &answer("b-core", true, Some(Confidence::Guess)));
        assert_eq!(next(&beliefs, &view, &no_stretch, &["b-core".into()]), None);
        let priors = finish(&beliefs, NOW);
        assert_eq!(priors.len(), 1);
        assert_eq!(priors[0].1.level, Familiarity::Partial);
        assert_eq!(priors[0].1.source, PriorSource::Asked);
    }

    #[test]
    fn core_wrong_then_recall_right_is_partial_missing_the_core_objective() {
        let f = Fixture::new(&["a"], &[]);
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "a-core"), &answer("a-core", false, UNSURE));
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::New), false, PriorSource::Asked));
        assert_eq!(next(&beliefs, &view, &bank, &["a-core".into()]).as_deref(), Some("a-recall"));
        update(&mut beliefs, &view, q(&bank, "a-recall"), &answer("a-recall", true, None));
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::Partial), true, PriorSource::Asked));
        assert_eq!(b(&beliefs, "a").missed_objectives, ["a core objective"]);
        assert_eq!(b(&beliefs, "a").asked, 2);
        let priors = finish(&beliefs, NOW);
        assert_eq!(
            priors,
            [(
                "a".to_string(),
                Prior {
                    level: Familiarity::Partial,
                    source: PriorSource::Asked,
                    missed_objectives: vec!["a core objective".into()],
                    at: NOW
                }
            )]
        );
    }

    #[test]
    fn a_confident_miss_blocks_inferred_known() {
        let f = Fixture::new(&["a", "b", "c"], &[("a", "b"), ("b", "c")]);
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "a-core"), &answer("a-core", false, SURE));
        update(&mut beliefs, &view, q(&bank, "c-core"), &answer("c-core", true, SURE));
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::Known), true, PriorSource::Inferred));
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::New), false, PriorSource::Asked), "still needs Recall");
        let asked = ["a-core".to_string(), "c-core".to_string()];
        assert_eq!(next(&beliefs, &view, &bank, &asked).as_deref(), Some("a-recall"));
    }

    #[test]
    fn mastered_units_start_settled_and_are_never_downgraded() {
        let mut f = Fixture::new(&["x", "a", "b"], &[("x", "a"), ("a", "b")]);
        f.units[1].mastered_at = Some(NOW - DAY);
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::Known), true, PriorSource::Proven));

        update(&mut beliefs, &view, q(&bank, "x-core"), &dont_know("x-core"));
        update(&mut beliefs, &view, q(&bank, "a-core"), &dont_know("a-core"));
        assert_eq!(state(&beliefs, "a"), (Some(Familiarity::Known), true, PriorSource::Proven));
        assert_eq!(b(&beliefs, "a").asked, 0);
        assert_eq!(state(&beliefs, "b"), (Some(Familiarity::New), true, PriorSource::Inferred));
        // Finishing never writes a prior over real progress.
        let priors = finish(&beliefs, NOW);
        assert_eq!(priors.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["x", "b"]);

        let mut tested = Fixture::new(&["t"], &[]);
        tested.units[0].tested_out = true;
        assert_eq!(state(&start(&tested.view(), &[]), "t"), (Some(Familiarity::Known), true, PriorSource::Proven));
    }

    #[test]
    fn checking_again_asks_about_a_mastered_unit_and_a_miss_takes_it_back() {
        let mut f = Fixture::new(&["m"], &[]);
        f.units[0].mastered_at = Some(NOW - DAY);
        let (view, bank) = (f.view(), f.bank());
        let fresh = || check_again(&view, &[]);
        assert_eq!(
            state(&fresh(), "m"),
            (Some(Familiarity::Known), false, PriorSource::Proven),
            "known, to be checked"
        );
        assert_eq!(next(&fresh(), &view, &bank, &[]).as_deref(), Some("m-core"), "asked like any other unit");

        // Missed, then right on Recall: some of it, missing the core objective.
        let mut some = fresh();
        update(&mut some, &view, q(&bank, "m-core"), &answer("m-core", false, UNSURE));
        assert_eq!(next(&some, &view, &bank, &["m-core".into()]).as_deref(), Some("m-recall"));
        update(&mut some, &view, q(&bank, "m-recall"), &answer("m-recall", true, None));
        let priors = finish(&some, NOW);
        assert_eq!(priors.len(), 1, "what it found is written over the mastery");
        assert_eq!((priors[0].1.level, priors[0].1.source), (Familiarity::Partial, PriorSource::Asked));
        assert_eq!(priors[0].1.missed_objectives, ["m core objective"]);

        for (outcome, level) in [(dont_know("m-core"), Familiarity::New), (not_sure("m-core"), Familiarity::Partial)] {
            let mut beliefs = fresh();
            update(&mut beliefs, &view, q(&bank, "m-core"), &outcome);
            assert_eq!(state(&beliefs, "m"), (Some(level), true, PriorSource::Asked));
            assert_eq!(finish(&beliefs, NOW)[0].1.level, level);
        }
    }

    #[test]
    fn checking_again_keeps_a_mastered_unit_on_a_right_answer_and_when_never_asked() {
        let mut f = Fixture::new(&["m"], &[]);
        f.units[0].tested_out = true;
        let (view, bank) = (f.view(), f.bank());
        // It passed its own quiz already: a right answer holds it however sure, with no harder question after.
        for sure in [Confidence::Guess, Confidence::Unsure, Confidence::Sure] {
            let mut beliefs = check_again(&view, &[]);
            update(&mut beliefs, &view, q(&bank, "m-core"), &answer("m-core", true, Some(sure)));
            assert_eq!(state(&beliefs, "m"), (Some(Familiarity::Known), true, PriorSource::Proven), "{sure:?}");
            assert_eq!(b(&beliefs, "m").asked, 1);
            assert_eq!(next(&beliefs, &view, &bank, &["m-core".into()]), None);
            assert!(finish(&beliefs, NOW).is_empty(), "nothing to change");
        }
        // Stopped before it was asked: it stays as it was.
        assert!(finish(&check_again(&view, &[]), NOW).is_empty());
    }

    #[test]
    fn a_mastered_unit_is_never_taken_back_by_what_another_unit_answered() {
        let mut f = Fixture::new(&["a", "m", "z"], &[("a", "m"), ("m", "z")]);
        f.units[1].mastered_at = Some(NOW - DAY);
        let (view, bank) = (f.view(), f.bank());

        // Not having learned what it builds on: the new unit after it is New by inference, the mastered one is asked.
        let mut beliefs = check_again(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "a-core"), &dont_know("a-core"));
        assert_eq!(state(&beliefs, "m"), (Some(Familiarity::Known), false, PriorSource::Proven));
        assert_eq!(state(&beliefs, "z"), (Some(Familiarity::New), true, PriorSource::Inferred));
        assert_eq!(next(&beliefs, &view, &bank, &["a-core".into()]).as_deref(), Some("m-core"));

        // Knowing what builds on it settles it without a question, and leaves its mastery alone.
        let mut beliefs = check_again(&view, &[]);
        update(&mut beliefs, &view, q(&bank, "z-core"), &answer("z-core", true, SURE));
        assert_eq!(state(&beliefs, "m"), (Some(Familiarity::Known), true, PriorSource::Proven));
        assert!(finish(&beliefs, NOW).iter().all(|(id, _)| id != "m"));
    }

    #[test]
    fn a_unit_mastered_since_the_session_began_is_held_like_one_mastered_before() {
        let mut f = Fixture::new(&["a", "m", "z"], &[("a", "m"), ("m", "z")]);
        let bank = f.bank();
        let begun = start(&f.view(), &[]);
        f.units[1].mastered_at = Some(NOW);
        let view = f.view();

        let mut beliefs = begun.clone();
        update(&mut beliefs, &view, q(&bank, "m-core"), &answer("m-core", true, UNSURE));
        assert_eq!(state(&beliefs, "m"), (Some(Familiarity::Known), true, PriorSource::Proven), "no Stretch to pass");

        let mut beliefs = begun.clone();
        update(&mut beliefs, &view, q(&bank, "a-core"), &dont_know("a-core"));
        assert!(!b(&beliefs, "m").settled, "still to be asked, not New by inference");

        // A miss here comes first; the easier question after it doesn't undo it.
        let mut beliefs = begun;
        update(&mut beliefs, &view, q(&bank, "m-core"), &answer("m-core", false, UNSURE));
        update(&mut beliefs, &view, q(&bank, "m-recall"), &answer("m-recall", true, SURE));
        assert_eq!(state(&beliefs, "m"), (Some(Familiarity::Partial), true, PriorSource::Asked));
    }

    #[test]
    fn the_estimate_counts_a_mastered_unit_checked_again_like_any_unit_not_asked_yet() {
        let mut f = course_26();
        let plain = remaining_estimate(&start(&f.view(), &[]), &f.view());
        for u in &mut f.units {
            u.mastered_at = Some(NOW - DAY);
        }
        let view = f.view();
        assert_eq!(remaining_estimate(&check_again(&view, &[]), &view), plain);
        assert_eq!(remaining_estimate(&start(&view, &[]), &view), 0, "a first session leaves them alone");
    }

    #[test]
    fn plan_minutes_count_a_mastered_unit_only_once_it_was_missed() {
        let mut f = Fixture::new(&["m"], &[]);
        f.units[0].mastered_at = Some(NOW - DAY);
        // A refresher from before it was mastered says nothing now.
        f.units[0].prior = Some(Prior {
            level: Familiarity::Partial,
            source: PriorSource::Asked,
            missed_objectives: vec![],
            at: NOW - 5 * DAY,
        });
        let view = f.view();
        assert_eq!(learning_minutes(&view, &[]), 0);
        assert_eq!(learning_minutes(&view, &[("m".into(), Some(Familiarity::Known))]), 0, "no Prove it either");
        assert_eq!(learning_minutes(&view, &[("m".into(), Some(Familiarity::Partial))]), 28);
        assert_eq!(learning_minutes(&view, &[("m".into(), Some(Familiarity::New))]), 55);
    }

    #[test]
    fn next_prefers_informative_units_and_respects_the_cap() {
        // A five-unit chain and two loners: the chain's middle settles the most.
        let f = Fixture::new(
            &["c1", "c2", "c3", "c4", "c5", "solo", "heavy"],
            &[("c1", "c2"), ("c2", "c3"), ("c3", "c4"), ("c4", "c5")],
        );
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        assert_eq!(next(&beliefs, &view, &bank, &[]).as_deref(), Some("c3-core"));

        // Weight counts: a weight-3 loner (3 × 1) beats a weight-1 pair (1 × 2).
        let mut weighted = Fixture::new(&["c1", "c2", "heavy"], &[("c1", "c2")]);
        weighted.units[2].weight = 3;
        for u in &mut weighted.units[..2] {
            u.weight = 1;
        }
        let wb = weighted.bank();
        let wbeliefs = start(&weighted.view(), &[]);
        assert_eq!(next(&wbeliefs, &weighted.view(), &wb, &[]).as_deref(), Some("heavy-core"));

        // After c3 is known for sure, c4 and c5 tie (each can settle the other, beating the loners); c4 wins by id.
        update(&mut beliefs, &view, q(&bank, "c3-core"), &answer("c3-core", true, SURE));
        let asked = vec!["c3-core".to_string()];
        assert_eq!(next(&beliefs, &view, &bank, &asked).as_deref(), Some("c4-core"));

        // Inferred units are asked only when no unsettled unit can be.
        let only_c: Vec<_> = bank.iter().filter(|q| q.unit_id.starts_with('c')).cloned().collect();
        let mut beliefs2 = beliefs.clone();
        for id in ["c4", "c5"] {
            let core = format!("{id}-core");
            update(&mut beliefs2, &view, q(&bank, &core), &answer(&core, true, SURE));
        }
        let asked2 = vec!["c3-core".to_string(), "c4-core".into(), "c5-core".into()];
        assert_eq!(next(&beliefs2, &view, &only_c, &asked2).as_deref(), Some("c1-core"), "inferred, with budget");

        // The cap: 7 units → max(8, ceil(1.6 × √7) × 3 = 15) = 15, at most 2 × 7 = 14.
        assert_eq!(question_cap(7), 14);
        assert_eq!(question_cap(26), 27);
        assert_eq!(question_cap(1), 2);
        assert_eq!(question_cap(4), 8);
        assert_eq!(question_cap(100), 48);
        let full: Vec<Id> = (0..14).map(|i| format!("x{i}")).collect();
        assert_eq!(next(&start(&view, &[]), &view, &bank, &full), None);
        assert!(next(&start(&view, &[]), &view, &bank, &full[..13]).is_some());
    }

    /// 26 units, mostly chains with a few cross links and loners.
    fn course_26() -> Fixture {
        let ids: Vec<String> = (0..10)
            .map(|i| format!("a{i}"))
            .chain((0..8).map(|i| format!("b{i}")))
            .chain((0..5).map(|i| format!("c{i}")))
            .chain((0..3).map(|i| format!("solo{i}")))
            .collect();
        let mut edges: Vec<(String, String)> = Vec::new();
        for (prefix, n) in [("a", 10), ("b", 8), ("c", 5)] {
            edges.extend((1..n).map(|i| (format!("{prefix}{}", i - 1), format!("{prefix}{i}"))));
        }
        edges.push(("a3".into(), "b5".into()));
        edges.push(("b2".into(), "c4".into()));
        edges.push(("a1".into(), "c0".into()));
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let edge_refs: Vec<(&str, &str)> = edges.iter().map(|(f, t)| (f.as_str(), t.as_str())).collect();
        let mut f = Fixture::new(&id_refs, &edge_refs);
        for (i, u) in f.units.iter_mut().enumerate() {
            u.weight = [1, 2, 3][i % 3];
        }
        f
    }

    fn run(f: &Fixture, respond: impl Fn(&BankQuestion) -> Outcome) -> (Vec<UnitBelief>, Vec<Id>) {
        let (view, bank) = (f.view(), f.bank());
        let mut beliefs = start(&view, &[]);
        let mut asked: Vec<Id> = Vec::new();
        while let Some(id) = next(&beliefs, &view, &bank, &asked) {
            let question = q(&bank, &id);
            update(&mut beliefs, &view, question, &respond(question));
            asked.push(id);
            assert!(asked.len() <= 60, "runaway session");
        }
        (beliefs, asked)
    }

    #[test]
    fn a_26_unit_course_settles_within_the_cap() {
        let f = course_26();
        let view = f.view();
        // One connected group of 23 (about 7) and three loners (2 each).
        assert_eq!(remaining_estimate(&start(&view, &[]), &view), 13);

        let (beliefs, asked) = run(&f, |q| answer(&q.id, true, SURE));
        assert!(asked.len() <= 27, "{} questions", asked.len());
        assert!(beliefs.iter().all(|b| b.settled && b.level == Some(Familiarity::Known)), "{beliefs:#?}");
        assert_eq!(remaining_estimate(&beliefs, &view), 0);

        let (beliefs, asked) = run(&f, |q| dont_know(&q.id));
        assert!(asked.len() <= 27, "{} questions", asked.len());
        assert!(beliefs.iter().all(|b| b.settled && b.level == Some(Familiarity::New)), "{beliefs:#?}");

        // A mixed learner never exceeds the cap either; whatever is left unsettled finishes New/Unreached.
        let (beliefs, asked) = run(&f, |q| answer(&q.id, q.unit_id.len() % 2 == 0, UNSURE));
        assert!(asked.len() <= 27, "{} questions", asked.len());
        let priors = finish(&beliefs, NOW);
        assert_eq!(priors.len(), 26);
        for (id, prior) in &priors {
            if !b(&beliefs, id).settled && b(&beliefs, id).level.is_none() {
                assert_eq!((prior.level, prior.source), (Familiarity::New, PriorSource::Unreached));
            }
        }
    }

    #[test]
    fn units_without_questions_stay_unsettled_and_finish_unreached() {
        let f = Fixture::new(&["a", "b"], &[]);
        let (view, bank) = (f.view(), f.bank());
        let only_a: Vec<_> = bank.into_iter().filter(|q| q.unit_id == "a").collect();
        let mut beliefs = start(&view, &[]);
        assert_eq!(next(&beliefs, &view, &only_a, &[]).as_deref(), Some("a-core"));
        update(&mut beliefs, &view, q(&only_a, "a-core"), &answer("a-core", true, SURE));
        assert_eq!(next(&beliefs, &view, &only_a, &["a-core".into()]), None);
        let priors = finish(&beliefs, NOW);
        assert_eq!(priors[1].0, "b");
        assert_eq!((priors[1].1.level, priors[1].1.source), (Familiarity::New, PriorSource::Unreached));
        // Missing Core: Recall is asked instead.
        let recall_only: Vec<_> = f.bank().into_iter().filter(|q| q.tier == PrimingTier::Recall).collect();
        assert_eq!(next(&start(&view, &[]), &view, &recall_only, &[]).as_deref(), Some("a-recall"));
    }

    #[test]
    fn learning_minutes_drop_for_known_and_partial() {
        let mut f = Fixture::new(&["a", "b", "c", "d"], &[("a", "b")]);
        f.units[3].mastered_at = Some(NOW);
        let view = f.view();
        // 3 open units × (45 + 10 checkpoint).
        let before = learning_minutes(&view, &[]);
        assert_eq!(before, 165);
        // a Known: Prove it 10; b Partial: 18 + 10; c New: 55.
        let now = learning_minutes(
            &view,
            &[("a".into(), Some(Familiarity::Known)), ("b".into(), Some(Familiarity::Partial)), ("c".into(), None)],
        );
        assert_eq!(now, 10 + 28 + 55);
        // Units not listed keep their own prior.
        f.units[2].prior = Some(Prior {
            level: Familiarity::Known,
            source: PriorSource::SelfRated,
            missed_objectives: vec![],
            at: NOW,
        });
        assert_eq!(learning_minutes(&f.view(), &[]), 55 + 55 + 10);
    }
}
