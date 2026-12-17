//! Agents without a chat: quiz writing and grading, the hearer, in `--no-session` omp processes with one host tool
//! each.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use contract::*;
use cram_core::{fsrs, insights, quiz};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::progress::Narrator;
use super::prompts::{self, Prompt};
use super::rpc::{Frame, Omp, Spawn, classify};
use super::tools::{args, definitions};
use crate::app::{AppRef, Snapshot, clock, new_id, now_ms};
use crate::db::{self, enc};
use crate::error::{ApiErr, ApiResult};
use futures_util::future::BoxFuture;

const GRADE_TIMEOUT: Duration = Duration::from_secs(90);
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// A writer nobody can stop (cram sheet, priming bank, multiple-choice rewrite) gives up after this long, so a stuck
/// one frees its writer slot. Generous: at Max effort a healthy writer can think quietly for many minutes.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// Why a stopped writer ended.
pub const STOPPED: &str = "stopped";

/// How long a worker may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patience {
    /// A short job someone is waiting on (grading, checking, hearing): given up after this long.
    Within(Duration),
    /// A quiz writer, which the learner can stop: as long as it needs. A quiet agent is thinking (at Max effort it can
    /// be silent a long time), not stuck; only its process exiting, the model reporting an error, or a stop ends it.
    Unlimited,
}

/// "90 seconds", "5 minutes", "1 minute".
fn span(d: Duration) -> String {
    let s = d.as_secs();
    let (n, unit) = if s >= 120 || (s >= 60 && s.is_multiple_of(60)) { (s / 60, "minute") } else { (s, "second") };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// A worker process and its frames.
pub struct Worker {
    /// Empty for the hearer, which runs before any course exists.
    pub course_id: String,
    omp: Arc<Omp>,
    rx: mpsc::UnboundedReceiver<Value>,
    used: bool,
    /// Prompts whose turn has not ended (`prompt_result` pending).
    open: u32,
    /// The `--thinking` level it runs at.
    effort: Effort,
    /// Tells someone what it is doing (the quiz page's progress log).
    narrator: Option<Narrator>,
    /// Cancelled when the learner stops it: the process is killed and the run ends with `STOPPED`.
    stop: CancellationToken,
}

/// What waiting for the next frame came to.
enum Wait {
    Frame(Value),
    /// The process exited.
    Gone,
    /// A `Within` deadline passed.
    Late(Duration),
    Stopped,
}

impl Worker {
    /// `tools`: the host tools it may call; `effort`: the run's override of the course's effort level.
    pub async fn spawn(
        app: &AppRef,
        course_id: &str,
        prompt: Prompt,
        tools: &[&str],
        effort: Option<Effort>,
    ) -> Result<Worker, String> {
        let id = course_id.to_owned();
        let (snap, sources) = app
            .db
            .call(move |c| Ok((Snapshot::load(c, &id)?, db::agent_sources(c, &id)?)))
            .await
            .map_err(|e| e.message)?;
        let system = prompts::render(prompt, &snap.course, &[], &sources, None, clock());
        let effort = effort.unwrap_or(snap.course.settings.effort);
        let course = snap.course;
        let types = course.settings.question_types;
        Self::launch(app, course_id, &app.prompts_dir(course_id), system, tools, types, effort, |file| {
            app.agents.spawn_spec(app, &course, file, None, true, effort)
        })
        .await
    }

    /// The hearer: it works before any course exists, so it has no sources, no course model and no built-in tools.
    pub async fn spawn_hearer(app: &AppRef, system: String, tool: &str) -> Result<Worker, String> {
        let dir = app.data.join("prompts");
        let spec = |file: &Path| app.agents.hearer_spec(app, file);
        Self::launch(app, "", &dir, system, &[tool], QuestionTypes::default(), Effort::Low, spec).await
    }

    /// Writes the system prompt to `dir`, starts omp with `spec`'s command line, gives it `tools`, and removes the
    /// prompt file again once omp has read it.
    #[allow(clippy::too_many_arguments)]
    async fn launch(
        app: &AppRef,
        course_id: &str,
        dir: &Path,
        system: String,
        tools: &[&str],
        types: QuestionTypes,
        effort: Effort,
        spec: impl FnOnce(&Path) -> Result<Spawn, String>,
    ) -> Result<Worker, String> {
        let file = dir.join(format!("{}-{}.md", tools.first().copied().unwrap_or("worker"), new_id()));
        tokio::fs::create_dir_all(dir).await.map_err(|e| e.to_string())?;
        tokio::fs::write(&file, system).await.map_err(|e| format!("Could not write the prompt: {e}"))?;
        let spawned = match spec(&file) {
            Ok(spec) => Omp::spawn(spec, app.agents.running()).await,
            Err(e) => Err(e),
        };
        let _ = tokio::fs::remove_file(&file).await;
        let (omp, rx) = spawned?;
        app.agents.track(&omp);
        omp.request("set_host_tools", definitions(tools, types), COMMAND_TIMEOUT).await?;
        Ok(Worker {
            course_id: course_id.to_owned(),
            omp,
            rx,
            used: false,
            open: 0,
            effort,
            narrator: None,
            stop: CancellationToken::new(),
        })
    }

    /// The `--thinking` level it runs at.
    pub fn effort(&self) -> Effort {
        self.effort
    }

    /// From now on, what the agent does is told to `narrator`.
    pub fn narrate(&mut self, narrator: Narrator) {
        self.narrator = Some(narrator);
    }

    /// Cancelling `stop` kills the agent and ends the run with `STOPPED`.
    pub fn stop_on(&mut self, stop: CancellationToken) {
        self.stop = stop;
    }

    fn note(&mut self, text: &str) {
        if let Some(n) = self.narrator.as_mut() {
            n.note(text);
        }
    }

    /// The narrator's count goes on from `from` for a batch of `size`; see `Narrator::batch`.
    pub fn batch(&mut self, from: usize, size: usize) {
        if let Some(n) = self.narrator.as_mut() {
            n.batch(from, size);
        }
    }

    pub fn close(&self) {
        self.omp.close();
    }

    /// Prompts and waits for the agent to call `tool` with arguments `accept` takes. A rejected call is answered
    /// with the error (the agent can fix it in the same turn) up to `retries` times; a turn that ends without the
    /// call gets one reminder. Besides that it ends early only when the agent's process exits, the model reports an
    /// error, it is stopped, or (for a short job) its deadline passes; see `Patience`.
    pub async fn run<T>(
        &mut self,
        message: &str,
        tool: &str,
        patience: Patience,
        retries: u8,
        mut accept: impl FnMut(Value) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.used {
            self.finish_turns().await?;
            self.omp.request("new_session", json!({}), COMMAND_TIMEOUT).await?;
        }
        self.used = true;
        let deadline = match patience {
            Patience::Within(limit) => Some((tokio::time::Instant::now() + limit, limit)),
            Patience::Unlimited => None,
        };
        self.prompt(message).await?;
        let mut rejected = 0u8;
        let mut reminded = false;
        loop {
            let wait = {
                let rx = &mut self.rx;
                let next = async move {
                    let got = match deadline {
                        Some((at, limit)) => tokio::time::timeout_at(at, rx.recv()).await.map_err(|_| limit),
                        None => Ok(rx.recv().await),
                    };
                    match got {
                        Ok(Some(v)) => Wait::Frame(v),
                        Ok(None) => Wait::Gone,
                        Err(limit) => Wait::Late(limit),
                    }
                };
                tokio::select! {
                    biased;
                    () = self.stop.cancelled() => Wait::Stopped,
                    w = next => w,
                }
            };
            let frame = match wait {
                Wait::Frame(v) => {
                    if let Some(n) = self.narrator.as_mut() {
                        n.frame(&v);
                    }
                    classify(&v)
                }
                Wait::Gone => {
                    // let the stderr reader finish so the message says why
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let tail = self.omp.stderr_tail();
                    let why = if tail.is_empty() { String::new() } else { format!(": {tail}") };
                    return Err(format!("the agent's process exited before it finished{why}"));
                }
                Wait::Late(limit) => return Err(format!("the agent took longer than {}", span(limit))),
                Wait::Stopped => {
                    self.omp.kill().await;
                    return Err(STOPPED.to_owned());
                }
            };
            match frame {
                Frame::ToolCall { id, tool: name, arguments } if name == tool => {
                    match checked(arguments, &mut accept) {
                        Ok(t) => {
                            self.omp.tool_result(&id, "Received. You are done; stop now.", false);
                            self.note("Delivered, and every one checks out");
                            return Ok(t);
                        }
                        Err(e) if rejected < retries => {
                            rejected += 1;
                            self.note(&format!("Sent back to be fixed: {e}"));
                            self.omp.tool_result(
                                &id,
                                &format!("{e} Fix this and call {tool} again with everything."),
                                true,
                            );
                        }
                        Err(e) => {
                            self.note(&format!("Still wrong after a fix: {e}"));
                            self.omp.tool_result(&id, &e, true);
                            return Err(e);
                        }
                    }
                }
                Frame::ToolCall { id, tool: name, .. } => {
                    self.omp.tool_result(&id, &format!("There is no tool {name} here; use {tool}."), true);
                }
                Frame::PromptResult { status, error, .. } => {
                    self.open = self.open.saturating_sub(1);
                    if status == "error" {
                        return Err(error.unwrap_or_else(|| "the model failed".to_owned()));
                    }
                    if reminded {
                        return Err(format!("the agent stopped without calling {tool}"));
                    }
                    reminded = true;
                    self.note("It stopped without handing anything in; asked it to now");
                    self.prompt(&format!("You must deliver your result by calling the `{tool}` tool now.")).await?;
                }
                _ => {}
            }
        }
    }

    async fn prompt(&mut self, message: &str) -> Result<(), String> {
        self.omp.request("prompt", json!({ "message": message }), COMMAND_TIMEOUT).await?;
        self.open += 1;
        Ok(())
    }

    /// Ends the previous job's turn (it usually ends by itself right after delivering): waits briefly, then aborts.
    async fn finish_turns(&mut self) -> Result<(), String> {
        let mut aborted = false;
        while self.open > 0 {
            let wait = if aborted { Duration::from_secs(10) } else { Duration::from_secs(2) };
            match tokio::time::timeout(wait, self.rx.recv()).await {
                Ok(Some(v)) => {
                    if let Frame::PromptResult { .. } = classify(&v) {
                        self.open -= 1;
                    }
                }
                Ok(None) => return Err(format!("the agent process stopped. {}", self.omp.stderr_tail())),
                Err(_) if !aborted => {
                    self.omp.request("abort", json!({}), COMMAND_TIMEOUT).await?;
                    aborted = true;
                }
                Err(_) => return Err("the previous grading turn would not end".to_owned()),
            }
        }
        Ok(())
    }
}

/// What a worker does with its tool's arguments: every ```figure in them must draw (and none sits in a choice), then
/// `accept` takes them. An error goes back to the agent as the tool's result.
fn checked<T>(arguments: Value, accept: impl FnOnce(Value) -> Result<T, String>) -> Result<T, String> {
    cram_core::figure::check_args(&arguments).map_err(|e| if e.ends_with('?') { e } else { format!("{e}.") })?;
    accept(arguments)
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.omp.close();
    }
}

// ───────────────────────────── quiz writing ─────────────────────────────

fn quiz_title(config: &QuizConfig, units: &[&Unit]) -> String {
    let label = match (config.kind, config.level) {
        _ if config.fixes.is_some() => "Fix your mistakes".to_owned(),
        (_, Some(n)) => format!("Level {n}"),
        (QuizKind::Checkpoint, None) => "Checkpoint".to_owned(),
        (QuizKind::Pretest, None) => "Pretest".to_owned(),
        (QuizKind::Placement, None) => "Placement".to_owned(),
        (QuizKind::Practice, None) => "Practice".to_owned(),
        (QuizKind::Mock, None) => return "Mock exam".to_owned(),
    };
    let names: Vec<&str> = units.iter().take(2).map(|u| u.title.as_str()).collect();
    match units.len() {
        0 => format!("{label}: whole course"),
        1 | 2 => format!("{label}: {}", names.join(", ")),
        n => format!("{label}: {} + {} more", names.join(", "), n - 2),
    }
}

/// Validates the config, allocates questions per unit, stores the quiz as Writing and starts its writer.
pub async fn create_quiz(app: &AppRef, course_id: String, config: QuizConfig) -> ApiResult<Quiz> {
    create(app, course_id, config, false).await
}

/// "Quiz me" on a unit: a short quiz on it alone at its level (`ladder::config`).
pub async fn quiz_me(app: &AppRef, unit_id: String) -> ApiResult<Quiz> {
    let (course, unit) = app
        .db
        .call(move |c| {
            let unit = db::unit(c, &unit_id)?;
            Ok((db::course(c, &unit.course_id)?, unit))
        })
        .await?;
    create(app, course.id.clone(), ladder::config(&unit, &course), false).await
}

/// The Fix your mistakes round of a finished "Quiz me" quiz (or of a fix round): one new question per miss.
pub async fn fix_round(app: &AppRef, quiz_id: String) -> ApiResult<Quiz> {
    let (course, config) = app
        .db
        .call(move |c| {
            let quiz = db::quiz(c, &quiz_id)?;
            let course = db::course(c, &quiz.course_id)?;
            let config = ladder::fix_config(&quiz, &course).map_err(ApiErr::conflict)?;
            Ok((course, config))
        })
        .await?;
    create(app, course.id, config, false).await
}

/// The Prove it quiz of a priming session: a Placement quiz over `unit_ids`, 2 questions per unit, no immediate
/// feedback, pass mark = the course's mastery threshold. Graded per unit when it is finished.
pub async fn create_prove_it(app: &AppRef, course: &Course, unit_ids: Vec<Id>) -> ApiResult<Quiz> {
    let max = quiz::max_count(QuizKind::Placement);
    let count = u8::try_from(unit_ids.len() * 2).unwrap_or(max).min(max);
    let config = QuizConfig {
        count,
        feedback: FeedbackTiming::End,
        pass_mark: course.settings.mastery_threshold,
        ..quiz::default_config(QuizKind::Placement, unit_ids, course)
    };
    create(app, course.id.clone(), config, true).await
}

async fn create(app: &AppRef, course_id: String, mut config: QuizConfig, prove_it: bool) -> ApiResult<Quiz> {
    let info = app.agents.info(app).await;
    if !info.available {
        return Err(ApiErr::unavailable(format!(
            "Quizzes are written by an agent, and omp is unavailable: {}",
            info.error
        )));
    }
    let max = quiz::max_count(config.kind);
    if config.count == 0 || config.count > max {
        return Err(ApiErr::bad(format!("A {} quiz has 1 to {max} questions.", enc(&config.kind))));
    }
    if !(0.0..=1.0).contains(&config.pass_mark) {
        return Err(ApiErr::bad("The pass mark is between 0 and 1."));
    }
    let id = course_id.clone();
    let quiz = app
        .db
        .call(move |c| {
            let s = Snapshot::load(c, &id)?;
            if s.units.is_empty() {
                return Err(ApiErr::conflict("This course has no units yet. Build the map first."));
            }
            if config.unit_ids.is_empty() && config.kind != QuizKind::Mock {
                return Err(ApiErr::bad("Pick at least one unit for this quiz."));
            }
            for u in &config.unit_ids {
                if s.unit(u).is_none() {
                    return Err(ApiErr::not_found("Unit"));
                }
            }
            // The kinds asked for, or the course's question types when none are.
            if config.kinds.is_empty() {
                config.kinds = quiz::default_config(config.kind, Vec::new(), &s.course).kinds;
            }
            let scope: Vec<&Unit> = config.unit_ids.iter().filter_map(|u| s.unit(u)).collect();
            let q = Quiz {
                id: new_id(),
                course_id: id.clone(),
                title: if prove_it { "Prove it".to_owned() } else { quiz_title(&config, &scope) },
                config,
                status: QuizStatus::Writing,
                plan: Vec::new(),
                questions: Vec::new(),
                answers: Vec::new(),
                score: None,
                passed: None,
                created_at: now_ms(),
                started_at: None,
                finished_at: None,
                error: String::new(),
            };
            db::insert_quiz(c, &q)?;
            if prove_it {
                db::set_prove_it(c, &q.id)?;
            }
            Ok(q)
        })
        .await?;
    app.emit(Event::QuizChanged { course_id: course_id.clone(), quiz_id: quiz.id.clone() });
    let app2 = Arc::clone(app);
    let quiz_id = quiz.id.clone();
    let stop = CancellationToken::new();
    app.agents.begin_writing(&quiz_id, stop.clone());
    tokio::spawn(async move {
        let result = write_questions(&app2, &course_id, &quiz_id, stop).await;
        app2.agents.end_writing(&quiz_id);
        if result.is_ok() {
            // Ready: the log has served its purpose. A failed quiz keeps it to show what happened.
            app2.agents.progress_clear(&quiz_id);
        }
        let outcome = app2
            .db
            .call(move |c| {
                let mut q = db::quiz(c, &quiz_id)?;
                // Stopped meanwhile: `stop_writing` has already said so.
                if q.status != QuizStatus::Writing {
                    return Ok(None);
                }
                match result {
                    Ok(questions) => {
                        q.questions = questions;
                        q.status = QuizStatus::Ready;
                    }
                    Err(e) => {
                        // Batches already written are not a quiz of their own.
                        q.questions = Vec::new();
                        q.status = QuizStatus::Failed;
                        q.error = if e == STOPPED {
                            STOPPED_ERROR.to_owned()
                        } else {
                            format!("The questions could not be written: {e}.")
                        };
                    }
                }
                db::update_quiz(c, &q)?;
                Ok(Some(q))
            })
            .await;
        match outcome {
            Ok(Some(q)) => app2.emit(Event::QuizChanged { course_id: q.course_id, quiz_id: q.id }),
            Ok(None) => {}
            Err(e) => tracing::warn!("quiz writing (quiz deleted meanwhile?): {e}"),
        }
    });
    Ok(quiz)
}

/// A stopped quiz's error.
const STOPPED_ERROR: &str = "You stopped the writer before it finished.";

/// Stops a quiz's writer (`POST /quizzes/:id/stop`): its agent is killed and the quiz fails as stopped, keeping its
/// progress log; Try again writes a new one. A quiz still marked Writing with no writer (the server restarted under
/// it) fails the same way. A quiz no longer being written comes back as it is.
pub async fn stop_writing(app: &AppRef, quiz_id: String) -> ApiResult<Quiz> {
    app.agents.stop_writing(&quiz_id);
    let (quiz, changed) = app
        .db
        .call(move |c| {
            let mut q = db::quiz(c, &quiz_id)?;
            if q.status != QuizStatus::Writing {
                return Ok((q, false));
            }
            // Batches already written are not a quiz of their own.
            q.questions = Vec::new();
            q.status = QuizStatus::Failed;
            q.error = STOPPED_ERROR.to_owned();
            db::update_quiz(c, &q)?;
            Ok((q, true))
        })
        .await?;
    if changed {
        app.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id.clone() });
    }
    Ok(quiz)
}

/// A quiz above this many questions is written in batches: one `submit_questions` call that large can be cut off.
const ONE_CALL_MAX: usize = 20;
/// The most questions in one batch.
const BATCH: usize = 15;

/// How many questions go in each of the writer's calls: all `total` up to `ONE_CALL_MAX`, else near-equal batches of
/// at most `BATCH`.
fn batch_sizes(total: usize) -> Vec<usize> {
    if total <= ONE_CALL_MAX {
        return vec![total];
    }
    let n = total.div_ceil(BATCH);
    (0..n).map(|i| total / n + usize::from(i < total % n)).collect()
}

/// Splits a per-unit allocation into the batches the writer delivers one call each (`batch_sizes`). Units keep
/// their order and a unit may straddle two batches; each unit's total over all batches is its allocation.
fn batches(allocation: &[(Id, u8)]) -> Vec<Vec<(Id, u8)>> {
    let total: usize = allocation.iter().map(|(_, n)| usize::from(*n)).sum();
    if total <= ONE_CALL_MAX {
        return vec![allocation.to_vec()];
    }
    let sizes = batch_sizes(total);
    let mut out = Vec::with_capacity(sizes.len());
    let mut sizes = sizes.into_iter();
    let mut batch = Vec::new();
    let mut room = sizes.next().unwrap_or(0);
    for (unit, count) in allocation {
        let mut left = *count;
        while left > 0 {
            let take = left.min(u8::try_from(room).unwrap_or(u8::MAX));
            batch.push((unit.clone(), take));
            left -= take;
            room -= usize::from(take);
            if room == 0 {
                out.push(std::mem::take(&mut batch));
                room = sizes.next().unwrap_or(0);
            }
        }
    }
    out
}

/// An Auto quiz's plan in the writer's batches, in plan order.
fn plan_batches(plan: &[PlannedQuestion]) -> Vec<&[PlannedQuestion]> {
    let mut rest = plan;
    batch_sizes(plan.len())
        .into_iter()
        .map(|n| {
            let (batch, tail) = rest.split_at(n);
            rest = tail;
            batch
        })
        .collect()
}

/// One `submit_questions` call's share of a quiz: questions per unit for a set count, or planned points for Auto.
enum Part<'a> {
    Allocated(Vec<(Id, u8)>),
    Planned(&'a [PlannedQuestion]),
}

impl Part<'_> {
    fn size(&self) -> usize {
        match self {
            Part::Allocated(batch) => batch.iter().map(|(_, n)| usize::from(*n)).sum(),
            Part::Planned(points) => points.len(),
        }
    }

    /// Its units, each once, in order.
    fn units(&self) -> Vec<&str> {
        let mut units: Vec<&str> = Vec::new();
        let ids: Box<dyn Iterator<Item = &str>> = match self {
            Part::Allocated(batch) => Box::new(batch.iter().map(|(u, _)| u.as_str())),
            Part::Planned(points) => Box::new(points.iter().map(|p| p.unit_id.as_str())),
        };
        for id in ids {
            if !units.contains(&id) {
                units.push(id);
            }
        }
        units
    }
}

/// A prompt as compared for repeats: lowercase, whitespace collapsed.
fn prompt_key(prompt: &str) -> String {
    prompt.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Where the quiz writer's tool calls come from: its [`Worker`], or a script in tests.
trait Author {
    /// Sends `message` and answers `tool`'s arguments once `accept` takes them, as [`Worker::run`] does.
    async fn ask<T>(
        &mut self,
        message: &str,
        tool: &str,
        accept: impl FnMut(Value) -> Result<T, String>,
    ) -> Result<T, String>;

    /// A line from CRAM itself in the progress log.
    fn note(&mut self, _text: &str) {}

    /// The questions are counted from here: `total` in `parts` batches.
    fn start(&mut self, _total: usize, _parts: usize) {}

    /// The writer now writes questions `from + 1` to `from + size`.
    fn batch(&mut self, _from: usize, _size: usize) {}
}

impl Author for Worker {
    async fn ask<T>(
        &mut self,
        message: &str,
        tool: &str,
        accept: impl FnMut(Value) -> Result<T, String>,
    ) -> Result<T, String> {
        self.run(message, tool, Patience::Unlimited, 1, accept).await
    }

    fn note(&mut self, text: &str) {
        Worker::note(self, text);
    }

    fn start(&mut self, total: usize, parts: usize) {
        let effort = effort_label(self.effort());
        if let Some(n) = self.narrator.as_mut() {
            n.set_total(total);
            let in_parts = if parts == 1 { String::new() } else { format!(" in {parts} parts") };
            n.note(&format!("Writing {total} questions{in_parts} at {effort} effort, taking as long as it needs"));
        }
    }

    fn batch(&mut self, from: usize, size: usize) {
        Worker::batch(self, from, size);
    }
}

/// What the quiz writer works from.
struct Job {
    snap: Snapshot,
    sources: Vec<Source>,
    logs: Vec<ReviewLog>,
    quiz: Quiz,
}

async fn load_job(app: &AppRef, course_id: &str, quiz_id: &str) -> Result<Job, String> {
    let (cid, qid) = (course_id.to_owned(), quiz_id.to_owned());
    app.db
        .call(move |c| {
            Ok(Job {
                snap: Snapshot::load(c, &cid)?,
                sources: db::agent_sources(c, &cid)?,
                logs: db::logs(c, &cid)?,
                quiz: db::quiz(c, &qid)?,
            })
        })
        .await
        .map_err(|e| e.message)
}

async fn write_questions(
    app: &AppRef,
    course_id: &str,
    quiz_id: &str,
    stop: CancellationToken,
) -> Result<Vec<Question>, String> {
    let job = load_job(app, course_id, quiz_id).await?;
    let tell = {
        let (app, cid, qid) = (Arc::clone(app), course_id.to_owned(), quiz_id.to_owned());
        move |line: ProgressLine| {
            app.agents.progress_push(&qid, line.clone());
            app.emit(Event::QuizProgress { course_id: cid.clone(), quiz_id: qid.clone(), line });
        }
    };
    let mut narrator =
        Narrator::new("submit_questions", "question", "\"unitId\"", usize::from(job.quiz.config.count), tell);
    narrator.note("Starting the question writer");
    let tools: &[&str] =
        if job.quiz.config.auto_count { &["plan_questions", "submit_questions"] } else { &["submit_questions"] };
    // Not raced against `stop`: dropping a spawn midway leaks its prompt file and a not-yet-ready omp.
    let mut worker = Worker::spawn(app, course_id, Prompt::QuizWriter, tools, job.quiz.config.effort).await?;
    if stop.is_cancelled() {
        worker.close();
        return Err(STOPPED.to_owned());
    }
    worker.stop_on(stop);
    worker.narrate(narrator);
    let written = write_with(app, job, &mut worker).await;
    worker.close();
    written
}

#[derive(Deserialize)]
struct PlanArg {
    points: Vec<PlannedQuestion>,
}

/// Writes the quiz's questions with `author`. An Auto quiz is planned first (unless it already has a plan): the
/// accepted plan is stored and its length becomes the quiz's count, so progress reads "Writing N of M" from then on;
/// then every batch writes its slice of the plan, one question per point. A quiz of a set count is allocated per
/// unit (`quiz::allocate`) and written in batches as before.
async fn write_with(app: &AppRef, job: Job, author: &mut impl Author) -> Result<Vec<Question>, String> {
    let Job { snap, sources, logs, mut quiz } = job;
    let clk = clock();
    let ins = insights::build(&snap.view(), &logs, &snap.quizzes, clk);
    // What the writer is told about a unit, under a heading the caller gives.
    let about = |unit_id: &str| {
        let Some(u) = snap.unit(unit_id) else { return String::new() };
        let mut s = format!("{}\nObjectives:\n", u.summary);
        for o in &u.objectives {
            s.push_str(&format!("- {o}\n"));
        }
        for r in &u.source_refs {
            if let Some(src) = sources.iter().find(|src| src.id == r.source_id) {
                s.push_str(&format!("Source: {} ({}) — {}\n", src.name, src.path, r.locator));
            }
        }
        let weak: Vec<String> = ins
            .weak_objectives
            .iter()
            .filter(|w| w.unit_id == unit_id)
            .take(3)
            .map(|w| format!("{} ({:.0}%)", w.objective, w.score * 100.0))
            .collect();
        if !weak.is_empty() {
            s.push_str(&format!("Weak objectives to emphasize: {}\n", weak.join("; ")));
        }
        s
    };
    let unit_title = |id: &str| snap.unit(id).map_or("a unit", |u| u.title.as_str());
    let kinds_line = format!(
        "Difficulty: {}.\nAllowed question kinds: {}.\n",
        enc(&quiz.config.difficulty),
        quiz.config.kinds.iter().map(enc).collect::<Vec<_>>().join(", "),
    );
    let instructions = quiz.config.instructions.trim().to_owned();

    if quiz.config.auto_count && quiz.plan.is_empty() {
        let (scope, prereqs) = quiz::scope(&snap.view(), &quiz.config);
        if scope.is_empty() {
            return Err("no units to ask about".to_owned());
        }
        let ceiling = quiz.config.count;
        author.note(&format!("Planning how many questions the units need (at most {ceiling})"));
        let limits = quiz::plan_limits(&snap.view(), &scope, &prereqs);
        let mut message = format!(
            "Plan a {} quiz before writing it: decide how many questions these units need. Start from one point per \
             objective; add a second only where an objective holds a separate skill. At most {ceiling} questions, \
             and no more per unit than its limit below.\n{kinds_line}",
            enc(&quiz.config.kind)
        );
        if quiz.config.kind == QuizKind::Mock {
            message
                .push_str("It is a mock exam: spread the points like the exam, more on units of higher exam weight.\n");
        }
        if quiz.config.difficulty == Difficulty::Adaptive {
            message.push_str("Spend more points on the weak objectives listed.\n");
        }
        message.push_str("\n# Units in scope\n");
        for id in &scope {
            let w = snap.unit(id).map_or(1, |u| u.weight);
            message.push_str(&format!(
                "\n## “{}” (unitId: {id}), exam weight {w} of 3, at most {} points\n{}",
                unit_title(id),
                limits.get(id).copied().unwrap_or(1),
                about(id)
            ));
        }
        if !prereqs.is_empty() {
            message.push_str(
                "\n# Prerequisites to review\nAt most one point each, only on what the units above actually use; \
                 leave out a prerequisite they don't lean on.\n",
            );
            for id in &prereqs {
                message.push_str(&format!("\n## “{}” (unitId: {id})\n{}", unit_title(id), about(id)));
            }
        }
        if !instructions.is_empty() {
            message.push_str(&format!("\nInstructions from the learner: {instructions}\n"));
        }
        message.push_str(
            "\nCall `plan_questions` once with every point, grouped by unit in the order above. Don't write questions \
             yet.",
        );
        let plan = author
            .ask(&message, "plan_questions", |v| {
                let a: PlanArg = args("plan_questions", v)?;
                quiz::validate_plan(a.points, &limits, &quiz.config.kinds, ceiling)
            })
            .await
            .map_err(|e| if e == STOPPED { e } else { format!("planning: {e}") })?;
        quiz = store_plan(app, &quiz.id, plan).await?;
        author.note(&format!("Planned {} questions", quiz.plan.len()));
    }

    let parts: Vec<Part> = if quiz.config.auto_count {
        plan_batches(&quiz.plan).into_iter().map(Part::Planned).collect()
    } else {
        let allocation: Vec<(Id, u8)> =
            quiz::allocate(&snap.view(), &quiz.config, clk).into_iter().filter(|(_, n)| *n > 0).collect();
        batches(&allocation).into_iter().map(Part::Allocated).collect()
    };
    let total: usize = parts.iter().map(Part::size).sum();
    if total == 0 {
        return Err("no units to ask about".to_owned());
    }
    let count = parts.len();
    author.start(total, count);
    let kind = enc(&quiz.config.kind);
    let allowed: HashSet<QuestionKind> = quiz.config.kinds.iter().copied().collect();
    let mut written: Vec<Question> = Vec::with_capacity(total);
    for (i, part) in parts.iter().enumerate() {
        let size = part.size();
        let mut message = if count == 1 {
            format!("Write a {kind} quiz of exactly {total} questions")
        } else {
            author.batch(written.len(), size);
            format!(
                "Write part {} of {count} of a {kind} quiz of {total} questions: exactly {size} questions now",
                i + 1
            )
        };
        message.push_str(match part {
            Part::Allocated(_) => ".\n",
            Part::Planned(_) => ", one for each planned point below, in this order.\n",
        });
        message.push_str(&kinds_line);
        match part {
            Part::Allocated(batch) => {
                for (unit_id, n) in batch {
                    message.push_str(&format!(
                        "\n## {n} question(s) for “{}” (unitId: {unit_id})\n{}",
                        unit_title(unit_id),
                        about(unit_id)
                    ));
                }
            }
            Part::Planned(points) => {
                message.push_str("\nPlanned points:\n");
                for (n, p) in points.iter().enumerate() {
                    message.push_str(&format!(
                        "{}. unitId {} (“{}”); objective: {}; tests: {}; kind: {}; difficulty {}\n",
                        n + 1,
                        p.unit_id,
                        unit_title(&p.unit_id),
                        p.objective,
                        p.tests,
                        enc(&p.kind),
                        p.difficulty
                    ));
                }
                for unit_id in part.units() {
                    message.push_str(&format!(
                        "\n## “{}” (unitId: {unit_id})\n{}",
                        unit_title(unit_id),
                        about(unit_id)
                    ));
                }
            }
        }
        if !instructions.is_empty() {
            message.push_str(&format!("\nInstructions from the learner: {instructions}\n"));
        }
        if !written.is_empty() {
            message.push_str(
                "\nAlready written for this quiz; don't repeat or paraphrase any of these, test other angles and \
                 objectives:\n",
            );
            for q in &written {
                message.push_str(&format!("- [{}] {}\n", unit_title(&q.unit_id), super::chat::clip(&q.prompt, 160)));
            }
        }
        message.push_str(&if count == 1 {
            "\nCall `submit_questions` once with all questions.".to_owned()
        } else {
            format!("\nCall `submit_questions` once with these {size} questions.")
        });

        let units: HashSet<String> = part.units().into_iter().map(str::to_owned).collect();
        let earlier: HashSet<String> = written.iter().map(|q| prompt_key(&q.prompt)).collect();
        let questions = author
            .ask(&message, "submit_questions", |v| {
                let questions = validate_questions(v, size, &allowed, &units)?;
                if let Part::Planned(points) = part
                    && let Some(n) = questions.iter().zip(points.iter()).position(|(q, p)| q.unit_id != p.unit_id)
                {
                    return Err(format!(
                        "Question {} is on unitId “{}”, but planned point {} is on “{}”. Write the points in the \
                         order given.",
                        n + 1,
                        questions[n].unit_id,
                        n + 1,
                        points[n].unit_id
                    ));
                }
                let mut seen = earlier.clone();
                if let Some(n) = questions.iter().position(|q| !seen.insert(prompt_key(&q.prompt))) {
                    return Err(format!(
                        "Question {} repeats a question already in this quiz: “{}”. Write a different one.",
                        n + 1,
                        super::chat::clip(&questions[n].prompt, 160)
                    ));
                }
                Ok(questions)
            })
            .await
            .map_err(|e| if count == 1 || e == STOPPED { e } else { format!("part {} of {count}: {e}", i + 1) })?;
        written.extend(questions);
        if i + 1 < count {
            // Progress: the quiz shows how many are written while it is still Writing (not once it is stopped).
            let (qid, so_far) = (quiz.id.clone(), written.clone());
            let cid = app
                .db
                .call(move |c| {
                    let mut q = db::quiz(c, &qid)?;
                    if q.status != QuizStatus::Writing {
                        return Ok(None);
                    }
                    q.questions = so_far;
                    db::update_quiz(c, &q)?;
                    Ok(Some(q.course_id))
                })
                .await
                .map_err(|e| e.message)?;
            if let Some(cid) = cid {
                app.emit(Event::QuizChanged { course_id: cid, quiz_id: quiz.id.clone() });
            }
        }
    }
    if quiz.config.shuffle {
        shuffle(&mut written, fsrs::seed(&quiz.id));
    }
    Ok(written)
}

fn effort_label(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::Normal => "normal",
        Effort::ExtraHigh => "extra high",
        Effort::Max => "max",
    }
}

/// Keeps an Auto quiz's accepted plan; its count becomes the plan's length.
async fn store_plan(app: &AppRef, quiz_id: &str, plan: Vec<PlannedQuestion>) -> Result<Quiz, String> {
    let qid = quiz_id.to_owned();
    let q = app
        .db
        .call(move |c| {
            let mut q = db::quiz(c, &qid)?;
            q.config.count = u8::try_from(plan.len()).unwrap_or(u8::MAX);
            q.plan = plan;
            db::update_quiz(c, &q)?;
            Ok(q)
        })
        .await
        .map_err(|e| e.message)?;
    app.emit(Event::QuizChanged { course_id: q.course_id.clone(), quiz_id: q.id.clone() });
    Ok(q)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuestionArg {
    unit_id: String,
    kind: QuestionKind,
    prompt: String,
    #[serde(default)]
    choices: Vec<String>,
    #[serde(default)]
    answer: Value,
    #[serde(default)]
    tolerance: f64,
    #[serde(default)]
    explanation: String,
    #[serde(default)]
    objective: String,
    #[serde(default)]
    difficulty: u8,
}

#[derive(Deserialize)]
struct QuestionsArg {
    questions: Vec<QuestionArg>,
}

fn index_list(answer: &str, len: usize) -> Option<Vec<usize>> {
    let list: Vec<usize> = answer.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    (!list.is_empty() && list.iter().all(|i| *i < len)).then_some(list)
}

fn validate_questions(
    v: Value,
    total: usize,
    allowed: &HashSet<QuestionKind>,
    units: &HashSet<String>,
) -> Result<Vec<Question>, String> {
    let a: QuestionsArg = args("submit_questions", v)?;
    if a.questions.len() != total {
        return Err(format!("You sent {} questions; the quiz needs exactly {total}.", a.questions.len()));
    }
    a.questions.into_iter().enumerate().map(|(i, q)| validate_question(i + 1, q, allowed, units)).collect()
}

/// Checks question number `n` and normalizes its answer (choice indices, true/false, numbers).
pub(crate) fn validate_question(
    n: usize,
    q: QuestionArg,
    allowed: &HashSet<QuestionKind>,
    units: &HashSet<String>,
) -> Result<Question, String> {
    if !units.contains(&q.unit_id) {
        return Err(format!("Question {n} has unitId “{}”, which is not one of this quiz's units.", q.unit_id));
    }
    if !allowed.contains(&q.kind) {
        return Err(format!(
            "Question {n} is a {} question; allowed kinds: {}.",
            enc(&q.kind),
            allowed.iter().map(enc).collect::<Vec<_>>().join(", ")
        ));
    }
    if q.prompt.trim().is_empty() {
        return Err(format!("Question {n} has no prompt."));
    }
    let mut answer = match &q.answer {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(x) => x.to_string(),
        Value::Bool(b) => if *b { "0" } else { "1" }.to_owned(),
        Value::Array(xs) => xs.iter().map(|x| x.to_string().trim_matches('"').to_owned()).collect::<Vec<_>>().join(","),
        _ => String::new(),
    };
    let mut choices = q.choices;
    let mut tolerance = q.tolerance;
    match q.kind {
        QuestionKind::Mcq => {
            if choices.len() < 3 {
                return Err(format!("Question {n} (mcq) needs at least 3 choices (ideally 4)."));
            }
            if index_list(&answer, choices.len()).is_none_or(|l| l.len() != 1) {
                return Err(format!(
                    "Question {n} (mcq): answer must be one choice index as text, 0 to {}.",
                    choices.len() - 1
                ));
            }
        }
        QuestionKind::MultiSelect => {
            if choices.len() < 2 {
                return Err(format!("Question {n} (multiSelect) needs choices."));
            }
            let Some(mut list) = index_list(&answer, choices.len()) else {
                return Err(format!("Question {n} (multiSelect): answer must be comma-separated choice indices."));
            };
            list.sort_unstable();
            list.dedup();
            answer = list.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
        }
        QuestionKind::TrueFalse => {
            choices = vec!["True".to_owned(), "False".to_owned()];
            answer = match answer.to_lowercase().as_str() {
                "0" | "true" => "0".to_owned(),
                "1" | "false" => "1".to_owned(),
                _ => {
                    return Err(format!("Question {n} (trueFalse): answer must be \"0\" (true) or \"1\" (false)."));
                }
            };
        }
        QuestionKind::Numeric => {
            if answer.parse::<f64>().is_err() {
                return Err(format!("Question {n} (numeric): answer must be a plain number, got “{answer}”."));
            }
            if tolerance.is_nan() || tolerance <= 0.0 {
                tolerance = 0.01;
            }
        }
        QuestionKind::Cloze => {
            if !q.prompt.contains("{{") {
                return Err(format!("Question {n} (cloze): the prompt needs a {{{{blank}}}}."));
            }
        }
        QuestionKind::Short | QuestionKind::Explain | QuestionKind::Problem => {}
    }
    if answer.is_empty() {
        return Err(format!("Question {n} has no answer."));
    }
    if !matches!(q.kind, QuestionKind::Mcq | QuestionKind::MultiSelect | QuestionKind::TrueFalse) {
        choices.clear();
    }
    Ok(Question {
        id: new_id(),
        unit_id: q.unit_id,
        kind: q.kind,
        prompt: q.prompt,
        choices,
        answer,
        tolerance,
        explanation: q.explanation,
        objective: q.objective,
        difficulty: q.difficulty.clamp(1, 3),
    })
}

/// Deterministic shuffle of question order and of mcq/multiSelect choices (answers remapped).
fn shuffle(questions: &mut [Question], seed: u64) {
    let mut state = seed | 1;
    let mut next = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for i in (1..questions.len()).rev() {
        questions.swap(i, next(i + 1));
    }
    for q in questions.iter_mut() {
        if !matches!(q.kind, QuestionKind::Mcq | QuestionKind::MultiSelect) {
            continue;
        }
        let mut order: Vec<usize> = (0..q.choices.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, next(i + 1));
        }
        let Some(old) = index_list(&q.answer, q.choices.len()) else { continue };
        let mut new: Vec<usize> = old.iter().filter_map(|o| order.iter().position(|x| x == o)).collect();
        new.sort_unstable();
        q.choices = order.iter().map(|&o| q.choices[o].clone()).collect();
        q.answer = new.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
    }
}

// ───────────────────────────── typed questions → multiple choice ─────────────────────────────

/// Writes one quiz's rewrite: `targets` as mcq, in order. Swapped out in tests.
pub(crate) type RewriteWriter = fn(AppRef, Id, Vec<Question>) -> BoxFuture<'static, Result<Vec<Question>, String>>;

fn agent_rewriter(
    app: AppRef,
    course_id: Id,
    targets: Vec<Question>,
) -> BoxFuture<'static, Result<Vec<Question>, String>> {
    Box::pin(async move {
        let message = quiz::rewrite_request(&targets.iter().collect::<Vec<_>>());
        let allowed: HashSet<QuestionKind> = [QuestionKind::Mcq].into();
        let units: HashSet<String> = targets.iter().map(|t| t.unit_id.clone()).collect();
        let mut worker = Worker::spawn(&app, &course_id, Prompt::QuizWriter, &["submit_questions"], None).await?;
        let written = worker
            .run(&message, "submit_questions", Patience::Within(WRITE_TIMEOUT), 1, |v| {
                validate_questions(v, targets.len(), &allowed, &units)
            })
            .await;
        worker.close();
        written
    })
}

/// The course's question types just changed to multiple choice: each unfinished quiz's unanswered questions of other
/// kinds are rewritten as multiple choice by the quiz writer, in the background. Only then, and only with an agent.
/// A quiz keeps its status the whole time (it can be taken meanwhile; a question answered before the rewrite lands
/// keeps its kind), and a question the writer doesn't deliver, or a writer that fails, leaves the original as it
/// was. Nothing is ever deleted.
pub async fn rewrite_as_choices(app: &AppRef, course_id: &str) {
    if !app.agents.info(app).await.available {
        return;
    }
    rewrite_with(app, course_id, agent_rewriter).await;
}

/// `rewrite_as_choices` with the writer.
pub(crate) async fn rewrite_with(app: &AppRef, course_id: &str, writer: RewriteWriter) {
    let id = course_id.to_owned();
    let quizzes = match app.db.call(move |c| db::quizzes(c, &id)).await {
        Ok(q) => q,
        Err(e) => return tracing::warn!("listing quizzes to rewrite as multiple choice: {e}"),
    };
    for q in quizzes {
        let targets: Vec<Question> = quiz::to_mcq(&q).into_iter().cloned().collect();
        if targets.is_empty() || !app.agents.begin_rewriting(&q.id) {
            continue;
        }
        let written = writer(Arc::clone(app), q.course_id.clone(), targets.clone()).await;
        let rewritten = match written {
            Ok(written) => quiz::adopt_rewrite(&targets, written),
            Err(e) => {
                tracing::warn!("rewriting a quiz's typed questions as multiple choice: {e}; they stay as they were");
                Vec::new()
            }
        };
        let quiz_id = q.id.clone();
        let stored = app
            .db
            .call(move |c| {
                let mut q = db::quiz(c, &quiz_id)?;
                // Finished meanwhile: its questions are what was answered.
                if !matches!(q.status, QuizStatus::Ready | QuizStatus::InProgress) {
                    return Ok(None);
                }
                if quiz::swap_in(&mut q, rewritten) == 0 {
                    return Ok(None);
                }
                db::update_quiz(c, &q)?;
                Ok(Some(q))
            })
            .await;
        app.agents.end_rewriting(&q.id);
        match stored {
            Ok(Some(q)) => app.emit(Event::QuizChanged { course_id: q.course_id, quiz_id: q.id }),
            Ok(None) => {}
            Err(e) => tracing::warn!("rewriting a quiz as multiple choice (deleted meanwhile?): {e}"),
        }
    }
}

// ───────────────────────────── answering and grading ─────────────────────────────

/// What the learner adds on an answer's feedback: a comment the tutor reads.
pub async fn reflect(app: &AppRef, quiz_id: String, input: AnswerReflection) -> ApiResult<Answer> {
    let (quiz, answer) = app
        .db
        .call(move |c| {
            let mut q = db::quiz(c, &quiz_id)?;
            if q.status != QuizStatus::InProgress {
                return Err(ApiErr::conflict("This quiz is finished; answers can't change."));
            }
            let answer = quiz::reflect(&mut q.answers, &input.question_id, &input.note).map_err(ApiErr::bad)?.clone();
            db::update_quiz(c, &q)?;
            Ok((q, answer))
        })
        .await?;
    app.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id.clone() });
    Ok(answer)
}

/// An answer, with how sure the learner was before it is revealed. With feedback after each question an answer is
/// final once given (the reveal follows it); with feedback at the end it can be changed until the quiz is finished.
/// A quiz that asks how sure needs it with every answer but "Not sure" / "I don't know", which have none.
pub async fn answer(app: &AppRef, quiz_id: String, input: AnswerInput) -> ApiResult<Answer> {
    let sure = if input.pass.is_some() { None } else { input.sure };
    let confidence = cram_core::priming::sure_level(sure).map_err(ApiErr::bad)?;
    let (quiz, answer) = app
        .db
        .call(move |c| {
            let mut q = db::quiz(c, &quiz_id)?;
            match q.status {
                QuizStatus::Ready => {
                    q.status = QuizStatus::InProgress;
                    q.started_at = Some(now_ms());
                }
                QuizStatus::InProgress => {}
                QuizStatus::Writing => return Err(ApiErr::conflict("The questions are still being written.")),
                _ => return Err(ApiErr::conflict("This quiz is finished; answers can't change.")),
            }
            if q.config.feedback == FeedbackTiming::Immediate
                && let Some(given) = q.answers.iter().find(|a| a.question_id == input.question_id)
            {
                // Sent twice (a double press): the first one stands.
                return Ok((q.clone(), given.clone()));
            }
            if q.config.ask_confidence && input.pass.is_none() && sure.is_none() {
                return Err(ApiErr::bad("Set how sure you are, from 1 to 10, before checking."));
            }
            let question =
                q.questions.iter().find(|x| x.id == input.question_id).ok_or_else(|| ApiErr::not_found("Question"))?;
            // "Not sure" and "I don't know" are wrong answers with nothing picked.
            let (response, score) = match input.pass {
                Some(_) => (String::new(), Some(0.0)),
                None => {
                    let score = quiz::auto_grade(question, &input.response);
                    (input.response, score)
                }
            };
            let answer = Answer {
                question_id: input.question_id.clone(),
                response,
                confidence,
                sure,
                score,
                feedback: String::new(),
                graded_by: if score.is_some() { GradedBy::Auto } else { GradedBy::Pending },
                elapsed_ms: input.elapsed_ms,
                note: String::new(),
                pass: input.pass,
                card_id: None,
            };
            q.answers.retain(|a| a.question_id != answer.question_id);
            q.answers.push(answer.clone());
            db::update_quiz(c, &q)?;
            Ok((q, answer))
        })
        .await?;
    app.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id.clone() });
    if answer.graded_by == GradedBy::Pending {
        start_grading(app, &quiz.id);
    }
    Ok(answer)
}

pub async fn finish(app: &AppRef, quiz_id: String) -> ApiResult<Quiz> {
    let id = quiz_id.clone();
    let quiz = app
        .db
        .call(move |c| {
            let mut q = db::quiz(c, &id)?;
            match q.status {
                QuizStatus::Ready | QuizStatus::InProgress => {
                    q.status = QuizStatus::Grading;
                    q.finished_at = Some(now_ms());
                    q.started_at.get_or_insert(now_ms());
                    db::update_quiz(c, &q)?;
                }
                QuizStatus::Grading | QuizStatus::Done => {}
                QuizStatus::Writing => return Err(ApiErr::conflict("The questions are still being written.")),
                QuizStatus::Failed => return Err(ApiErr::conflict("This quiz could not be written.")),
            }
            Ok(q)
        })
        .await?;
    if quiz.status == QuizStatus::Done {
        return Ok(quiz);
    }
    let quiz = settle(app, quiz_id).await?;
    if quiz.status == QuizStatus::Grading {
        start_grading(app, &quiz.id);
    }
    Ok(quiz)
}

/// Settles a quiz; a settled Prove it quiz can leave Known units unproven, so the Prove it quiz is refreshed.
async fn settle(app: &AppRef, quiz_id: String) -> ApiResult<Quiz> {
    let quiz = app.settle_quiz(quiz_id).await?;
    if quiz.status == QuizStatus::Done && quiz.config.kind == QuizKind::Placement {
        crate::priming::refresh_prove_it_later(app, &quiz.course_id);
    }
    Ok(quiz)
}

/// Grades a quiz's Pending answers in the background, one grader process per batch. Idempotent per quiz.
fn start_grading(app: &AppRef, quiz_id: &str) {
    if !app.agents.begin_grading(quiz_id) {
        return;
    }
    let app = Arc::clone(app);
    let quiz_id = quiz_id.to_owned();
    tokio::spawn(async move {
        let failures = grade_pending(&app, &quiz_id).await;
        app.agents.end_grading(&quiz_id);
        let id = quiz_id.clone();
        let error = (!failures.is_empty()).then(|| {
            format!(
                "Couldn't grade {}: {}. Finish the quiz again to retry.",
                super::tools::plural(failures.len(), "answer"),
                failures.last().map(String::as_str).unwrap_or("")
            )
        });
        let recorded = app
            .db
            .call(move |c| {
                let mut q = db::quiz(c, &id)?;
                q.error = error.unwrap_or_default();
                db::update_quiz(c, &q)?;
                Ok(q.course_id)
            })
            .await;
        match recorded {
            Ok(course_id) => {
                app.emit(Event::QuizChanged { course_id, quiz_id: quiz_id.clone() });
                if let Err(e) = settle(&app, quiz_id).await {
                    tracing::warn!("settling a quiz: {e}");
                }
            }
            Err(e) => tracing::warn!("grading a deleted quiz: {e}"),
        }
    });
}

async fn grade_pending(app: &AppRef, quiz_id: &str) -> Vec<String> {
    let mut failures = Vec::new();
    let mut tried: HashSet<String> = HashSet::new();
    let mut worker: Option<Worker> = None;
    loop {
        let id = quiz_id.to_owned();
        let Ok(quiz) = app.db.call(move |c| db::quiz(c, &id)).await else { break };
        let Some((question, answer)) = quiz
            .answers
            .iter()
            .filter(|a| a.graded_by == GradedBy::Pending && !tried.contains(&a.question_id))
            .find_map(|a| quiz.questions.iter().find(|q| q.id == a.question_id).map(|q| (q.clone(), a.clone())))
        else {
            break;
        };
        tried.insert(answer.question_id.clone());
        if worker.is_none() {
            match Worker::spawn(app, &quiz.course_id, Prompt::Grader, &["submit_grade"], None).await {
                Ok(w) => worker = Some(w),
                Err(e) => {
                    failures.push(e);
                    break;
                }
            }
        }
        let Some(w) = worker.as_mut() else { break };
        let mut message = format!("Question ({}):\n{}\n", enc(&question.kind), question.prompt);
        for (i, ch) in question.choices.iter().enumerate() {
            message.push_str(&format!("{i}. {ch}\n"));
        }
        message.push_str(&format!(
            "\nExpected answer:\n{}\n\nWhy:\n{}\n\nLearner's response:\n{}\n",
            question.answer, question.explanation, answer.response
        ));
        match w.run(&message, "submit_grade", Patience::Within(GRADE_TIMEOUT), 1, parse_grade).await {
            Ok(grade) => {
                let id = quiz_id.to_owned();
                let qid = answer.question_id.clone();
                let stored = app
                    .db
                    .call(move |c| {
                        let mut q = db::quiz(c, &id)?;
                        if let Some(a) =
                            q.answers.iter_mut().find(|a| a.question_id == qid && a.graded_by == GradedBy::Pending)
                        {
                            a.score = Some(grade.score);
                            a.feedback = grade.feedback;
                            a.graded_by = GradedBy::Agent;
                        }
                        db::update_quiz(c, &q)?;
                        Ok(q.course_id)
                    })
                    .await;
                match stored {
                    Ok(course_id) => app.emit(Event::QuizChanged { course_id, quiz_id: quiz_id.to_owned() }),
                    Err(_) => break,
                }
            }
            Err(e) => {
                failures.push(e);
                // A broken process is not reused.
                worker = None;
            }
        }
    }
    failures
}

pub struct Grade {
    pub score: f64,
    pub verdict: Verdict,
    pub feedback: String,
}

#[derive(Deserialize)]
struct GradeArg {
    score: f64,
    verdict: Verdict,
    #[serde(default)]
    feedback: String,
}

fn parse_grade(v: Value) -> Result<Grade, String> {
    let a: GradeArg = args("submit_grade", v)?;
    if !a.score.is_finite() || !(0.0..=1.0).contains(&a.score) {
        return Err("score must be a number from 0 to 1.".to_owned());
    }
    Ok(Grade { score: a.score, verdict: a.verdict, feedback: a.feedback })
}

/// `/review/check`: the warm grader judges a typed answer to a card.
pub async fn check(app: &AppRef, req: CheckRequest) -> ApiResult<CheckResult> {
    let info = app.agents.info(app).await;
    if !info.available {
        return Err(ApiErr::unavailable(format!(
            "Checking answers needs an agent, and omp is unavailable: {}",
            info.error
        )));
    }
    let card_id = req.card_id.clone();
    let (course_id, card, unit) = app
        .db
        .call(move |c| {
            let course_id = db::card_course(c, &card_id)?;
            let card = db::card(c, &card_id)?;
            let unit = db::unit(c, &card.unit_id)?;
            Ok((course_id, card, unit))
        })
        .await?;
    let message = format!(
        "Flashcard ({}) from the unit “{}”:\n{}\n\nExpected answer:\n{}\n\nWhy:\n{}\n\nLearner's response:\n{}\n",
        enc(&card.kind),
        unit.title,
        card.front,
        card.back,
        card.explanation,
        req.response
    );
    let mut slot = app.agents.grader.lock().await;
    if slot.as_ref().is_some_and(|w| w.course_id != course_id) {
        *slot = None;
    }
    if slot.is_none() {
        *slot = Some(
            Worker::spawn(app, &course_id, Prompt::Grader, &["submit_grade"], None)
                .await
                .map_err(|e| ApiErr::unavailable(format!("Couldn't start the grader: {e}")))?,
        );
    }
    let Some(worker) = slot.as_mut() else { return Err(ApiErr::internal("grader missing")) };
    match worker.run(&message, "submit_grade", Patience::Within(CHECK_TIMEOUT), 1, parse_grade).await {
        Ok(g) => Ok(CheckResult {
            suggested: match g.verdict {
                Verdict::Correct => Rating::Good,
                Verdict::Partial => Rating::Hard,
                Verdict::Incorrect => Rating::Again,
            },
            verdict: g.verdict,
            feedback: g.feedback,
        }),
        Err(e) => {
            *slot = None;
            Err(ApiErr::new(
                axum::http::StatusCode::GATEWAY_TIMEOUT,
                format!("The answer couldn't be checked: {e}. Grade it yourself this time."),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::broadcast;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::Agents;
    use crate::app::App;
    use crate::db::Db;
    use crate::share::Imports;
    use crate::share_client::ShareClient;

    /// An app with no omp: agents are unavailable.
    fn app() -> Arc<App> {
        let data = std::env::temp_dir().join(format!("cram-workers-{}", new_id()));
        std::fs::create_dir_all(data.join("courses")).expect("data dir");
        let (events, _) = broadcast::channel(256);
        Arc::new(App {
            db: Db::open(&data.join("cram.db")).expect("db"),
            events,
            data,
            agents: Agents::new(None),
            shutdown: CancellationToken::new(),
            share: ShareClient::new("http://127.0.0.1:9"),
            imports: Imports::default(),
            fitting: Default::default(),
            together: Default::default(),
            auth: Default::default(),
        })
    }

    #[test]
    fn large_quizzes_are_written_in_batches_that_keep_each_units_share() {
        let alloc = |counts: &[u8]| -> Vec<(Id, u8)> {
            counts.iter().enumerate().map(|(i, n)| (format!("u{i}"), *n)).collect()
        };
        for counts in [
            &[5u8, 7, 8][..],
            &[21],
            &[13, 1, 9, 7, 20],
            &[100],
            &[3; 33],
            &[12, 12, 13, 13, 12, 13, 12, 13],
            &[60, 40],
        ] {
            let a = alloc(counts);
            let total: usize = counts.iter().map(|&n| usize::from(n)).sum();
            let plan = batches(&a);
            let sizes: Vec<usize> = plan.iter().map(|b| b.iter().map(|(_, n)| usize::from(*n)).sum()).collect();
            assert_eq!(sizes.iter().sum::<usize>(), total, "{counts:?}");
            if total <= ONE_CALL_MAX {
                assert_eq!(plan, std::slice::from_ref(&a), "{counts:?}: one call");
                continue;
            }
            assert_eq!(plan.len(), total.div_ceil(BATCH), "{counts:?}");
            assert!(sizes.iter().all(|&s| s <= BATCH && s + 1 >= total / plan.len()), "{counts:?}: {sizes:?}");
            for (unit, n) in &a {
                let got: usize = plan.iter().flatten().filter(|(u, _)| u == unit).map(|(_, k)| usize::from(*k)).sum();
                assert_eq!(got, usize::from(*n), "{counts:?}: {unit} keeps its share");
            }
            assert!(plan.iter().flatten().all(|(_, n)| *n > 0), "{counts:?}: no empty entries");
        }
        let split: Vec<Vec<(Id, u8)>> = batches(&alloc(&[30, 20]));
        let u = |i: usize, n: u8| (format!("u{i}"), n);
        assert_eq!(split, [vec![u(0, 13)], vec![u(0, 13)], vec![u(0, 4), u(1, 8)], vec![u(1, 12)]], "50 → 13+13+12+12");
        assert_eq!(prompt_key("  What is\n the  Gradient? "), prompt_key("what is the gradient?"));
    }

    /// The quiz writer's whole check of a `submit_questions` call, as `Worker::run` applies it.
    fn writer_check(v: Value) -> Result<Vec<Question>, String> {
        let allowed = HashSet::from([QuestionKind::Mcq, QuestionKind::Numeric]);
        let units = HashSet::from(["u1".to_owned()]);
        checked(v, |v| validate_questions(v, 2, &allowed, &units))
    }

    #[test]
    fn the_quiz_writer_takes_good_figures_and_names_a_broken_one() {
        let graph = "```figure\n{\"x\": [-2, 2], \"items\": [{\"type\": \"function\", \"fn\": \"x^3 - 3x\", \"label\": \"$f$\"}]}\n```";
        let call = |prompt: &str, explanation: &str, choice: &str| {
            json!({ "questions": [
                { "unitId": "u1", "kind": "mcq", "prompt": prompt, "choices": [choice, "$(-1, 1)$", "$(-2, 2)$", "nowhere"],
                  "answer": "0", "explanation": explanation, "objective": "o", "difficulty": 2 },
                { "unitId": "u1", "kind": "numeric", "prompt": "Read $f(1)$ off the graph.", "answer": "-2",
                  "explanation": format!("At $x = 1$ the curve is at $-2$:\n\n{graph}"), "objective": "o", "difficulty": 1 }
            ]})
        };
        let good = writer_check(call(
            &format!("Where is $f$ increasing?\n\n{graph}"),
            "Where $f' > 0$.",
            "$x < -1$ or $x > 1$",
        ))
        .expect("good figures pass");
        assert!(good[0].prompt.contains("```figure\n{\"x\""), "the figure is kept in the prompt");
        assert!(good[1].explanation.contains("x^3 - 3x"), "and in the explanation");

        let broken = graph.replace("x^3 - 3x", "x^3 - 3sinx");
        assert_eq!(
            writer_check(call(&format!("Where is $f$ increasing?\n\n{broken}"), "", "$x > 1$")).unwrap_err(),
            "`questions[0].prompt`, figure 1: item 1 `function`: `fn` = \"x^3 - 3sinx\": unknown name `sinx` at column 8; \
             did you mean sin(x)?"
        );
        assert_eq!(
            writer_check(call("Where is $f$ increasing?", "", graph)).unwrap_err(),
            "`questions[0].choices[0]`: a choice can't hold a figure; draw it once in the prompt and let the choices \
             refer to it (\"the curve labelled $g$\", \"on $(-1, 1)$\")."
        );
    }

    /// The quiz writer as a script. `plans` answer `plan_questions` in turn until one is accepted (as the agent fixes a
    /// rejected call); every `submit_questions` gets one question per point (or per allocated question) it is asked.
    struct Script {
        plans: Vec<Value>,
        asked: Vec<String>,
    }

    impl Author for Script {
        async fn ask<T>(
            &mut self,
            message: &str,
            tool: &str,
            mut accept: impl FnMut(Value) -> Result<T, String>,
        ) -> Result<T, String> {
            self.asked.push(tool.to_owned());
            if tool == "plan_questions" {
                let mut last = Err("no plan".to_owned());
                for v in std::mem::take(&mut self.plans) {
                    last = checked(v, &mut accept);
                    if last.is_ok() {
                        break;
                    }
                }
                return last;
            }
            let mut units: Vec<String> = Vec::new();
            for line in message.lines() {
                if let Some((_, rest)) = line.split_once(". unitId ") {
                    units.push(rest.split(' ').next().unwrap_or_default().to_owned());
                } else if let Some(rest) = line.strip_prefix("## ")
                    && let Some((n, tail)) = rest.split_once(" question(s) for ")
                    && let Some((_, id)) = tail.rsplit_once("(unitId: ")
                {
                    let n: usize = n.parse().expect("a count");
                    units.extend(std::iter::repeat_n(id.trim_end_matches(')').to_owned(), n));
                }
            }
            let call = self.asked.len();
            let questions: Vec<Value> = units
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    json!({ "unitId": u, "kind": "mcq", "prompt": format!("Question {i} of call {call}"),
                            "choices": ["a", "b", "c", "d"], "answer": "0", "explanation": "Because.",
                            "objective": "o", "difficulty": 2 })
                })
                .collect();
            checked(json!({ "questions": questions }), &mut accept)
        }
    }

    /// A course with two units and a Writing practice quiz on both, as `create` stores it.
    async fn practice(app: &Arc<App>, auto_count: bool, count: u8) -> (Quiz, Vec<Id>) {
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: "MATH 151".into(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let mut units = Vec::new();
        for title in ["Derivative rules", "Chain rule"] {
            let input = UnitInput {
                title: title.into(),
                summary: String::new(),
                // Seven objectives: room for up to 14 points each.
                objectives: (1..=7).map(|i| format!("Use the {title}, case {i}")).collect(),
                est_minutes: 60,
                weight: 2,
                module: String::new(),
                source_refs: vec![],
            };
            units.push(app.create_unit(course.id.clone(), input).await.expect("unit").id);
        }
        let config = QuizConfig {
            count,
            auto_count,
            include_prereqs: false,
            ..quiz::default_config(QuizKind::Practice, units.clone(), &course)
        };
        let q = Quiz {
            id: new_id(),
            course_id: course.id.clone(),
            title: "Practice".into(),
            config,
            status: QuizStatus::Writing,
            plan: Vec::new(),
            questions: Vec::new(),
            answers: Vec::new(),
            score: None,
            passed: None,
            created_at: now_ms(),
            started_at: None,
            finished_at: None,
            error: String::new(),
        };
        let stored = q.clone();
        app.db.call(move |c| db::insert_quiz(c, &stored)).await.expect("insert");
        (q, units)
    }

    fn plan_of(points: &[(&Id, String)]) -> Value {
        let points: Vec<Value> = points
            .iter()
            .map(|(u, tests)| json!({ "unitId": u, "objective": "o", "tests": tests, "kind": "mcq", "difficulty": 2 }))
            .collect();
        json!({ "points": points })
    }

    #[tokio::test]
    async fn an_auto_quiz_has_as_many_questions_as_its_accepted_plan() {
        let app = app();
        let (q, units) = practice(&app, true, 100).await;
        let twice = plan_of(&[(&units[0], "Product rule".into()), (&units[1], "product rule.".into())]);
        let points: Vec<(&Id, String)> =
            (0..25).map(|i| (&units[usize::from(i >= 13)], format!("Point {i}"))).collect();
        let mut script = Script { plans: vec![twice, plan_of(&points)], asked: Vec::new() };
        let job = load_job(&app, &q.course_id, &q.id).await.expect("job");
        let written = write_with(&app, job, &mut script).await.expect("written");

        assert_eq!(script.asked, ["plan_questions", "submit_questions", "submit_questions"], "planned, then 13 + 12");
        assert_eq!(written.len(), 25, "one question per planned point");
        for (i, u) in units.iter().enumerate() {
            let want = if i == 0 { 13 } else { 12 };
            assert_eq!(written.iter().filter(|w| &w.unit_id == u).count(), want, "each point on its unit");
        }
        let stored = stored(&app, &q.id).await;
        assert_eq!(stored.config.count, 25, "the count is the accepted plan's length, not the ceiling");
        assert_eq!(stored.plan.len(), 25);
        assert!(stored.config.auto_count);
        assert_eq!(stored.plan[24].tests, "Point 24");
    }

    #[tokio::test]
    async fn a_plan_over_the_ceiling_fails_the_quiz_and_a_set_count_is_never_planned() {
        let app = app();
        let (q, units) = practice(&app, true, 3).await;
        let points: Vec<(&Id, String)> = (0..4).map(|i| (&units[0], format!("Point {i}"))).collect();
        let mut script = Script { plans: vec![plan_of(&points)], asked: Vec::new() };
        let job = load_job(&app, &q.course_id, &q.id).await.expect("job");
        let e = write_with(&app, job, &mut script).await.unwrap_err();
        assert!(e.starts_with("planning: ") && e.contains("at most 3"), "{e}");
        assert!(stored(&app, &q.id).await.plan.is_empty(), "nothing kept");

        let (q, units) = practice(&app, false, 10).await;
        let mut script = Script { plans: Vec::new(), asked: Vec::new() };
        let job = load_job(&app, &q.course_id, &q.id).await.expect("job");
        let written = write_with(&app, job, &mut script).await.expect("written");
        assert_eq!(script.asked, ["submit_questions"], "allocated and written in one call, as before");
        assert_eq!(written.len(), 10);
        assert!(units.iter().all(|u| written.iter().any(|w| &w.unit_id == u)), "every unit asked about");
        let stored = stored(&app, &q.id).await;
        assert_eq!((stored.config.count, stored.plan.len()), (10, 0));
    }

    fn question(id: &str, unit_id: &str, kind: QuestionKind, choices: &[&str], answer: &str) -> Question {
        Question {
            id: id.into(),
            unit_id: unit_id.into(),
            kind,
            prompt: format!("Prompt {id}"),
            choices: choices.iter().map(|s| s.to_string()).collect(),
            answer: answer.into(),
            tolerance: 0.01,
            explanation: format!("Why {id}"),
            objective: "Compute limits".into(),
            difficulty: 2,
        }
    }

    /// A quiz written before every question was multiple choice, stored as it was.
    async fn legacy(app: &Arc<App>, questions: Vec<Question>, answered: &[&str], started: bool) -> Quiz {
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: "MATH 151".into(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let unit = app
            .create_unit(
                course.id.clone(),
                UnitInput {
                    title: "Limits".into(),
                    summary: String::new(),
                    objectives: vec!["Compute limits".into()],
                    est_minutes: 60,
                    weight: 2,
                    module: String::new(),
                    source_refs: vec![],
                },
            )
            .await
            .expect("unit");
        let mut config = quiz::default_config(QuizKind::Checkpoint, vec![unit.id.clone()], &course);
        config.kinds = vec![QuestionKind::Mcq, QuestionKind::Numeric, QuestionKind::Short, QuestionKind::Problem];
        let q = Quiz {
            id: new_id(),
            course_id: course.id.clone(),
            title: "Checkpoint: Limits".into(),
            config,
            status: if started { QuizStatus::InProgress } else { QuizStatus::Ready },
            plan: Vec::new(),
            questions: questions.into_iter().map(|q| Question { unit_id: unit.id.clone(), ..q }).collect(),
            answers: answered
                .iter()
                .map(|id| Answer {
                    question_id: (*id).into(),
                    response: "-1".into(),
                    confidence: None,
                    sure: None,
                    score: Some(1.0),
                    feedback: String::new(),
                    graded_by: GradedBy::Agent,
                    elapsed_ms: 1000,
                    note: String::new(),
                    pass: None,
                    card_id: None,
                })
                .collect(),
            score: None,
            passed: None,
            created_at: now_ms(),
            started_at: started.then(now_ms),
            finished_at: None,
            error: String::new(),
        };
        let stored = q.clone();
        app.db.call(move |c| db::insert_quiz(c, &stored)).await.expect("insert");
        q
    }

    fn writes_choices(_: AppRef, _: Id, targets: Vec<Question>) -> BoxFuture<'static, Result<Vec<Question>, String>> {
        // Rewrites only the first one, as a writer that sent too few would.
        let first = targets.into_iter().next().map(|t| Question {
            kind: QuestionKind::Mcq,
            choices: vec!["0.8333".into(), "1.2".into(), "-0.8333".into(), "1.6666".into()],
            answer: "0".into(),
            ..t
        });
        Box::pin(async move { Ok(first.into_iter().collect()) })
    }

    fn fails(_: AppRef, _: Id, _: Vec<Question>) -> BoxFuture<'static, Result<Vec<Question>, String>> {
        Box::pin(async { Err("the model failed".to_owned()) })
    }

    fn typed_quiz() -> Vec<Question> {
        vec![
            question("m", "", QuestionKind::Mcq, &["No value", "k=2", "k=1", "k=0"], "2"),
            question("n", "", QuestionKind::Numeric, &[], "0.8333"),
            question("s", "", QuestionKind::Short, &[], "$-1$; the limit does not exist"),
            question("p", "", QuestionKind::Problem, &[], "The limit is 1/4."),
        ]
    }

    async fn stored(app: &Arc<App>, id: &str) -> Quiz {
        let id = id.to_owned();
        app.db.call(move |c| db::quiz(c, &id)).await.expect("quiz")
    }

    #[tokio::test]
    async fn switching_to_multiple_choice_rewrites_unanswered_typed_questions_and_keeps_the_rest() {
        let app = app();
        let q = legacy(&app, typed_quiz(), &["s"], true).await;
        rewrite_with(&app, &q.course_id, writes_choices).await;
        let done = stored(&app, &q.id).await;
        assert_eq!(done.status, QuizStatus::InProgress, "never a status older builds can't read");
        let kinds: Vec<(&str, QuestionKind)> = done.questions.iter().map(|x| (x.id.as_str(), x.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("m", QuestionKind::Mcq),
                ("n", QuestionKind::Mcq),
                ("s", QuestionKind::Short),
                ("p", QuestionKind::Problem)
            ],
            "the number one rewritten in place, the answered one untouched, the undelivered one kept"
        );
        assert_eq!(done.questions[3], q.questions[3], "never deleted");
        let picked = answer(
            &app,
            q.id.clone(),
            AnswerInput { question_id: "n".into(), response: "0".into(), elapsed_ms: 1, sure: Some(6), pass: None },
        )
        .await
        .expect("answer the rewritten one");
        assert_eq!(picked.score, Some(1.0));
    }

    #[tokio::test]
    async fn a_failed_rewrite_leaves_every_question_as_it_was() {
        let app = app();
        let q = legacy(&app, typed_quiz(), &[], false).await;
        rewrite_with(&app, &q.course_id, fails).await;
        let done = stored(&app, &q.id).await;
        assert_eq!((done.status, &done.questions), (QuizStatus::Ready, &q.questions));
    }

    #[tokio::test]
    async fn how_sure_is_set_with_the_answer_and_an_immediate_answer_is_final() {
        let app = app();
        let mcq = |id: &str| question(id, "", QuestionKind::Mcq, &["a", "b", "c", "d"], "2");
        let q = legacy(&app, vec![mcq("a")], &[], true).await;
        let input = |response: &str, sure| AnswerInput {
            question_id: "a".into(),
            response: response.into(),
            elapsed_ms: 5,
            sure,
            pass: None,
        };
        let e = answer(&app, q.id.clone(), input("2", None)).await.unwrap_err();
        assert!(e.message.contains("how sure"), "the checkpoint asks how sure: {}", e.message);
        let first = answer(&app, q.id.clone(), input("1", Some(9))).await.expect("answer");
        assert_eq!((first.sure, first.confidence, first.score), (Some(9), Some(Confidence::Sure), Some(0.0)));
        let again = answer(&app, q.id.clone(), input("2", Some(3))).await.expect("sent twice");
        assert_eq!((again.response.as_str(), again.sure), ("1", Some(9)), "revealed: the first answer stands");
    }

    #[tokio::test]
    async fn not_sure_and_dont_know_are_wrong_answers_with_their_marker() {
        let app = app();
        let mcq = |id: &str| question(id, "", QuestionKind::Mcq, &["a", "b", "c", "d"], "2");
        let q = legacy(&app, vec![mcq("a"), mcq("b"), mcq("c")], &[], true).await;
        let pass = |id: &str, pass| AnswerInput {
            question_id: id.into(),
            response: "2".into(),
            elapsed_ms: 5,
            sure: Some(7),
            pass,
        };
        let not_sure = answer(&app, q.id.clone(), pass("a", Some(AnswerPass::NotSure))).await.expect("not sure");
        let dont_know = answer(&app, q.id.clone(), pass("b", Some(AnswerPass::DontKnow))).await.expect("don't know");
        let picked = answer(&app, q.id.clone(), pass("c", None)).await.expect("picked");
        for (a, marker) in [(&not_sure, AnswerPass::NotSure), (&dont_know, AnswerPass::DontKnow)] {
            assert_eq!(a.pass, Some(marker));
            assert_eq!(
                (a.response.as_str(), a.score, a.graded_by, a.sure),
                ("", Some(0.0), GradedBy::Auto, None),
                "wrong, nothing picked, no how-sure"
            );
        }
        assert_eq!((picked.pass, picked.score), (None, Some(1.0)), "a pick is graded as before");
        let stored = stored(&app, &q.id).await;
        assert_eq!(
            stored.answers.iter().map(|a| a.pass).collect::<Vec<_>>(),
            [Some(AnswerPass::NotSure), Some(AnswerPass::DontKnow), None]
        );

        // Answers stored before the marker and card ids existed read as picks without a card.
        let old: Answer = serde_json::from_value(json!({
            "questionId": "x", "response": "1", "confidence": null, "score": 0.0, "feedback": "",
            "gradedBy": "auto", "elapsedMs": 1
        }))
        .expect("old answer");
        assert_eq!((old.pass, old.card_id), (None, None));
        let input: AnswerInput =
            serde_json::from_value(json!({ "questionId": "x", "response": "1", "elapsedMs": 1 })).expect("old input");
        assert_eq!((input.pass, input.sure), (None, None));
    }

    #[test]
    fn deadlines_read_in_seconds_or_minutes() {
        assert_eq!(span(Duration::from_secs(90)), "90 seconds");
        assert_eq!(span(Duration::from_secs(60)), "1 minute");
        assert_eq!(span(Duration::from_secs(38 * 60)), "38 minutes");
        assert_eq!(span(Duration::from_secs(1)), "1 second");
    }

    /// One thinking paragraph, as omp streams it.
    const THINK: &str = r#"printf '%s\n' '{"type":"message_update","messageId":"m1","message":{"role":"assistant"},"assistantMessageEvent":{"type":"thinking_delta","delta":"Working on the next question.\n\n"}}'"#;
    /// Handing in `submit_questions`.
    const DELIVER: &str = r#"printf '%s\n' '{"type":"host_tool_call","id":"h1","toolCallId":"t1","toolName":"submit_questions","arguments":{"questions":[]}}'"#;

    /// A stand-in omp: it answers every command, and after the prompt runs `then` (shell).
    async fn fake_writer(app: &AppRef, then: &str) -> Worker {
        let dir = app.data.join(format!("fake-{}", new_id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' '{{"type":"ready"}}'
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":"\(c[0-9]*\)".*/\1/p')
  [ -n "$id" ] && printf '%s\n' "{{\"type\":\"response\",\"id\":\"$id\",\"success\":true,\"data\":{{}}}}"
  case "$line" in
    *'"type":"prompt"'*)
      {then}
      ;;
  esac
done
"#
        );
        let omp = dir.join("omp");
        std::fs::write(&omp, script).expect("omp");
        std::fs::set_permissions(&omp, std::os::unix::fs::PermissionsExt::from_mode(0o755)).expect("chmod");
        let spec = |_: &Path| Ok(Spawn { program: omp.clone(), args: Vec::new(), cwd: dir.clone() });
        Worker::launch(
            app,
            "",
            &dir,
            "Write.".into(),
            &["submit_questions"],
            QuestionTypes::default(),
            Effort::Max,
            spec,
        )
        .await
        .expect("the fake omp starts")
    }

    fn told(worker: &mut Worker) -> Arc<std::sync::Mutex<Vec<(ProgressKind, String)>>> {
        let lines: Arc<std::sync::Mutex<Vec<(ProgressKind, String)>>> = Arc::default();
        let sink = Arc::clone(&lines);
        worker.narrate(Narrator::new("submit_questions", "question", "\"unitId\"", 0, move |l| {
            sink.lock().expect("lines").push((l.kind, l.text));
        }));
        lines
    }

    #[tokio::test]
    async fn a_slow_writer_is_waited_for_and_its_progress_told() {
        let app = app();
        let mut worker =
            fake_writer(&app, &format!("for i in 1 2 3 4 5 6; do sleep 0.3; {THINK}; done; {DELIVER}")).await;
        let lines = told(&mut worker);
        let got = worker.run("Write them.", "submit_questions", Patience::Unlimited, 1, Ok::<Value, String>).await;
        assert_eq!(got, Ok(json!({ "questions": [] })));
        let thought = (ProgressKind::Thought, "Working on the next question.".to_owned());
        let mut want = vec![thought; 6];
        want.push((ProgressKind::Note, "Delivered, and every one checks out".to_owned()));
        assert_eq!(*lines.lock().expect("lines"), want);
    }

    #[tokio::test]
    async fn a_writer_silent_for_a_long_time_but_alive_is_not_a_failure() {
        let app = app();
        // thinking at Max can say nothing for minutes; 3 s of silence stands in for that
        let mut worker = fake_writer(&app, &format!("{THINK}; sleep 3; {DELIVER}")).await;
        let started = std::time::Instant::now();
        let got = worker.run("Write them.", "submit_questions", Patience::Unlimited, 1, Ok::<Value, String>).await;
        assert_eq!(got, Ok(json!({ "questions": [] })));
        assert!(started.elapsed() >= Duration::from_secs(3), "it waited out the silence");
    }

    #[tokio::test]
    async fn a_writer_whose_process_crashes_fails_saying_so() {
        let app = app();
        let crash = format!("{THINK}; printf 'provider connection reset\\n' >&2; exit 3");
        let mut worker = fake_writer(&app, &crash).await;
        let got = worker.run("Write them.", "submit_questions", Patience::Unlimited, 1, Ok::<Value, String>).await;
        assert_eq!(
            got,
            Err("the agent's process exited before it finished: provider connection reset".to_owned()),
            "what it last said on stderr says why"
        );
    }

    #[tokio::test]
    async fn a_stopped_writer_is_killed_and_ends_as_stopped() {
        let app = app();
        let mut worker = fake_writer(&app, &format!("{THINK}; exec sleep 600")).await;
        let stop = CancellationToken::new();
        worker.stop_on(stop.clone());
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            stop.cancel();
        });
        let got = worker.run("Write them.", "submit_questions", Patience::Unlimited, 1, Ok::<Value, String>).await;
        stopper.await.expect("stopper");
        assert_eq!(got, Err(STOPPED.to_owned()));
        let gone = tokio::time::timeout(Duration::from_secs(5), async {
            while app.agents.running().load(std::sync::atomic::Ordering::SeqCst) > 0 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        assert!(gone.await.is_ok(), "the process is gone, not left thinking");
    }

    #[tokio::test]
    async fn a_short_job_still_has_its_deadline() {
        let app = app();
        let mut worker = fake_writer(&app, "exec sleep 600").await;
        let got = worker
            .run("Grade it.", "submit_questions", Patience::Within(Duration::from_secs(1)), 1, Ok::<Value, String>)
            .await;
        assert_eq!(got, Err("the agent took longer than 1 second".to_owned()));
    }

    #[tokio::test]
    async fn stopping_fails_a_quiz_still_being_written_and_leaves_a_written_one_alone() {
        let app = app();
        let writing = legacy(&app, typed_quiz(), &[], false).await;
        let id = writing.id.clone();
        app.db
            .call(move |c| {
                let mut q = db::quiz(c, &id)?;
                q.status = QuizStatus::Writing;
                db::update_quiz(c, &q)
            })
            .await
            .expect("writing");
        let stop = CancellationToken::new();
        app.agents.begin_writing(&writing.id, stop.clone());
        let stopped = stop_writing(&app, writing.id.clone()).await.expect("stop");
        assert!(stop.is_cancelled(), "its writer was told to stop");
        assert_eq!((stopped.status, stopped.error.as_str()), (QuizStatus::Failed, STOPPED_ERROR));
        let ready = legacy(&app, typed_quiz(), &[], false).await;
        let same = stop_writing(&app, ready.id.clone()).await.expect("stop a ready quiz");
        assert_eq!((same.status, same.error.as_str()), (QuizStatus::Ready, ""));
    }
}
