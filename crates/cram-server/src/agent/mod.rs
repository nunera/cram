//! omp agents: the process registry, detection, chat sessions, host tools and workers.

pub mod chat;
pub mod connect;
pub mod lesson;
pub mod progress;
pub mod prompts;
pub mod rpc;
pub mod tools;
pub mod workers;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use contract::{AgentInfo, Course, Effort, Event, ProgressLine};
use serde_json::{Value, json};

use crate::app::AppRef;
use crate::platform::find_program;
use rpc::{Omp, Spawn};
use workers::Worker;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the agents are off, when it is that nobody has connected an AI account yet.
pub const NO_ACCOUNT: &str = "No AI account is connected yet.";
/// Why the agents are off, when there is no agent program at all (the desktop app comes with one).
pub const NOT_INSTALLED: &str = "The program that runs CRAM's agents, omp, isn't on this computer.";

pub struct Agents {
    program: Option<PathBuf>,
    /// What the last detection found; `detecting` is held while one runs.
    info: Mutex<Option<AgentInfo>>,
    detecting: tokio::sync::Mutex<()>,
    /// Goes up when another AI account may be in use: a process keeps the one it started with.
    account: AtomicU32,
    running: Arc<AtomicU32>,
    pub(crate) pool: Mutex<HashMap<String, Arc<chat::Live>>>,
    pub(crate) spawn_lock: tokio::sync::Mutex<()>,
    /// The warm grader for `/review/check`.
    pub grader: tokio::sync::Mutex<Option<Worker>>,
    grading: Mutex<HashSet<String>>,
    /// Quizzes whose typed questions are being rewritten as multiple choice.
    rewriting: Mutex<HashSet<String>>,
    /// The progress log of each quiz being written, or that failed since the server started.
    progress: Mutex<HashMap<String, VecDeque<ProgressLine>>>,
    /// What stops each quiz writer at work, by quiz id.
    writers: Mutex<HashMap<String, tokio_util::sync::CancellationToken>>,
    procs: Mutex<Vec<Weak<Omp>>>,
}

/// `OMP_BIN`, else `omp` on PATH.
pub fn find_omp() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("OMP_BIN").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(bin));
    }
    find_program(&std::env::var_os("PATH")?, &["omp"])
}

impl Agents {
    /// `program`: the omp executable, `None` when there is none (agents report unavailable).
    pub fn new(program: Option<PathBuf>) -> Agents {
        Agents {
            program,
            info: Mutex::default(),
            detecting: tokio::sync::Mutex::default(),
            account: AtomicU32::new(0),
            running: Arc::default(),
            pool: Mutex::default(),
            spawn_lock: tokio::sync::Mutex::new(()),
            grader: tokio::sync::Mutex::new(None),
            grading: Mutex::default(),
            rewriting: Mutex::default(),
            progress: Mutex::default(),
            writers: Mutex::default(),
            procs: Mutex::default(),
        }
    }

    pub fn running(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.running)
    }

    pub fn track(&self, omp: &Arc<Omp>) {
        let mut procs = lock(&self.procs);
        procs.retain(|w| w.strong_count() > 0);
        procs.push(Arc::downgrade(omp));
    }

    /// Detection runs once (the first caller waits for it), and again when asked to [`Agents::look_again`]; `running`
    /// is live.
    pub async fn info(&self, app: &AppRef) -> AgentInfo {
        let _detecting = self.detecting.lock().await;
        let known = lock(&self.info).clone();
        let info = match known {
            Some(info) => info,
            None => self.detect_now(app).await,
        };
        AgentInfo { running: self.running.load(Ordering::SeqCst), ..info }
    }

    /// Which account agents started now run on: a process from before it changed is not kept for another turn.
    pub fn account(&self) -> u32 {
        self.account.load(Ordering::SeqCst)
    }

    /// Detects again, after an account may have been connected, and tells every open page.
    pub async fn look_again(&self, app: &AppRef) -> AgentInfo {
        let info = self.detect_again(app).await;
        app.emit(Event::AgentChanged);
        info
    }

    async fn detect_again(&self, app: &AppRef) -> AgentInfo {
        self.account.fetch_add(1, Ordering::SeqCst);
        let _detecting = self.detecting.lock().await;
        self.detect_now(app).await
    }

    async fn detect_now(&self, app: &AppRef) -> AgentInfo {
        let info = self.detect(app).await;
        *lock(&self.info) = Some(info.clone());
        info
    }

    async fn detect(&self, app: &AppRef) -> AgentInfo {
        let unavailable = |error: String| AgentInfo {
            available: false,
            installed: self.program.is_some(),
            version: String::new(),
            model: String::new(),
            models: Vec::new(),
            no_thinking: Vec::new(),
            running: 0,
            error,
        };
        let Some(program) = self.program.clone() else {
            return unavailable(NOT_INSTALLED.to_owned());
        };
        let spec = Spawn {
            program,
            args: base_args(app, &app.data, true)
                .into_iter()
                .chain(["--tools".to_owned(), "read".to_owned()])
                .collect(),
            cwd: app.data.clone(),
        };
        let (omp, _rx) = match Omp::spawn(spec, self.running()).await {
            Ok(x) => x,
            // with no account it says how to log in, or which API keys it takes, and stops
            Err(e) if e.contains("/login") || e.contains("API key") => {
                tracing::info!("{e}");
                return unavailable(NO_ACCOUNT.to_owned());
            }
            Err(e) => return unavailable(e),
        };
        let version = omp.ready.get("version").and_then(Value::as_str).unwrap_or_default().to_owned();
        let state = omp.request("get_state", json!({}), Duration::from_secs(30)).await.unwrap_or_default();
        let model = state.get("model").and_then(model_name).unwrap_or_default();
        let models = omp.request("get_available_models", json!({}), Duration::from_secs(90)).await;
        omp.close();
        // (name, can think harder): omp's `reasoning` flag on each model.
        let listed: Vec<(String, bool)> = match models {
            Ok(data) => {
                let list = data.get("models").cloned().unwrap_or(data);
                list.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| {
                                Some((model_name(m)?, m.get("reasoning").and_then(Value::as_bool).unwrap_or(true)))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Err(e) => {
                return AgentInfo { version, ..unavailable(format!("The agents couldn't list their models: {e}")) };
            }
        };
        let no_thinking = listed.iter().filter(|(_, thinks)| !thinks).map(|(n, _)| n.clone()).collect();
        let models: Vec<String> = listed.into_iter().map(|(n, _)| n).collect();
        if models.is_empty() {
            return AgentInfo { version, ..unavailable(NO_ACCOUNT.to_owned()) };
        }
        let error = String::new();
        AgentInfo { available: true, installed: true, version, model, models, no_thinking, running: 0, error }
    }

    /// The omp command line for a chat (`no_session` false) or a worker.
    pub fn spawn_spec(
        &self,
        app: &AppRef,
        course: &Course,
        prompt_file: &Path,
        resume: Option<&str>,
        no_session: bool,
        effort: Effort,
    ) -> Result<Spawn, String> {
        let program = self.program.clone().ok_or(NOT_INSTALLED)?;
        let dir = app.course_dir(&course.id);
        let mut args = base_args(app, &dir, no_session);
        if !no_session {
            args.push("--session-dir".to_owned());
            args.push(app.chats_dir(&course.id).display().to_string());
        }
        args.push("--tools".to_owned());
        args.push(if no_session { "read" } else { "read,web_search" }.to_owned());
        args.push("--system-prompt".to_owned());
        args.push(prompt_file.display().to_string());
        if let Some(model) = self.model(app, course.settings.model.trim()) {
            args.push("--model".to_owned());
            args.push(model);
        }
        args.push("--thinking".to_owned());
        args.push(effort.omp_level().to_owned());
        if let Some(file) = resume {
            args.push("--resume".to_owned());
            args.push(file.to_owned());
        }
        Ok(Spawn { program, args, cwd: dir })
    }

    /// The model to name for a course that asks for `wanted` ("" for none); `None` leaves it to omp. With an account
    /// connected in CRAM the agents run on that one alone, so a model is always named: `wanted` while the account has
    /// it, else the account's own. omp refuses a model of an account set aside, the one a resumed chat began on too.
    fn model(&self, app: &AppRef, wanted: &str) -> Option<String> {
        let known = lock(&self.info);
        match known.as_ref().filter(|i| !i.model.is_empty() && connect::settings_file(&app.data).is_file()) {
            Some(info) if !info.models.iter().any(|m| m == wanted) => Some(info.model.clone()),
            _ => (!wanted.is_empty()).then(|| wanted.to_owned()),
        }
    }

    /// The hearer's omp command line: no session, no built-in tools (it only reads the words it is sent and answers
    /// through its host tool), omp's default model, and little thinking so the chips come back while the learner is
    /// still on the first step.
    pub fn hearer_spec(&self, app: &AppRef, prompt_file: &Path) -> Result<Spawn, String> {
        let program = self.program.clone().ok_or(NOT_INSTALLED)?;
        let mut args = base_args(app, &app.data, true);
        args.push("--system-prompt".to_owned());
        args.push(prompt_file.display().to_string());
        args.push("--thinking".to_owned());
        args.push("low".to_owned());
        Ok(Spawn { program, args, cwd: app.data.clone() })
    }

    /// Marks a quiz as being graded; false when it already is.
    pub fn begin_grading(&self, quiz_id: &str) -> bool {
        lock(&self.grading).insert(quiz_id.to_owned())
    }

    pub fn end_grading(&self, quiz_id: &str) {
        lock(&self.grading).remove(quiz_id);
    }

    /// Marks a quiz as having its questions rewritten; false when it already is.
    pub fn begin_rewriting(&self, quiz_id: &str) -> bool {
        lock(&self.rewriting).insert(quiz_id.to_owned())
    }

    pub fn end_rewriting(&self, quiz_id: &str) {
        lock(&self.rewriting).remove(quiz_id);
    }

    /// One more line in a quiz's progress log.
    pub fn progress_push(&self, quiz_id: &str, line: ProgressLine) {
        progress::push(lock(&self.progress).entry(quiz_id.to_owned()).or_default(), line);
    }

    /// A quiz's progress log, oldest first; empty when it has none here.
    pub fn progress(&self, quiz_id: &str) -> Vec<ProgressLine> {
        lock(&self.progress).get(quiz_id).map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn progress_clear(&self, quiz_id: &str) {
        lock(&self.progress).remove(quiz_id);
    }

    /// A quiz's writer is at work; cancelling `stop` stops it.
    pub fn begin_writing(&self, quiz_id: &str, stop: tokio_util::sync::CancellationToken) {
        lock(&self.writers).insert(quiz_id.to_owned(), stop);
    }

    pub fn end_writing(&self, quiz_id: &str) {
        lock(&self.writers).remove(quiz_id);
    }

    /// Stops a quiz's writer, when one is at work.
    pub fn stop_writing(&self, quiz_id: &str) {
        if let Some(stop) = lock(&self.writers).remove(quiz_id) {
            stop.cancel();
        }
    }

    /// Closes every omp (stdin EOF), waits briefly for them to exit, then kills the rest.
    pub async fn shutdown(&self) {
        let lives: Vec<Arc<chat::Live>> = lock(&self.pool).drain().map(|(_, l)| l).collect();
        for live in &lives {
            live.close();
        }
        *self.grader.lock().await = None;
        let procs: Vec<Arc<Omp>> = lock(&self.procs).iter().filter_map(Weak::upgrade).collect();
        for p in &procs {
            p.close();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.running.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        for p in &procs {
            p.kill().await;
        }
    }
}

/// A model as omp describes it, by the name `--model` takes: `provider/id`.
fn model_name(m: &Value) -> Option<String> {
    let id = m.get("id").and_then(Value::as_str)?;
    Some(match m.get("provider").and_then(Value::as_str) {
        Some(p) => format!("{p}/{id}"),
        None => id.to_owned(),
    })
}

/// What every omp CRAM starts shares. `--no-tools` keeps the learner's own omp setup out (his MCP servers, custom
/// tools, memory): an agent has only the built-in tools its spec names in `--tools`, plus CRAM's host tools.
fn base_args(app: &AppRef, cwd: &Path, no_session: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "--mode",
        "rpc",
        "--no-ui",
        "--no-title",
        "--no-skills",
        "--no-rules",
        "--no-context-files",
        "--no-extensions",
        "--no-lsp",
        "--no-tools",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if no_session {
        args.push("--no-session".to_owned());
    }
    args.push("--cwd".to_owned());
    args.push(cwd.display().to_string());
    let settings = connect::settings_file(&app.data);
    if settings.is_file() {
        args.push("--config".to_owned());
        args.push(settings.display().to_string());
    }
    args
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use contract::{ChatRole, Effort, NewChat, NewCourse};
    use tokio::sync::broadcast;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::prompts::Prompt;
    use crate::app::App;
    use crate::db::Db;
    use crate::platform::tests::stand_in;
    use crate::share::Imports;
    use crate::share_client::ShareClient;

    /// An app whose "omp" writes its arguments to `args.txt` and exits before it is ready.
    fn app() -> (Arc<App>, PathBuf) {
        let data = std::env::temp_dir().join(format!("cram-thinking-{}", crate::app::new_id()));
        std::fs::create_dir_all(data.join("courses")).expect("data dir");
        let record = data.join("args.txt");
        let omp = stand_in(&data, "omp", &format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", record.display()));
        let (events, _) = broadcast::channel(256);
        let app = Arc::new(App {
            db: Db::open(&data.join("cram.db")).expect("db"),
            events,
            data,
            agents: Agents::new(Some(omp)),
            shutdown: CancellationToken::new(),
            share: ShareClient::new("http://127.0.0.1:9"),
            imports: Imports::default(),
            fitting: Default::default(),
            together: Default::default(),
            auth: Default::default(),
        });
        (app, record)
    }

    async fn course(app: &AppRef, effort: Effort) -> Course {
        app.create_course(NewCourse {
            title: "Calculus".into(),
            subject: String::new(),
            exam_at: None,
            exam_label: String::new(),
            settings: Some(contract::CourseSettings { effort, ..crate::ops::default_settings() }),
            visibility: None,
        })
        .await
        .expect("course")
    }

    #[test]
    fn each_effort_step_asks_omp_for_more_than_the_one_before() {
        // Normal is omp's own default level, `high`, said explicitly; two steps below it and two above.
        assert_eq!(Effort::Low.omp_level(), "low");
        assert_eq!(Effort::Medium.omp_level(), "medium");
        assert_eq!(Effort::Normal.omp_level(), "high");
        assert_eq!(Effort::ExtraHigh.omp_level(), "xhigh");
        assert_eq!(Effort::Max.omp_level(), "max");
        assert_eq!(Effort::default(), Effort::Normal);
        let order = ["minimal", "low", "medium", "high", "xhigh", "max"];
        let steps = [Effort::Low, Effort::Medium, Effort::Normal, Effort::ExtraHigh, Effort::Max];
        let rank = |e: Effort| order.iter().position(|l| *l == e.omp_level()).expect("a known level");
        assert!(steps.windows(2).all(|w| rank(w[0]) < rank(w[1])), "each step asks for more than the last");
    }

    #[test]
    fn stored_efforts_keep_their_level_and_the_old_more_reads_as_extra_high() {
        let all = [Effort::Low, Effort::Medium, Effort::Normal, Effort::ExtraHigh, Effort::Max];
        let names: Vec<String> = all.iter().map(|e| serde_json::to_string(e).expect("ser")).collect();
        assert_eq!(names, [r#""low""#, r#""medium""#, r#""normal""#, r#""extraHigh""#, r#""max""#]);
        for (e, n) in all.iter().zip(&names) {
            assert_eq!(serde_json::from_str::<Effort>(n).expect("de"), *e);
        }
        // the owner's More already ran `xhigh`: it stays there, written back under the new name
        let more = serde_json::from_str::<Effort>(r#""more""#).expect("old value");
        assert_eq!(more, Effort::ExtraHigh);
        assert_eq!(more.omp_level(), "xhigh");
        assert_eq!(serde_json::to_string(&more).expect("ser"), r#""extraHigh""#);
    }

    #[tokio::test]
    async fn an_old_more_chat_and_course_setting_read_back_as_extra_high() {
        let (app, _) = app();
        let course = course(&app, Effort::Max).await;
        let new = NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Guide,
            unit_ids: vec![],
            message: String::new(),
            excerpt: String::new(),
            effort: None,
        };
        let chat = chat::create(&app, new, vec![]).await.expect("chat");
        let (cid, chid) = (course.id.clone(), chat.id.clone());
        let (chat, course) = app
            .db
            .call(move |c| {
                c.execute("UPDATE chats SET effort = 'more' WHERE id = ?1", [&chid])?;
                c.execute(
                    "UPDATE courses SET settings = json_set(settings, '$.effort', 'more') WHERE id = ?1",
                    [&cid],
                )?;
                Ok((crate::db::chat(c, &chid)?, crate::db::course(c, &cid)?))
            })
            .await
            .expect("read back");
        assert_eq!(chat.chat.effort, Effort::ExtraHigh);
        assert_eq!(course.settings.effort, Effort::ExtraHigh);
    }

    #[tokio::test]
    async fn the_effort_level_reaches_the_omp_command_line_and_a_run_override_beats_the_course() {
        let (app, _) = app();
        let more = course(&app, Effort::ExtraHigh).await;
        let run = |effort| {
            let app = Arc::clone(&app);
            let id = more.id.clone();
            async move {
                let _ = std::fs::remove_file(app.data.join("args.txt"));
                assert!(Worker::spawn(&app, &id, Prompt::QuizWriter, &["submit_questions"], effort).await.is_err());
                std::fs::read_to_string(app.data.join("args.txt")).expect("omp ran")
            }
        };
        let level = |args: &str| {
            let words: Vec<&str> = args.split_whitespace().collect();
            let at = words.iter().position(|w| *w == "--thinking").expect("--thinking");
            assert_eq!(words.iter().filter(|w| **w == "--thinking").count(), 1, "once: {args}");
            words[at + 1].to_owned()
        };
        assert_eq!(level(&run(None).await), "xhigh", "the course default");
        let overrides = [
            (Effort::Low, "low"),
            (Effort::Medium, "medium"),
            (Effort::Normal, "high"),
            (Effort::ExtraHigh, "xhigh"),
            (Effort::Max, "max"),
        ];
        for (e, want) in overrides {
            assert_eq!(level(&run(Some(e)).await), want, "the run's override: {e:?}");
        }
    }

    #[tokio::test]
    async fn a_chat_keeps_its_effort_level_for_follow_ups() {
        let (app, _) = app();
        let course = course(&app, Effort::ExtraHigh).await;
        let new = |effort| NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Guide,
            unit_ids: vec![],
            message: String::new(),
            excerpt: String::new(),
            effort,
        };
        let default = chat::create(&app, new(None), vec![]).await.expect("chat");
        assert_eq!(default.effort, Effort::ExtraHigh, "the course default");
        let max = chat::create(&app, new(Some(Effort::Max)), vec![]).await.expect("chat");
        assert_eq!(max.effort, Effort::Max, "the override");
        let id = max.id.clone();
        let stored = app.db.call(move |c| crate::db::chat(c, &id)).await.expect("stored");
        assert_eq!(stored.chat.effort, Effort::Max, "stored with the chat");
        let patched =
            chat::patch(&app, max.id.clone(), contract::ChatPatch { effort: Some(Effort::Low), ..Default::default() })
                .await
                .expect("patched");
        assert_eq!(patched.effort, Effort::Low, "the control changes it for the next turns");
        let file = app.data.join("prompt.md");
        let spec = app.agents.spawn_spec(&app, &course, &file, None, false, patched.effort).expect("spec");
        assert!(spec.args.windows(2).any(|w| w == ["--thinking", "low"]));
    }

    /// His own omp setup (MCP servers such as his browser or Trello, custom tools, memory) never reaches CRAM's agents:
    /// a chat gets read and web search, a worker read, the hearer nothing, besides CRAM's own host tools.
    #[tokio::test]
    async fn the_agents_load_none_of_the_learners_own_omp_tools() {
        let (app, _) = app();
        let course = course(&app, Effort::Normal).await;
        let file = app.data.join("prompt.md");
        let chat = app.agents.spawn_spec(&app, &course, &file, None, false, Effort::Normal).expect("chat");
        let worker = app.agents.spawn_spec(&app, &course, &file, None, true, Effort::Normal).expect("worker");
        let hearer = app.agents.hearer_spec(&app, &file).expect("hearer");
        for (what, spec, tools) in
            [("chat", &chat, Some("read,web_search")), ("worker", &worker, Some("read")), ("hearer", &hearer, None)]
        {
            assert_eq!(spec.args.iter().filter(|a| *a == "--no-tools").count(), 1, "{what}: {:?}", spec.args);
            let named = spec.args.windows(2).find(|w| w[0] == "--tools").map(|w| w[1].as_str());
            assert_eq!(named, tools, "{what}: {:?}", spec.args);
        }
    }

    #[tokio::test]
    async fn a_first_message_the_agent_cannot_take_leaves_no_chat_behind() {
        let (app, _) = app();
        let course = course(&app, Effort::Normal).await;
        let new = NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Guide,
            unit_ids: vec![],
            message: "Where do people go wrong here?".into(),
            excerpt: String::new(),
            effort: None,
        };
        let err = chat::create(&app, new, vec![]).await.expect_err("this omp never gets ready");
        assert_eq!(err.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        let cid = course.id.clone();
        let chats = app.db.call(move |c| crate::db::chats(c, &cid)).await.expect("chats");
        assert!(chats.is_empty(), "no empty chat in All chats: {chats:?}");
    }

    #[tokio::test]
    async fn an_empty_chat_changes_role_in_place_but_one_with_messages_cannot() {
        let (app, _) = app();
        let course = course(&app, Effort::Normal).await;
        let new = NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Guide,
            unit_ids: vec![],
            message: String::new(),
            excerpt: String::new(),
            effort: None,
        };
        let chat = chat::create(&app, new, vec![]).await.expect("chat");
        assert_eq!(chat.title, "Questions");
        let to = |role| contract::ChatPatch { role: Some(role), ..Default::default() };
        let builder = chat::patch(&app, chat.id.clone(), to(ChatRole::Builder)).await.expect("switched");
        assert_eq!(builder.role, ChatRole::Builder);
        assert_eq!(builder.title, "Building the map", "named for its new role");

        let id = chat.id.clone();
        app.db
            .call(move |c| {
                let m = contract::ChatMessage {
                    id: crate::app::new_id(),
                    chat_id: id,
                    author: contract::Author::Learner,
                    text: "Split the first unit".into(),
                    tool: None,
                    widget: None,
                    at: crate::app::now_ms(),
                    entry_id: String::new(),
                    lesson: None,
                    outline: None,
                    images: Vec::new(),
                };
                crate::db::insert_message(c, &m)
            })
            .await
            .expect("message");
        let err = chat::patch(&app, chat.id.clone(), to(ChatRole::Tutor)).await.expect_err("mid-conversation");
        assert_eq!(err.status, axum::http::StatusCode::CONFLICT);
        let id = chat.id.clone();
        let stored = app.db.call(move |c| crate::db::chat(c, &id)).await.expect("stored");
        assert_eq!(stored.chat.role, ChatRole::Builder, "unchanged");
    }
}
