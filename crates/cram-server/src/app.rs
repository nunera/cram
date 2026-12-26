//! Shared server state, time, ids, and the course snapshot the core computes over.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{Local, Offset};
use contract::*;
use cram_core::fsrs::Weights;
use cram_core::{CheckpointResult, Clock, CourseView};
use rusqlite::Connection;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::account::Auth;
use crate::agent::Agents;
use crate::db::{self, Db};
use crate::error::ApiResult;
use crate::scheduler::Fitting;
use crate::share::Imports;
use crate::share_client::ShareClient;
use crate::together::Together;

pub struct App {
    pub db: Db,
    pub events: broadcast::Sender<Event>,
    pub data: PathBuf,
    pub agents: Agents,
    pub shutdown: CancellationToken,
    /// The share service (`CRAM_SHARE_URL`).
    pub share: ShareClient,
    /// Import previews waiting for confirmation.
    pub imports: Imports,
    /// The scheduler fit in progress, if any, and the last fit's error.
    pub fitting: Fitting,
    /// Google sign-ins started here and not back yet.
    pub auth: Auth,
    /// The study room this computer hosts or is in (`crate::together`).
    pub together: Together,
}

pub type AppRef = Arc<App>;

impl App {
    pub fn emit(&self, event: Event) {
        // No subscribers is fine: nobody is watching.
        let _ = self.events.send(event);
    }

    pub fn course_dir(&self, course_id: &str) -> PathBuf {
        self.data.join("courses").join(course_id)
    }

    pub fn sources_dir(&self, course_id: &str) -> PathBuf {
        self.course_dir(course_id).join("sources")
    }

    pub fn chats_dir(&self, course_id: &str) -> PathBuf {
        self.course_dir(course_id).join("chats")
    }

    pub fn prompts_dir(&self, course_id: &str) -> PathBuf {
        self.course_dir(course_id).join("prompts")
    }

    /// Pictures learners put in the course's chats (`crate::chat_images`).
    pub fn chat_images_dir(&self, course_id: &str) -> PathBuf {
        self.course_dir(course_id).join("chat-images")
    }
}

pub fn now_ms() -> Ms {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Now, with the machine's local UTC offset for "today" math.
pub fn clock() -> Clock {
    let offset_min = Local::now().offset().fix().local_minus_utc() / 60;
    Clock { now: now_ms(), offset_min }
}

pub fn new_id() -> Id {
    ulid::Ulid::new().to_string()
}

/// Everything the core needs about one course, owned.
pub struct Snapshot {
    pub course: Course,
    pub units: Vec<Unit>,
    pub prereqs: Vec<Prereq>,
    pub cards: Vec<Card>,
    pub quizzes: Vec<Quiz>,
    pub checkpoints: Vec<CheckpointResult>,
    /// The learner's scheduler weights (app-wide).
    pub weights: Weights,
}

impl Snapshot {
    pub fn load(c: &Connection, course_id: &str) -> ApiResult<Snapshot> {
        let course = db::course(c, course_id)?;
        let quizzes = db::quizzes(c, course_id)?;
        Ok(Snapshot {
            checkpoints: checkpoints(&quizzes),
            units: db::units(c, course_id)?,
            prereqs: db::prereqs(c, course_id)?,
            cards: db::cards(c, course_id)?,
            quizzes,
            course,
            weights: db::weights(c)?,
        })
    }

    pub fn view(&self) -> CourseView<'_> {
        CourseView {
            course: &self.course,
            units: &self.units,
            prereqs: &self.prereqs,
            cards: &self.cards,
            checkpoints: &self.checkpoints,
            weights: &self.weights,
        }
    }

    pub fn unit(&self, id: &str) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    /// A unit by id, or by title (case-insensitive) as agents often write it.
    pub fn find_unit(&self, key: &str) -> Option<&Unit> {
        let key = key.trim();
        self.unit(key).or_else(|| self.units.iter().find(|u| u.title.trim().eq_ignore_ascii_case(key)))
    }
}

/// Finished checkpoint and placement quizzes, per unit in their scope. A unit's score is the mean of its own
/// questions when it has any, else a checkpoint's score. A placement passes or fails each unit on its own questions
/// and says nothing about a unit it asked none on.
pub fn checkpoints(quizzes: &[Quiz]) -> Vec<CheckpointResult> {
    let mut out = Vec::new();
    for q in quizzes {
        if q.status != QuizStatus::Done || !matches!(q.config.kind, QuizKind::Checkpoint | QuizKind::Placement) {
            continue;
        }
        let (Some(score), Some(passed)) = (q.score, q.passed) else { continue };
        let at = q.finished_at.unwrap_or(q.created_at);
        for unit_id in &q.config.unit_ids {
            if q.config.kind == QuizKind::Placement {
                if let Some(score) = cram_core::quiz::unit_score(q, unit_id) {
                    let passed = score >= q.config.pass_mark;
                    out.push(CheckpointResult { unit_id: unit_id.clone(), score, passed, at });
                }
                continue;
            }
            let scores: Vec<f64> = q
                .questions
                .iter()
                .filter(|x| &x.unit_id == unit_id && cram_core::quiz::counts(q, &x.id))
                .filter_map(|x| q.answers.iter().find(|a| a.question_id == x.id).and_then(|a| a.score))
                .collect();
            let unit_score = if scores.is_empty() { score } else { scores.iter().sum::<f64>() / scores.len() as f64 };
            out.push(CheckpointResult { unit_id: unit_id.clone(), score: unit_score, passed, at });
        }
    }
    out
}
