//! Chats: one omp session each, driven by a live `omp --mode rpc` process while in use (at most `MAX_LIVE`; the
//! least recently used idle one is closed and resumes later with `--resume`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use contract::*;
use cram_core::learning::{ChatTeaching, JUST_TELL_ME, Learner};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::lesson::{self, Guard};
use super::prompts::{self, Prompt};
use super::rpc::{Frame, Omp, classify, text_of};
use super::tools::{self, Ctx, chat_tools};
use crate::app::{AppRef, clock, new_id, now_ms};
use crate::chat_images;
use crate::db::{self, ChatRow, enc};
use crate::error::{ApiErr, ApiResult};

const MAX_LIVE: usize = 3;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A chat with a running process.
pub struct Live {
    chat_id: String,
    course_id: String,
    /// The question types its tools were set up for (the course's setting when it started).
    question_types: QuestionTypes,
    omp: Arc<Omp>,
    /// The model takes pictures (its `input` lists `image`, or omp didn't say).
    sees_images: bool,
    /// The AI account it runs on ([`crate::agent::Agents::account`]).
    account: u32,
    st: Mutex<LiveState>,
    closing: AtomicBool,
    /// Closed for a new process that carries the chat on, whose status is now the chat's.
    replaced: AtomicBool,
    /// The older unit of the one surprise question this process may still ask (`habits::session`).
    surprise: Mutex<Option<Id>>,
}

/// What the agent is blocked on: a question widget or a lesson step waiting for the learner. A question's right
/// answer is kept with its message in the database, so it is graded whenever the answer comes.
enum Pending {
    Widget { call: String },
    Lesson { call: String },
}

impl Pending {
    fn call(&self) -> &str {
        match self {
            Pending::Widget { call } | Pending::Lesson { call } => call,
        }
    }
}

struct LiveState {
    status: ChatStatus,
    /// Prompts sent whose `prompt_result` has not arrived.
    outstanding: u32,
    last_used: Instant,
    /// omp messageId → the stored message id the deltas stream into.
    streams: HashMap<String, String>,
    /// Open `ask_learner` widgets and waiting `teach_step` lessons, by widget or lesson id.
    asks: HashMap<String, Pending>,
    /// Built-in tool calls in flight (call id → name, args), for their chat lines.
    tool_starts: HashMap<String, (String, Value)>,
    /// Learner messages and the exact text sent for them (to find their session entries).
    sent: Vec<(String, String)>,
    host_tasks: HashMap<String, AbortHandle>,
    /// Teach first: no new question right after "I don't know" until something was taught.
    guard: Guard,
}

impl Live {
    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.omp.close();
    }

    fn status(&self) -> ChatStatus {
        lock(&self.st).status
    }
}

// ───────────────────────────── status and messages ─────────────────────────────

async fn set_status(app: &AppRef, chat_id: &str, status: ChatStatus, error: &str) {
    if let Some(live) = lock(&app.agents.pool).get(chat_id) {
        lock(&live.st).status = status;
    }
    let (id, err) = (chat_id.to_owned(), error.to_owned());
    match app.db.call(move |c| db::set_chat_status(c, &id, status, &err, now_ms())).await {
        Ok(false) => {}
        Ok(true) => app.emit(Event::ChatStatus { chat_id: chat_id.to_owned(), status, error: error.to_owned() }),
        Err(e) => tracing::warn!("chat status: {e}"),
    }
}

/// A turn of chat `chat_id` ended well: when it is a Builder's, the map was just built, so its course is dated
/// (`CourseGraph::map_built_at`) and the Sources page can say what was added since.
pub(crate) async fn map_built(app: &AppRef, chat_id: &str) {
    let id = chat_id.to_owned();
    match app.db.call(move |c| db::set_map_built(c, &id, now_ms())).await {
        Ok(Some(course_id)) => app.emit(Event::GraphChanged { course_id }),
        Ok(None) => {}
        Err(e) => tracing::warn!("dating the map: {e}"),
    }
}

async fn store(app: &AppRef, m: ChatMessage) -> ApiResult<ChatMessage> {
    let copy = m.clone();
    app.db.call(move |c| db::insert_message(c, &copy)).await?;
    app.emit(Event::ChatMessage { message: m.clone() });
    Ok(m)
}

fn message(chat_id: &str, author: Author, text: String) -> ChatMessage {
    ChatMessage {
        id: new_id(),
        chat_id: chat_id.to_owned(),
        author,
        text,
        tool: None,
        widget: None,
        at: now_ms(),
        entry_id: String::new(),
        lesson: None,
        outline: None,
        images: Vec::new(),
    }
}

async fn tool_line(app: &AppRef, chat_id: &str, name: &str, summary: String, ok: bool, text: String) {
    let mut m = message(chat_id, Author::System, text);
    m.tool = Some(ToolNote { name: name.to_owned(), summary, ok });
    if let Err(e) = store(app, m).await {
        tracing::warn!("tool line: {e}");
    }
}

// ───────────────────────────── processes ─────────────────────────────

/// The chat's live process, when it can take the next turn. One on an account that is no longer the one in use is
/// closed instead, unless a turn still runs in it.
fn live_now(app: &AppRef, chat_id: &str) -> Option<Arc<Live>> {
    let mut pool = lock(&app.agents.pool);
    let live = Arc::clone(pool.get(chat_id)?);
    {
        let mut st = lock(&live.st);
        if live.account == app.agents.account() || st.outstanding > 0 {
            st.last_used = Instant::now();
            drop(st);
            return Some(live);
        }
    }
    pool.remove(chat_id);
    live.replaced.store(true, Ordering::SeqCst);
    live.close();
    None
}

/// The chat's live process, spawning (or resuming) one if needed.
/// `announce`: report the new process as Ready (callers about to prompt keep their Working status instead).
async fn ensure_live(app: &AppRef, chat_id: &str, announce: bool) -> ApiResult<Arc<Live>> {
    if let Some(live) = live_now(app, chat_id) {
        return Ok(live);
    }
    let _guard = app.agents.spawn_lock.lock().await;
    if let Some(live) = live_now(app, chat_id) {
        return Ok(live);
    }
    let account = app.agents.account();
    let info = app.agents.info(app).await;
    if !info.available {
        return Err(ApiErr::unavailable(format!("The agent is unavailable: {}", info.error)));
    }
    let victim = {
        let pool = lock(&app.agents.pool);
        if pool.len() < MAX_LIVE {
            None
        } else {
            let idle = pool
                .values()
                .filter(|l| matches!(l.status(), ChatStatus::Ready | ChatStatus::Error | ChatStatus::Idle))
                .min_by_key(|l| lock(&l.st).last_used)
                .cloned();
            Some(idle.ok_or_else(|| {
                ApiErr::conflict("Three agents are busy right now. Stop one, or wait for one to finish.")
            })?)
        }
    };
    if let Some(v) = victim {
        lock(&app.agents.pool).remove(&v.chat_id);
        v.close();
    }

    let id = chat_id.to_owned();
    let (row, course, units, sources, profile, start, voice) = app
        .db
        .call(move |c| {
            let row = db::chat(c, &id)?;
            let course = db::course(c, &row.chat.course_id)?;
            let units = db::units(c, &course.id)?;
            let sources = db::agent_sources(c, &course.id)?;
            let profile = db::learning(c)?;
            let start = crate::habits::session(c, &row, &course, &units, profile.as_ref())?;
            let voice = db::course_voice(c, &course.id)?;
            Ok((row, course, units, sources, profile, start, voice))
        })
        .await?;
    let mut system = system_prompt(&row, &course, &units, &sources, profile.as_ref()) + &start.block;
    // tutor and guide chats follow the book's voice card when its Tutor switch is on
    system.push_str(&crate::voice::system(Prompt::Chat(row.chat.role), voice.as_ref()));
    let dir = app.prompts_dir(&course.id);
    tokio::fs::create_dir_all(&dir).await?;
    tokio::fs::create_dir_all(app.chats_dir(&course.id)).await?;
    let file = dir.join(format!("{}.md", row.chat.id));
    tokio::fs::write(&file, system).await?;
    let resume = (!row.session_file.is_empty() && std::path::Path::new(&row.session_file).exists())
        .then_some(row.session_file.as_str());
    let started = async {
        let spec = app.agents.spawn_spec(app, &course, &file, resume, false, row.chat.effort)?;
        let (omp, rx) = Omp::spawn(spec, app.agents.running()).await?;
        app.agents.track(&omp);
        let tools = chat_tools(row.chat.role, &course.settings);
        omp.request("set_host_tools", tools, COMMAND_TIMEOUT).await?;
        let state = omp.request("get_state", json!({}), COMMAND_TIMEOUT).await?;
        Ok::<_, String>((omp, rx, state))
    }
    .await;
    let (omp, rx, state) = match started {
        Ok(x) => x,
        Err(e) => {
            set_status(app, chat_id, ChatStatus::Error, &e).await;
            return Err(ApiErr::unavailable(e));
        }
    };
    if let Some(file) = state.get("sessionFile").and_then(Value::as_str) {
        let (id, file) = (chat_id.to_owned(), file.to_owned());
        app.db.call(move |c| db::set_session_file(c, &id, &file)).await?;
    }
    let live = Arc::new(Live {
        chat_id: chat_id.to_owned(),
        course_id: course.id.clone(),
        question_types: course.settings.question_types,
        omp,
        sees_images: sees_images(&state),
        account,
        st: Mutex::new(LiveState {
            status: ChatStatus::Ready,
            outstanding: 0,
            last_used: Instant::now(),
            streams: HashMap::new(),
            asks: HashMap::new(),
            tool_starts: HashMap::new(),
            sent: Vec::new(),
            host_tasks: HashMap::new(),
            guard: Guard::default(),
        }),
        closing: AtomicBool::new(false),
        replaced: AtomicBool::new(false),
        surprise: Mutex::new(start.surprise),
    });
    lock(&app.agents.pool).insert(chat_id.to_owned(), Arc::clone(&live));
    tokio::spawn(drive(Arc::clone(app), Arc::clone(&live), rx));
    if announce {
        set_status(app, chat_id, ChatStatus::Ready, "").await;
    }
    Ok(live)
}

/// Whether the session's model takes pictures: `get_state`'s model lists its `input` kinds; without that list, yes.
fn sees_images(state: &Value) -> bool {
    state
        .pointer("/model/input")
        .and_then(Value::as_array)
        .is_none_or(|kinds| kinds.iter().any(|k| k.as_str() == Some("image")))
}

/// A chat's system prompt: its role's, and for the teaching roles (Tutor, Guide) how this learner learns, the chat's
/// own style and strictness over the learner's profile.
pub(crate) fn system_prompt(
    row: &ChatRow,
    course: &Course,
    units: &[Unit],
    sources: &[Source],
    profile: Option<&LearningProfile>,
) -> String {
    let chat_units: Vec<&Unit> = row.chat.unit_ids.iter().filter_map(|u| units.iter().find(|x| &x.id == u)).collect();
    let chat = ChatTeaching { style: row.chat.style, strictness: row.chat.strictness };
    let learner = Learner { profile, chat: Some(chat) };
    let teaches = matches!(row.chat.role, ChatRole::Tutor | ChatRole::Guide);
    prompts::render(Prompt::Chat(row.chat.role), course, &chat_units, sources, teaches.then_some(&learner), clock())
}

/// Sends a prompt (a follow-up while the agent is working). `message_id`: the stored learner message it carries.
/// `teach_first`: the learner said they don't know; the next question waits until something is taught. `images`:
/// omp `ImageContent`s sent with it (`crate::chat_images`).
async fn deliver(
    app: &AppRef,
    live: &Arc<Live>,
    text: String,
    message_id: Option<String>,
    teach_first: bool,
    images: Vec<Value>,
) {
    let follow = {
        let mut st = lock(&live.st);
        st.outstanding += 1;
        st.last_used = Instant::now();
        if let Some(id) = message_id {
            st.sent.push((id, text.clone()));
        }
        if teach_first {
            st.guard.owe();
        }
        // Another prompt is in flight: this one waits as a follow-up.
        st.outstanding > 1
    };
    set_status(app, &live.chat_id, ChatStatus::Working, "").await;
    if !images.is_empty() && !live.sees_images {
        let line = "This model can’t see pictures, so the agent may get only your words. They stay saved here.";
        tool_line(app, &live.chat_id, "pictures", line.into(), true, String::new()).await;
    }
    let mut fields = json!({ "message": text });
    if follow {
        fields["streamingBehavior"] = json!("followUp");
    }
    if !images.is_empty() {
        fields["images"] = Value::Array(images);
    }
    let result = live.omp.request("prompt", fields, COMMAND_TIMEOUT).await;
    let done_locally = match &result {
        Ok(data) => data.get("agentInvoked").and_then(Value::as_bool) == Some(false),
        Err(_) => true,
    };
    if done_locally {
        let idle = {
            let mut st = lock(&live.st);
            st.outstanding = st.outstanding.saturating_sub(1);
            st.outstanding == 0
        };
        match result {
            Err(e) => set_status(app, &live.chat_id, ChatStatus::Error, &e).await,
            Ok(_) if idle => set_status(app, &live.chat_id, ChatStatus::Ready, "").await,
            Ok(_) => {}
        }
    }
}

/// Spawns (if needed) and prompts in the background; failures become the chat's Error status.
fn deliver_later(app: &AppRef, chat_id: &str, text: String, message_id: Option<String>, teach_first: bool) {
    deliver_later_with(app, chat_id, text, message_id, teach_first, Vec::new());
}

/// [`deliver_later`] with pictures. While a question or lesson step is open the text answers it, and the pictures
/// follow in a prompt of their own (a tool's answer carries only words).
fn deliver_later_with(
    app: &AppRef,
    chat_id: &str,
    text: String,
    message_id: Option<String>,
    teach_first: bool,
    images: Vec<Value>,
) {
    let app = Arc::clone(app);
    let chat_id = chat_id.to_owned();
    tokio::spawn(async move {
        match ensure_live(&app, &chat_id, false).await {
            Ok(live) => {
                if !lock(&live.st).asks.is_empty() {
                    answer_asks(&app, &live, &text, None).await;
                    if !images.is_empty() {
                        let with = "The picture I sent with my answer.".to_owned();
                        deliver(&app, &live, with, None, false, images).await;
                    }
                } else {
                    deliver(&app, &live, text, message_id, teach_first, images).await;
                }
            }
            Err(e) => set_status(&app, &chat_id, ChatStatus::Error, &e.message).await,
        }
    });
}

/// The learner typed in the chat while a widget or lesson step was open: that text answers it. `next` (CRAM's
/// instruction, e.g. after "Just tell me") replaces what the tutor is told to do next, and teaching comes first.
async fn answer_asks(app: &AppRef, live: &Arc<Live>, text: &str, next: Option<&str>) {
    let open: Vec<(String, Pending)> = lock(&live.st).asks.drain().collect();
    for (id, pending) in open {
        let (result, call, owe) = match &pending {
            Pending::Widget { call } => {
                let reply = WidgetReply {
                    answer: text.to_owned(),
                    confidence: None,
                    sure: None,
                    thinking: String::new(),
                    stuck: None,
                    correct: None,
                };
                let (key, r) = (id.clone(), reply.clone());
                let updated = app.db.call(move |c| store_reply(c, &key, r)).await;
                let correct = match updated {
                    Ok((m, correct)) => {
                        app.emit(Event::ChatMessage { message: m });
                        correct
                    }
                    Err(_) => None,
                };
                let owe = lesson::needs_teaching(&reply, correct);
                (lesson::widget_result(&reply, correct), call, owe)
            }
            Pending::Lesson { call } => {
                let response = LessonResponse { choice: None, text: text.to_owned() };
                let owe = lesson::wants_teaching(&response);
                let key = id.clone();
                let r = response.clone();
                let updated = app
                    .db
                    .call(move |c| {
                        let mut m = db::message_by_lesson(c, &key)?;
                        if let Some(l) = m.lesson.as_mut() {
                            l.response = Some(r);
                        }
                        db::update_message(c, &m)?;
                        Ok(m)
                    })
                    .await;
                if let Ok(m) = updated {
                    app.emit(Event::ChatMessage { message: m });
                }
                (lesson::lesson_result(&response), call, owe)
            }
        };
        let mut result = result;
        let owe = owe || next.is_some();
        if let Some(n) = next {
            result["next"] = json!(n);
        }
        if owe {
            lock(&live.st).guard.owe();
        }
        live.omp.tool_result(call, &result.to_string(), false);
    }
    set_status(app, &live.chat_id, ChatStatus::Working, "").await;
}

/// Reads one process's frames until it exits.
async fn drive(app: AppRef, live: Arc<Live>, mut rx: mpsc::UnboundedReceiver<Value>) {
    while let Some(v) = rx.recv().await {
        match classify(&v) {
            Frame::TextDelta { message_id, delta } => {
                let id = {
                    let mut st = lock(&live.st);
                    st.guard.text(&delta);
                    st.streams.entry(message_id).or_insert_with(new_id).clone()
                };
                app.emit(Event::ChatDelta { chat_id: live.chat_id.clone(), message_id: id, delta });
            }
            Frame::AssistantEnd { message_id, text, error } => {
                let id = lock(&live.st).streams.remove(&message_id).unwrap_or_else(new_id);
                if !text.trim().is_empty() {
                    let mut m = message(&live.chat_id, Author::Agent, text);
                    m.id = id;
                    if let Err(e) = store(&app, m).await {
                        tracing::warn!("assistant message: {e}");
                    }
                }
                if let Some(e) = error {
                    tool_line(&app, &live.chat_id, "error", e, false, String::new()).await;
                }
            }
            Frame::ToolCall { id, tool, arguments } => {
                let task = tokio::spawn(host_tool(Arc::clone(&app), Arc::clone(&live), id.clone(), tool, arguments));
                lock(&live.st).host_tasks.insert(id, task.abort_handle());
            }
            Frame::ToolCancel { target } => {
                let asking = {
                    let mut st = lock(&live.st);
                    if let Some(t) = st.host_tasks.remove(&target) {
                        t.abort();
                    }
                    st.asks.retain(|_, p| p.call() != target);
                    st.status == ChatStatus::Asking && st.asks.is_empty()
                };
                if asking {
                    set_status(&app, &live.chat_id, ChatStatus::Working, "").await;
                }
            }
            Frame::ToolStart { call_id, name, args } => {
                // host tools say what they did themselves; this line is for omp's built-in ones
                if !tools::GUIDE_TOOLS.contains(&name.as_str()) && !tools::TUTOR_TOOLS.contains(&name.as_str()) {
                    lock(&live.st).tool_starts.insert(call_id, (name, args));
                }
            }
            Frame::ToolEnd { call_id, is_error, .. } => {
                let start = lock(&live.st).tool_starts.remove(&call_id);
                if let Some((name, args)) = start {
                    tool_line(&app, &live.chat_id, &name, builtin_summary(&name, &args), !is_error, String::new())
                        .await;
                }
            }
            Frame::PromptResult { status, error, .. } => {
                let idle = {
                    let mut st = lock(&live.st);
                    st.outstanding = st.outstanding.saturating_sub(1);
                    st.outstanding == 0
                };
                if status == "error" {
                    let e = error.unwrap_or_else(|| "The model returned an error.".to_owned());
                    set_status(&app, &live.chat_id, ChatStatus::Error, &e).await;
                } else if idle && live.status() != ChatStatus::Asking {
                    set_status(&app, &live.chat_id, ChatStatus::Ready, "").await;
                }
                if idle {
                    map_entries(&app, &live).await;
                    if status != "error" {
                        // A Builder turn may have made the map: date it, and write its priming questions ahead of
                        // Start.
                        map_built(&app, &live.chat_id).await;
                        crate::priming::after_builder_turn(&app, &live.chat_id);
                    }
                }
            }
            Frame::SessionSettled => {
                let settle = {
                    let st = lock(&live.st);
                    st.outstanding == 0 && st.status == ChatStatus::Working
                };
                if settle {
                    set_status(&app, &live.chat_id, ChatStatus::Ready, "").await;
                }
            }
            Frame::Response { success: false, error, .. } => {
                tracing::warn!("omp ({}): {}", live.chat_id, error.unwrap_or_default());
            }
            _ => {}
        }
    }
    // The process is gone.
    for (_, t) in lock(&live.st).host_tasks.drain() {
        t.abort();
    }
    if live.replaced.load(Ordering::SeqCst) {
        return;
    }
    let ours = {
        let mut pool = lock(&app.agents.pool);
        match pool.get(&live.chat_id) {
            Some(l) if Arc::ptr_eq(l, &live) => {
                pool.remove(&live.chat_id);
                true
            }
            _ => false,
        }
    };
    let was = live.status();
    if live.closing.load(Ordering::SeqCst) || !matches!(was, ChatStatus::Working | ChatStatus::Asking) {
        if ours || live.closing.load(Ordering::SeqCst) {
            set_status(&app, &live.chat_id, ChatStatus::Idle, "").await;
        }
    } else {
        let tail = live.omp.stderr_tail();
        let error = format!("The agent stopped unexpectedly. {tail}");
        set_status(&app, &live.chat_id, ChatStatus::Error, error.trim()).await;
    }
}

fn builtin_summary(name: &str, args: &Value) -> String {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    match name {
        "read" => {
            let path = s("path");
            let short = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            format!("Read {}", if short.is_empty() { "a file".to_owned() } else { short })
        }
        "web_search" => format!("Searched the web for “{}”", s("query")),
        other => format!("Used {other}"),
    }
}

async fn host_tool(app: AppRef, live: Arc<Live>, call_id: String, tool: String, arguments: Value) {
    // a figure that would not draw goes back to the agent to fix, before anything is shown or stored
    if let Err(e) = cram_core::figure::check_args(&arguments) {
        tracing::info!("chat {}: {tool} sent a figure that does not draw: {e}", live.chat_id);
        live.omp.tool_result(&call_id, &tools::figure_error(&tool, &e), true);
        lock(&live.st).host_tasks.remove(&call_id);
        return;
    }
    match tool.as_str() {
        "ask_learner" => ask(&app, &live, &call_id, arguments).await,
        "new_question" => bank_question(&app, &live, &call_id, arguments).await,
        "teach_step" => teach(&app, &live, &call_id, arguments).await,
        "set_outline" => set_outline(&app, &live, &call_id, arguments).await,
        _ => {
            let ctx = Ctx { app: Arc::clone(&app), course_id: live.course_id.clone() };
            let out = if tool == "attach_unit" {
                tools::attach_unit(&ctx, &live.chat_id, arguments).await
            } else {
                tools::run(&ctx, &tool, arguments).await
            };
            tool_line(&app, &live.chat_id, &tool, out.summary, out.ok, out.link).await;
            live.omp.tool_result(&call_id, &out.text, !out.ok);
        }
    }
    lock(&live.st).host_tasks.remove(&call_id);
}

async fn ask(app: &AppRef, live: &Arc<Live>, call_id: &str, v: Value) {
    let surprise = v.get("surprise").and_then(Value::as_bool) == Some(true);
    let a = match lesson::ask(v, live.question_types) {
        Ok(a) => a,
        Err(e) => return live.omp.tool_result(call_id, &e, true),
    };
    let refused = lock(&live.st).guard.ask();
    if let Err(e) = refused {
        tracing::info!("chat {}: held a question back until something is taught", live.chat_id);
        return live.omp.tool_result(call_id, e, true);
    }
    let widget = Widget {
        id: new_id(),
        kind: a.kind,
        prompt: a.prompt,
        choices: a.choices,
        answer: None,
        explanation: None,
        ask_confidence: a.ask_confidence,
        ask_thinking: a.ask_thinking,
        reply: None,
        flagged: false,
    };
    let mut m = message(&live.chat_id, Author::Agent, String::new());
    m.widget = Some(widget.clone());
    if let Err(e) = store(app, m).await {
        return live.omp.tool_result(call_id, &format!("Could not show the question: {e}"), true);
    }
    let (id, key, why) = (widget.id.clone(), a.answer, a.explanation);
    if let Err(e) = app.db.call(move |c| db::set_widget_key(c, &id, &key, &why)).await {
        tracing::warn!("chat {}: the question's answer key was not kept: {e}", live.chat_id);
    }
    // The chat's one surprise review: its answer counts on the older unit.
    if let Some(unit_id) = surprise.then(|| lock(&live.surprise).take()).flatten() {
        let (wid, cid) = (widget.id.clone(), live.chat_id.clone());
        if let Err(e) = app.db.call(move |c| crate::habits::begin_surprise(c, &wid, &cid, &unit_id)).await {
            tracing::warn!("chat {}: the surprise review was not kept: {e}", live.chat_id);
        }
    }
    lock(&live.st).asks.insert(widget.id, Pending::Widget { call: call_id.to_owned() });
    set_status(app, &live.chat_id, ChatStatus::Asking, "").await;
}

/// `new_question`: a checked question from the levels bank (`levels::bank`), asked as a card and waited on like an
/// `ask_learner` one. Held back, like `ask_learner`, while the learner is owed teaching.
async fn bank_question(app: &AppRef, live: &Arc<Live>, call_id: &str, v: Value) {
    if let Err(e) = lock(&live.st).guard.ask() {
        return live.omp.tool_result(call_id, e, true);
    }
    match crate::levels::bank::tutor_question(app, &live.chat_id, &live.course_id, v).await {
        Ok(widget_id) => {
            lock(&live.st).asks.insert(widget_id, Pending::Widget { call: call_id.to_owned() });
            set_status(app, &live.chat_id, ChatStatus::Asking, "").await;
        }
        Err(e) => live.omp.tool_result(call_id, &e, true),
    }
}

/// `teach_step`: shows a lesson card; with `checkIn` it waits for the learner's response like a question.
async fn teach(app: &AppRef, live: &Arc<Live>, call_id: &str, v: Value) {
    let step = match lesson::step(new_id(), v) {
        Ok(s) => s,
        Err(e) => return live.omp.tool_result(call_id, &e, true),
    };
    let (id, outline_step, awaits) = (step.id.clone(), step.outline_step, step.awaits);
    // Waiting before it shows: a fast click must find the call.
    if awaits {
        lock(&live.st).asks.insert(id.clone(), Pending::Lesson { call: call_id.to_owned() });
    }
    let mut m = message(&live.chat_id, Author::Agent, String::new());
    m.lesson = Some(Box::new(step));
    if let Err(e) = store(app, m).await {
        lock(&live.st).asks.remove(&id);
        return live.omp.tool_result(call_id, &format!("Could not show the lesson step: {e}"), true);
    }
    lock(&live.st).guard.taught();
    if let Some(at) = outline_step {
        let chat_id = live.chat_id.clone();
        let moved = app
            .db
            .call(move |c| {
                let Some(mut m) = db::outline_message(c, &chat_id)? else { return Ok(None) };
                let Some(o) = m.outline.as_mut() else { return Ok(None) };
                let at = at.min(u16::try_from(o.steps.len()).unwrap_or(u16::MAX));
                if o.current == at {
                    return Ok(None);
                }
                o.current = at;
                db::update_message(c, &m)?;
                Ok(Some(m))
            })
            .await;
        match moved {
            Ok(Some(m)) => app.emit(Event::ChatMessage { message: m }),
            Ok(None) => {}
            Err(e) => tracing::warn!("moving the outline marker: {e}"),
        }
    }
    if awaits {
        // Unless the learner already answered while the outline moved.
        if lock(&live.st).asks.contains_key(&id) {
            set_status(app, &live.chat_id, ChatStatus::Asking, "").await;
        }
    } else {
        live.omp.tool_result(call_id, &json!({ "shown": true }).to_string(), false);
    }
}

/// `set_outline`: the chat's one lesson plan, created or replaced in place.
async fn set_outline(app: &AppRef, live: &Arc<Live>, call_id: &str, v: Value) {
    let outline = match lesson::outline(v) {
        Ok(o) => o,
        Err(e) => return live.omp.tool_result(call_id, &e, true),
    };
    let steps = outline.steps.len();
    let chat_id = live.chat_id.clone();
    let saved = app
        .db
        .call(move |c| {
            let m = match db::outline_message(c, &chat_id)? {
                Some(mut m) => {
                    m.outline = Some(outline);
                    db::update_message(c, &m)?;
                    m
                }
                None => {
                    let mut m = message(&chat_id, Author::Agent, String::new());
                    m.outline = Some(outline);
                    db::insert_message(c, &m)?;
                    m
                }
            };
            Ok(m)
        })
        .await;
    match saved {
        Ok(m) => {
            app.emit(Event::ChatMessage { message: m });
            let note = "Shown pinned at the top of the chat. Pass outlineStep to teach_step to move the marker.";
            live.omp.tool_result(call_id, &json!({ "steps": steps, "note": note }).to_string(), false);
        }
        Err(e) => live.omp.tool_result(call_id, &format!("Could not show the outline: {e}"), true),
    }
}

/// After a turn: link stored learner/agent messages to their omp session entries (for branching).
async fn map_entries(app: &AppRef, live: &Arc<Live>) {
    let Ok(data) = live.omp.request("get_entries", json!({}), COMMAND_TIMEOUT).await else { return };
    let entries: Vec<(String, String, String)> = data
        .get("entries")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|e| e.get("type").and_then(Value::as_str) == Some("message"))
                .filter_map(|e| {
                    let id = e.get("id").and_then(Value::as_str)?.to_owned();
                    let m = e.get("message")?;
                    let role = m.get("role").and_then(Value::as_str)?.to_owned();
                    Some((id, role, text_of(m).trim().to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    let sent: HashMap<String, String> = lock(&live.st).sent.iter().cloned().collect();
    let chat_id = live.chat_id.clone();
    let result = app
        .db
        .call(move |c| {
            let messages = db::messages(c, &chat_id)?;
            let used: std::collections::HashSet<&str> =
                messages.iter().map(|m| m.entry_id.as_str()).filter(|e| !e.is_empty()).collect();
            let mut cursor = 0;
            let mut changed = Vec::new();
            for m in messages.iter().filter(|m| m.entry_id.is_empty() && !m.text.trim().is_empty()) {
                let role = match m.author {
                    Author::Learner => "user",
                    Author::Agent => "assistant",
                    Author::System => continue,
                };
                let want = sent.get(&m.id).map(|s| s.trim()).unwrap_or(m.text.trim());
                if let Some(i) = entries[cursor..]
                    .iter()
                    .position(|(id, r, t)| r == role && t == want && !used.contains(id.as_str()))
                {
                    let (id, _, _) = &entries[cursor + i];
                    db::set_entry_id(c, &m.id, id)?;
                    let mut m = m.clone();
                    m.entry_id = id.clone();
                    changed.push(m);
                    cursor += i + 1;
                }
            }
            Ok(changed)
        })
        .await;
    match result {
        Ok(changed) => {
            for m in changed {
                app.emit(Event::ChatMessage { message: m });
            }
        }
        Err(e) => tracing::warn!("mapping entries: {e}"),
    }
}

// ───────────────────────────── the API ─────────────────────────────

fn unit_titles(units: &[Unit], ids: &[Id]) -> Vec<String> {
    ids.iter().filter_map(|id| units.iter().find(|u| &u.id == id)).map(|u| u.title.clone()).collect()
}

/// Units were renamed (`before` → `after`): the course's chats still named for their units take the new names.
pub(crate) fn follow_unit_titles(
    c: &rusqlite::Connection,
    course_id: &str,
    before: &[Unit],
    after: &[Unit],
) -> ApiResult<()> {
    for mut row in db::chats(c, course_id)? {
        let ids = &row.chat.unit_ids;
        if ids.is_empty() {
            continue;
        }
        let was = chat_title(row.chat.role, &unit_titles(before, ids), "");
        let now = chat_title(row.chat.role, &unit_titles(after, ids), "");
        if row.chat.title == was && was != now {
            row.chat.title = now;
            db::update_chat(c, &row.chat)?;
        }
    }
    Ok(())
}

/// The text on one line, cut to `max` characters with an ellipsis.
pub(crate) fn clip(text: &str, max: usize) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= max { t } else { format!("{}…", t.chars().take(max).collect::<String>().trim_end()) }
}

/// A prompt carrying a conversation's transcript, then the message: for a shared chat (it has no omp session of its
/// own, `shared`) or a branch taken while the parent waits on the learner (its session can't be forked mid-turn).
fn with_transcript(history: &[ChatMessage], text: &str, shared: bool) -> String {
    let mut out = String::from(if shared {
        "This conversation was shared with the course by another learner and has no session here. \
         Its transcript so far, for context:\n\n<transcript>\n"
    } else {
        "The conversation so far, for context:\n\n<transcript>\n"
    });
    for m in history {
        let who = match m.author {
            Author::Learner => "Learner",
            Author::Agent => "Agent",
            Author::System => "Note",
        };
        let body = match (&m.tool, &m.widget, &m.lesson, &m.outline) {
            (Some(t), ..) => t.summary.clone(),
            (None, Some(w), ..) => {
                let reply = match &w.reply {
                    None => "(no answer)".to_owned(),
                    Some(r) if r.stuck.is_some() => format!("I'm stuck ({})", db::enc(&r.stuck)),
                    Some(r) => r.answer.clone(),
                };
                format!("{}\nQuestion for the learner: {}\nTheir answer: {reply}", m.text, w.prompt)
            }
            (None, None, Some(l), _) => cram_core::lesson::step_markdown(l),
            (None, None, None, Some(o)) => cram_core::lesson::outline_markdown(o),
            (None, None, None, None) => m.text.clone(),
        };
        let body = match m.images.len() {
            0 => body,
            1 => format!("{body}\n[1 picture]"),
            n => format!("{body}\n[{n} pictures]"),
        };
        if !body.trim().is_empty() {
            out.push_str(&format!("{who}: {}\n\n", body.trim()));
        }
    }
    out.push_str("</transcript>\n\nContinue from here with me. My message:\n\n");
    out.push_str(text);
    out
}

/// The pictures in a transcript sent with [`with_transcript`], as omp `ImageContent`s: the newest
/// [`chat_images::MAX_IMAGES`], oldest first.
async fn transcript_pictures(app: &AppRef, course_id: &str, history: &[ChatMessage]) -> Vec<Value> {
    let mut newest: Vec<ChatImage> =
        history.iter().rev().flat_map(|m| m.images.iter().rev()).take(chat_images::MAX_IMAGES).cloned().collect();
    newest.reverse();
    chat_images::load_for_omp(&app.chat_images_dir(course_id), &newest).await
}

async fn insert_chat(app: &AppRef, row: ChatRow) -> ApiResult<Chat> {
    let copy = row.clone();
    app.db.call(move |c| db::insert_chat(c, &copy)).await?;
    app.emit(Event::ChatCreated { chat: row.chat.clone() });
    app.emit(Event::GraphChanged { course_id: row.chat.course_id.clone() });
    Ok(row.chat)
}

pub(crate) fn new_row(course_id: &str, title: String, role: ChatRole, unit_ids: Vec<Id>, effort: Effort) -> ChatRow {
    let now = now_ms();
    ChatRow {
        chat: Chat {
            id: new_id(),
            course_id: course_id.to_owned(),
            title,
            role,
            unit_ids,
            parent_id: None,
            excerpt: String::new(),
            branch_message_id: None,
            effort,
            style: None,
            strictness: None,
            status: ChatStatus::Idle,
            error: String::new(),
            created_at: now,
            updated_at: now,
        },
        session_file: String::new(),
        origin_key: None,
    }
}

async fn require_agent(app: &AppRef) -> ApiResult<()> {
    let info = app.agents.info(app).await;
    if info.available { Ok(()) } else { Err(ApiErr::unavailable(format!("The agent is unavailable: {}", info.error))) }
}

/// `pictures` go with the first message, which may be pictures alone.
pub async fn create(app: &AppRef, input: NewChat, pictures: Vec<chat_images::Picture>) -> ApiResult<Chat> {
    let cid = input.course_id.clone();
    let (course, units, quizzes) =
        app.db.call(move |c| Ok((db::course(c, &cid)?, db::units(c, &cid)?, db::quizzes(c, &cid)?))).await?;
    for u in &input.unit_ids {
        if !units.iter().any(|x| &x.id == u) {
            return Err(ApiErr::not_found("Unit"));
        }
    }
    // a first message the agent can't take leaves no empty chat behind (the dock keeps it in the new chat's box)
    let asked = !input.message.trim().is_empty() || !pictures.is_empty();
    if asked {
        require_agent(app).await?;
    }
    let title = if input.excerpt.trim().is_empty() || input.message.trim().is_empty() {
        chat_title(input.role, &unit_titles(&units, &input.unit_ids), &input.message)
    } else {
        // about a passage of the unit's notes, so the question tells it from the unit's other chats
        clip(&input.message, 48)
    };
    let effort = input.effort.unwrap_or(course.settings.effort);
    let mut row = new_row(&input.course_id, title, input.role, input.unit_ids.clone(), effort);
    row.chat.excerpt = input.excerpt;
    let chat = insert_chat(app, row).await?;
    if input.role == ChatRole::Tutor {
        for u in &input.unit_ids {
            app.start_unit(u.clone()).await?;
        }
    }
    if asked {
        send(app, &chat.id, input.message, pictures).await?;
    } else if input.role == ChatRole::Tutor && app.agents.info(app).await.available {
        set_status(app, &chat.id, ChatStatus::Working, "").await;
        deliver_later(app, &chat.id, tutor_opener(&quizzes, &input.unit_ids), None, false);
    }
    Ok(chat)
}

/// "Checkpoint: The chain rule (63%, not passed)".
fn quiz_line(q: &Quiz) -> String {
    let score = q.score.map(|s| format!("{}%", (s * 100.0).round())).unwrap_or_else(|| "not scored".to_owned());
    let passed = match q.passed {
        Some(true) => ", passed",
        Some(false) => ", not passed",
        None => "",
    };
    format!("“{}” ({score}{passed})", q.title)
}

/// The title of a Tutor chat without a unit, until it knows one (`attach_unit` then names the chat after it).
pub const OPEN_TUTOR_TITLE: &str = "Tutor";

/// A new chat's title: a Tutor's from its units, else from the topic typed as its first message, else "Tutor"; a
/// Guide's from the question or its units.
pub(crate) fn chat_title(role: ChatRole, units: &[String], message: &str) -> String {
    match role {
        ChatRole::Builder => "Building the map".to_owned(),
        ChatRole::Tutor if !units.is_empty() => format!("Learning {}", units.join(", ")),
        ChatRole::Tutor if !message.trim().is_empty() => format!("Learning {}", clip(message, 48)),
        ChatRole::Tutor => OPEN_TUTOR_TITLE.to_owned(),
        ChatRole::Guide if !message.trim().is_empty() => clip(message, 48),
        ChatRole::Guide if !units.is_empty() => format!("About {}", units.join(", ")),
        ChatRole::Guide => "Questions".to_owned(),
    }
}

/// A branch's title: the words of its passage, without figures and formulas (a plain symbol like `$y$` is a word), or
/// after its parent when there are none.
fn branch_title(passage: &str, parent: &str) -> String {
    let outside = |s: &str, mark: &str| s.split(mark).step_by(2).collect::<Vec<_>>().join(" ");
    let prose = outside(&outside(passage, "```"), "$$");
    let words: String =
        prose.split('$').enumerate().filter(|(i, s)| i % 2 == 0 || !s.contains('\\')).map(|(_, s)| s).collect();
    if words.trim().is_empty() { format!("Branch of {parent}") } else { format!("“{}”", clip(&words, 40)) }
}

/// A new Tutor chat's first prompt: begin the unit, from the latest finished quiz on it when there is one. Without a
/// unit, the learner hasn't said what to learn yet: the tutor asks.
fn tutor_opener(quizzes: &[Quiz], unit_ids: &[Id]) -> String {
    if unit_ids.is_empty() {
        return "Teach me something in this course. Ask me what I want to learn, and suggest two or three things \
                worth my time now."
            .to_owned();
    }
    let begin = "Let's begin this unit.";
    let Some(q) = unit_ids.iter().find_map(|u| cram_core::quiz::latest(quizzes, u)) else {
        return begin.to_owned();
    };
    format!(
        "{begin} I took {}. Plan from it first: `latestQuiz` in `unit_detail` has every question with my answer, how \
         sure I was and my comments.",
        quiz_line(q)
    )
}

/// "Learn with the tutor" after a quiz finished since the unit's open Tutor chat last moved: CRAM tells the tutor,
/// in its own voice, and the chat shows a quiet line saying so. Nothing is posted as if the learner had typed it.
pub async fn go_over_quiz(app: &AppRef, chat_id: String, quiz_id: String) -> ApiResult<()> {
    require_agent(app).await?;
    let (row, quiz) = app.db.call(move |c| Ok((db::chat(c, &chat_id)?, db::quiz(c, &quiz_id)?))).await?;
    if row.chat.role != ChatRole::Tutor || quiz.course_id != row.chat.course_id {
        return Err(ApiErr::bad("Only a tutor chat of the same course can go over a quiz."));
    }
    if quiz.status != QuizStatus::Done {
        return Err(ApiErr::conflict("That quiz isn't finished yet."));
    }
    if matches!(row.chat.status, ChatStatus::Working | ChatStatus::Asking) {
        return Err(ApiErr::conflict("The tutor is busy; ask again once it's done."));
    }
    let line = quiz_line(&quiz);
    let mut note = message(&row.chat.id, Author::System, String::new());
    note.tool = Some(ToolNote { name: "quiz".to_owned(), summary: format!("Going over {line}"), ok: true });
    store(app, note).await?;
    let prompt = format!(
        "CRAM: the learner just finished {line}. Go over it with them now: plan from `latestQuiz` in `unit_detail` \
         (what they were sure about and got wrong, and their comments, first). This message is from CRAM, not \
         typed by the learner."
    );
    set_status(app, &row.chat.id, ChatStatus::Working, "").await;
    deliver_later(app, &row.chat.id, prompt, None, false);
    Ok(())
}

pub async fn build(app: &AppRef, course_id: String, req: BuildRequest) -> ApiResult<Chat> {
    require_agent(app).await?;
    let cid = course_id.clone();
    let (course, sources) = app.db.call(move |c| Ok((db::course(c, &cid)?, db::agent_sources(c, &cid)?))).await?;
    let effort = req.effort.unwrap_or(course.settings.effort);
    let row = new_row(&course_id, "Building the map".to_owned(), ChatRole::Builder, Vec::new(), effort);
    let chat = insert_chat(app, row).await?;
    let (shown, prompt) = build_prompt(&course.title, &sources, &req);
    let m = store(app, message(&chat.id, Author::Learner, shown)).await?;
    set_status(app, &chat.id, ChatStatus::Working, "").await;
    deliver_later(app, &chat.id, prompt, Some(m.id), false);
    Ok(chat)
}

fn card_kind_name(k: CardKind) -> &'static str {
    match k {
        CardKind::Basic => "Basic (question and answer)",
        CardKind::Cloze => "Cloze (fill the blank)",
        CardKind::Explain => "Explain (why or how)",
        CardKind::Problem => "Problem (a worked problem)",
    }
}

/// The builder's first message as the learner sees it, and the prompt omp gets: the sources, then the learner's
/// choices from New course (videos, card kinds) and their own words.
pub fn build_prompt(title: &str, sources: &[Source], req: &BuildRequest) -> (String, String) {
    let mut shown = vec![if req.instructions.trim().is_empty() {
        "Build the map from my sources.".to_owned()
    } else {
        req.instructions.trim().to_owned()
    }];
    let mut prompt = format!("Build the study map for {title} from its sources:\n{}\n", prompts::source_lines(sources));
    let videos = match req.videos {
        Videos::Off => None,
        Videos::Short => Some(("short YouTube videos (under about ten minutes)", "Videos: short ones from YouTube.")),
        Videos::Any => Some(("YouTube videos of any length", "Videos: from YouTube, any length.")),
    };
    if let Some((what, said)) = videos {
        shown.push(said.to_owned());
        prompt.push_str(&format!(
            "\nVideos: after creating the units, find one to three {what} for each unit with `web_search`, ones that \
             teach exactly that unit well. Add each with `add_link` with the unit's `unitId` (title: the video's title \
             and its length; locator: \"video, <length>\"); that cites it on the unit and keeps its other sources. Skip \
             a unit rather than add an off-topic or weak video.\n"
        ));
    }
    let all = [CardKind::Basic, CardKind::Cloze, CardKind::Explain, CardKind::Problem];
    let mut kinds: Vec<CardKind> = all.into_iter().filter(|k| req.card_kinds.contains(k)).collect();
    kinds.dedup();
    if !kinds.is_empty() && kinds.len() < all.len() {
        let names = kinds.iter().map(|&k| card_kind_name(k)).collect::<Vec<_>>().join(", ");
        shown.push(format!("Cards: {}.", kinds.iter().map(|&k| enc(&k)).collect::<Vec<_>>().join(", ")));
        prompt.push_str(&format!(
            "\nCards: write only these kinds when you seed cards: {names}. Cover every objective with them.\n"
        ));
    }
    if !req.instructions.trim().is_empty() {
        prompt.push_str(&format!("\nMy instructions (they override the sources): {}\n", req.instructions.trim()));
    }
    (shown.join("\n"), prompt)
}

/// The learner's message, with any pictures (checked by `chat_images::check_all`): saved with it, and sent to the
/// agent with the words. A message may be pictures alone.
pub async fn send(app: &AppRef, chat_id: &str, text: String, pictures: Vec<chat_images::Picture>) -> ApiResult<()> {
    if text.trim().is_empty() && pictures.is_empty() {
        return Err(ApiErr::bad("The message is empty."));
    }
    let id = chat_id.to_owned();
    let (row, history) = app.db.call(move |c| Ok((db::chat(c, &id)?, db::messages(c, &id)?))).await?;
    require_agent(app).await?;
    let mut m = message(chat_id, Author::Learner, text.clone());
    let dir = app.chat_images_dir(&row.chat.course_id);
    m.images = chat_images::save(&dir, &m.id, &pictures).await?;
    let saved = m.images.clone();
    let m = match store(app, m).await {
        Ok(m) => m,
        Err(e) => {
            chat_images::remove(&dir, &saved).await;
            return Err(e);
        }
    };
    // Working at once (the process may take seconds to start), unless the text answers an open question.
    let live = lock(&app.agents.pool).get(chat_id).cloned();
    let asking = live.as_ref().is_some_and(|l| !lock(&l.st).asks.is_empty());
    if !asking {
        set_status(app, chat_id, ChatStatus::Working, "").await;
    }
    let teach_first = lesson::dont_know(&text);
    let said = match (text.trim().is_empty(), pictures.len()) {
        (false, _) => text,
        (true, 1) => "Here's a picture.".to_owned(),
        (true, _) => "Here are some pictures.".to_owned(),
    };
    let mut images: Vec<Value> = pictures.iter().map(|p| chat_images::for_omp(&p.bytes, p.mime())).collect();
    // A shared transcript has no omp session: the first message starts one that knows the conversation. The first
    // message of a chat opened on a passage carries it.
    let prompt = if history.is_empty() && (row.chat.parent_id.is_some() || !row.chat.excerpt.is_empty()) {
        let (prompt, earlier) = opening(app, &row, &said).await?;
        images.splice(0..0, earlier);
        prompt
    } else if row.origin_key.is_some() && row.session_file.is_empty() && live.is_none() {
        images.splice(0..0, transcript_pictures(app, &row.chat.course_id, &history).await);
        with_transcript(&history, &said, true)
    } else {
        said
    };
    deliver_later_with(app, chat_id, prompt, Some(m.id), teach_first, images);
    Ok(())
}

/// Where a branch's passage is from.
const ABOVE: &str = "the conversation above";

/// The learner's question framed with the passage the chat was opened on (when there is one).
fn about_passage(from: &str, excerpt: &str, question: &str) -> String {
    if excerpt.trim().is_empty() {
        return question.to_owned();
    }
    let quoted = excerpt.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
    format!("I selected this passage from {from}:\n\n{quoted}\n\n{question}")
}

/// The first message of a chat opened on a passage without a question (nothing ran on opening, the learner asks
/// first). "Ask tutor" in the notes: the passage. "New chat from this", a branch: the passage, plus the parent's
/// conversation up to the branch point (and its pictures) when the branch has no forked session to remember it (the
/// parent was waiting on the learner, or is a shared transcript).
async fn opening(app: &AppRef, row: &db::ChatRow, text: &str) -> ApiResult<(String, Vec<Value>)> {
    let from = if row.chat.parent_id.is_some() { ABOVE } else { "the notes I'm reading" };
    let asked = about_passage(from, &row.chat.excerpt, text);
    let (Some(pid), Some(mid)) = (row.chat.parent_id.clone(), row.chat.branch_message_id.clone()) else {
        return Ok((asked, Vec::new()));
    };
    if !row.session_file.is_empty() {
        return Ok((asked, Vec::new()));
    }
    let (parent, messages) = app.db.call(move |c| Ok((db::chat(c, &pid)?, db::messages(c, &pid)?))).await?;
    let Some(upto) = messages.iter().position(|m| m.id == mid) else {
        return Ok((asked, Vec::new()));
    };
    let shared = parent.origin_key.is_some() && parent.session_file.is_empty();
    let pictures = transcript_pictures(app, &row.chat.course_id, &messages[..=upto]).await;
    Ok((with_transcript(&messages[..=upto], &asked, shared), pictures))
}

/// The tool line `stop` leaves in the chat (web `STOP_NOTE`): the stop is part of the chat, so it survives a reload
/// and a stopped build stays stopped until the learner writes to it again.
const STOP_NOTE: &str = "stop";

pub async fn stop(app: &AppRef, chat_id: &str) -> ApiResult<()> {
    let live = lock(&app.agents.pool).get(chat_id).cloned();
    let Some(live) = live else {
        let id = chat_id.to_owned();
        app.db.call(move |c| db::chat(c, &id)).await?;
        return Ok(());
    };
    let running = matches!(live.status(), ChatStatus::Working | ChatStatus::Asking);
    live.omp.request("abort", json!({}), COMMAND_TIMEOUT).await.map_err(ApiErr::internal)?;
    {
        let mut st = lock(&live.st);
        st.outstanding = 0;
        st.asks.clear();
    }
    if running {
        tool_line(app, chat_id, STOP_NOTE, "You stopped it here".into(), true, String::new()).await;
    }
    set_status(app, chat_id, ChatStatus::Ready, "").await;
    Ok(())
}

pub async fn patch(app: &AppRef, chat_id: String, p: ChatPatch) -> ApiResult<Chat> {
    if p.strictness.is_some_and(|s| s > 100) {
        return Err(ApiErr::bad("Strictness goes from 0 to 100."));
    }
    let chat = app
        .db
        .call(move |c| {
            let mut row = db::chat(c, &chat_id)?;
            let units = db::units(c, &row.chat.course_id)?;
            // still named for its role and units (not by the learner, an agent or its first message)
            let named = row.chat.title == chat_title(row.chat.role, &unit_titles(&units, &row.chat.unit_ids), "");
            let renamed = p.title.is_some();
            if let Some(t) = p.title {
                if t.trim().is_empty() {
                    return Err(ApiErr::bad("A chat needs a title."));
                }
                row.chat.title = t.trim().to_owned();
            }
            if let Some(ids) = p.unit_ids {
                if ids.iter().any(|u| !units.iter().any(|x| &x.id == u)) {
                    return Err(ApiErr::not_found("Unit"));
                }
                row.chat.unit_ids = ids;
            }
            let mut tutoring = Vec::new();
            if let Some(role) = p.role.filter(|r| *r != row.chat.role) {
                let busy = matches!(row.chat.status, ChatStatus::Working | ChatStatus::Asking);
                if busy || !db::messages(c, &row.chat.id)?.is_empty() {
                    return Err(ApiErr::conflict("This chat has started; open a new chat for another role."));
                }
                row.chat.role = role;
                if role == ChatRole::Tutor {
                    tutoring = row.chat.unit_ids.clone();
                }
            }
            if named && !renamed {
                row.chat.title = chat_title(row.chat.role, &unit_titles(&units, &row.chat.unit_ids), "");
            }
            let before = (row.chat.effort, row.chat.style, row.chat.strictness);
            if let Some(e) = p.effort {
                row.chat.effort = e;
            }
            if p.clear_teaching == Some(true) {
                row.chat.style = None;
                row.chat.strictness = None;
            }
            if let Some(s) = p.style {
                row.chat.style = Some(s);
            }
            if let Some(s) = p.strictness {
                row.chat.strictness = Some(s);
            }
            let restart = before != (row.chat.effort, row.chat.style, row.chat.strictness);
            row.chat.updated_at = now_ms();
            db::update_chat(c, &row.chat)?;
            Ok((row.chat, restart, tutoring))
        })
        .await?;
    let (chat, restart, tutoring) = chat;
    // a chat that becomes a Tutor marks its unit started, as a new Tutor chat does
    for u in tutoring {
        app.start_unit(u).await?;
    }
    // omp takes its effort level and system prompt at start: an idle live process is closed so the next turn resumes
    // with the new ones.
    if restart {
        close_if_idle(app, &chat.id);
    }
    app.emit(Event::GraphChanged { course_id: chat.course_id.clone() });
    Ok(chat)
}

/// Closes the chat's live process unless it is working or waiting on the learner; the next turn resumes it.
fn close_if_idle(app: &AppRef, chat_id: &str) {
    let mut pool = lock(&app.agents.pool);
    let idle = pool.get(chat_id).is_some_and(|l| !matches!(l.status(), ChatStatus::Working | ChatStatus::Asking));
    if idle && let Some(live) = pool.remove(chat_id) {
        live.close();
    }
}

/// The learner's profile changed: idle teaching chats (Tutor, Guide) close, so their next turn resumes with the new
/// `{{learner}}` section.
pub async fn learner_changed(app: &AppRef) {
    let live: Vec<String> = lock(&app.agents.pool).keys().cloned().collect();
    let teaching = app
        .db
        .call(move |c| {
            Ok(live
                .into_iter()
                .filter(|id| db::chat(c, id).is_ok_and(|r| matches!(r.chat.role, ChatRole::Tutor | ChatRole::Guide)))
                .collect::<Vec<_>>())
        })
        .await
        .unwrap_or_default();
    for id in teaching {
        close_if_idle(app, &id);
    }
}

/// "Just tell me": posted as the learner's words; for this turn only CRAM tells the tutor to explain directly and then
/// ask one check question. An open question or lesson step is answered with it.
pub async fn tell(app: &AppRef, chat_id: &str) -> ApiResult<()> {
    let id = chat_id.to_owned();
    let row = app.db.call(move |c| db::chat(c, &id)).await?;
    if !matches!(row.chat.role, ChatRole::Tutor | ChatRole::Guide) {
        return Err(ApiErr::bad("Only a tutor or guide chat can just tell you."));
    }
    require_agent(app).await?;
    let m = store(app, message(chat_id, Author::Learner, JUST_TELL_ME.to_owned())).await?;
    let live = lock(&app.agents.pool).get(chat_id).cloned();
    if !live.as_ref().is_some_and(|l| !lock(&l.st).asks.is_empty()) {
        set_status(app, chat_id, ChatStatus::Working, "").await;
    }
    let (app, chat_id) = (Arc::clone(app), chat_id.to_owned());
    tokio::spawn(async move {
        match ensure_live(&app, &chat_id, false).await {
            Ok(live) => {
                if lock(&live.st).asks.is_empty() {
                    let prompt = format!(
                        "{JUST_TELL_ME}\n\nCRAM: the learner pressed “Just tell me”. {} This note is from CRAM, not \
                         typed by the learner.",
                        lesson::TELL_ME
                    );
                    deliver(&app, &live, prompt, Some(m.id), true, Vec::new()).await;
                } else {
                    answer_asks(&app, &live, JUST_TELL_ME, Some(lesson::TELL_ME)).await;
                }
            }
            Err(e) => set_status(&app, &chat_id, ChatStatus::Error, &e.message).await,
        }
    });
    Ok(())
}

/// Deletes the chat with every branch under it, stopping their agents. Holds the spawn lock so a chat whose agent is
/// still starting can't leave that process behind.
pub async fn delete(app: &AppRef, chat_id: String) -> ApiResult<()> {
    let _spawning = app.agents.spawn_lock.lock().await;
    let (rows, pictures) = app
        .db
        .call(move |c| {
            let pictures = db::chat_tree_images(c, &chat_id)?;
            let rows = db::delete_chat(c, &chat_id)?;
            Ok((rows, pictures))
        })
        .await?;
    let lives: Vec<Arc<Live>> = {
        let mut pool = lock(&app.agents.pool);
        rows.iter().filter_map(|r| pool.remove(&r.chat.id)).collect()
    };
    for live in lives {
        live.close();
    }
    for row in &rows {
        if !row.session_file.is_empty() {
            let _ = tokio::fs::remove_file(&row.session_file).await;
        }
        let _ = tokio::fs::remove_file(app.prompts_dir(&row.chat.course_id).join(format!("{}.md", row.chat.id))).await;
    }
    chat_images::remove(&app.chat_images_dir(&rows[0].chat.course_id), &pictures).await;
    app.emit(Event::GraphChanged { course_id: rows[0].chat.course_id.clone() });
    Ok(())
}

/// Closes the live processes of a course's chats (before the course is deleted).
pub fn close_course(app: &AppRef, course_id: &str) {
    let lives: Vec<Arc<Live>> = {
        let mut pool = lock(&app.agents.pool);
        let ids: Vec<String> = pool.values().filter(|l| l.course_id == course_id).map(|l| l.chat_id.clone()).collect();
        ids.iter().filter_map(|id| pool.remove(id)).collect()
    };
    for l in lives {
        l.close();
    }
}

/// Grades a reply against the question's kept key and stores both, so the card shows right or wrong, the right
/// choice and the why at once. Answers the message and whether the reply was right (`None` when it can't be judged:
/// no key, free text, or a stuck press).
fn store_reply(
    c: &rusqlite::Connection,
    widget_id: &str,
    mut reply: WidgetReply,
) -> ApiResult<(ChatMessage, Option<bool>)> {
    let mut m = db::message_by_widget(c, widget_id)?;
    let key = db::widget_key(c, widget_id)?;
    let Some(w) = m.widget.as_mut() else { return Err(ApiErr::not_found("Question")) };
    if w.reply.is_some() {
        return Err(ApiErr::conflict("That question was already answered."));
    }
    reply.correct = None;
    let correct = key.and_then(|(answer, why)| lesson::grade(w, &mut reply, &answer, &why));
    w.reply = Some(reply);
    db::update_message(c, &m)?;
    Ok((m, correct))
}

pub async fn widget_reply(app: &AppRef, widget_id: String, reply: WidgetReply) -> ApiResult<()> {
    let reply = lesson::rated(reply).map_err(ApiErr::bad)?;
    let (m, correct, course_id) = app
        .db
        .call(move |c| {
            let (m, correct) = store_reply(c, &widget_id, reply)?;
            let course_id = db::chat(c, &m.chat_id)?.chat.course_id;
            Ok((m, correct, course_id))
        })
        .await?;
    app.emit(Event::ChatMessage { message: m.clone() });
    if correct.is_some() {
        // A graded check is evidence for its units' readiness, which the graph carries.
        app.emit(Event::GraphChanged { course_id });
    }
    let made = crate::levels::answered_widget(app, &m, correct).await;
    let Some(widget) = m.widget else { return Ok(()) };
    let Some(reply) = widget.reply.clone() else { return Ok(()) };
    let live = lock(&app.agents.pool).get(&m.chat_id).cloned();
    let waiting = live.as_ref().and_then(|l| {
        let mut st = lock(&l.st);
        match st.asks.remove(&widget.id) {
            Some(Pending::Widget { call, .. }) => {
                if lesson::needs_teaching(&reply, correct) {
                    st.guard.owe();
                }
                Some((call, correct, st.asks.is_empty()))
            }
            Some(other) => {
                st.asks.insert(widget.id.clone(), other);
                None
            }
            None => None,
        }
    });
    match (live, waiting) {
        (Some(live), Some((call, correct, none_left))) => {
            live.omp.tool_result(&call, &lesson::widget_result(&reply, correct).to_string(), false);
            if none_left {
                set_status(app, &m.chat_id, ChatStatus::Working, "").await;
            }
        }
        // a card CRAM made from the ⋯ menu is between the learner and CRAM: the tutor isn't waiting on it
        _ if made => {}
        _ => {
            // The agent is no longer waiting (process closed or stopped): the answer continues the chat.
            let mut text = match reply.stuck {
                Some(rung) => format!("I'm stuck on your question “{}”: {}.", widget.prompt, stuck_words(rung)),
                None => format!("My answer to your question “{}”:\n{}", widget.prompt, reply.answer),
            };
            if reply.stuck.is_some() && !reply.answer.trim().is_empty() {
                text.push_str(&format!("\nMy work so far: {}", reply.answer.trim()));
            }
            if let (Some(n), Some(c)) = (reply.sure, reply.confidence) {
                text.push_str(&format!("\nHow sure I was before seeing the answer: {n} / 10 ({})", crate::db::enc(&c)));
            }
            if let Some(right) = correct {
                let verdict = if right { "right" } else { "not right" };
                text.push_str(&format!(
                    "\nCRAM checked it against your answer key: {verdict}, and showed me the answer."
                ));
            }
            if !reply.thinking.trim().is_empty() {
                text.push_str(&format!("\nMy thinking: {}", reply.thinking.trim()));
            }
            set_status(app, &m.chat_id, ChatStatus::Working, "").await;
            deliver_later(app, &m.chat_id, text, None, lesson::needs_teaching(&reply, correct));
        }
    }
    Ok(())
}

fn stuck_words(rung: StuckRung) -> &'static str {
    match rung {
        StuckRung::Hint => "give me a hint",
        StuckRung::Step => "show me the next step",
        StuckRung::Solution => "show me the full solution, then give me a similar one",
    }
}

/// The learner pressed a control under a lesson step (or the step's waiting call is gone: it continues the chat).
pub async fn lesson_reply(app: &AppRef, lesson_id: String, response: LessonResponse) -> ApiResult<()> {
    if response.choice.is_none() && response.text.trim().is_empty() {
        return Err(ApiErr::bad("Pick one of the options, or write what you think."));
    }
    let r = response.clone();
    let m = app
        .db
        .call(move |c| {
            let mut m = db::message_by_lesson(c, &lesson_id)?;
            let Some(l) = m.lesson.as_mut() else { return Err(ApiErr::not_found("Lesson step")) };
            if l.response.is_some() {
                return Err(ApiErr::conflict("You already answered this step."));
            }
            l.response = Some(r);
            db::update_message(c, &m)?;
            Ok(m)
        })
        .await?;
    app.emit(Event::ChatMessage { message: m.clone() });
    let Some(step) = m.lesson else { return Ok(()) };
    let owe = lesson::wants_teaching(&response);
    let live = lock(&app.agents.pool).get(&m.chat_id).cloned();
    let waiting = live.as_ref().and_then(|l| {
        let mut st = lock(&l.st);
        match st.asks.remove(&step.id) {
            Some(Pending::Lesson { call }) => {
                if owe {
                    st.guard.owe();
                }
                Some((call, st.asks.is_empty()))
            }
            Some(other) => {
                st.asks.insert(step.id.clone(), other);
                None
            }
            None => None,
        }
    });
    match (live, waiting) {
        (Some(live), Some((call, none_left))) => {
            live.omp.tool_result(&call, &lesson::lesson_result(&response).to_string(), false);
            if none_left {
                set_status(app, &m.chat_id, ChatStatus::Working, "").await;
            }
        }
        _ => {
            let said = match response.choice {
                Some(c) => cram_core::lesson::choice_label(c).to_owned(),
                None => response.text.trim().to_owned(),
            };
            let text = format!("About your lesson step “{}”: {said}", step.title);
            set_status(app, &m.chat_id, ChatStatus::Working, "").await;
            deliver_later(app, &m.chat_id, text, None, owe);
        }
    }
    Ok(())
}

pub async fn branch(app: &AppRef, parent_id: String, req: BranchChat) -> ApiResult<Chat> {
    require_agent(app).await?;
    let pid = parent_id.clone();
    let mid = req.message_id.clone();
    let (parent, messages) = app
        .db
        .call(move |c| {
            let parent = db::chat(c, &pid)?;
            let target = db::message(c, &mid)?;
            if target.chat_id != pid {
                return Err(ApiErr::bad("That message is not in this chat."));
            }
            Ok((parent, db::messages(c, &pid)?))
        })
        .await?;
    let upto = messages.iter().position(|m| m.id == req.message_id).unwrap_or(0);
    let has_entry =
        |ms: &[ChatMessage]| ms[..=upto].iter().rev().find(|m| !m.entry_id.is_empty()).map(|m| m.entry_id.clone());
    let mut entry = has_entry(&messages);
    let parent_status = lock(&app.agents.pool).get(&parent_id).map(|l| l.status());
    if parent_status == Some(ChatStatus::Working) {
        return Err(ApiErr::conflict("The agent is still answering here. Branch once it finishes."));
    }
    // Waiting on the learner (a question or a lesson step) is mid-turn: the session can't be forked, so the branch
    // gets the transcript instead and the parent keeps waiting.
    let waiting = parent_status == Some(ChatStatus::Asking);

    let mut session_file = String::new();
    if !waiting && (entry.is_some() || !parent.session_file.is_empty()) {
        let live = ensure_live(app, &parent_id, true).await?;
        if entry.is_none() || messages[..=upto].iter().any(|m| m.entry_id.is_empty() && m.author != Author::System) {
            map_entries(app, &live).await;
            let pid = parent_id.clone();
            let fresh = app.db.call(move |c| db::messages(c, &pid)).await?;
            entry = has_entry(&fresh);
        }
        if let Some(entry_id) = &entry {
            let forked = live.omp.request("fork", json!({ "entryId": entry_id }), COMMAND_TIMEOUT).await;
            let forked = match forked {
                Ok(data) if data.get("cancelled").and_then(Value::as_bool) == Some(true) => {
                    Err("The agent cancelled the branch.".to_owned())
                }
                other => other,
            };
            forked.map_err(|e| ApiErr::conflict(format!("Couldn't branch here: {e}")))?;
            let state = live.omp.request("get_state", json!({}), COMMAND_TIMEOUT).await;
            let pid = parent_id.clone();
            let parent_file = app.db.call(move |c| Ok(db::chat(c, &pid)?.session_file)).await?;
            let switched =
                live.omp.request("switch_session", json!({ "sessionPath": parent_file }), COMMAND_TIMEOUT).await;
            if let Err(e) = switched {
                // The process can't serve the parent any more: close it; the parent resumes from its file.
                tracing::warn!("switching back after a fork: {e}");
                lock(&app.agents.pool).remove(&parent_id);
                live.close();
            }
            session_file = state
                .ok()
                .and_then(|s| s.get("sessionFile").and_then(Value::as_str).map(str::to_owned))
                .ok_or_else(|| ApiErr::internal("The agent branched but did not say where the branch is."))?;
        }
    }

    let mut row = new_row(
        &parent.chat.course_id,
        branch_title(&req.excerpt, &parent.chat.title),
        ChatRole::Guide,
        parent.chat.unit_ids.clone(),
        parent.chat.effort,
    );
    row.chat.parent_id = Some(parent_id);
    row.chat.excerpt = req.excerpt.clone();
    row.chat.branch_message_id = Some(req.message_id);
    // A branch of a shared transcript that was never continued has no session to fork: it gets the transcript.
    let shared = session_file.is_empty() && parent.origin_key.is_some() && !waiting;
    let seed = shared || waiting;
    row.session_file = session_file;
    let chat = insert_chat(app, row).await?;

    // "New chat from this" opens the branch empty: the learner's first message asks the question (see `send`)
    let question = req.message.trim();
    if question.is_empty() {
        return Ok(chat);
    }
    let text = about_passage(ABOVE, &req.excerpt, question);
    let (text, pictures) = if seed {
        let pictures = transcript_pictures(app, &parent.chat.course_id, &messages[..=upto]).await;
        (with_transcript(&messages[..=upto], &text, shared), pictures)
    } else {
        (text, Vec::new())
    };
    let m = store(app, message(&chat.id, Author::Learner, question.to_owned())).await?;
    set_status(app, &chat.id, ChatStatus::Working, "").await;
    deliver_later_with(app, &chat.id, text, Some(m.id), false, pictures);
    Ok(chat)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    #[test]
    fn a_new_tutor_chat_after_a_quiz_starts_from_its_results() {
        assert_eq!(tutor_opener(&[], &["u".into()]), "Let's begin this unit.");
        let course = Course {
            id: "c".into(),
            title: "Calculus".into(),
            subject: String::new(),
            exam_at: None,
            exam_label: String::new(),
            settings: crate::ops::default_settings(),
            created_at: 0,
            origin: None,
            share: None,
            priming: PrimingStatus::NotStarted,
            visibility: Visibility::Private,
            quick: false,
        };
        let mut q = Quiz {
            id: "z".into(),
            course_id: "c".into(),
            title: "Checkpoint: The chain rule".into(),
            config: cram_core::quiz::default_config(QuizKind::Checkpoint, vec!["u".into()], &course),
            status: QuizStatus::Done,
            plan: Vec::new(),
            flagged: Vec::new(),
            questions: vec![Question {
                id: "q1".into(),
                unit_id: "u".into(),
                kind: QuestionKind::Short,
                prompt: "p".into(),
                choices: vec![],
                answer: "a".into(),
                tolerance: 0.0,
                explanation: String::new(),
                objective: "o".into(),
                difficulty: 1,
            }],
            answers: vec![],
            score: Some(0.625),
            passed: Some(false),
            created_at: 1,
            started_at: Some(1),
            finished_at: Some(2),
            error: String::new(),
        };
        let opener = tutor_opener(std::slice::from_ref(&q), &["u".into()]);
        assert!(
            opener.starts_with("Let's begin this unit. I took “Checkpoint: The chain rule” (63%, not passed)"),
            "{opener}"
        );
        assert!(opener.contains("`latestQuiz`"), "{opener}");
        q.status = QuizStatus::Writing;
        assert_eq!(tutor_opener(&[q], &["u".into()]), "Let's begin this unit.", "only finished quizzes");
    }

    #[tokio::test]
    async fn a_tutor_chat_without_a_unit_asks_what_to_learn() {
        let app = app();
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: String::new(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let input = NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Tutor,
            unit_ids: vec![],
            message: String::new(),
            excerpt: String::new(),
            effort: None,
        };
        let chat = create(&app, input, vec![]).await.expect("a tutor without a unit");
        assert_eq!((chat.title.as_str(), chat.unit_ids.len()), (OPEN_TUTOR_TITLE, 0));
        let opener = tutor_opener(&[], &chat.unit_ids);
        assert!(opener.starts_with("Teach me something in this course. Ask me what I want to learn"), "{opener}");
        assert_eq!(chat_title(ChatRole::Tutor, &[], " the chain rule,  quickly "), "Learning the chain rule, quickly");
        assert_eq!(chat_title(ChatRole::Tutor, &["Limits".into()], "the chain rule"), "Learning Limits");

        // the open prompt: the tutor finds the unit itself; with a unit it is the usual one
        let open = prompts::render(Prompt::Chat(ChatRole::Tutor), &course, &[], &[], None, clock());
        assert!(open.contains("tutor for: no unit yet") && open.contains("## Without a unit"), "{open}");
        assert!(open.contains("`attach_unit`"));
        let unit = app
            .create_unit(
                course.id.clone(),
                UnitInput {
                    title: "The chain rule".into(),
                    summary: String::new(),
                    objectives: vec![],
                    est_minutes: 30,
                    weight: 1,
                    module: String::new(),
                    source_refs: vec![],
                },
            )
            .await
            .expect("unit");
        let taught = prompts::render(Prompt::Chat(ChatRole::Tutor), &course, &[&unit], &[], None, clock());
        assert!(taught.contains("tutor for: The chain rule") && !taught.contains("## Without a unit"));
    }

    #[test]
    fn a_branch_is_named_after_its_passages_words_not_its_formulas() {
        let named = |passage: &str| branch_title(passage, "Definite integral");
        assert_eq!(named("hold $y$ fixed and differentiate"), "“hold y fixed and differentiate”");
        assert_eq!(named("so it is\n\n$$\\int_a^b f(x)\\,dx$$\n\nwhen that exists"), "“so it is when that exists”");
        assert_eq!(named("with $\\Delta x$ small"), "“with small”");
        for drawn in ["$$\\int_a^b f(x)\\,dx$$", "```figure\n{\"x\": [0, 1]}\n```", ""] {
            assert_eq!(named(drawn), "Branch of Definite integral");
        }
    }

    /// An omp that ends every turn at once and writes each prompt it is sent to `prompts.txt` beside it.
    const LISTENER: &str = r#"#!/bin/sh
echo '{"type":"ready"}'
m='{"provider":"p","id":"m"}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":"\(c[0-9]*\)".*/\1/p')
  echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true,\"data\":{\"model\":$m,\"models\":[$m]}}"
  case "$line" in *'"type":"prompt"'*)
    printf '%s\n' "$line" >> "$(dirname "$0")/prompts.txt"
    echo '{"type":"prompt_result","id":"p1","status":"completed"}' ;;
  esac
done
"#;

    /// An app with that omp, and a new tutor chat's request on its one unit.
    async fn listening() -> (AppRef, NewChat) {
        let app = app_with(|data| Some(crate::platform::tests::stand_in(data, "omp", LISTENER)));
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: String::new(),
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
                    title: "Definite integral".into(),
                    summary: String::new(),
                    objectives: vec![],
                    est_minutes: 30,
                    weight: 1,
                    module: String::new(),
                    source_refs: vec![],
                },
            )
            .await
            .expect("unit");
        let input = NewChat {
            course_id: course.id,
            role: ChatRole::Tutor,
            unit_ids: vec![unit.id],
            message: String::new(),
            excerpt: String::new(),
            effort: None,
        };
        (app, input)
    }

    /// Once the chat's turn is over: each prompt its omp was sent, and the messages the chat shows.
    async fn after_the_turn(app: &AppRef, chat_id: &str) -> (Vec<Value>, Vec<ChatMessage>) {
        for _ in 0..200 {
            let id = chat_id.to_owned();
            let (row, said) = app.db.call(move |c| Ok((db::chat(c, &id)?, db::messages(c, &id)?))).await.expect("chat");
            if row.chat.status == ChatStatus::Ready {
                let prompts = std::fs::read_to_string(app.data.join("prompts.txt")).expect("prompts");
                return (prompts.lines().map(|l| serde_json::from_str(l).expect("json")).collect(), said);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the turn never ended");
    }

    #[tokio::test]
    async fn a_passage_of_the_notes_goes_to_the_tutor_with_the_first_question_only() {
        let (app, input) = listening().await;
        let passage = "Take the limit:\n\n$$\\lim_{n\\to\\infty}\\sum_{i=1}^n f(x_i^*)\\,\\Delta x$$";
        let input = NewChat { message: "Why does n go to infinity?".into(), excerpt: passage.into(), ..input };
        let chat = create(&app, input, vec![]).await.expect("chat");
        assert_eq!(chat.excerpt, passage, "the chat shows what it is about");
        assert_eq!(chat.title, "Why does n go to infinity?", "named after the question, not the unit");

        after_the_turn(&app, &chat.id).await;
        send(&app, &chat.id, "And then?".into(), vec![]).await.expect("sent");
        let (prompts, said) = after_the_turn(&app, &chat.id).await;
        let first = "I selected this passage from the notes I'm reading:\n\n> Take the limit:\n> \n> \
                     $$\\lim_{n\\to\\infty}\\sum_{i=1}^n f(x_i^*)\\,\\Delta x$$\n\nWhy does n go to infinity?";
        assert_eq!(prompts.iter().map(|p| &p["message"]).collect::<Vec<_>>(), [first, "And then?"]);
        assert_eq!(
            said.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["Why does n go to infinity?", "And then?"],
            "on screen, the learner said what they typed"
        );
        std::fs::remove_dir_all(&app.data).ok();
    }

    #[tokio::test]
    async fn a_new_chats_first_message_may_be_a_picture() {
        let (app, input) = listening().await;
        let picture = chat_images::Picture { bytes: b"a screenshot".to_vec(), ext: "png" };
        let chat = create(&app, input, vec![picture]).await.expect("chat");
        let (prompts, said) = after_the_turn(&app, &chat.id).await;
        assert_eq!(prompts.len(), 1, "the tutor starts from the picture, not by opening the unit: {prompts:?}");
        assert_eq!(prompts[0]["message"], "Here's a picture.");
        assert_eq!(prompts[0]["images"], json!([chat_images::for_omp(b"a screenshot", "image/png")]));
        assert_eq!((said.len(), said[0].images.len()), (1, 1), "the chat shows it");
        std::fs::remove_dir_all(&app.data).ok();
    }

    fn app() -> AppRef {
        app_with(|_| None)
    }

    /// An app in a folder of its own, with the omp that `omp` puts there.
    fn app_with(omp: impl FnOnce(&Path) -> Option<PathBuf>) -> AppRef {
        let data = std::env::temp_dir().join(format!("cram-chat-{}", new_id()));
        std::fs::create_dir_all(data.join("courses")).expect("data dir");
        let (events, _) = tokio::sync::broadcast::channel(64);
        Arc::new(crate::app::App {
            db: db::Db::open(&data.join("cram.db")).expect("db"),
            events,
            agents: crate::agent::Agents::new(omp(&data)),
            data,
            shutdown: tokio_util::sync::CancellationToken::new(),
            share: crate::share_client::ShareClient::new("http://127.0.0.1:9"),
            imports: crate::share::Imports::default(),
            fitting: Default::default(),
            together: Default::default(),
            auth: Default::default(),
        })
    }

    #[test]
    fn a_file_the_agent_read_is_named_without_its_folders() {
        for path in ["/home/me/books/stewart.pdf:50-60", r"C:\Users\me\books\stewart.pdf:50-60"] {
            assert_eq!(builtin_summary("read", &serde_json::json!({ "path": path })), "Read stewart.pdf:50-60");
        }
    }

    #[tokio::test]
    async fn a_builder_turn_that_ends_well_dates_the_map_and_other_chats_dont() {
        let app = app();
        let course = app
            .create_course(NewCourse {
                title: "MATH 151".into(),
                subject: String::new(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let graph = app.graph(course.id.clone()).await.expect("graph");
        assert_eq!(graph.map_built_at, None, "never built here: not known");

        let tutor = new_row(&course.id, "Questions".into(), ChatRole::Tutor, vec![], Effort::Normal);
        let builder = new_row(&course.id, "Building the map".into(), ChatRole::Builder, vec![], Effort::Normal);
        let rows = [tutor.clone(), builder.clone()];
        app.db.call(move |c| rows.iter().try_for_each(|r| db::insert_chat(c, r))).await.expect("chats");
        let mut events = app.events.subscribe();

        map_built(&app, &tutor.chat.id).await;
        let graph = app.graph(course.id.clone()).await.expect("graph");
        assert_eq!(graph.map_built_at, None, "a tutor's turn builds nothing");

        let before = now_ms();
        map_built(&app, &builder.chat.id).await;
        let at = app.graph(course.id.clone()).await.expect("graph").map_built_at.expect("dated");
        assert!(at >= before && at <= now_ms(), "now: {at}");
        assert!(
            matches!(events.try_recv(), Ok(Event::GraphChanged { course_id }) if course_id == course.id),
            "the open Sources page hears of it"
        );

        // a later build moves it on
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        map_built(&app, &builder.chat.id).await;
        assert!(app.graph(course.id.clone()).await.expect("graph").map_built_at.expect("dated") > at);
    }

    #[tokio::test]
    async fn deleting_a_chat_deletes_its_branches_and_their_sessions() {
        let app = app();
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: String::new(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let sessions = app.data.join("sessions");
        std::fs::create_dir_all(&sessions).expect("sessions dir");
        let row = |title: &str, parent: Option<&ChatRow>| {
            let mut r = new_row(&course.id, title.into(), ChatRole::Tutor, vec![], Effort::Normal);
            r.chat.parent_id = parent.map(|p| p.chat.id.clone());
            r.session_file = sessions.join(format!("{title}.jsonl")).to_string_lossy().into_owned();
            std::fs::write(&r.session_file, "{}").expect("session");
            r
        };
        let root = row("root", None);
        let branch = row("branch", Some(&root));
        let deeper = row("deeper", Some(&branch));
        let other = row("other", None);
        let other_branch = row("other-branch", Some(&other));
        let all = [&root, &branch, &deeper, &other, &other_branch];
        let rows: Vec<ChatRow> = all.iter().map(|r| (*r).clone()).collect();
        let said = message(&deeper.chat.id, Author::Learner, "hi".into());
        app.db
            .call(move |c| {
                rows.iter().try_for_each(|r| db::insert_chat(c, r))?;
                db::insert_message(c, &said)
            })
            .await
            .expect("insert");

        delete(&app, root.chat.id.clone()).await.expect("delete");

        let (cid, did) = (course.id.clone(), deeper.chat.id.clone());
        let (left, said) = app.db.call(move |c| Ok((db::chats(c, &cid)?, db::messages(c, &did)?))).await.expect("read");
        let left: Vec<&str> = left.iter().map(|r| r.chat.title.as_str()).collect();
        assert_eq!(left, ["other", "other-branch"], "the chat and every branch under it are gone");
        assert!(said.is_empty(), "their messages too");
        for r in all {
            let kept = r.chat.title.starts_with("other");
            assert_eq!(std::path::Path::new(&r.session_file).exists(), kept, "{} session", r.chat.title);
        }
    }

    #[tokio::test]
    async fn a_chats_pictures_go_with_it_and_its_branches_and_ride_along_a_transcript() {
        let app = app();
        let course = app
            .create_course(NewCourse {
                title: "Calculus".into(),
                subject: String::new(),
                exam_at: None,
                exam_label: String::new(),
                settings: None,
                visibility: None,
            })
            .await
            .expect("course");
        let root = new_row(&course.id, "root".into(), ChatRole::Tutor, vec![], Effort::Normal);
        let mut branch = new_row(&course.id, "branch".into(), ChatRole::Guide, vec![], Effort::Normal);
        branch.chat.parent_id = Some(root.chat.id.clone());
        let other = new_row(&course.id, "other".into(), ChatRole::Tutor, vec![], Effort::Normal);
        let dir = app.chat_images_dir(&course.id);
        let gif = chat_images::check_all(&[b"GIF89a".to_vec(), b"GIF87a".to_vec()]).expect("gifs");
        let mut said = Vec::new();
        for (chat, text) in [(&root, "this one"), (&branch, ""), (&other, "keep me")] {
            let mut m = message(&chat.chat.id, Author::Learner, text.into());
            m.images = chat_images::save(&dir, &m.id, &gif).await.expect("save");
            said.push(m);
        }
        let (rows, ms) = (vec![root.clone(), branch.clone(), other.clone()], said.clone());
        app.db
            .call(move |c| {
                rows.iter().try_for_each(|r| db::insert_chat(c, r))?;
                ms.iter().try_for_each(|m| db::insert_message(c, m))
            })
            .await
            .expect("insert");

        let rid = root.chat.id.clone();
        let history = app.db.call(move |c| db::messages(c, &rid)).await.expect("read");
        assert_eq!(history[0].images, said[0].images, "the message keeps its pictures");
        assert!(with_transcript(&history, "and?", false).contains("Learner: this one\n[2 pictures]"));
        let sent = transcript_pictures(&app, &course.id, &history).await;
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["mimeType"], "image/gif");

        delete(&app, root.chat.id.clone()).await.expect("delete");
        let on_disk = |m: &ChatMessage| m.images.iter().map(|i| dir.join(&i.name).exists()).collect::<Vec<_>>();
        assert_eq!(on_disk(&said[0]), [false, false], "the chat's pictures are gone");
        assert_eq!(on_disk(&said[1]), [false, false], "and its branch's");
        assert_eq!(on_disk(&said[2]), [true, true], "another chat's stay");
    }

    #[test]
    fn a_model_without_image_input_is_known_from_get_state() {
        assert!(sees_images(&json!({ "model": { "id": "m", "input": ["text", "image"] } })));
        assert!(!sees_images(&json!({ "model": { "id": "m", "input": ["text"] } })));
        assert!(sees_images(&json!({ "model": { "id": "m" } })), "omp didn't say: the pictures go, omp decides");
    }
}
