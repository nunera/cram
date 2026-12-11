//! "Tell omp about this course", the first step of New course: the learner talks (or types) about the class, and
//! the hearer, an omp worker with one host tool (`submit_heard`, prompt `prompts/hearer.md`), picks out the course,
//! the exam, the minutes a day, the topics, the worries and the material they mentioned. The web shows each as a
//! chip to keep, untick or fix. Without omp nothing is picked out (503) and New course goes straight to its steps.

use std::sync::LazyLock;
use std::time::Duration;

use contract::Heard;
use chrono::{NaiveDate, NaiveTime};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::agent::prompts;
use crate::agent::tools::args;
use crate::agent::workers::{Patience, Worker};
use crate::app::{AppRef, clock};
use crate::error::{ApiErr, ApiResult};
use cram_core::Clock;

pub const TOOL: &str = "submit_heard";
const TIMEOUT: Duration = Duration::from_secs(90);
/// A few minutes of talking; more is a syllabus, which belongs on the material step.
const MAX_CHARS: usize = 6000;
/// Topics, worries or material hints kept, each.
const MAX_ITEMS: usize = 12;
/// Hearers running at once; the web sends one at a time, so more than this is a stuck tab or a loop.
static RUNNING: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

/// What the learner said, picked apart by the hearer. Empty words hear nothing (and start no agent).
pub async fn hear(app: &AppRef, text: &str) -> ApiResult<Heard> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Heard::default());
    }
    if text.chars().count() > MAX_CHARS {
        return Err(ApiErr::bad(
            "That's more than omp picks apart at once. Say it in a few sentences and add the rest as material.",
        ));
    }
    let info = app.agents.info(app).await;
    if !info.available {
        return Err(ApiErr::unavailable(format!("omp is off, so nothing was picked out. {}", info.error)));
    }
    let _turn = RUNNING.acquire().await.map_err(|e| ApiErr::internal(e.to_string()))?;
    let clk = clock();
    let mut worker = Worker::spawn_hearer(app, prompts::hearer(clk), TOOL)
        .await
        .map_err(|e| ApiErr::unavailable(format!("omp couldn't start to listen: {e}")))?;
    let message = format!(
        "What the learner said about their new course:\n\n\"\"\"\n{text}\n\"\"\"\n\nCall `{TOOL}` once with what they said."
    );
    let heard = worker.run(&message, TOOL, Patience::Within(TIMEOUT), 1, |v| validate(v, clk)).await;
    worker.close();
    heard.map_err(|e| ApiErr::unavailable(format!("omp couldn't pick things out just now: {e}")))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct HeardArg {
    course: String,
    subject: String,
    exam_at: String,
    exam_label: String,
    minutes_per_day: u32,
    topics: Vec<String>,
    worries: Vec<String>,
    material_hints: Vec<String>,
}

/// One line, single-spaced, at most `max` characters.
fn clean(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(max).collect::<String>().trim_end().to_owned()
}

/// Cleaned, empty ones dropped, each said once (case aside), and none of `taken`.
fn items(list: &[String], taken: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in list.iter().map(|s| clean(s.trim_end_matches(['.', ',', ';']), 80)) {
        let low = s.to_lowercase();
        if s.is_empty() || out.iter().chain(taken).any(|o| o.to_lowercase() == low) {
            continue;
        }
        out.push(s);
        if out.len() == MAX_ITEMS {
            break;
        }
    }
    out
}

/// `YYYY-MM-DD`, or with `THH:MM` (or a space) after it: the day and the time, the day today or later.
fn exam_at(s: &str, clock: Clock) -> Result<(Option<String>, Option<String>), String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok((None, None));
    }
    let (day, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    let wrong = || format!("examAt \"{s}\" must be YYYY-MM-DD or YYYY-MM-DDTHH:MM (24-hour).");
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| wrong())?;
    let time = match time.filter(|t| !t.is_empty()) {
        Some(t) => Some(
            NaiveTime::parse_from_str(t, "%H:%M")
                .or_else(|_| NaiveTime::parse_from_str(t, "%H:%M:%S"))
                .map_err(|_| wrong())?,
        ),
        None => None,
    };
    let today = clock.today();
    let day = day.format("%Y-%m-%d").to_string();
    // ISO days order as strings
    if day < today {
        return Err(format!(
            "examAt {day} is before today ({today}). A date already past this year means next year; leave it empty if \
             no date was said."
        ));
    }
    Ok((Some(day), time.map(|t| t.format("%H:%M").to_string())))
}

fn validate(v: Value, clock: Clock) -> Result<Heard, String> {
    let a: HeardArg = args(TOOL, v)?;
    if a.minutes_per_day > 600 {
        return Err(format!("minutesPerDay is minutes a day, 0 to 600; {} is too many.", a.minutes_per_day));
    }
    let (exam_day, exam_time) = exam_at(&a.exam_at, clock)?;
    let worries = items(&a.worries, &[]);
    Ok(Heard {
        course: clean(&a.course, 40),
        subject: clean(&a.subject, 80),
        exam_label: clean(&a.exam_label, 40),
        exam_day,
        exam_time,
        minutes_per_day: u16::try_from(a.minutes_per_day).ok().filter(|m| *m > 0),
        topics: items(&a.topics, &worries),
        material_hints: items(&a.material_hints, &[]),
        worries,
    })
}

#[cfg(test)]
mod tests;
