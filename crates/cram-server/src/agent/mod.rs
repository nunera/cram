//! omp agents: the process registry, detection, chat sessions, host tools and workers.

pub mod chat;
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

use contract::{AgentInfo, Course, Effort, ProgressLine};
use serde_json::{Value, json};

use crate::app::AppRef;
use rpc::{Omp, Spawn};
use workers::Worker;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Agents {
    program: Option<PathBuf>,
    info: tokio::sync::OnceCell<AgentInfo>,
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
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join("omp")).find(|p| is_executable(p))
}

pub(crate) fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Agents {
    /// `program`: the omp executable, `None` when there is none (agents report unavailable).
    pub fn new(program: Option<PathBuf>) -> Agents {
        Agents {
            program,
            info: tokio::sync::OnceCell::new(),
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

    /// Detection runs once (the first caller waits for it); `running` is live.
    pub async fn info(&self, app: &AppRef) -> AgentInfo {
        let mut info = self.info.get_or_init(|| self.detect(app)).await.clone();
        info.running = self.running.load(Ordering::SeqCst);
        info
    }

    async fn detect(&self, app: &AppRef) -> AgentInfo {
        let unavailable = |error: String| AgentInfo {
            available: false,
            version: String::new(),
            models: Vec::new(),
            no_thinking: Vec::new(),
            running: 0,
            error,
        };
        let Some(program) = self.program.clone() else {
            return unavailable("omp is not on PATH. Install omp (or set OMP_BIN) to use the agents.".to_owned());
        };
        let spec = Spawn {
            program,
            args: base_args(&app.data, true).into_iter().chain(["--tools".to_owned(), "read".to_owned()]).collect(),
            cwd: app.data.clone(),
        };
        let (omp, _rx) = match Omp::spawn(spec, self.running()).await {
            Ok(x) => x,
            Err(e) => return unavailable(e),
        };
        let version = omp.ready.get("version").and_then(Value::as_str).unwrap_or_default().to_owned();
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
                                let id = m.get("id").and_then(Value::as_str)?;
                                let name = match m.get("provider").and_then(Value::as_str) {
                                    Some(p) => format!("{p}/{id}"),
                                    None => id.to_owned(),
                                };
                                Some((name, m.get("reasoning").and_then(Value::as_bool).unwrap_or(true)))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Err(e) => {
                return AgentInfo { version, ..unavailable(format!("omp started but could not list models: {e}")) };
            }
        };
        let no_thinking = listed.iter().filter(|(_, thinks)| !thinks).map(|(n, _)| n.clone()).collect();
        let models: Vec<String> = listed.into_iter().map(|(n, _)| n).collect();
        if models.is_empty() {
            return AgentInfo {
                version,
                ..unavailable(
                    "omp has no usable model. Run omp once in a terminal to sign in to a provider.".to_owned(),
                )
            };
        }
        AgentInfo { available: true, version, models, no_thinking, running: 0, error: String::new() }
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
        let program = self.program.clone().ok_or("omp is not on PATH.")?;
        let dir = app.course_dir(&course.id);
        let mut args = base_args(&dir, no_session);
        if !no_session {
            args.push("--session-dir".to_owned());
            args.push(app.chats_dir(&course.id).display().to_string());
        }
        args.push("--tools".to_owned());
        args.push(if no_session { "read" } else { "read,web_search" }.to_owned());
        args.push("--system-prompt".to_owned());
        args.push(prompt_file.display().to_string());
        if !course.settings.model.trim().is_empty() {
            args.push("--model".to_owned());
            args.push(course.settings.model.trim().to_owned());
        }
        args.push("--thinking".to_owned());
        args.push(effort.omp_level().to_owned());
        if let Some(file) = resume {
            args.push("--resume".to_owned());
            args.push(file.to_owned());
        }
        Ok(Spawn { program, args, cwd: dir })
    }

    /// The hearer's omp command line: no session, no built-in tools (it only reads the words it is sent and answers
    /// through its host tool), omp's default model, and little thinking so the chips come back while the learner is
    /// still on the first step.
    pub fn hearer_spec(&self, app: &AppRef, prompt_file: &Path) -> Result<Spawn, String> {
        let program = self.program.clone().ok_or("omp is not on PATH.")?;
        let mut args = base_args(&app.data, true);
        args.push("--no-tools".to_owned());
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

fn base_args(cwd: &Path, no_session: bool) -> Vec<String> {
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
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if no_session {
        args.push("--no-session".to_owned());
    }
    args.push("--cwd".to_owned());
    args.push(cwd.display().to_string());
    args
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;

    use contract::{ChatRole, Effort, NewChat, NewCourse};
    use tokio::sync::broadcast;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::prompts::Prompt;
    use crate::app::App;
    use crate::db::Db;
    use crate::share::Imports;
    use crate::share_client::ShareClient;

    /// An app whose "omp" writes its arguments to `args.txt` and exits before it is ready.
    fn app() -> (Arc<App>, PathBuf) {
        let data = std::env::temp_dir().join(format!("cram-thinking-{}", crate::app::new_id()));
        std::fs::create_dir_all(data.join("courses")).expect("data dir");
        let record = data.join("args.txt");
        let omp = data.join("omp");
        std::fs::write(&omp, format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", record.display())).expect("omp");
        std::fs::set_permissions(&omp, std::fs::Permissions::from_mode(0o755)).expect("chmod");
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
            effort: None,
        };
        let chat = chat::create(&app, new).await.expect("chat");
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
                assert!(Worker::spawn(&app, &id, Prompt::QuizWriter, "submit_questions", effort).await.is_err());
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
            effort,
        };
        let default = chat::create(&app, new(None)).await.expect("chat");
        assert_eq!(default.effort, Effort::ExtraHigh, "the course default");
        let max = chat::create(&app, new(Some(Effort::Max))).await.expect("chat");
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
}
