//! omp agents: the process registry, detection, chat sessions, host tools and workers.

pub mod chat;
pub mod lesson;
pub mod prompts;
pub mod rpc;
pub mod tools;
pub mod workers;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use contract::{AgentInfo, Course};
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

fn is_executable(p: &Path) -> bool {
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
        let models: Vec<String> = match models {
            Ok(data) => {
                let list = data.get("models").cloned().unwrap_or(data);
                list.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| {
                                let id = m.get("id").and_then(Value::as_str)?;
                                Some(match m.get("provider").and_then(Value::as_str) {
                                    Some(p) => format!("{p}/{id}"),
                                    None => id.to_owned(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Err(e) => {
                return AgentInfo { version, ..unavailable(format!("omp started but could not list models: {e}")) };
            }
        };
        if models.is_empty() {
            return AgentInfo {
                version,
                ..unavailable(
                    "omp has no usable model. Run omp once in a terminal to sign in to a provider.".to_owned(),
                )
            };
        }
        AgentInfo { available: true, version, models, running: 0, error: String::new() }
    }

    /// The omp command line for a chat (`no_session` false) or a worker.
    pub fn spawn_spec(
        &self,
        app: &AppRef,
        course: &Course,
        prompt_file: &Path,
        resume: Option<&str>,
        no_session: bool,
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
        if let Some(file) = resume {
            args.push("--resume".to_owned());
            args.push(file.to_owned());
        }
        Ok(Spawn { program, args, cwd: dir })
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
