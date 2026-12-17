//! Pure study logic. See docs/architecture.md § "cram-core API".
//!
//! No IO, no clock (time is a parameter), no randomness (fuzz is hashed from ids).

pub mod crunch;
pub mod figure;
pub mod fsrs;
pub mod graph;
pub mod insights;
pub mod ladder;
pub mod learning;
pub mod lesson;
pub mod plan;
pub mod priming;
pub mod quiz;
pub mod session;
pub mod share;

#[cfg(test)]
mod testutil;

pub use contract::{
    ActivityPoint, Answer, CalibrationBin, Card, CardKind, Confidence, Course, CourseSettings, Day, DayOverride,
    Difficulty, FeedbackTiming, ForecastPoint, Gating, GradeInput, GradeResult, GradedBy, Id, Insights, Memory,
    Mistake, Ms, NextDue, Phase, Plan, PlanDay, PlanFit, PlanItem, PlanItemKind, Prereq, Question, QuestionKind, Quiz,
    QuizConfig, QuizKind, QuizStatus, Rating, ReviewItem, ReviewLog, ReviewQuery, ReviewQueue, ReviewReason, Unit,
    UnitState, UnitStatus, WeakObjective,
};

/// Milliseconds per minute.
pub(crate) const MINUTE: Ms = 60_000;
/// Milliseconds per hour.
pub(crate) const HOUR: Ms = 60 * MINUTE;
/// Milliseconds per day.
pub(crate) const DAY: Ms = 24 * HOUR;

/// Everything the core needs to know about one course.
#[derive(Debug, Clone, Copy)]
pub struct CourseView<'a> {
    pub course: &'a Course,
    pub units: &'a [Unit],
    pub prereqs: &'a [Prereq],
    pub cards: &'a [Card],
    /// Finished checkpoint/placement quizzes per unit: (unit_id, score 0–1, passed, finished_at).
    pub checkpoints: &'a [CheckpointResult],
    /// The learner's scheduler weights (fitted across courses, else the defaults); see [`CourseView::params`].
    pub weights: &'a fsrs::Weights,
}

/// One finished checkpoint or placement quiz for a unit.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointResult {
    pub unit_id: Id,
    pub score: f64,
    pub passed: bool,
    pub at: Ms,
}

/// Local-time helper: the server passes the local UTC offset (minutes east) for "today" math.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub now: Ms,
    pub offset_min: i32,
}

impl Clock {
    /// The local calendar day of `now`.
    pub fn today(&self) -> Day {
        self.day_of(self.now)
    }

    /// The local calendar day `at` falls on.
    pub fn day_of(&self, at: Ms) -> Day {
        day_string(self.day_number(at))
    }

    /// The instant local midnight starts `day`. `day` must be `YYYY-MM-DD` (as produced by [`Clock::day_of`]);
    /// a malformed value is treated as today.
    pub fn start_of_day(&self, day: &Day) -> Ms {
        let n = parse_day(day).unwrap_or_else(|| self.day_number(self.now));
        self.start_of_day_number(n)
    }

    /// Days since 1970-01-01 of the local day `at` falls on.
    pub(crate) fn day_number(&self, at: Ms) -> i64 {
        (at + Ms::from(self.offset_min) * MINUTE).div_euclid(DAY)
    }

    /// The instant local midnight starts day number `n` (days since 1970-01-01).
    pub(crate) fn start_of_day_number(&self, n: i64) -> Ms {
        n * DAY - Ms::from(self.offset_min) * MINUTE
    }
}

/// `YYYY-MM-DD` for a day number (days since 1970-01-01), proleptic Gregorian.
pub(crate) fn day_string(n: i64) -> Day {
    let (y, m, d) = civil_from_days(n);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Day number (days since 1970-01-01) of a `YYYY-MM-DD` string; `None` when malformed or not a real date.
pub(crate) fn parse_day(day: &str) -> Option<i64> {
    let mut parts = day.trim().splitn(3, '-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// Weekday of a day number, Monday = 0 … Sunday = 6.
pub(crate) fn weekday(n: i64) -> usize {
    // 1970-01-01 was a Thursday (3 with Monday = 0).
    (n + 3).rem_euclid(7) as usize
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Howard Hinnant's civil-date algorithms (http://howardhinnant.github.io/date_algorithms.html).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Mean of an iterator of values; `None` when empty.
pub(crate) fn mean(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.into_iter().fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for n in [-719_468, -1, 0, 1, 59, 60, 10_957, 11_016, 20_794, 2_932_896] {
            assert_eq!(parse_day(&day_string(n)), Some(n), "day {n}");
        }
        assert_eq!(day_string(0), "1970-01-01");
        assert_eq!(day_string(11_016), "2000-02-29");
        assert_eq!(parse_day("2026-12-07"), Some(20_794));
        assert_eq!(parse_day("2026-02-29"), None);
        assert_eq!(parse_day("garbage"), None);
        assert_eq!(weekday(20_794), 0, "2026-12-07 is a Monday");
    }

    #[test]
    fn clock_uses_offset() {
        // 2026-12-07T03:00Z
        let now = 20_794 * DAY + 3 * HOUR;
        let utc = Clock { now, offset_min: 0 };
        let chicago = Clock { now, offset_min: -360 };
        let tokyo = Clock { now, offset_min: 540 };
        assert_eq!(utc.today(), "2026-12-07");
        assert_eq!(chicago.today(), "2026-12-06");
        assert_eq!(tokyo.today(), "2026-12-07");
        assert_eq!(chicago.start_of_day(&"2026-12-06".to_string()), 20_793 * DAY + 6 * HOUR);
        assert_eq!(tokyo.start_of_day(&"2026-12-07".to_string()), 20_794 * DAY - 9 * HOUR);
        assert_eq!(chicago.day_of(chicago.start_of_day(&"2026-12-06".to_string())), "2026-12-06");
        assert_eq!(chicago.day_of(chicago.start_of_day(&"2026-12-06".to_string()) - 1), "2026-12-05");
    }
}
