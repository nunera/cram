//! Priming, "Find what you know" (docs/priming.md): sessions over the map, the question bank and its writers,
//! self-sort, finishing (priors, seeded cards, the Prove it quiz), and hand-set priors.
//!
//! The adaptive logic is `cram_core::priming`; this module stores, schedules agents, and emits events.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use contract::*;
use cram_core::fsrs::{self, Params};
use cram_core::priming::{self as core, BankQuestion, Outcome};
use cram_core::{graph, plan};
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::agent::prompts::Prompt;
use crate::agent::tools::args;
use crate::agent::workers::{self, QuestionArg, Worker, validate_question};
use crate::app::{AppRef, Snapshot, clock, new_id, now_ms};
use crate::db::{self, PrimingAnswerRow, SessionRow};
use crate::error::{ApiErr, ApiResult};
use crate::share;

const TOOL: &str = "submit_priming_questions";
/// Units per writer.
const BATCH: usize = 8;
const WRITE_TIMEOUT: Duration = Duration::from_secs(6 * 60);
/// Map edits that change which units are Known refresh the Prove it quiz once they settle.
const PROVE_IT_DEBOUNCE: Duration = Duration::from_secs(3);
/// Longest note on what the learner knew, in characters.
pub(crate) const NOTE_MAX: usize = 2000;

/// At most two bank writers at once, whatever the number of courses or sessions (agents share a small pool).
static WRITERS: Semaphore = Semaphore::const_new(2);

/// Per course: units whose bank is being written, and the last writer error.
#[derive(Default)]
struct Flight {
    units: HashSet<Id>,
    error: String,
}

static FLIGHTS: LazyLock<Mutex<HashMap<Id, Flight>>> = LazyLock::new(Mutex::default);
/// Per course: the latest pending Prove it refresh.
static REFRESHES: LazyLock<Mutex<HashMap<Id, u64>>> = LazyLock::new(Mutex::default);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn writing(course_id: &str) -> bool {
    lock(&FLIGHTS).get(course_id).is_some_and(|f| !f.units.is_empty())
}

// ───────────────────────────── shared helpers ─────────────────────────────

/// A response or answer as the learner saw it: the choice text for mcq/true-false, else as typed.
pub fn shown(q: &BankQuestion, raw: &str) -> String {
    match q.kind {
        QuestionKind::Mcq | QuestionKind::TrueFalse => {
            raw.trim().parse::<usize>().ok().and_then(|i| q.choices.get(i)).cloned().unwrap_or_else(|| raw.to_owned())
        }
        _ => raw.to_owned(),
    }
}

/// Answered Sure and got it wrong.
pub fn confident_miss(a: &PrimingAnswerRow) -> bool {
    !a.correct && !a.dont_know && a.confidence == Some(Confidence::Sure)
}

fn open(status: PrimingSessionStatus) -> bool {
    matches!(status, PrimingSessionStatus::Preparing | PrimingSessionStatus::Ready)
}

/// Every unit's plan level now: the session's belief where it has one, else the unit's stored prior.
fn levels(s: &Snapshot, beliefs: &[UnitBelief]) -> Vec<(Id, Option<Familiarity>)> {
    s.units
        .iter()
        .map(|u| {
            let belief = beliefs.iter().find(|b| b.unit_id == u.id).and_then(|b| b.level);
            (u.id.clone(), belief.or_else(|| u.prior.as_ref().map(|p| p.level)))
        })
        .collect()
}

fn stored_levels(s: &Snapshot) -> Vec<(Id, Option<Familiarity>)> {
    levels(s, &[])
}

/// Picks the question to ask now (Questions mode, open session) and the status that goes with it: keeps the
/// current question while its unit is unsettled. With no question to ask while `pending` (writers still working)
/// and some unsettled unit in scope still without questions, the session is Preparing until the next batch lands;
/// Ready with no question only means the bank is complete (or writing failed) and nothing is left to ask.
fn advance(row: &mut SessionRow, s: &Snapshot, bank: &[BankQuestion], pending: bool) {
    if row.mode != PrimingMode::Questions || !open(row.status) {
        row.current_id = None;
        return;
    }
    let still_open = row
        .current_id
        .as_ref()
        .and_then(|id| bank.iter().find(|q| &q.id == id))
        .is_some_and(|q| row.beliefs.iter().any(|b| b.unit_id == q.unit_id && !b.settled));
    if !still_open {
        let scope: HashSet<&str> = row.unit_ids.iter().map(String::as_str).collect();
        let usable: Vec<BankQuestion> = bank.iter().filter(|q| scope.contains(q.unit_id.as_str())).cloned().collect();
        row.current_id = core::next(&row.beliefs, &s.view(), &usable, &row.asked);
    }
    // `remaining_estimate` is 0 once the question cap is reached: then nothing more will be asked anyway.
    let waiting = row.current_id.is_none()
        && pending
        && !missing_units(row, bank).is_empty()
        && core::remaining_estimate(&row.beliefs, &s.view()) > 0;
    row.status = if waiting { PrimingSessionStatus::Preparing } else { PrimingSessionStatus::Ready };
}

fn question_out(s: &Snapshot, q: &BankQuestion) -> PrimingQuestion {
    PrimingQuestion {
        id: q.id.clone(),
        unit_id: q.unit_id.clone(),
        unit_title: s.unit(&q.unit_id).map(|u| u.title.clone()).unwrap_or_default(),
        tier: q.tier,
        kind: q.kind,
        prompt: q.prompt.clone(),
        choices: q.choices.clone(),
    }
}

/// The answer of an open session still waiting for "How confident were you?": given, but not counted yet.
fn waiting_answer(c: &Connection, row: &SessionRow) -> ApiResult<Option<PrimingAnswerRow>> {
    if row.mode != PrimingMode::Questions || !open(row.status) {
        return Ok(None);
    }
    Ok(db::session_answers(c, &row.id)?.into_iter().rfind(|a| !row.asked.contains(&a.question_id)))
}

fn session_out(c: &Connection, s: &Snapshot, row: &SessionRow, bank: &[BankQuestion]) -> ApiResult<PrimingSession> {
    let view = s.view();
    let exists = |id: &str| s.unit(id).is_some();
    let beliefs: Vec<UnitBelief> = row.beliefs.iter().filter(|b| exists(&b.unit_id)).cloned().collect();
    let current = row.current_id.as_ref().and_then(|id| bank.iter().find(|q| &q.id == id)).map(|q| question_out(s, q));
    // The answered question may have gone stale since, so it comes from the whole bank.
    let feedback = match waiting_answer(c, row)? {
        Some(a) => {
            let q = db::bank_question(c, &a.question_id)?;
            Some(PrimingFeedback {
                question: question_out(s, &q),
                response: a.response,
                correct: a.correct,
                dont_know: a.dont_know,
                not_sure: a.not_sure,
                answer: q.answer,
                explanation: q.explanation,
            })
        }
        None => None,
    };
    let asking = row.mode == PrimingMode::Questions && open(row.status);
    Ok(PrimingSession {
        id: row.id.clone(),
        course_id: row.course_id.clone(),
        mode: row.mode,
        status: row.status,
        unit_ids: row.unit_ids.iter().filter(|id| exists(id)).cloned().collect(),
        remaining_estimate: if asking { core::remaining_estimate(&beliefs, &view) } else { 0 },
        plan_minutes_before: row.plan_minutes_before,
        plan_minutes_now: core::learning_minutes(&view, &levels(s, &beliefs)),
        beliefs,
        current,
        feedback,
        answered: u32::try_from(row.asked.len()).unwrap_or(u32::MAX),
        error: row.error.clone(),
        created_at: row.created_at,
    })
}

/// Makes a graded answer count, with how confident the learner was (1–10, read as guess/unsure/sure; none after "I
/// haven't learned this yet" or "Not sure") and their note on what they knew: moves the beliefs and records the
/// question as asked.
fn count_answer(
    c: &Connection,
    row: &mut SessionRow,
    s: &Snapshot,
    mut a: PrimingAnswerRow,
    sure: Option<u8>,
    note: String,
) -> ApiResult<()> {
    let q = db::bank_question(c, &a.question_id)?;
    a.sure = if a.dont_know || a.not_sure { None } else { sure };
    a.confidence = a.sure.map(core::confidence);
    a.note = note;
    let outcome = Outcome {
        question_id: q.id.clone(),
        correct: a.correct,
        confidence: a.confidence,
        dont_know: a.dont_know,
        not_sure: a.not_sure,
    };
    core::update(&mut row.beliefs, &s.view(), &q, &outcome);
    db::insert_priming_answer(c, &a)?;
    row.asked.push(q.id.clone());
    if row.current_id.as_ref() == Some(&q.id) {
        row.current_id = None;
    }
    Ok(())
}

/// Loads a session with what it is shown with (the bank as it may still be asked: fresh questions only).
fn load(c: &Connection, id: &str) -> ApiResult<(SessionRow, Snapshot, Vec<BankQuestion>)> {
    let row = db::session(c, id)?;
    let s = Snapshot::load(c, &row.course_id)?;
    let bank = fresh_bank(c, &s)?;
    Ok((row, s, bank))
}

/// Ends a session that is still open (Abandoned or Failed) and gives the course back its previous priming status
/// when no other session is open.
fn close_session(c: &Connection, row: &mut SessionRow, status: PrimingSessionStatus) -> ApiResult<()> {
    row.status = status;
    row.current_id = None;
    db::update_session(c, row)?;
    let mut course = db::course(c, &row.course_id)?;
    if course.priming == PrimingStatus::InProgress && db::open_sessions(c, &row.course_id)?.is_empty() {
        course.priming = row.previous;
        db::update_course(c, &course)?;
    }
    Ok(())
}

fn changed(app: &AppRef, course_id: &str, session_id: &str) {
    app.emit(Event::PrimingChanged { course_id: course_id.to_owned(), session_id: session_id.to_owned() });
}

/// Units in scope that still need questions: unsettled, with no fresh bank question.
fn missing_units(row: &SessionRow, bank: &[BankQuestion]) -> Vec<Id> {
    let have: HashSet<&str> = bank.iter().map(|q| q.unit_id.as_str()).collect();
    row.beliefs.iter().filter(|b| !b.settled && !have.contains(b.unit_id.as_str())).map(|b| b.unit_id.clone()).collect()
}

// ───────────────────────────── freshness ─────────────────────────────

/// A unit's content as its questions are written against it: title, summary, objectives, source refs.
pub fn content_hash(u: &Unit) -> String {
    let json = serde_json::to_string(&(&u.title, &u.summary, &u.objectives, &u.source_refs)).unwrap_or_default();
    format!("{:016x}", fsrs::seed(&json))
}

/// Whether a bank question no longer fits its unit. Questions written before hashes existed (`unit_hash` '') are
/// judged by what is known: stale when their objective left the unit or an agent edited the unit after them.
fn is_stale(row: &db::BankRow, unit: Option<&Unit>, agent_edits: &[(Ms, String)]) -> bool {
    // Questions are multiple choice only: older type-in ones are rewritten.
    if row.question.kind != QuestionKind::Mcq {
        return true;
    }
    let Some(unit) = unit else { return true };
    if !row.unit_hash.is_empty() {
        return row.unit_hash != content_hash(unit);
    }
    let objective_gone = !unit.objectives.is_empty() && !unit.objectives.contains(&row.question.objective);
    objective_gone || agent_edits.iter().any(|(at, title)| title == &unit.title && *at > row.created_at)
}

/// Bank rows with whether each is stale.
fn judged_bank(c: &Connection, s: &Snapshot) -> ApiResult<Vec<(db::BankRow, bool)>> {
    let rows = db::bank_rows(c, &s.course.id)?;
    let edits =
        if rows.iter().any(|r| r.unit_hash.is_empty()) { db::agent_unit_edits(c, &s.course.id)? } else { Vec::new() };
    Ok(rows
        .into_iter()
        .map(|r| {
            let stale = is_stale(&r, s.unit(&r.question.unit_id), &edits);
            (r, stale)
        })
        .collect())
}

/// The questions that may still be asked: stale and flagged ones never are.
fn fresh_bank(c: &Connection, s: &Snapshot) -> ApiResult<Vec<BankQuestion>> {
    Ok(judged_bank(c, s)?.into_iter().filter(|(r, stale)| !stale && !r.flagged).map(|(r, _)| r.question).collect())
}

/// Deletes stale questions nobody answered (answered ones stay: their answers still count) and stamps fresh
/// questions written before hashes existed with their unit's hash. Answers the units that lost questions.
fn sweep(c: &Connection, s: &Snapshot) -> ApiResult<Vec<Id>> {
    let mut units = Vec::new();
    for (row, stale) in judged_bank(c, s)? {
        if stale && !row.answered {
            db::delete_bank_question(c, &row.question.id)?;
            if !units.contains(&row.question.unit_id) {
                units.push(row.question.unit_id.clone());
            }
        } else if !stale
            && row.unit_hash.is_empty()
            && let Some(u) = s.unit(&row.question.unit_id)
        {
            db::set_bank_hash(c, &row.question.id, &content_hash(u))?;
        }
    }
    Ok(units)
}

/// A unit was created, edited or deleted: drop its stale questions, rewrite them for open sessions that still need
/// them, and withdraw a stale question being asked.
pub fn content_changed(app: &AppRef, course_id: &str) {
    let app = Arc::clone(app);
    let course_id = course_id.to_owned();
    tokio::spawn(async move { refresh(&app, &course_id, false).await });
}

// ───────────────────────────── sessions ─────────────────────────────

pub async fn start(app: &AppRef, course_id: String, input: StartPriming) -> ApiResult<PrimingSession> {
    let info = app.agents.info(app).await;
    let available = info.available;
    let busy = writing(&course_id);
    let (out, abandoned, missing) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let s = Snapshot::load(&tx, &course_id)?;
            if s.units.is_empty() {
                return Err(ApiErr::conflict("This course has no units yet. Build the map first."));
            }
            let order = graph::topo_order(&s.units, &s.prereqs);
            let scope: Vec<Id> = if input.unit_ids.is_empty() {
                order
            } else {
                if let Some(bad) = input.unit_ids.iter().find(|id| s.unit(id).is_none()) {
                    return Err(ApiErr::bad(format!("Unit {bad} is not in this course.")));
                }
                let wanted: HashSet<&str> = input.unit_ids.iter().map(String::as_str).collect();
                order.into_iter().filter(|id| wanted.contains(id.as_str())).collect()
            };
            let view = s.view();
            sweep(&tx, &s)?;
            let bank = fresh_bank(&tx, &s)?;
            let beliefs = core::start(&view, &scope);
            // Questions need an agent only to write what the bank lacks.
            let have: HashSet<&str> = bank.iter().map(|q| q.unit_id.as_str()).collect();
            // Units being written right now (a prefetch after the Builder) count as covered: they will land.
            let in_flight: HashSet<Id> = lock(&FLIGHTS).get(&course_id).map(|f| f.units.clone()).unwrap_or_default();
            let covered = beliefs
                .iter()
                .all(|b| b.settled || have.contains(b.unit_id.as_str()) || in_flight.contains(&b.unit_id));
            let mode = input.mode.unwrap_or(if info.available || covered {
                PrimingMode::Questions
            } else {
                PrimingMode::SelfSort
            });
            if mode == PrimingMode::Questions && !info.available && !covered {
                return Err(ApiErr::unavailable(format!(
                    "The questions are written by an agent, and omp is unavailable: {}. Sort the units yourself instead.",
                    info.error.trim_end_matches('.')
                )));
            }
            let mut abandoned = Vec::new();
            for mut old in db::open_sessions(&tx, &course_id)? {
                let same: HashSet<&Id> = old.unit_ids.iter().collect();
                if old.mode == mode && same == scope.iter().collect::<HashSet<_>>() {
                    // Pressing Start again (or after a reload) resumes it.
                    let missing = if mode == PrimingMode::Questions { missing_units(&old, &bank) } else { vec![] };
                    let out = session_out(&tx, &s, &old, &bank)?;
                    tx.commit()?;
                    return Ok((out, abandoned, missing));
                }
                close_session(&tx, &mut old, PrimingSessionStatus::Abandoned)?;
                abandoned.push(old.id);
            }
            let mut course = db::course(&tx, &course_id)?;
            let mut row = SessionRow {
                id: new_id(),
                course_id: course_id.clone(),
                mode,
                status: PrimingSessionStatus::Ready,
                unit_ids: scope,
                beliefs,
                current_id: None,
                asked: Vec::new(),
                previous: course.priming,
                plan_minutes_before: core::learning_minutes(&view, &stored_levels(&s)),
                error: String::new(),
                created_at: now_ms(),
            };
            let missing = if mode == PrimingMode::Questions { missing_units(&row, &bank) } else { vec![] };
            // Writers start below for what's missing (or are already writing it).
            advance(&mut row, &s, &bank, busy || (info.available && !missing.is_empty()));
            db::insert_session(&tx, &row)?;
            course.priming = PrimingStatus::InProgress;
            db::update_course(&tx, &course)?;
            let out = session_out(&tx, &s, &row, &bank)?;
            tx.commit()?;
            Ok((out, abandoned, missing))
        })
        .await?;
    for id in abandoned {
        changed(app, &out.course_id, &id);
    }
    changed(app, &out.course_id, &out.id);
    app.emit(Event::CourseChanged { course_id: out.course_id.clone() });
    if !missing.is_empty() && available {
        write_bank(app, &out.course_id, missing);
    }
    Ok(out)
}

/// The open session of a course, if any (resuming after a reload).
pub async fn current(app: &AppRef, course_id: String) -> ApiResult<Option<PrimingSession>> {
    let id = course_id.clone();
    let row = app
        .db
        .call(move |c| {
            db::course(c, &id)?;
            Ok(db::open_sessions(c, &id)?.into_iter().next())
        })
        .await?;
    match row {
        Some(r) => get(app, r.id).await.map(Some),
        None => Ok(None),
    }
}

pub async fn get(app: &AppRef, session_id: String) -> ApiResult<PrimingSession> {
    let id = session_id.clone();
    let course_id = app.db.call(move |c| Ok(db::session(c, &id)?.course_id)).await?;
    // Heals a bank gone stale while the server was down (or edited behind its back).
    refresh(app, &course_id, false).await;
    let (out, missing) = app
        .db
        .call(move |c| {
            let (row, s, bank) = load(c, &session_id)?;
            let missing = if row.mode == PrimingMode::Questions && open(row.status) {
                missing_units(&row, &bank)
            } else {
                Vec::new()
            };
            Ok((session_out(c, &s, &row, &bank)?, missing))
        })
        .await?;
    // After a restart nothing is writing a Preparing session's questions: pick the work up again.
    if out.status == PrimingSessionStatus::Preparing && !writing(&out.course_id) {
        if missing.is_empty() || !app.agents.info(app).await.available {
            refresh(app, &out.course_id, true).await;
        } else {
            write_bank(app, &out.course_id, missing);
        }
    }
    Ok(out)
}

/// Grades an answer and shows it back (`feedback`); it counts once the learner says how confident they were
/// (`confidence`).
pub async fn answer(app: &AppRef, session_id: String, input: PrimingAnswer) -> ApiResult<PrimingSession> {
    if input.dont_know && input.not_sure {
        return Err(ApiErr::bad("Answer either \"I haven't learned this yet\" or \"Not sure\", not both."));
    }
    let out = app
        .db
        .call(move |c| {
            let (row, s, bank) = load(c, &session_id)?;
            if row.mode != PrimingMode::Questions {
                return Err(ApiErr::conflict("This session sorts units by hand; it has no questions."));
            }
            if row.asked.contains(&input.question_id) {
                // Sent twice: the first one counted.
                return session_out(c, &s, &row, &bank);
            }
            if let Some(waiting) = waiting_answer(c, &row)? {
                if waiting.question_id == input.question_id {
                    // Sent twice: the first one stands.
                    return session_out(c, &s, &row, &bank);
                }
                return Err(ApiErr::conflict("Say how confident you were in the last answer first."));
            }
            match row.status {
                PrimingSessionStatus::Ready => {}
                PrimingSessionStatus::Preparing => {
                    return Err(ApiErr::conflict("The questions are still being written."));
                }
                _ => return Err(ApiErr::conflict("This session is over.")),
            }
            if row.current_id.as_deref() != Some(input.question_id.as_str()) {
                return Err(ApiErr::conflict("That isn't the question being asked now. Reload to see it."));
            }
            let q = bank.iter().find(|q| q.id == input.question_id).ok_or_else(|| ApiErr::not_found("Question"))?;
            db::insert_priming_answer(
                c,
                &PrimingAnswerRow {
                    session_id: row.id.clone(),
                    question_id: q.id.clone(),
                    unit_id: q.unit_id.clone(),
                    correct: !input.dont_know && !input.not_sure && core::grade(q, &input.response),
                    response: if input.dont_know || input.not_sure { String::new() } else { input.response },
                    confidence: None,
                    sure: None,
                    note: String::new(),
                    dont_know: input.dont_know,
                    not_sure: input.not_sure,
                    elapsed_ms: input.elapsed_ms,
                    at: now_ms(),
                },
            )?;
            session_out(c, &s, &row, &bank)
        })
        .await?;
    changed(app, &out.course_id, &out.id);
    Ok(out)
}

/// "How confident were you?" (and what they knew, in their words) for the answer waiting after its feedback: it
/// counts, and the next question comes.
pub async fn confidence(app: &AppRef, session_id: String, mut input: PrimingConfidence) -> ApiResult<PrimingSession> {
    if input.sure.is_some_and(|n| !(1..=10).contains(&n)) {
        return Err(ApiErr::bad("How confident is a number from 1 to 10."));
    }
    input.note = input.note.trim().to_owned();
    if input.note.chars().count() > NOTE_MAX {
        return Err(ApiErr::bad(format!("Keep the note under {NOTE_MAX} characters.")));
    }
    let out = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let (mut row, s, bank) = load(&tx, &session_id)?;
            if row.asked.contains(&input.question_id) {
                // Sent twice: the first one counted.
                return session_out(&tx, &s, &row, &bank);
            }
            if !open(row.status) {
                return Err(ApiErr::conflict("This session is over."));
            }
            let a = waiting_answer(&tx, &row)?.filter(|a| a.question_id == input.question_id).ok_or_else(|| {
                ApiErr::conflict("That answer isn't waiting for how confident you were. Reload to see where you are.")
            })?;
            count_answer(&tx, &mut row, &s, a, input.sure, input.note)?;
            let pending = writing(&row.course_id);
            advance(&mut row, &s, &bank, pending);
            db::update_session(&tx, &row)?;
            let out = session_out(&tx, &s, &row, &bank)?;
            tx.commit()?;
            Ok(out)
        })
        .await?;
    changed(app, &out.course_id, &out.id);
    Ok(out)
}

/// Flags a question of this session as wrong or unclear: it is never asked again (in any session), an answer to it
/// still waiting for its confidence is dropped, and when its unit has no question left that the session still
/// needs, the unit's questions are written again (the writer is shown what was flagged).
pub async fn flag(app: &AppRef, session_id: String, input: FlagPrimingQuestion) -> ApiResult<PrimingSession> {
    let writer = app.agents.info(app).await.available.then_some(agent_writer as BatchWriter);
    flag_with(app, session_id, input, writer).await
}

/// `flag` with the writer for the rewrite (`None`: nobody can write questions).
async fn flag_with(
    app: &AppRef,
    session_id: String,
    input: FlagPrimingQuestion,
    writer: Option<BatchWriter>,
) -> ApiResult<PrimingSession> {
    let available = writer.is_some();
    let (out, rewrite) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let mut row = db::session(&tx, &session_id)?;
            let qid = input.question_id.as_str();
            let waiting = waiting_answer(&tx, &row)?.filter(|a| a.question_id == qid);
            let ours =
                row.current_id.as_deref() == Some(qid) || row.asked.iter().any(|id| id == qid) || waiting.is_some();
            if !ours {
                return Err(ApiErr::bad("That question isn't part of this session."));
            }
            let unit_id = db::bank_question(&tx, qid)?.unit_id;
            db::flag_bank_question(&tx, qid)?;
            if waiting.is_some() {
                db::delete_priming_answer(&tx, &row.id, qid)?;
            }
            let s = Snapshot::load(&tx, &row.course_id)?;
            let bank = fresh_bank(&tx, &s)?;
            let mut rewrite = Vec::new();
            if open(row.status) && row.mode == PrimingMode::Questions {
                if available && missing_units(&row, &bank).contains(&unit_id) {
                    rewrite.push(unit_id);
                }
                let pending = writing(&row.course_id) || !rewrite.is_empty();
                advance(&mut row, &s, &bank, pending);
                db::update_session(&tx, &row)?;
            }
            let out = session_out(&tx, &s, &row, &bank)?;
            tx.commit()?;
            Ok((out, rewrite))
        })
        .await?;
    if let Some(writer) = writer
        && !rewrite.is_empty()
    {
        write_bank_with(app, &out.course_id, rewrite, writer);
    }
    changed(app, &out.course_id, &out.id);
    Ok(out)
}

pub async fn rate(app: &AppRef, session_id: String, input: SelfRating) -> ApiResult<PrimingSession> {
    let out = app
        .db
        .call(move |c| {
            let (mut row, s, bank) = load(c, &session_id)?;
            if !open(row.status) {
                return Err(ApiErr::conflict("This session is over. Change the unit on the map instead."));
            }
            let b = row
                .beliefs
                .iter_mut()
                .find(|b| b.unit_id == input.unit_id)
                .ok_or_else(|| ApiErr::bad("That unit is not part of this session."))?;
            if input.level != Familiarity::Partial {
                b.missed_objectives.clear();
            }
            b.level = Some(input.level);
            b.settled = true;
            b.source = PriorSource::SelfRated;
            let pending = writing(&row.course_id);
            advance(&mut row, &s, &bank, pending);
            db::update_session(c, &row)?;
            session_out(c, &s, &row, &bank)
        })
        .await?;
    changed(app, &out.course_id, &out.id);
    Ok(out)
}

/// The day of the plan's last unfinished learning step (Learn, Checkpoint or Prove it), when there's an exam and
/// everything fits before it (an over-full plan has no "ready by" day).
fn ready_day(p: &Plan, course: &Course) -> Option<Day> {
    course.exam_at?;
    if matches!(p.fit, PlanFit::Over { .. }) {
        return None;
    }
    p.days
        .iter()
        .rev()
        .find(|d| {
            d.items.iter().any(|i| {
                !i.done && matches!(i.kind, PlanItemKind::Learn | PlanItemKind::Checkpoint | PlanItemKind::ProveIt)
            })
        })
        .map(|d| d.day.clone())
}

fn plan_of(c: &Connection, s: &Snapshot) -> ApiResult<Plan> {
    let overrides = db::overrides(c, &s.course.id)?;
    let logs = db::logs(c, &s.course.id)?;
    Ok(plan::build(&s.view(), &overrides, &logs, clock()))
}

/// For a card of a unit that just became Known: the memory of one Good review now, if it was never reviewed.
fn seeded(card: &Card, course: &Course, p: &Params, now: Ms) -> Option<Memory> {
    (card.memory.reps == 0).then(|| fsrs::seed_known(&card.memory, now, p, course.exam_at, fsrs::seed(&card.id)))
}

/// Sets a unit's prior and keeps its cards in step: becoming Known seeds its never-reviewed cards; leaving Known
/// puts the seeded cards still unreviewed back to New. Answers whether any card changed.
fn set_prior(c: &Connection, course: &Course, unit: &mut Unit, prior: Option<Prior>, now: Ms) -> ApiResult<bool> {
    let was_known = unit.prior.as_ref().is_some_and(|p| p.level == Familiarity::Known);
    let is_known = prior.as_ref().is_some_and(|p| p.level == Familiarity::Known);
    unit.prior = prior;
    db::update_unit(c, unit)?;
    let mut cards_changed = false;
    if is_known && !was_known {
        let p = Params::with_weights(db::weights(c)?, course.settings.target_retention);
        for mut card in db::unit_cards(c, &unit.id)? {
            if let Some(memory) = seeded(&card, course, &p, now) {
                card.memory = memory;
                db::update_card(c, &card)?;
                cards_changed = true;
            }
        }
    } else if was_known && !is_known {
        cards_changed = reset_seeded(c, &unit.id, now)?;
    }
    Ok(cards_changed)
}

fn reset_seeded(c: &Connection, unit_id: &str, now: Ms) -> ApiResult<bool> {
    let cards = db::seeded_unreviewed(c, unit_id)?;
    for mut card in cards.iter().cloned() {
        card.memory = fsrs::new_memory(now);
        db::update_card(c, &card)?;
    }
    Ok(!cards.is_empty())
}

pub async fn finish(app: &AppRef, session_id: String) -> ApiResult<PrimingResult> {
    let (mut result, course) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let (mut row, s, bank) = load(&tx, &session_id)?;
            if !open(row.status) {
                return Err(ApiErr::conflict("This session is already over."));
            }
            // "Good enough" while an answer's feedback shows: it counts, without a confidence.
            if let Some(a) = waiting_answer(&tx, &row)? {
                count_answer(&tx, &mut row, &s, a, None, String::new())?;
            }
            let ready_before = ready_day(&plan_of(&tx, &s)?, &s.course);
            let now = now_ms();
            let (mut known, mut partial, mut new) = (0u32, 0u32, 0u32);
            for (unit_id, prior) in core::finish(&row.beliefs, now) {
                let Some(unit) = s.unit(&unit_id) else { continue };
                // Real progress is never downgraded.
                if unit.mastered_at.is_some() || unit.tested_out {
                    continue;
                }
                match prior.level {
                    Familiarity::Known => known += 1,
                    Familiarity::Partial => partial += 1,
                    Familiarity::New => new += 1,
                }
                let mut unit = unit.clone();
                set_prior(&tx, &s.course, &mut unit, Some(prior), now)?;
            }
            row.status = PrimingSessionStatus::Done;
            row.current_id = None;
            db::update_session(&tx, &row)?;
            let mut course = db::course(&tx, &row.course_id)?;
            course.priming = PrimingStatus::Done;
            db::update_course(&tx, &course)?;
            // Answers on questions that went stale since still show (their questions are kept).
            let full_bank = db::bank(&tx, &row.course_id)?;
            let confident_misses: Vec<ConfidentMiss> = db::session_answers(&tx, &row.id)?
                .into_iter()
                .filter(confident_miss)
                .filter_map(|a| {
                    let q = full_bank.iter().find(|q| q.id == a.question_id)?;
                    Some(ConfidentMiss {
                        unit_id: a.unit_id.clone(),
                        prompt: q.prompt.clone(),
                        response: shown(q, &a.response),
                        answer: shown(q, &q.answer),
                        explanation: q.explanation.clone(),
                        note: a.note.clone(),
                    })
                })
                .collect();
            let after = Snapshot::load(&tx, &row.course_id)?;
            let ready_after = ready_day(&plan_of(&tx, &after)?, &after.course);
            let session = session_out(&tx, &after, &row, &bank)?;
            tx.commit()?;
            Ok((
                PrimingResult {
                    session,
                    known,
                    partial,
                    new,
                    confident_misses,
                    prove_it_quiz_id: None,
                    ready_before,
                    ready_after,
                },
                after.course,
            ))
        })
        .await?;
    let course_id = course.id.clone();
    changed(app, &course_id, &result.session.id);
    app.emit(Event::CourseChanged { course_id: course_id.clone() });
    app.graph_changed(&course_id);
    app.cards_changed(&course_id, None);
    result.prove_it_quiz_id = renew_prove_it(app, &course_id).await?;
    Ok(result)
}

pub async fn abandon(app: &AppRef, session_id: String) -> ApiResult<()> {
    let row = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let mut row = db::session(&tx, &session_id)?;
            match row.status {
                PrimingSessionStatus::Preparing | PrimingSessionStatus::Ready => {
                    close_session(&tx, &mut row, PrimingSessionStatus::Abandoned)?;
                }
                PrimingSessionStatus::Abandoned | PrimingSessionStatus::Failed => {}
                PrimingSessionStatus::Done => return Err(ApiErr::conflict("This session is already finished.")),
            }
            tx.commit()?;
            Ok(row)
        })
        .await?;
    changed(app, &row.course_id, &row.id);
    app.emit(Event::CourseChanged { course_id: row.course_id.clone() });
    app.emit(Event::PlanChanged { course_id: row.course_id });
    Ok(())
}

/// "Skip, teach me everything": priming Skipped, any open session abandoned.
pub async fn skip(app: &AppRef, course_id: String) -> ApiResult<Course> {
    let (course, abandoned) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let mut abandoned = Vec::new();
            for mut row in db::open_sessions(&tx, &course_id)? {
                row.status = PrimingSessionStatus::Abandoned;
                row.current_id = None;
                db::update_session(&tx, &row)?;
                abandoned.push(row.id);
            }
            let mut course = db::course(&tx, &course_id)?;
            course.priming = PrimingStatus::Skipped;
            db::update_course(&tx, &course)?;
            let course = share::course_out(&tx, course)?;
            tx.commit()?;
            Ok((course, abandoned))
        })
        .await?;
    for id in abandoned {
        changed(app, &course.id, &id);
    }
    app.emit(Event::CourseChanged { course_id: course.id.clone() });
    app.emit(Event::PlanChanged { course_id: course.id.clone() });
    Ok(course)
}

/// Sets a unit's prior from the map. Known by hand still needs the Prove it check.
pub async fn patch_prior(app: &AppRef, unit_id: String, p: PriorPatch) -> ApiResult<Unit> {
    let (unit, cards_changed) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let mut unit = db::unit(&tx, &unit_id)?;
            let course = db::course(&tx, &unit.course_id)?;
            let now = now_ms();
            let prior = p.level.map(|level| Prior {
                level,
                source: PriorSource::SelfRated,
                // A refresher keeps the objectives it was given; other levels have none.
                missed_objectives: match (&unit.prior, level) {
                    (Some(old), Familiarity::Partial) => old.missed_objectives.clone(),
                    _ => Vec::new(),
                },
                at: now,
            });
            let cards_changed = set_prior(&tx, &course, &mut unit, prior, now)?;
            tx.commit()?;
            Ok((unit, cards_changed))
        })
        .await?;
    app.graph_changed(&unit.course_id);
    if cards_changed {
        app.cards_changed(&unit.course_id, Some(&unit.id));
    }
    refresh_prove_it_later(app, &unit.course_id);
    Ok(unit)
}

// ───────────────────────────── Prove it ─────────────────────────────

/// Units the learner knows by priming or by hand that no Prove it quiz has confirmed yet.
fn unproven(s: &Snapshot) -> Vec<Id> {
    graph::topo_order(&s.units, &s.prereqs)
        .into_iter()
        .filter(|id| {
            s.unit(id).is_some_and(|u| {
                !u.tested_out
                    && u.mastered_at.is_none()
                    && u.prior.as_ref().is_some_and(|p| p.level == Familiarity::Known)
            })
        })
        .collect()
}

/// What to do about the course's Prove it quiz so the plan's Prove it item always has one behind it.
#[derive(Debug, PartialEq)]
enum ProveItPlan {
    /// The right quiz exists (or one is being taken: it stays until it's finished).
    Keep(Id),
    /// Delete stale unstarted quizzes, then write one over `create` (none when it's empty).
    Renew { delete: Vec<Id>, create: Vec<Id> },
}

fn prove_it_plan(unproven: Vec<Id>, unfinished: &[Quiz]) -> ProveItPlan {
    let taken = |q: &Quiz| match q.status {
        QuizStatus::InProgress | QuizStatus::Grading => true,
        QuizStatus::Rewriting => q.started_at.is_some(),
        _ => false,
    };
    if let Some(q) = unfinished.iter().find(|q| taken(q)) {
        return ProveItPlan::Keep(q.id.clone());
    }
    let wanted: HashSet<&Id> = unproven.iter().collect();
    if let [q] = unfinished
        && q.status != QuizStatus::Failed
        && !unproven.is_empty()
        && q.config.unit_ids.iter().collect::<HashSet<_>>() == wanted
    {
        return ProveItPlan::Keep(q.id.clone());
    }
    ProveItPlan::Renew { delete: unfinished.iter().map(|q| q.id.clone()).collect(), create: unproven }
}

/// Makes the course's Prove it quiz cover exactly its unproven Known units: creates one when there is none,
/// replaces a stale unstarted one, leaves one being taken alone. Answers the quiz id.
async fn renew_prove_it(app: &AppRef, course_id: &str) -> ApiResult<Option<Id>> {
    let id = course_id.to_owned();
    let (course, plan) = app
        .db
        .call(move |c| {
            let s = Snapshot::load(c, &id)?;
            let plan = prove_it_plan(unproven(&s), &db::unfinished_prove_its(c, &id)?);
            if let ProveItPlan::Renew { delete, .. } = &plan {
                let tx = c.transaction()?;
                for q in delete {
                    db::delete_quiz(&tx, q)?;
                }
                tx.commit()?;
            }
            Ok((s.course, plan))
        })
        .await?;
    let units = match plan {
        ProveItPlan::Keep(id) => return Ok(Some(id)),
        ProveItPlan::Renew { delete, create } => {
            for quiz_id in delete {
                app.emit(Event::QuizChanged { course_id: course_id.to_owned(), quiz_id });
            }
            create
        }
    };
    if units.is_empty() || !app.agents.info(app).await.available {
        return Ok(None);
    }
    Ok(Some(workers::create_prove_it(app, &course, units).await?.id))
}

/// Runs `job` once calls for `key` stop for `delay`: a burst of calls runs it once, after the last.
fn debounce<F>(key: &str, delay: Duration, job: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let generation = {
        let mut map = lock(&REFRESHES);
        let g = map.entry(key.to_owned()).or_default();
        *g += 1;
        *g
    };
    let key = key.to_owned();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        if lock(&REFRESHES).get(&key) != Some(&generation) {
            return;
        }
        job.await;
    });
}

/// Brings the Prove it quiz in line with the map once edits stop for a moment (one agent call per burst).
pub(crate) fn refresh_prove_it_later(app: &AppRef, course_id: &str) {
    let app = Arc::clone(app);
    let id = course_id.to_owned();
    debounce(course_id, PROVE_IT_DEBOUNCE, async move {
        if let Err(e) = renew_prove_it(&app, &id).await {
            tracing::warn!("refreshing the Prove it quiz: {e}");
        }
    });
}

/// Per-unit grading of a finished Prove it quiz (called inside `settle_in`'s transaction): a unit at or above the
/// pass mark is tested out (prior Proven); below, it becomes Partial with the objectives it missed, and the cards
/// seeded for it that are still unreviewed go back to New. Answers whether cards changed.
pub fn grade_prove_it(c: &Connection, q: &Quiz, now: Ms) -> ApiResult<bool> {
    let mut cards_changed = false;
    for unit_id in &q.config.unit_ids {
        let mut unit = match db::unit(c, unit_id) {
            Ok(u) => u,
            Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => continue,
            Err(e) => return Err(e),
        };
        if unit.tested_out || unit.mastered_at.is_some() {
            continue;
        }
        let scored: Vec<(&Question, f64)> = q
            .questions
            .iter()
            .filter(|x| &x.unit_id == unit_id)
            .map(|x| (x, q.answers.iter().find(|a| a.question_id == x.id).and_then(|a| a.score).unwrap_or(0.0)))
            .collect();
        if scored.is_empty() {
            continue;
        }
        let score = scored.iter().map(|(_, s)| s).sum::<f64>() / scored.len() as f64;
        if score >= q.config.pass_mark {
            unit.tested_out = true;
            unit.prior = Some(Prior {
                level: Familiarity::Known,
                source: PriorSource::Proven,
                missed_objectives: vec![],
                at: now,
            });
            db::update_unit(c, &unit)?;
        } else {
            let mut missed: Vec<String> = Vec::new();
            for (x, s) in &scored {
                let o = x.objective.trim();
                if *s < q.config.pass_mark && !o.is_empty() && !missed.iter().any(|m| m == o) {
                    missed.push(o.to_owned());
                }
            }
            if missed.is_empty() {
                missed = unit.objectives.clone();
            }
            unit.prior = Some(Prior {
                level: Familiarity::Partial,
                source: PriorSource::Proven,
                missed_objectives: missed,
                at: now,
            });
            db::update_unit(c, &unit)?;
            cards_changed |= reset_seeded(c, &unit.id, now)?;
        }
    }
    Ok(cards_changed)
}

// ───────────────────────────── the question bank ─────────────────────────────

/// After a Builder turn: a NotStarted course's bank is written in the background, so Start is instant.
pub fn after_builder_turn(app: &AppRef, chat_id: &str) {
    let app = Arc::clone(app);
    let chat_id = chat_id.to_owned();
    tokio::spawn(async move {
        let loaded = app
            .db
            .call(move |c| {
                let row = db::chat(c, &chat_id)?;
                let s = Snapshot::load(c, &row.chat.course_id)?;
                let have: HashSet<Id> = fresh_bank(c, &s)?.into_iter().map(|q| q.unit_id).collect();
                let (course, units) = (s.course, s.units);
                let missing: Vec<Id> = units
                    .iter()
                    .filter(|u| !u.tested_out && u.mastered_at.is_none() && !have.contains(&u.id))
                    .map(|u| u.id.clone())
                    .collect();
                Ok((row.chat.role, course, missing))
            })
            .await;
        let (role, course, missing) = match loaded {
            Ok(x) => x,
            Err(e) => return tracing::warn!("priming prefetch: {e}"),
        };
        if role != ChatRole::Builder || course.priming != PrimingStatus::NotStarted || missing.is_empty() {
            return;
        }
        if app.agents.info(&app).await.available {
            write_bank(&app, &course.id, missing);
        }
    });
}

/// Writes one batch of units' questions.
type BatchWriter = fn(AppRef, Id, Vec<Id>) -> BoxFuture<'static, Result<Vec<BankQuestion>, String>>;

fn agent_writer(app: AppRef, course_id: Id, units: Vec<Id>) -> BoxFuture<'static, Result<Vec<BankQuestion>, String>> {
    Box::pin(async move { write_batch(&app, &course_id, &units).await })
}

/// Splits units (in learning order) into batches of at most `BATCH`, as even as possible: 26 → 7, 7, 6, 6.
fn batches(units: &[Id]) -> Vec<Vec<Id>> {
    if units.is_empty() {
        return Vec::new();
    }
    let count = units.len().div_ceil(BATCH);
    let (base, extra) = (units.len() / count, units.len() % count);
    let mut rest = units;
    (0..count)
        .map(|i| {
            let (head, tail) = rest.split_at(base + usize::from(i < extra));
            rest = tail;
            head.to_vec()
        })
        .collect()
}

/// Starts writers for `units` not already being written.
fn write_bank(app: &AppRef, course_id: &str, units: Vec<Id>) {
    write_bank_with(app, course_id, units, agent_writer);
}

/// Batches are dispatched in learning order: a batch takes a writer slot only after the batches before it did, so
/// the first questions to land are for the first units, never a small tail batch. A batch is all or nothing
/// (`validate_bank` wants every tier of every unit); a failed batch is tried once more with a fresh writer.
fn write_bank_with(app: &AppRef, course_id: &str, units: Vec<Id>, writer: BatchWriter) {
    let fresh: Vec<Id> = {
        let mut flights = lock(&FLIGHTS);
        let flight = flights.entry(course_id.to_owned()).or_default();
        let fresh: Vec<Id> = units.into_iter().filter(|u| !flight.units.contains(u)).collect();
        flight.units.extend(fresh.iter().cloned());
        fresh
    };
    let app = Arc::clone(app);
    let course_id = course_id.to_owned();
    tokio::spawn(async move {
        for batch in batches(&fresh) {
            let permit = match WRITERS.acquire().await {
                Ok(p) => p,
                Err(e) => return tracing::warn!("priming writers closed: {e}"),
            };
            let app = Arc::clone(&app);
            let course_id = course_id.clone();
            tokio::spawn(async move {
                let mut result = written(&app, &course_id, &batch, writer).await;
                if let Err(e) = &result {
                    tracing::warn!("priming questions for {} units, retrying: {e}", batch.len());
                    result = written(&app, &course_id, &batch, writer).await;
                }
                drop(permit);
                store_batch(&app, &course_id, &batch, result).await;
            });
        }
    });
}

/// A batch's questions, each with the content hash of its unit as the writer was given it.
async fn written(
    app: &AppRef,
    course_id: &str,
    batch: &[Id],
    writer: BatchWriter,
) -> Result<Vec<(BankQuestion, String)>, String> {
    let id = course_id.to_owned();
    let hashes: HashMap<Id, String> = app
        .db
        .call(move |c| Ok(db::units(c, &id)?.iter().map(|u| (u.id.clone(), content_hash(u))).collect()))
        .await
        .map_err(|e| e.message)?;
    let questions = writer(Arc::clone(app), course_id.to_owned(), batch.to_vec()).await?;
    Ok(questions
        .into_iter()
        .filter_map(|q| {
            let hash = hashes.get(&q.unit_id)?.clone();
            Some((q, hash))
        })
        .collect())
}

/// Stores a batch's questions, takes its units off the writing list, and updates the open sessions. A unit edited
/// while its questions were being written gets them stale (its hash moved on): the refresh drops and rewrites them.
async fn store_batch(app: &AppRef, course_id: &str, batch: &[Id], result: Result<Vec<(BankQuestion, String)>, String>) {
    let stored = match result {
        Ok(questions) => {
            let id = course_id.to_owned();
            app.db
                .call(move |c| {
                    let tx = c.transaction()?;
                    let now = now_ms();
                    let units: HashSet<Id> = db::units(&tx, &id)?.into_iter().map(|u| u.id).collect();
                    for (q, hash) in questions.iter().filter(|(q, _)| units.contains(&q.unit_id)) {
                        db::insert_bank_question(&tx, &id, q, hash, now)?;
                    }
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.message)
        }
        Err(e) => Err(e),
    };
    {
        let mut flights = lock(&FLIGHTS);
        if let Some(f) = flights.get_mut(course_id) {
            for u in batch {
                f.units.remove(u);
            }
            if let Err(e) = &stored {
                f.error.clone_from(e);
            }
        }
    }
    if let Err(e) = &stored {
        tracing::warn!("priming questions for {} units: {e}", batch.len());
    }
    refresh(app, course_id, true).await;
}

/// Brings open sessions in line with the bank: drops stale questions (queuing a rewrite for each unit an open
/// session still needs, and withdrawing a stale question being asked), makes Preparing sessions Ready, picks
/// questions, or fails a session when nothing can be asked and nothing more is coming. `announce`: report every open
/// session (new questions landed), else only those that changed.
async fn refresh(app: &AppRef, course_id: &str, announce: bool) {
    let writer = app.agents.info(app).await.available.then_some(agent_writer as BatchWriter);
    refresh_with(app, course_id, announce, writer).await;
}

/// `refresh` with the writer for rewrites (`None`: nobody can write questions).
async fn refresh_with(app: &AppRef, course_id: &str, announce: bool, writer: Option<BatchWriter>) {
    let busy = writing(course_id);
    let available = writer.is_some();
    let error = lock(&FLIGHTS).get(course_id).map(|f| f.error.clone()).unwrap_or_default();
    let id = course_id.to_owned();
    let result = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let s = Snapshot::load(&tx, &id)?;
            let swept = sweep(&tx, &s)?;
            let bank = fresh_bank(&tx, &s)?;
            let have: HashSet<&str> = bank.iter().map(|q| q.unit_id.as_str()).collect();
            let mut touched = Vec::new();
            let mut rewrite: Vec<Id> = Vec::new();
            for mut row in db::open_sessions(&tx, &id)? {
                if row.mode != PrimingMode::Questions {
                    continue;
                }
                let needs: Vec<Id> = missing_units(&row, &bank)
                    .into_iter()
                    .filter(|u| swept.contains(u) && s.unit(u).is_some() && available)
                    .collect();
                let pending = busy || !needs.is_empty();
                for u in needs {
                    if !rewrite.contains(&u) {
                        rewrite.push(u);
                    }
                }
                if row.status == PrimingSessionStatus::Preparing
                    && !pending
                    && !row.unit_ids.iter().any(|u| have.contains(u.as_str()))
                {
                    row.error = if error.is_empty() {
                        "No questions could be written for these units.".to_owned()
                    } else {
                        format!("The questions couldn't be written: {error}.")
                    };
                    close_session(&tx, &mut row, PrimingSessionStatus::Failed)?;
                    touched.push(row.id);
                    continue;
                }
                let before = (row.status, row.current_id.clone(), row.error.clone());
                advance(&mut row, &s, &bank, pending);
                if !pending && !error.is_empty() && row.current_id.is_none() && !missing_units(&row, &bank).is_empty() {
                    row.error = format!("Questions for some units couldn't be written: {error}.");
                }
                let moved = before != (row.status, row.current_id.clone(), row.error.clone());
                if moved {
                    db::update_session(&tx, &row)?;
                }
                if announce || moved || !swept.is_empty() {
                    touched.push(row.id);
                }
            }
            tx.commit()?;
            Ok((touched, rewrite))
        })
        .await;
    match result {
        Ok((ids, rewrite)) => {
            if let Some(writer) = writer
                && !rewrite.is_empty()
            {
                write_bank_with(app, course_id, rewrite, writer);
            }
            for sid in &ids {
                changed(app, course_id, sid);
            }
            if !ids.is_empty() {
                app.emit(Event::CourseChanged { course_id: course_id.to_owned() });
            }
        }
        Err(e) => tracing::warn!("refreshing priming sessions of a deleted course? {e}"),
    }
    // Forget the course's error once nothing is writing (a writer started meanwhile keeps its entry).
    let mut flights = lock(&FLIGHTS);
    if flights.get(course_id).is_some_and(|f| f.units.is_empty()) {
        flights.remove(course_id);
    }
}

#[derive(Deserialize)]
struct BankArg {
    tier: PrimingTier,
    #[serde(flatten)]
    question: QuestionArg,
}

#[derive(Deserialize)]
struct BankArgs {
    questions: Vec<BankArg>,
}

async fn write_batch(app: &AppRef, course_id: &str, unit_ids: &[Id]) -> Result<Vec<BankQuestion>, String> {
    let id = course_id.to_owned();
    let (snap, sources, bank) = app
        .db
        .call(move |c| Ok((Snapshot::load(c, &id)?, db::sources(c, &id)?, db::bank_rows(c, &id)?)))
        .await
        .map_err(|e| e.message)?;
    let units: Vec<Unit> = unit_ids.iter().filter_map(|u| snap.unit(u)).cloned().collect();
    if units.is_empty() {
        return Ok(Vec::new());
    }
    let flagged: Vec<BankQuestion> = bank.into_iter().filter(|r| r.flagged).map(|r| r.question).collect();
    let message = writer_message(&units, &sources, &flagged);
    let mut worker = Worker::spawn(app, course_id, Prompt::PrimingWriter, TOOL).await?;
    let result = worker.run(&message, TOOL, WRITE_TIMEOUT, 1, |v| validate_bank(v, &units)).await;
    worker.close();
    result
}

/// What a bank writer is asked: each unit with its objectives and sources, and the questions of it the learner
/// flagged as wrong or unclear, so the new ones don't repeat them.
fn writer_message(units: &[Unit], sources: &[Source], flagged: &[BankQuestion]) -> String {
    let mut message = format!(
        "Write the priming questions for these {} units: exactly 3 per unit (recall, core, stretch), {} in total.\n",
        units.len(),
        units.len() * 3
    );
    for u in units {
        message.push_str(&format!("\n## “{}” (unitId: {})\n{}\nObjectives:\n", u.title, u.id, u.summary));
        for o in &u.objectives {
            message.push_str(&format!("- {o}\n"));
        }
        for r in &u.source_refs {
            if let Some(s) = sources.iter().find(|s| s.id == r.source_id) {
                let path = if s.path.is_empty() { "(file not on this machine)" } else { s.path.as_str() };
                message.push_str(&format!("Source: {} ({path}), {}\n", s.name, r.locator));
            }
        }
        let bad: Vec<&BankQuestion> = flagged.iter().filter(|q| q.unit_id == u.id).collect();
        if !bad.is_empty() {
            message.push_str("The learner flagged these earlier questions as wrong or unclear; don't repeat them:\n");
            for q in bad {
                message.push_str(&format!("- {}\n", q.prompt.replace('\n', " ")));
            }
        }
    }
    message.push_str(&format!("\nCall `{TOOL}` once with all questions."));
    message
}

/// Checks a `submit_priming_questions` call: every unit gets one question per tier, multiple choice, each
/// tied to one of its unit's objectives (normalized to the verbatim text).
fn validate_bank(v: Value, units: &[Unit]) -> Result<Vec<BankQuestion>, String> {
    let a: BankArgs = args(TOOL, v)?;
    let allowed: HashSet<QuestionKind> = [QuestionKind::Mcq].into();
    let ids: HashSet<String> = units.iter().map(|u| u.id.clone()).collect();
    let mut seen: HashSet<(Id, PrimingTier)> = HashSet::new();
    let mut out = Vec::with_capacity(a.questions.len());
    for (i, arg) in a.questions.into_iter().enumerate() {
        let n = i + 1;
        let q = validate_question(n, arg.question, &allowed, &ids)?;
        let Some(unit) = units.iter().find(|u| u.id == q.unit_id) else { continue };
        if !seen.insert((q.unit_id.clone(), arg.tier)) {
            return Err(format!("Question {n} is a second {} question for “{}”.", db::enc(&arg.tier), unit.title));
        }
        let objective = if unit.objectives.is_empty() {
            q.objective.trim().to_owned()
        } else {
            let want = q.objective.trim();
            unit.objectives.iter().find(|o| o.trim().eq_ignore_ascii_case(want)).cloned().ok_or_else(|| {
                format!(
                    "Question {n}: `objective` must be one of “{}”'s objectives, copied verbatim: {}",
                    unit.title,
                    unit.objectives.iter().map(|o| format!("“{o}”")).collect::<Vec<_>>().join("; ")
                )
            })?
        };
        out.push(BankQuestion {
            id: q.id,
            unit_id: q.unit_id,
            tier: arg.tier,
            kind: q.kind,
            prompt: q.prompt,
            choices: q.choices,
            answer: q.answer,
            tolerance: q.tolerance,
            explanation: q.explanation,
            objective,
        });
    }
    let missing: Vec<String> = units
        .iter()
        .flat_map(|u| {
            [PrimingTier::Recall, PrimingTier::Core, PrimingTier::Stretch]
                .into_iter()
                .filter(|t| !seen.contains(&(u.id.clone(), *t)))
                .map(|t| format!("{} for “{}” ({})", db::enc(&t), u.title, u.id))
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!("Missing questions: {}.", missing.join("; ")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
