//! Day-by-day study plan. See docs/architecture.md § "Planner".

use std::collections::HashMap;

use crate::fsrs::{self, Params};
use crate::graph::{known_unproven, order_by, topo_order, unit_states};
use crate::{
    Clock, CourseView, HOUR, Memory, Ms, Phase, Plan, PlanDay, PlanItem, PlanItemKind, PlanPace, Rating, ReviewLog,
    Unit, UnitState, UnitStatus, day_string,
};
use contract::{Familiarity, PrimingStatus};

mod recipe;
mod shaky;
pub use recipe::{QuizDone, follow_recipe};
pub use shaky::{ShakyUnit, bring_back};

const OPEN_DAYS: i64 = 14;
/// Units a day without an exam date: a steady rolling pace.
const OPEN_PACE: usize = 2;
pub(crate) const MOCK_MINUTES: u16 = 45;
pub(crate) const CONSOLIDATE_MINUTES: u16 = 30;
const CHECKPOINT_MINUTES: u16 = 10;
const DEFAULT_LEARN_MINUTES: u16 = 45;
/// The "Find what you know" suggestion.
pub(crate) const PRIME_MINUTES: u16 = 10;
/// Prove it: this many minutes per Known unit, at least the minimum.
const PROVE_IT_MINUTES_PER_UNIT: u16 = 5;
const PROVE_IT_MIN_MINUTES: u16 = 10;
/// A Partial unit's refresher takes this share of the full learning time, at least the minimum.
const REFRESH_SHARE: f64 = 0.4;
const REFRESH_MIN_MINUTES: u16 = 10;
/// Cards assumed for a unit that has none yet.
const ESTIMATED_CARDS_PER_UNIT: u32 = 8;
const DEFAULT_REVIEW_SECONDS: f64 = 15.0;
/// Measured pace is used once this many reviews exist.
const MIN_LOGS_FOR_PACE: usize = 30;
/// A single review longer than this counts as this (an idle tab, not thinking).
const MAX_REVIEW_MS: u32 = 5 * 60_000;
/// No new learning on the last this many days before the exam.
const NO_NEW_LEARNING_DAYS: i64 = 2;
/// Simulated reviews per card are bounded (a Good streak quickly outgrows any horizon).
const MAX_SIMULATED_REVIEWS: usize = 200;

/// The plan from now to the exam: the adaptive day-by-day plan, or reviews only once the exam is over.
///
/// The course's options filter what is planned: with flashcards off, no card review of any kind (and no review
/// time); with the pretest off, no "Find what you know" or Prove it, and every unit is learned in full whatever its
/// prior says. Nothing is changed: turning an option back on plans as before.
pub fn build(view: &CourseView, logs: &[ReviewLog], clock: Clock) -> Plan {
    let settings = &view.course.settings;
    let unprimed: Vec<Unit>;
    let studied = view.studied();
    let view = if settings.pretest {
        studied
    } else {
        unprimed = view.units.iter().map(|u| Unit { prior: None, ..u.clone() }).collect();
        CourseView { units: &unprimed, ..studied }
    };
    let logs = if settings.flashcards { logs } else { &[] };
    let mut p = planned(&view, logs, clock);
    if !settings.flashcards {
        for day in &mut p.days {
            day.items.retain(|it| !reviews_cards(it.kind));
        }
    }
    p
}

fn planned(view: &CourseView, logs: &[ReviewLog], clock: Clock) -> Plan {
    if view.course.exam_at.is_some_and(|at| at <= clock.now) {
        after(view, logs, clock)
    } else {
        classic(view, logs, clock)
    }
}

/// Once the exam is over nothing is learned any more: today's due reviews only, and nothing to be behind or ahead on.
fn after(view: &CourseView, logs: &[ReviewLog], clock: Clock) -> Plan {
    let mut notes = Vec::new();
    let review_seconds = review_pace(logs, &mut notes);
    let now = clock.now;
    let due = view.cards.iter().filter(|c| !c.suspended && c.memory.phase != Phase::New && c.memory.due <= now).count();
    let mut day = PlanDay { day: day_string(clock.day_number(now)), items: Vec::new(), is_exam_day: false };
    if due > 0 {
        let minutes = review_minutes(due as u32, review_seconds) as u16;
        day.items.push(item(PlanItemKind::Review, None, format!("Review {}", plural(due, "card")), minutes));
    }
    let cards = view.course.settings.flashcards;
    notes.push(if cards { "The exam is over: reviews only, no new learning." } else { "The exam is over." }.into());
    Plan { course_id: view.course.id.clone(), generated_at: now, days: vec![day], pace: PlanPace::Done, notes }
}

/// Adaptive day-by-day plan from today to the exam (exam day included, marked), or a rolling 14 days without one.
/// It is computed from what is done, so it always follows it: today gets its share of what was left this morning,
/// and the rest is spread evenly over the learning days left. See "Planner" in docs/architecture.md.
fn classic(view: &CourseView, logs: &[ReviewLog], clock: Clock) -> Plan {
    let course = view.course;
    let settings = &course.settings;
    let now = clock.now;
    let today = clock.day_number(now);
    let exam_day = course.exam_at.map(|at| clock.day_number(at)).filter(|&d| d >= today);
    let last_day = exam_day.unwrap_or(today + OPEN_DAYS - 1);
    let n_days = (last_day - today + 1) as usize;
    let exam = exam_day.and(course.exam_at);
    let params = view.params();
    let mut notes = Vec::new();

    // Fixed slots.
    let mut fixed: Vec<Vec<PlanItem>> = vec![Vec::new(); n_days];
    let states = unit_states(view, clock);
    let state_of: HashMap<&str, &UnitState> = states.iter().map(|s| (s.unit_id.as_str(), s)).collect();
    let learn_last = match exam_day {
        Some(e) => (e - NO_NEW_LEARNING_DAYS - 1).max(today),
        None => last_day,
    };
    if let Some(e) = exam_day {
        let days_before = i64::from(settings.mock_exam_days_before);
        let mock = e - days_before;
        if days_before > 0 && mock >= today {
            fixed[(mock - today) as usize].push(item(PlanItemKind::Mock, None, "Mock exam".into(), MOCK_MINUTES));
            notes.push(format!("Mock exam on {}, {} days before the exam.", day_string(mock), days_before));
        }
        if e > today {
            let title = consolidate_title(view.units, &states);
            fixed[(e - 1 - today) as usize].push(item(PlanItemKind::Consolidate, None, title, CONSOLIDATE_MINUTES));
            notes.push(format!(
                "{} is a light consolidation day; no new learning in the last {NO_NEW_LEARNING_DAYS} days before the exam.",
                day_string(e - 1)
            ));
        }
    } else {
        // A passed exam plans `after`, so no exam date here means none was set.
        notes.push(format!("No exam date: a steady {} a day.", plural(OPEN_PACE, "unit")));
    }

    // Review forecast for cards already being reviewed.
    let review_seconds = review_pace(logs, &mut notes);
    let horizon = Horizon { clock, today, last_day, exam_day, exam, params: &params };
    let mut reviews = vec![0u32; n_days];
    for card in view.cards.iter().filter(|c| !c.suspended && c.memory.phase != Phase::New) {
        horizon.simulate(card.memory, now.max(card.memory.due), fsrs::seed(&card.id), &mut reviews);
    }

    // Priming: units the learner already knows skip learning; one short Prove it check today.
    let known: Vec<&Unit> = view.units.iter().filter(|u| known_unproven(u)).collect();
    let prove_it = (!known.is_empty()).then(|| {
        let minutes = prove_it_minutes(known.len());
        notes.push(format!("Prove it today checks the {} you already know.", plural(known.len(), "unit")));
        match known.as_slice() {
            [one] => item(PlanItemKind::ProveIt, Some(one.id.clone()), format!("Prove it: {}", one.title), minutes),
            _ => item(PlanItemKind::ProveIt, None, format!("Prove it: {}", plural(known.len(), "unit")), minutes),
        }
    });

    // Learning, in topological order (units touched today first, so today's items stay visible). Units finished
    // today stay on today, done; today's share counts them, so finishing early pulls the next ones forward and
    // whatever is left over rolls into the days after.
    let done_today = |u: &Unit| u.mastered_at.is_some_and(|at| clock.day_number(at) == today);
    let touched_today = |u: &Unit| u.started_at.is_some_and(|at| clock.day_number(at) == today) || done_today(u);
    let to_learn: Vec<Unit> = view
        .units
        .iter()
        .filter(|u| {
            let done = state_of
                .get(u.id.as_str())
                .is_some_and(|s| matches!(s.status, UnitStatus::Mastered | UnitStatus::Fading));
            !known_unproven(u) && (!done || done_today(u))
        })
        .cloned()
        .collect();
    let units: HashMap<&str, &Unit> = to_learn.iter().map(|u| (u.id.as_str(), u)).collect();
    let topo: HashMap<String, usize> =
        topo_order(view.units, view.prereqs).into_iter().enumerate().map(|(i, id)| (id, i)).collect();
    // Units the learner said they're struggling with come as early as their prerequisites allow.
    let order = order_by(&to_learn, view.prereqs, |u| (!touched_today(u), !u.struggling, topo[&u.id]));
    let learn_days = (learn_last - today + 1) as usize;
    let progress = to_learn.iter().filter(|u| done_today(u)).count();
    let open = to_learn.len() - progress;
    let todays_share = share(to_learn.len(), exam_day.map(|_| learn_days));
    let open_today = todays_share.saturating_sub(progress).min(open);
    // Open units per day: today's, then the rest spread over the learning days left (two weeks at the steady pace
    // without an exam; what doesn't fit them rolls in as days pass).
    let mut quota = vec![open_today];
    match exam_day {
        Some(_) => quota.extend(spread(open - open_today, learn_days - 1)),
        None => quota.extend(std::iter::repeat_n(OPEN_PACE, n_days - 1)),
    }
    let mut slots: Vec<(usize, &Unit)> = Vec::new();
    let mut day = 0;
    for id in &order {
        let unit = units[id.as_str()];
        if done_today(unit) {
            slots.push((0, unit));
            continue;
        }
        while day < quota.len() && quota[day] == 0 {
            day += 1;
        }
        let Some(left) = quota.get_mut(day) else { continue };
        *left -= 1;
        slots.push((day, unit));
    }
    if let Some(last) = slots.iter().map(|&(d, _)| d).max().filter(|_| exam_day.is_some()) {
        notes.push(format!(
            "All {} are learned by {}.",
            plural(to_learn.len(), "unit"),
            day_string(today + last as i64)
        ));
    }

    // Cards of a unit enter review on its learning day.
    for &(d, unit) in &slots {
        let start = if d == 0 { now } else { clock.start_of_day_number(today + d as i64) + 18 * HOUR };
        let unit_cards: Vec<_> = view.cards.iter().filter(|c| c.unit_id == unit.id && !c.suspended).collect();
        let new_cards = if !settings.flashcards {
            0
        } else if unit_cards.is_empty() {
            ESTIMATED_CARDS_PER_UNIT
        } else {
            unit_cards.iter().filter(|c| c.memory.phase == Phase::New).count() as u32
        };
        for i in 0..new_cards {
            let seed = fsrs::seed(&format!("{}#{i}", unit.id));
            horizon.simulate(fsrs::new_memory(start), start, seed, &mut reviews);
        }
    }

    // Done flags for today.
    let nothing_due = !view.cards.iter().any(|c| !c.suspended && c.memory.phase != Phase::New && c.memory.due <= now);
    let started_today = |u: &Unit| {
        u.started_at.is_some_and(|at| clock.day_number(at) == today)
            && state_of.get(u.id.as_str()).is_some_and(|s| s.status != UnitStatus::Locked)
    };

    let mut days: Vec<PlanDay> = (0..n_days)
        .map(|i| PlanDay {
            day: day_string(today + i as i64),
            items: Vec::new(),
            is_exam_day: Some(today + i as i64) == exam_day,
        })
        .collect();
    for (i, day) in days.iter_mut().enumerate() {
        if reviews[i] > 0 {
            let minutes = review_minutes(reviews[i], review_seconds) as u16;
            let mut review =
                item(PlanItemKind::Review, None, format!("Review {}", plural(reviews[i] as usize, "card")), minutes);
            review.done = i == 0 && nothing_due;
            day.items.push(review);
        }
    }
    if let Some(it) = prove_it {
        days[0].items.push(it);
    }
    for (d, unit) in slots {
        // A Partial unit gets a refresher on what was missed rather than the full lesson.
        let verb =
            if unit.prior.as_ref().is_some_and(|p| p.level == Familiarity::Partial) { "Refresh" } else { "Learn" };
        let mut learn = item(
            PlanItemKind::Learn,
            Some(unit.id.clone()),
            format!("{verb}: {}", unit.title),
            unit_learn_minutes(unit),
        );
        let mut checkpoint = item(
            PlanItemKind::Checkpoint,
            Some(unit.id.clone()),
            format!("Checkpoint: {}", unit.title),
            CHECKPOINT_MINUTES,
        );
        if d == 0 {
            learn.done = done_today(unit) || started_today(unit);
            checkpoint.done = done_today(unit);
        }
        days[d].items.extend([learn, checkpoint]);
    }
    // Never primed and something left to learn: suggest "Find what you know" first, even mid-course (a course from
    // before priming existed, or imported and then partly studied). Proven units stay out of its scope.
    let unproven = view.units.iter().any(|u| u.mastered_at.is_none() && !u.tested_out);
    let prime = settings.pretest && course.priming == PrimingStatus::NotStarted && unproven;
    for (day, fixed) in days.iter_mut().zip(fixed) {
        day.items.extend(fixed);
    }
    if prime {
        days[0].items.insert(0, item(PlanItemKind::Prime, None, "Find what you know".into(), PRIME_MINUTES));
    }

    let pace = if open == 0 && known.is_empty() {
        PlanPace::Done
    } else {
        pace(view, clock, exam_day.map(|_| learn_days + 1), progress, todays_share)
    };
    Plan { course_id: course.id.clone(), generated_at: now, days, pace, notes }
}

/// Units to learn on a day with `left` units to go: an even share of the `days` learning days left (the larger
/// shares first), or the steady pace without an exam (`None`).
fn share(left: usize, days: Option<usize>) -> usize {
    match days {
        Some(days) => left.div_ceil(days.max(1)),
        None => left.min(OPEN_PACE),
    }
}

/// `n` units over `days` days, as evenly as possible, the larger shares first.
fn spread(n: usize, days: usize) -> Vec<usize> {
    (0..days).map(|i| n / days + usize::from(i < n % days)).collect()
}

/// How the learner stands against the plan: yesterday's share against the units finished yesterday, plus any
/// finished today beyond today's share. The plan has already absorbed both (it is computed from what is done);
/// this only says so. `days_yesterday`: the learning days left as of yesterday, `None` without an exam.
fn pace(
    view: &CourseView,
    clock: Clock,
    days_yesterday: Option<usize>,
    progress: usize,
    todays_share: usize,
) -> PlanPace {
    let today = clock.day_number(clock.now);
    let (start, yesterday) = (clock.start_of_day_number(today), clock.start_of_day_number(today - 1));
    let carried = if view.course.created_at < start {
        // Units in the plan yesterday morning: not known (those get Prove it), not yet done, made by then.
        let done_before = |u: &Unit, at: Ms| u.mastered_at.map_or(u.tested_out, |m| m < at);
        let scope = view.units.iter().filter(|u| !known_unproven(u) && u.created_at < start);
        let left = scope.clone().filter(|u| !done_before(u, yesterday)).count();
        let done = scope.filter(|u| u.mastered_at.is_some_and(|m| (yesterday..start).contains(&m))).count();
        done as i64 - share(left, days_yesterday) as i64
    } else {
        0
    };
    let balance = carried + (progress as i64 - todays_share as i64).max(0);
    match balance {
        0 => PlanPace::OnTrack,
        b if b > 0 => PlanPace::Ahead { units: b as u32 },
        b => PlanPace::Behind { units: b.unsigned_abs() as u32 },
    }
}

fn item(kind: PlanItemKind, unit_id: Option<String>, title: String, minutes: u16) -> PlanItem {
    PlanItem { kind, unit_id, title, minutes, done: false, difficulty: None }
}

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// A plan item done as a review of the course's cards (due reviews, the consolidation day): none is planned while
/// the course's flashcards are off.
pub fn reviews_cards(kind: PlanItemKind) -> bool {
    matches!(kind, PlanItemKind::Review | PlanItemKind::Consolidate)
}

fn learn_minutes(unit: &Unit) -> u16 {
    if unit.est_minutes == 0 { DEFAULT_LEARN_MINUTES } else { unit.est_minutes }
}

/// Learning minutes at a familiarity level: New (or never primed) the full time, Partial a refresher, Known none.
pub(crate) fn learn_minutes_at(unit: &Unit, level: Option<Familiarity>) -> u16 {
    let full = learn_minutes(unit);
    match level {
        None | Some(Familiarity::New) => full,
        Some(Familiarity::Partial) => ((REFRESH_SHARE * f64::from(full)).round() as u16).max(REFRESH_MIN_MINUTES),
        Some(Familiarity::Known) => 0,
    }
}

/// Learning minutes for the unit's own prior.
fn unit_learn_minutes(unit: &Unit) -> u16 {
    learn_minutes_at(unit, unit.prior.as_ref().map(|p| p.level))
}

/// Planned minutes of learning a unit at a level, its checkpoint included. Known units take no learning time;
/// they share one Prove it check (see [`prove_it_minutes`]).
pub(crate) fn unit_plan_minutes(unit: &Unit, level: Option<Familiarity>) -> u32 {
    match level {
        Some(Familiarity::Known) => 0,
        _ => u32::from(learn_minutes_at(unit, level) + CHECKPOINT_MINUTES),
    }
}

/// Length of the Prove it check for `units` Known units.
pub(crate) fn prove_it_minutes(units: usize) -> u16 {
    PROVE_IT_MINUTES_PER_UNIT.saturating_mul(u16::try_from(units).unwrap_or(u16::MAX)).max(PROVE_IT_MIN_MINUTES)
}

pub(crate) fn review_minutes(count: u32, seconds: f64) -> i64 {
    (f64::from(count) * seconds / 60.0).ceil() as i64
}

/// Seconds per review: measured from logs when there are enough, else 15 s.
pub(crate) fn review_pace(logs: &[ReviewLog], notes: &mut Vec<String>) -> f64 {
    if logs.len() < MIN_LOGS_FOR_PACE {
        return DEFAULT_REVIEW_SECONDS;
    }
    let total_ms: u64 = logs.iter().map(|l| u64::from(l.elapsed_ms.min(MAX_REVIEW_MS))).sum();
    let seconds = (total_ms as f64 / logs.len() as f64 / 1000.0).max(1.0);
    notes.push(format!("Reviews are estimated at {seconds:.0} s per card from your last {} reviews.", logs.len()));
    seconds
}

/// Fading units first, then the weakest by mastery; at most three.
pub(crate) fn consolidate_title(units: &[Unit], states: &[UnitState]) -> String {
    let title: HashMap<&str, &str> = units.iter().map(|u| (u.id.as_str(), u.title.as_str())).collect();
    let mut weak: Vec<&UnitState> = states.iter().filter(|s| s.status != UnitStatus::Locked).collect();
    weak.sort_by(|a, b| {
        (b.status == UnitStatus::Fading)
            .cmp(&(a.status == UnitStatus::Fading))
            .then(a.mastery.total_cmp(&b.mastery))
            .then(a.unit_id.cmp(&b.unit_id))
    });
    let names: Vec<&str> = weak.iter().take(3).filter_map(|s| title.get(s.unit_id.as_str()).copied()).collect();
    if names.is_empty() { "Consolidate: light review".into() } else { format!("Consolidate: {}", names.join(", ")) }
}

/// The planning window and how reviews are simulated within it.
struct Horizon<'a> {
    clock: Clock,
    today: i64,
    last_day: i64,
    exam_day: Option<i64>,
    exam: Option<Ms>,
    params: &'a Params,
}

impl Horizon<'_> {
    /// Counts the reviews of one card, graded Good every time, from `first` on (exam day excluded).
    fn simulate(&self, mut mem: Memory, first: Ms, seed: u64, reviews: &mut [u32]) {
        let mut at = first;
        for _ in 0..MAX_SIMULATED_REVIEWS {
            let day = self.clock.day_number(at).max(self.today);
            if day > self.last_day || self.exam_day.is_some_and(|e| day >= e) {
                return;
            }
            reviews[(day - self.today) as usize] += 1;
            mem = fsrs::review(&mem, Rating::Good, at, self.params, self.exam, seed);
            at = mem.due.max(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::{CheckpointResult, Course, DAY, Prereq};

    fn view<'a>(
        course: &'a Course,
        units: &'a [Unit],
        prereqs: &'a [Prereq],
        cards: &'a [crate::Card],
        checkpoints: &'a [CheckpointResult],
    ) -> CourseView<'a> {
        CourseView { course, units, prereqs, cards, checkpoints, weights: &crate::fsrs::DEFAULT_WEIGHTS }
    }

    fn plan(course: &Course, units: &[Unit], prereqs: &[Prereq], cards: &[crate::Card]) -> Plan {
        build(&view(course, units, prereqs, cards, &[]), &[], clock())
    }

    fn learn_days(p: &Plan, id: &str) -> Vec<usize> {
        p.days
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.items.iter().any(|it| it.kind == PlanItemKind::Learn && it.unit_id.as_deref() == Some(id))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn day_of_kind(p: &Plan, kind: PlanItemKind, id: Option<&str>) -> Option<usize> {
        p.days.iter().position(|d| d.items.iter().any(|it| it.kind == kind && it.unit_id.as_deref() == id))
    }

    /// Learn items per day, done or not.
    fn learn_counts(p: &Plan) -> Vec<usize> {
        p.days.iter().map(|d| d.items.iter().filter(|it| it.kind == PlanItemKind::Learn).count()).collect()
    }

    /// `n` units with no prerequisites, in creation order.
    fn units(n: usize) -> Vec<Unit> {
        (0..n).map(|i| unit(&format!("u{i:02}"), "M", 2, NOW - 20 * DAY + i as Ms)).collect()
    }

    /// Primed, with no mock exam, so only learning and reviews are planned.
    fn plain(exam_at: Option<Ms>) -> Course {
        let mut c = course(exam_at);
        c.priming = contract::PrimingStatus::Done;
        c.settings.mock_exam_days_before = 0;
        c
    }

    /// Every unit is planned exactly once, Learn and its Checkpoint on the same day, and never in the last two days
    /// before the exam.
    fn assert_all_placed(p: &Plan, units: &[Unit], learn_last: usize) {
        for u in units {
            let days = learn_days(p, &u.id);
            assert_eq!(days.len(), 1, "{} on {days:?}", u.id);
            assert_eq!(day_of_kind(p, PlanItemKind::Checkpoint, Some(&u.id)), Some(days[0]), "{}", u.id);
            assert!(days[0] <= learn_last, "{} on day {}", u.id, days[0]);
        }
    }

    #[test]
    fn work_is_spread_evenly_over_the_days_left_without_a_time_budget() {
        // Exam in 8 days: learning on days 0..=5 (none in the last 2 days before the exam).
        let mut course = plain(Some(NOW + 8 * DAY));
        course.created_at = NOW;
        let mut list = units(14);
        // However long a unit is, it is one step, never split across days.
        list[0].est_minutes = 400;
        let p = plan(&course, &list, &[], &[]);
        assert_eq!(p.days.len(), 9);
        assert_eq!(learn_counts(&p), [3, 3, 2, 2, 2, 2, 0, 0, 0]);
        assert_all_placed(&p, &list, 5);
        let long: Vec<_> =
            p.days.iter().flat_map(|d| &d.items).filter(|it| it.unit_id.as_deref() == Some("u00")).collect();
        assert_eq!(long.len(), 2, "one Learn and one Checkpoint");
        // A course made today has nothing to be behind on.
        assert_eq!(p.pace, PlanPace::OnTrack);

        // Prerequisites come first even when the even spread puts them on the same day.
        let prereqs = [edge("u13", "u00")];
        let p = plan(&course, &list, &prereqs, &[]);
        assert!(learn_days(&p, "u13")[0] <= learn_days(&p, "u00")[0]);
        assert_all_placed(&p, &list, 5);

        // No exam date: a steady rolling pace over two weeks.
        let mut open = plain(None);
        open.created_at = NOW;
        let p = plan(&open, &units(5), &[], &[]);
        assert_eq!(p.days.len(), 14);
        assert_eq!(learn_counts(&p)[..4], [2, 2, 1, 0]);
        assert_eq!(p.pace, PlanPace::OnTrack);
        let p = plan(&open, &units(40), &[], &[]);
        assert!(learn_counts(&p).iter().all(|&n| n == OPEN_PACE), "{:?}", learn_counts(&p));
    }

    #[test]
    fn falling_behind_rolls_the_rest_forward_and_rebalances() {
        // Yesterday 10 units were left over 7 learning days: 2 were due. Today 6 learning days are left.
        let course = plain(Some(NOW + 8 * DAY));
        let list = units(10);

        // Yesterday's 2 done: on track, the other 8 spread over the 6 days.
        let mut on_pace = list.clone();
        for u in &mut on_pace[..2] {
            u.mastered_at = Some(NOW - DAY);
        }
        let p = plan(&course, &on_pace, &[], &[]);
        assert_eq!(p.pace, PlanPace::OnTrack);
        assert_eq!(learn_counts(&p)[..7], [2, 2, 1, 1, 1, 1, 0]);

        // Nothing done yesterday: 2 behind, and the plan has already moved them into the days left.
        let p = plan(&course, &list, &[], &[]);
        assert_eq!(p.pace, PlanPace::Behind { units: 2 });
        assert_eq!(learn_counts(&p)[..7], [2, 2, 2, 2, 1, 1, 0]);
        assert_all_placed(&p, &list, 5);

        // Closer to the exam: yesterday's share was bigger, and still nothing is dropped.
        let late = Course { exam_at: Some(NOW + 6 * DAY), ..course.clone() };
        let p = plan(&late, &list, &[], &[]);
        assert_eq!(p.pace, PlanPace::Behind { units: 2 });
        assert_eq!(learn_counts(&p)[..5], [3, 3, 2, 2, 0]);
        assert_all_placed(&p, &list, 3);

        // One done today counts toward today's share; it stays in today, done, and 1 more is left for today.
        let mut started = list.clone();
        started[0].started_at = Some(NOW - 2 * HOUR);
        started[0].mastered_at = Some(NOW - HOUR);
        let checkpoints = [CheckpointResult { unit_id: "u00".into(), score: 0.9, passed: true, at: NOW - HOUR }];
        let p = build(&view(&course, &started, &[], &[], &checkpoints), &[], clock());
        assert_eq!(p.pace, PlanPace::Behind { units: 2 });
        let today: Vec<_> = p.days[0].items.iter().filter(|it| it.kind == PlanItemKind::Learn).collect();
        assert_eq!(today.len(), 2);
        assert!(today[0].done && today[0].unit_id.as_deref() == Some("u00"));
        assert!(!today[1].done);
        assert_all_placed(&p, &started, 5);
    }

    #[test]
    fn getting_ahead_pulls_the_rest_forward() {
        let course = plain(Some(NOW + 8 * DAY));
        let mut list = units(10);
        // 4 done yesterday when 2 were due: 2 ahead, and the 6 left are 1 a day.
        for u in &mut list[..4] {
            u.mastered_at = Some(NOW - DAY);
        }
        let p = plan(&course, &list, &[], &[]);
        assert_eq!(p.pace, PlanPace::Ahead { units: 2 });
        assert_eq!(learn_counts(&p)[..7], [1, 1, 1, 1, 1, 1, 0]);

        // 2 more today when 1 was due: 3 ahead, and the last learning day is free.
        for u in &mut list[4..6] {
            u.mastered_at = Some(NOW - HOUR);
        }
        let p = plan(&course, &list, &[], &[]);
        assert_eq!(p.pace, PlanPace::Ahead { units: 3 });
        assert_eq!(learn_counts(&p)[..7], [2, 1, 1, 1, 1, 0, 0]);
        assert!(p.days[0].items.iter().filter(|it| it.kind == PlanItemKind::Learn).all(|it| it.done));
    }

    #[test]
    fn after_the_exam_the_plan_is_reviews_only() {
        let list = units(6);
        let cards = [reviewed_card("k", "u00", 2.0, 5.0)];
        // Also when the exam was earlier today.
        for exam in [NOW - DAY, NOW - HOUR] {
            let p = plan(&plain(Some(exam)), &list, &[], &cards);
            assert_eq!(p.pace, PlanPace::Done);
            let kinds: Vec<_> = p.days.iter().flat_map(|d| &d.items).map(|it| it.kind).collect();
            assert_eq!(kinds, [PlanItemKind::Review], "{exam}");
            assert_eq!(p.notes, ["The exam is over: reviews only, no new learning."]);
        }
    }

    #[test]
    fn after_the_exam_without_flashcards_nothing_is_planned() {
        let mut course = plain(Some(NOW - DAY));
        course.settings.flashcards = false;
        let cards = [reviewed_card("k", "u00", 2.0, 5.0)];
        let p = plan(&course, &units(3), &[], &cards);
        assert_eq!(p.pace, PlanPace::Done);
        assert!(p.days.iter().all(|d| d.items.is_empty()));
        assert_eq!(p.notes, ["The exam is over."]);
    }

    /// However close the exam is, the plan is the same day-by-day plan: every unit learned with its checkpoint on the
    /// learning days left, and only the steps that plan has.
    #[test]
    fn an_exam_hours_or_days_away_keeps_the_day_by_day_plan() {
        let list = units(5);
        for exam in [NOW + 2 * HOUR, NOW + DAY, NOW + 2 * DAY, NOW + 3 * DAY] {
            let p = plan(&plain(Some(exam)), &list, &[], &[]);
            assert_all_placed(&p, &list, 0);
            let kinds: Vec<_> = p.days.iter().flat_map(|d| &d.items).map(|it| it.kind).collect();
            assert!(
                kinds.iter().all(|k| matches!(
                    k,
                    PlanItemKind::Learn | PlanItemKind::Checkpoint | PlanItemKind::Review | PlanItemKind::Consolidate
                )),
                "{exam}: {kinds:?}"
            );
        }
    }

    #[test]
    fn nothing_left_to_learn_is_done() {
        let mut list = units(3);
        for u in &mut list {
            u.mastered_at = Some(NOW - 10 * DAY);
        }
        let cards = [reviewed_card("k", "u00", 2.0, 5.0)];
        for exam in [Some(NOW + 10 * DAY), None] {
            let p = plan(&plain(exam), &list, &[], &cards);
            assert_eq!(p.pace, PlanPace::Done, "{exam:?}");
            assert!(learn_counts(&p).iter().all(|&n| n == 0));
            assert_eq!(p.days[0].items[0].kind, PlanItemKind::Review);
        }
        // No units at all: nothing to do either.
        assert_eq!(plan(&plain(Some(NOW + 10 * DAY)), &[], &[], &[]).pace, PlanPace::Done);
    }

    #[test]
    fn prerequisites_are_learned_first_and_fixed_slots_placed() {
        let exam_at = NOW + 20 * DAY - HOUR;
        let course = course(Some(exam_at));
        assert_eq!(clock().day_number(exam_at) - clock().day_number(NOW), 20);
        // Created in reverse so that creation order alone would get it wrong.
        let units = vec![
            Unit { est_minutes: 90, ..unit("c", "M", 3, NOW + 3) },
            unit("b", "M", 2, NOW + 2),
            unit("a", "M", 1, NOW + 1),
            unit("x", "M", 3, NOW),
        ];
        let prereqs = [edge("a", "b"), edge("b", "c")];
        let p = plan(&course, &units, &prereqs, &[]);

        assert_eq!(p.days.len(), 21);
        assert_eq!(p.days[0].day, "2026-12-07");
        let exam = p.days.last().unwrap();
        assert!(exam.is_exam_day && exam.items.is_empty());
        assert!(p.days[..20].iter().all(|d| !d.is_exam_day));

        for (before, after) in [("a", "b"), ("b", "c")] {
            let before_day = learn_days(&p, before)[0];
            let after_day = learn_days(&p, after)[0];
            assert!(before_day <= after_day, "{before} on {before_day}, {after} on {after_day}");
            let ck = day_of_kind(&p, PlanItemKind::Checkpoint, Some(before)).unwrap();
            assert!(ck <= after_day);
        }
        assert_all_placed(&p, &units, 17);

        // Mock 3 days out, consolidate the day before, no learning in the last 2 days before the exam.
        assert_eq!(day_of_kind(&p, PlanItemKind::Mock, None), Some(17));
        assert_eq!(day_of_kind(&p, PlanItemKind::Consolidate, None), Some(19));
        for d in &p.days[18..] {
            assert!(d.items.iter().all(|it| it.kind != PlanItemKind::Learn));
        }
        // Cards of learned units are forecast for review (8 estimated per unit without cards).
        assert!(p.days.iter().flat_map(|d| &d.items).any(|it| it.kind == PlanItemKind::Review));
        assert!(p.notes.iter().any(|n| n.contains("Mock exam on 2026-12-24")));
        // Deterministic.
        assert_eq!(p, plan(&course, &units, &prereqs, &[]));
    }

    #[test]
    fn reviews_forecast_and_measured_pace() {
        let course = course(Some(NOW + 10 * DAY));
        let mut units = vec![unit("a", "M", 2, NOW)];
        units[0].mastered_at = Some(NOW - 5 * DAY);
        let cards: Vec<_> = (0..40).map(|i| reviewed_card(&format!("c{i}"), "a", 2.0, 3.0)).collect();
        let checkpoints = [CheckpointResult { unit_id: "a".into(), score: 0.9, passed: true, at: NOW - 5 * DAY }];
        let view = view(&course, &units, &[], &cards, &checkpoints);
        let p = build(&view, &[], clock());
        // All 40 are overdue: reviewed today at 15 s → 10 minutes; not done since they are due.
        let today = &p.days[0].items[0];
        assert_eq!(
            (today.kind, today.title.as_str(), today.minutes, today.done),
            (PlanItemKind::Review, "Review 40 cards", 10, false)
        );
        // Every card comes back at least once before the exam window closes.
        let total: u32 =
            p.days.iter().flat_map(|d| &d.items).filter(|it| it.kind == PlanItemKind::Review).count() as u32;
        assert!(total >= 2);

        let logs: Vec<ReviewLog> = (0..30)
            .map(|i| ReviewLog {
                id: format!("l{i}"),
                card_id: "c0".into(),
                unit_id: "a".into(),
                at: NOW - DAY,
                rating: Rating::Good,
                confidence: None,
                response: String::new(),
                predicted: 0.9,
                elapsed_ms: 30_000,
                confident_error: false,
            })
            .collect();
        let p = build(&view, &logs, clock());
        assert_eq!(p.days[0].items[0].minutes, 20, "40 × 30 s");
    }

    #[test]
    fn todays_items_are_marked_done() {
        let course = course(Some(NOW + 15 * DAY));
        let mut units = vec![unit("a", "M", 2, NOW - DAY), unit("b", "M", 2, NOW)];
        units[0].started_at = Some(NOW - HOUR);
        units[0].mastered_at = Some(NOW);
        let checkpoints = [CheckpointResult { unit_id: "a".into(), score: 0.9, passed: true, at: NOW }];
        let prereqs = [edge("a", "b")];
        let p = build(&view(&course, &units, &prereqs, &[], &checkpoints), &[], clock());
        let today = &p.days[0];
        let find = |kind, id: &str| {
            today.items.iter().find(|it| it.kind == kind && it.unit_id.as_deref() == Some(id)).unwrap()
        };
        assert!(find(PlanItemKind::Learn, "a").done);
        assert!(find(PlanItemKind::Checkpoint, "a").done);
        assert!(
            !p.days.iter().flat_map(|d| &d.items).filter(|it| it.unit_id.as_deref() == Some("b")).any(|it| it.done)
        );
        let review = today.items.iter().find(|it| it.kind == PlanItemKind::Review);
        assert!(review.is_none_or(|r| r.done), "nothing is due");
    }

    /// A mid-course library: chains and a branch, one unit mastered with reviewed cards, one started, cards of
    /// mixed phases, an exam in 18 days.
    fn compat_fixture() -> (Course, Vec<Unit>, Vec<Prereq>, Vec<crate::Card>, Vec<CheckpointResult>) {
        let mut course = course(Some(NOW + 18 * DAY - 2 * HOUR));
        course.priming = contract::PrimingStatus::Skipped;
        let mut units = vec![
            Unit { est_minutes: 30, ..unit("limits", "Limits", 3, NOW - 20 * DAY) },
            Unit { est_minutes: 60, ..unit("continuity", "Limits", 2, NOW - 20 * DAY + 1) },
            Unit { est_minutes: 75, ..unit("derivative", "Derivatives", 3, NOW - 20 * DAY + 2) },
            Unit { est_minutes: 45, ..unit("chain", "Derivatives", 3, NOW - 20 * DAY + 3) },
            Unit { est_minutes: 0, ..unit("implicit", "Derivatives", 2, NOW - 20 * DAY + 4) },
            Unit { est_minutes: 50, ..unit("related", "Applications", 1, NOW - 20 * DAY + 5) },
            Unit { est_minutes: 40, ..unit("extrema", "Applications", 3, NOW - 20 * DAY + 6) },
            Unit { est_minutes: 35, ..unit("lhopital", "Applications", 1, NOW - 20 * DAY + 7) },
        ];
        units[0].started_at = Some(NOW - 10 * DAY);
        units[0].mastered_at = Some(NOW - 8 * DAY);
        units[1].started_at = Some(NOW - 2 * DAY);
        let prereqs = vec![
            edge("limits", "continuity"),
            edge("limits", "derivative"),
            edge("derivative", "chain"),
            edge("chain", "implicit"),
            edge("implicit", "related"),
            edge("derivative", "extrema"),
            edge("continuity", "lhopital"),
            edge("derivative", "lhopital"),
        ];
        let mut cards: Vec<crate::Card> =
            (0..6).map(|i| reviewed_card(&format!("lim{i}"), "limits", 3.0 + f64::from(i), 2.0)).collect();
        cards.push(reviewed_card("cont0", "continuity", 1.5, 1.0));
        cards.extend((0..4).map(|i| new_card(&format!("cont{}", i + 1), "continuity")));
        cards.extend((0..5).map(|i| new_card(&format!("der{i}"), "derivative")));
        let checkpoints =
            vec![CheckpointResult { unit_id: "limits".into(), score: 0.85, passed: true, at: NOW - 8 * DAY }];
        (course, units, prereqs, cards, checkpoints)
    }

    fn item_lines(p: &Plan) -> Vec<String> {
        p.days
            .iter()
            .flat_map(|d| {
                d.items.iter().map(move |it| {
                    format!(
                        "{} {:?} {} {} {}{}",
                        d.day,
                        it.kind,
                        it.unit_id.as_deref().unwrap_or("-"),
                        it.title,
                        it.minutes,
                        if it.done { " done" } else { "" }
                    )
                })
            })
            .collect()
    }

    /// Priming only adds its suggestion: a course never primed gets the same plan plus "Find what you know" first
    /// on today, with or without progress.
    #[test]
    fn prime_only_adds_its_suggestion() {
        let (course, units, prereqs, cards, checkpoints) = compat_fixture();
        let view = view(&course, &units, &prereqs, &cards, &checkpoints);
        let p = build(&view, &[], clock());

        let mut not_started_course = course.clone();
        not_started_course.priming = contract::PrimingStatus::NotStarted;
        let not_started = CourseView { course: &not_started_course, ..view };
        let primed = build(&not_started, &[], clock());
        let mut expected = item_lines(&p);
        expected.insert(0, "2026-12-07 Prime - Find what you know 10".into());
        assert_eq!(item_lines(&primed), expected);
        assert_eq!((&primed.pace, &primed.notes), (&p.pace, &p.notes));

        let mut fresh = units.clone();
        for u in &mut fresh {
            (u.started_at, u.mastered_at) = (None, None);
        }
        let fresh_cards: Vec<_> =
            cards.iter().map(|c| crate::Card { memory: fsrs::new_memory(NOW - DAY), ..c.clone() }).collect();
        let skipped = CourseView { units: &fresh, cards: &fresh_cards, checkpoints: &[], ..view };
        let not_started = CourseView { course: &not_started_course, ..skipped };
        let base = build(&skipped, &[], clock());
        let primed = build(&not_started, &[], clock());
        assert!(item_lines(&base).iter().all(|l| !l.contains("Prime")));
        let mut expected = item_lines(&base);
        expected.insert(0, "2026-12-07 Prime - Find what you know 10".into());
        assert_eq!(item_lines(&primed), expected);
        assert_eq!((primed.pace, primed.notes), (base.pace, base.notes));

        // Done: unchanged.
        let mut done_course = course.clone();
        done_course.priming = contract::PrimingStatus::Done;
        let done = build(&CourseView { course: &done_course, ..view }, &[], clock());
        assert_eq!(item_lines(&done), item_lines(&p));
    }

    fn prior(level: Familiarity) -> Option<contract::Prior> {
        Some(contract::Prior { level, source: contract::PriorSource::Asked, missed_objectives: vec![], at: NOW - HOUR })
    }

    fn learn_total(p: &Plan) -> u32 {
        p.days
            .iter()
            .flat_map(|d| &d.items)
            .filter(|it| it.kind == PlanItemKind::Learn)
            .map(|it| u32::from(it.minutes))
            .sum()
    }

    fn items(p: &Plan, kind: PlanItemKind) -> Vec<(usize, &PlanItem)> {
        p.days
            .iter()
            .enumerate()
            .flat_map(|(i, d)| d.items.iter().filter(move |it| it.kind == kind).map(move |it| (i, it)))
            .collect()
    }

    #[test]
    fn priors_shrink_the_plan() {
        let mut course = course(Some(NOW + 20 * DAY - HOUR));
        course.priming = contract::PrimingStatus::Done;
        let mut units = vec![
            unit("a", "M", 2, NOW),
            unit("b", "M", 2, NOW + 1),
            unit("c", "M", 2, NOW + 2),
            Unit { est_minutes: 0, ..unit("d", "M", 2, NOW + 3) },
        ];
        let prereqs = [edge("a", "b"), edge("b", "c")];
        let base = plan(&course, &units, &prereqs, &[]);
        assert_eq!(learn_total(&base), 180);
        assert!(items(&base, PlanItemKind::ProveIt).is_empty());

        units[0].prior = prior(Familiarity::Known);
        units[1].prior = prior(Familiarity::Partial);
        units[2].prior = prior(Familiarity::New);
        let p = plan(&course, &units, &prereqs, &[]);
        // a: none; b: max(10, round(0.4 × 45)) = 18; c and d (never primed, default 45) in full.
        assert_eq!(learn_total(&p), 18 + 45 + 45);
        assert!(learn_days(&p, "a").is_empty());
        assert_eq!(day_of_kind(&p, PlanItemKind::Checkpoint, Some("a")), None);
        // The Known unit unlocks b right away; b gets a refresher and its usual checkpoint.
        assert_eq!(learn_days(&p, "b"), [0]);
        let titles: Vec<&str> = items(&p, PlanItemKind::Learn)
            .iter()
            .filter(|(_, it)| it.unit_id.as_deref() == Some("b"))
            .map(|(_, it)| it.title.as_str())
            .collect();
        assert_eq!(titles, ["Refresh: Unit b"]);
        assert!(day_of_kind(&p, PlanItemKind::Checkpoint, Some("b")).is_some());
        assert!(
            items(&p, PlanItemKind::Learn)
                .iter()
                .all(|(_, it)| it.title.starts_with("Learn: ") || it.unit_id.as_deref() == Some("b"))
        );
        // One Prove it for the Known unit, today.
        let prove = items(&p, PlanItemKind::ProveIt);
        assert_eq!(prove.len(), 1);
        let (day, it) = prove[0];
        assert_eq!(
            (day, it.unit_id.as_deref(), it.title.as_str(), it.minutes, it.done),
            (0, Some("a"), "Prove it: Unit a", 10, false)
        );
        // Planned minutes agree with the priming estimate.
        let view = view(&course, &units, &prereqs, &[], &[]);
        assert_eq!(crate::priming::learning_minutes(&view, &[]), 10 + 28 + 55 + 55);

        // Proven: no more Prove it, and it counts as mastered.
        units[0].tested_out = true;
        let p = plan(&course, &units, &prereqs, &[]);
        assert!(items(&p, PlanItemKind::ProveIt).is_empty());
        assert!(learn_days(&p, "a").is_empty());

        // Everything known: only Prove it, which is still something to do.
        let all_known: Vec<Unit> =
            units.iter().map(|u| Unit { prior: prior(Familiarity::Known), tested_out: false, ..u.clone() }).collect();
        let p = plan(&course, &all_known, &prereqs, &[]);
        assert_eq!(learn_total(&p), 0);
        let prove = items(&p, PlanItemKind::ProveIt);
        assert_eq!(prove.len(), 1);
        assert_eq!(
            (prove[0].0, prove[0].1.unit_id.as_deref(), prove[0].1.title.as_str(), prove[0].1.minutes),
            (0, None, "Prove it: 4 units", 20)
        );
        assert_eq!(p.pace, PlanPace::OnTrack);
    }

    #[test]
    fn prime_is_offered_while_unproven_units_remain() {
        let course = course(Some(NOW + 20 * DAY - HOUR));
        assert_eq!(course.priming, contract::PrimingStatus::NotStarted);
        let mut units = vec![unit("a", "M", 2, NOW), unit("b", "M", 2, NOW + 1)];
        let p = plan(&course, &units, &[], &[]);
        let first = &p.days[0].items[0];
        assert_eq!(
            (first.kind, first.title.as_str(), first.minutes, first.done),
            (PlanItemKind::Prime, "Find what you know", 10, false)
        );
        assert_eq!(items(&p, PlanItemKind::Prime).len(), 1);
        // No units: nothing to prime.
        assert!(items(&plan(&course, &[], &[], &[]), PlanItemKind::Prime).is_empty());
        // A reviewed card or a started unit doesn't hide it: the rest of the course can still be primed.
        let p = plan(&course, &units, &[], &[reviewed_card("k", "a", 3.0, 1.0)]);
        assert_eq!(p.days[0].items[0].kind, PlanItemKind::Prime);
        assert_eq!(items(&p, PlanItemKind::Prime).len(), 1);
        units[1].started_at = Some(NOW - DAY);
        let p = plan(&course, &units, &[], &[]);
        assert_eq!(p.days[0].items[0].kind, PlanItemKind::Prime);
        // One unit proven, the other not: still offered.
        units[0].mastered_at = Some(NOW - DAY);
        assert_eq!(items(&plan(&course, &units, &[], &[]), PlanItemKind::Prime).len(), 1);
        // Every unit mastered or tested out: nothing left to find.
        units[1].tested_out = true;
        assert!(items(&plan(&course, &units, &[], &[]), PlanItemKind::Prime).is_empty());
        // Skipped, in progress or done: no suggestion.
        units[0].mastered_at = None;
        units[1].tested_out = false;
        for status in
            [contract::PrimingStatus::Skipped, contract::PrimingStatus::InProgress, contract::PrimingStatus::Done]
        {
            let c = Course { priming: status, ..course.clone() };
            assert!(items(&plan(&c, &units, &[], &[]), PlanItemKind::Prime).is_empty(), "{status:?}");
        }
    }

    /// A course with an exam ahead: the whole plan (days, pace, notes) as a snapshot. `CRAM_UPDATE_SNAPSHOT=1`
    /// rewrites it.
    #[test]
    fn plan_matches_the_snapshot() {
        let mut course = course(Some(NOW + 12 * DAY + 4 * HOUR));
        course.priming = contract::PrimingStatus::Done;
        let units = vec![
            Unit { est_minutes: 30, ..unit("a", "M1", 2, NOW) },
            Unit { est_minutes: 40, ..unit("b", "M1", 3, NOW + 1) },
            Unit { est_minutes: 30, ..unit("c", "M2", 1, NOW + 2) },
            Unit { est_minutes: 50, mastered_at: Some(NOW - 3 * DAY), ..unit("d", "M2", 2, NOW + 3) },
            Unit { est_minutes: 30, ..unit("e", "M2", 3, NOW + 4) },
        ];
        let prereqs = [edge("a", "b"), edge("b", "e"), edge("d", "e")];
        let cards = [reviewed_card("k1", "d", 4.0, 2.0), reviewed_card("k2", "d", 10.0, 1.0), new_card("k3", "a")];
        let p = plan(&course, &units, &prereqs, &cards);
        let got =
            serde_json::to_string_pretty(&serde_json::json!({ "days": p.days, "pace": p.pace, "notes": p.notes }))
                .unwrap();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/full_plan.json");
        if std::env::var_os("CRAM_UPDATE_SNAPSHOT").is_some() {
            std::fs::write(path, &got).unwrap();
        }
        assert_eq!(got, std::fs::read_to_string(path).unwrap());
    }

    /// Card reviews of any kind in the plan: due reviews and the consolidation day.
    fn reviewing(p: &Plan) -> usize {
        p.days.iter().flat_map(|d| &d.items).filter(|it| reviews_cards(it.kind)).count()
    }

    #[test]
    fn flashcards_off_plans_no_reviews_and_on_brings_them_back() {
        let mut course = course(Some(NOW + 20 * DAY - HOUR));
        course.priming = contract::PrimingStatus::Done;
        let units = vec![unit("a", "M", 2, NOW), unit("b", "M", 2, NOW + 1)];
        let cards = [reviewed_card("k1", "a", 2.0, 3.0), reviewed_card("k2", "a", 5.0, 1.0), new_card("k3", "b")];
        let on = plan(&course, &units, &[], &cards);
        assert!(!items(&on, PlanItemKind::Review).is_empty());

        course.settings.flashcards = false;
        let off = plan(&course, &units, &[], &cards);
        assert_eq!(reviewing(&off), 0);
        assert!(!off.notes.iter().any(|n| n.contains("reviews only")));
        // Learning and checkpoints are planned as before.
        for id in ["a", "b"] {
            assert!(!learn_days(&off, id).is_empty(), "{id}");
            assert!(day_of_kind(&off, PlanItemKind::Checkpoint, Some(id)).is_some(), "{id}");
        }
        // Close to the exam, the same.
        let near = Course { exam_at: Some(NOW + 2 * DAY), ..course.clone() };
        assert_eq!(reviewing(&plan(&near, &units, &[], &cards)), 0);

        course.settings.flashcards = true;
        assert_eq!(plan(&course, &units, &[], &cards).days, on.days, "the same cards plan the same reviews");
    }

    #[test]
    fn flashcards_off_hides_cards_from_unit_states_and_the_review_queue() {
        let mut course = course(None);
        let units = vec![unit("a", "M", 2, NOW)];
        let cards = [reviewed_card("k1", "a", 2.0, 3.0), new_card("k2", "a")];
        let q = crate::ReviewQuery { course_id: "c".into(), unit_ids: vec![], minutes: Some(20), extra: true };
        let seen = |course: &Course| {
            let view = CourseView {
                course,
                units: &units,
                prereqs: &[],
                cards: &cards,
                checkpoints: &[],
                weights: &crate::fsrs::DEFAULT_WEIGHTS,
            };
            let s = &unit_states(&view, clock())[0];
            (s.cards_total, s.cards_due, crate::session::queue(&view, &q, 0, clock()).items.len())
        };
        let on = seen(&course);
        assert_eq!((on.0, on.1), (2, 1));
        assert!(on.2 > 0);
        course.settings.flashcards = false;
        assert_eq!(seen(&course), (0, 0, 0), "nothing due to announce, nothing to review");
        course.settings.flashcards = true;
        assert_eq!(seen(&course), on);
    }

    #[test]
    fn pretest_off_goes_straight_to_learning_and_on_brings_it_back() {
        let mut course = course(Some(NOW + 20 * DAY - HOUR));
        assert_eq!(course.priming, contract::PrimingStatus::NotStarted);
        let units = vec![
            Unit { prior: prior(Familiarity::Known), ..unit("a", "M", 2, NOW) },
            Unit { prior: prior(Familiarity::Partial), ..unit("b", "M", 2, NOW + 1) },
            unit("c", "M", 2, NOW + 2),
        ];
        let on = plan(&course, &units, &[], &[]);
        assert_eq!(on.days[0].items[0].kind, PlanItemKind::Prime);
        assert_eq!(items(&on, PlanItemKind::ProveIt).len(), 1);

        course.settings.pretest = false;
        let off = plan(&course, &units, &[], &[]);
        assert!(items(&off, PlanItemKind::Prime).is_empty());
        assert!(items(&off, PlanItemKind::ProveIt).is_empty());
        let first = off.days[0].items.iter().find(|it| !reviews_cards(it.kind)).map(|it| it.kind);
        assert_eq!(first, Some(PlanItemKind::Learn), "the first thing to do is learning");
        // Every unit is learned in full with its checkpoint, whatever was answered before.
        assert_eq!(learn_total(&off), 3 * 45);
        assert!(items(&off, PlanItemKind::Learn).iter().all(|(_, it)| it.title.starts_with("Learn: ")));
        for id in ["a", "b", "c"] {
            assert!(day_of_kind(&off, PlanItemKind::Checkpoint, Some(id)).is_some(), "{id}");
        }
        let near = Course { exam_at: Some(NOW + 2 * DAY), ..course.clone() };
        let p = plan(&near, &units, &[], &[]);
        assert!(items(&p, PlanItemKind::Prime).is_empty() && items(&p, PlanItemKind::ProveIt).is_empty());
        assert!(!learn_days(&p, "a").is_empty(), "the known unit is taught too");

        course.settings.pretest = true;
        assert_eq!(plan(&course, &units, &[], &[]).days, on.days, "the answers given count again");
    }
}
