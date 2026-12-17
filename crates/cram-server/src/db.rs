//! SQLite storage: one WAL connection behind a mutex, used only from blocking threads (`Db::call`). Rows map to
//! contract types here and nowhere else.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use contract::*;
use cram_core::fsrs::{self, Weights};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{ApiErr, ApiResult};

mod pins;

pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_init.sql"),
    include_str!("../migrations/002_sharing.sql"),
    include_str!("../migrations/003_priming.sql"),
    include_str!("../migrations/004_priming_hash.sql"),
    include_str!("../migrations/005_lessons.sql"),
    include_str!("../migrations/006_crunch.sql"),
    include_str!("../migrations/007_fsrs7.sql"),
    include_str!("../migrations/008_priming_flag.sql"),
    include_str!("../migrations/009_accounts.sql"),
    include_str!("../migrations/010_priming_note.sql"),
    include_str!("../migrations/011_local_profile.sql"),
    include_str!("../migrations/012_profile_photo.sql"),
    include_str!("../migrations/013_quick_cram.sql"),
    include_str!("../migrations/014_chat_thinking.sql"),
    include_str!("../migrations/015_answering.sql"),
    include_str!("../migrations/016_accounts_safety.sql"),
    include_str!("../migrations/017_unit_struggling.sql"),
    include_str!("../migrations/018_chat_images.sql"),
    include_str!("../migrations/019_quiz_plan.sql"),
    include_str!("../migrations/020_source_priority_note.sql"),
    include_str!("../migrations/021_card_provenance.sql"),
    include_str!("../migrations/022_learning.sql"),
    include_str!("../migrations/023_learning_sessions.sql"),
    include_str!("../migrations/024_unit_notes.sql"),
];

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

/// Only this user may read or write the database: it holds the account's session token and shares' edit tokens.
#[cfg(unix)]
fn owner_only(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn owner_only(_: &Path) -> std::io::Result<()> {
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Db> {
        owner_only(path)?;
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;
        // SQLite gives the -wal and -shm files the database's mode, but ones made before this build may be wider.
        owner_only(path)?;
        Ok(Db(Arc::new(Mutex::new(conn))))
    }

    /// Runs `f` on a blocking thread with the connection.
    pub async fn call<T, F>(&self, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> ApiResult<T> + Send + 'static,
    {
        let db = Arc::clone(&self.0);
        tokio::task::spawn_blocking(move || {
            let mut conn = db.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut conn)
        })
        .await
        .map_err(|e| ApiErr::internal(format!("Database task failed: {e}")))?
    }
}

/// Brings the library up to the newest schema, one migration per transaction. A library from before the map turned
/// vertical has its pins turned to the new direction in the same step (`pins`), so they're kept, not lost.
fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let target = i64::try_from(i)? + 1;
        if version >= target {
            continue;
        }
        let tx = conn.transaction()?;
        if target == pins::TURNED_DOWN_AT {
            pins::turn_down(&tx)?;
        }
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", target)?;
        tx.commit()?;
    }
    Ok(())
}

// ───────────────────────────── encoding helpers ─────────────────────────────

/// A unit enum's serde name ("pastExam").
pub fn enc<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn conv(e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(e))
}

fn dec<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(s)).map_err(conv)
}

pub fn to_json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".to_owned())
}

fn from_json<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(conv)
}

fn opt_json<T: DeserializeOwned>(s: Option<String>) -> rusqlite::Result<Option<T>> {
    s.map(from_json).transpose()
}

// ───────────────────────────── rows ─────────────────────────────

fn course_row(r: &Row) -> rusqlite::Result<Course> {
    Ok(Course {
        id: r.get("id")?,
        title: r.get("title")?,
        subject: r.get("subject")?,
        exam_at: r.get("exam_at")?,
        exam_label: r.get("exam_label")?,
        settings: from_json(r.get("settings")?)?,
        created_at: r.get("created_at")?,
        origin: opt_json(r.get("origin_json")?)?,
        // `stale` is computed by `share::course_out` where a course leaves the server.
        share: opt_json(r.get("share_json")?)?,
        priming: dec(r.get("priming")?)?,
        visibility: dec(r.get("visibility")?)?,
        quick: r.get("quick")?,
    })
}

fn source_row(r: &Row) -> rusqlite::Result<Source> {
    Ok(Source {
        id: r.get("id")?,
        course_id: r.get("course_id")?,
        name: r.get("name")?,
        kind: dec(r.get("kind")?)?,
        path: r.get("path")?,
        bytes: u64::try_from(r.get::<_, i64>("bytes")?).unwrap_or(0),
        added_at: r.get("added_at")?,
        accepted: r.get("accepted")?,
        priority: r.get("priority")?,
        note: r.get("note")?,
    })
}

fn unit_row(r: &Row) -> rusqlite::Result<Unit> {
    Ok(Unit {
        id: r.get("id")?,
        course_id: r.get("course_id")?,
        title: r.get("title")?,
        summary: r.get("summary")?,
        objectives: from_json(r.get("objectives")?)?,
        est_minutes: r.get("est_minutes")?,
        weight: r.get("weight")?,
        source_refs: from_json(r.get("source_refs")?)?,
        module: r.get("module")?,
        pos: opt_json(r.get("pos")?)?,
        tested_out: r.get("tested_out")?,
        mastered_at: r.get("mastered_at")?,
        started_at: r.get("started_at")?,
        prior: opt_json(r.get("prior_json")?)?,
        flag: r.get::<_, Option<String>>("flag")?.map(dec).transpose()?,
        struggling: r.get("struggling")?,
        created_at: r.get("created_at")?,
    })
}

fn card_row(r: &Row) -> rusqlite::Result<Card> {
    Ok(Card {
        id: r.get("id")?,
        unit_id: r.get("unit_id")?,
        kind: dec(r.get("kind")?)?,
        front: r.get("front")?,
        back: r.get("back")?,
        explanation: r.get("explanation")?,
        hint: r.get("hint")?,
        source_locator: r.get("source_locator")?,
        provenance: opt_json(r.get("provenance_json")?)?,
        memory: from_json(r.get("memory")?)?,
        suspended: r.get("suspended")?,
        leech: r.get("leech")?,
        origin: dec(r.get("origin")?)?,
        created_at: r.get("created_at")?,
    })
}

fn log_row(r: &Row) -> rusqlite::Result<ReviewLog> {
    Ok(ReviewLog {
        id: r.get("id")?,
        card_id: r.get("card_id")?,
        unit_id: r.get("unit_id")?,
        at: r.get("at")?,
        rating: dec(r.get("rating")?)?,
        confidence: r.get::<_, Option<String>>("confidence")?.map(dec).transpose()?,
        response: r.get("response")?,
        predicted: r.get("predicted")?,
        elapsed_ms: r.get("elapsed_ms")?,
        confident_error: r.get("confident_error")?,
    })
}

fn quiz_row(r: &Row) -> rusqlite::Result<Quiz> {
    Ok(Quiz {
        id: r.get("id")?,
        course_id: r.get("course_id")?,
        title: r.get("title")?,
        config: from_json(r.get("config")?)?,
        status: dec(r.get("status")?)?,
        questions: from_json(r.get("questions")?)?,
        plan: from_json(r.get("plan")?)?,
        answers: from_json(r.get("answers")?)?,
        score: r.get("score")?,
        passed: r.get("passed")?,
        created_at: r.get("created_at")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        error: r.get("error")?,
    })
}

/// A chat row plus the fields that never reach the wire.
#[derive(Debug, Clone)]
pub struct ChatRow {
    pub chat: Chat,
    pub session_file: String,
    /// Imported from a share: a read-only transcript until the learner continues it.
    pub origin_key: Option<String>,
}

fn chat_row(r: &Row) -> rusqlite::Result<ChatRow> {
    Ok(ChatRow {
        chat: Chat {
            id: r.get("id")?,
            course_id: r.get("course_id")?,
            title: r.get("title")?,
            role: dec(r.get("role")?)?,
            unit_ids: from_json(r.get("unit_ids")?)?,
            parent_id: r.get("parent_id")?,
            excerpt: r.get("excerpt")?,
            branch_message_id: r.get("branch_message_id")?,
            effort: dec(r.get("effort")?)?,
            mode: r.get("mode")?,
            strictness: r.get("strictness")?,
            status: dec(r.get("status")?)?,
            error: r.get("error")?,
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
        },
        session_file: r.get("session_file")?,
        origin_key: r.get("origin_key")?,
    })
}

fn message_row(r: &Row) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: r.get("id")?,
        chat_id: r.get("chat_id")?,
        author: dec(r.get("author")?)?,
        text: r.get("text")?,
        tool: opt_json(r.get("tool")?)?,
        widget: opt_json(r.get("widget")?)?,
        at: r.get("at")?,
        entry_id: r.get("entry_id")?,
        lesson: opt_json(r.get("lesson")?)?,
        outline: opt_json(r.get("outline")?)?,
        images: opt_json(r.get("images")?)?.unwrap_or_default(),
    })
}

fn all<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    f: fn(&Row) -> rusqlite::Result<T>,
) -> ApiResult<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params, f)?.collect::<rusqlite::Result<Vec<T>>>()?;
    Ok(rows)
}

fn one<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    f: fn(&Row) -> rusqlite::Result<T>,
    what: &str,
) -> ApiResult<T> {
    conn.query_row(sql, params, f).optional()?.ok_or_else(|| ApiErr::not_found(what))
}

// ───────────────────────────── courses ─────────────────────────────

pub fn courses(c: &Connection) -> ApiResult<Vec<Course>> {
    all(c, "SELECT * FROM courses ORDER BY created_at DESC", [], course_row)
}

pub fn course(c: &Connection, id: &str) -> ApiResult<Course> {
    one(c, "SELECT * FROM courses WHERE id = ?1", [id], course_row, "Course")
}

pub fn insert_course(c: &Connection, x: &Course) -> ApiResult<()> {
    c.execute(
        "INSERT INTO courses (id, title, subject, exam_at, exam_label, settings, created_at, origin_json, share_json, \
         priming, visibility, quick) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            x.id,
            x.title,
            x.subject,
            x.exam_at,
            x.exam_label,
            to_json(&x.settings),
            x.created_at,
            x.origin.as_ref().map(to_json),
            x.share.as_ref().map(to_json),
            enc(&x.priming),
            enc(&x.visibility),
            x.quick
        ],
    )?;
    Ok(())
}

pub fn update_course(c: &Connection, x: &Course) -> ApiResult<()> {
    c.execute(
        "UPDATE courses SET title=?2, subject=?3, exam_at=?4, exam_label=?5, settings=?6, priming=?7, visibility=?8 \
         WHERE id=?1",
        params![
            x.id,
            x.title,
            x.subject,
            x.exam_at,
            x.exam_label,
            to_json(&x.settings),
            enc(&x.priming),
            enc(&x.visibility)
        ],
    )?;
    Ok(())
}

pub fn delete_course(c: &Connection, id: &str) -> ApiResult<()> {
    if c.execute("DELETE FROM courses WHERE id = ?1", [id])? == 0 {
        return Err(ApiErr::not_found("Course"));
    }
    Ok(())
}

/// The course on this machine imported from share `share_id`, if any.
pub fn course_by_share(c: &Connection, share_id: &str) -> ApiResult<Option<Course>> {
    Ok(c.query_row(
        "SELECT * FROM courses WHERE json_extract(origin_json, '$.shareId') = ?1 ORDER BY created_at LIMIT 1",
        [share_id],
        course_row,
    )
    .optional()?)
}

pub fn set_course_origin(c: &Connection, id: &str, origin: &CourseOrigin) -> ApiResult<()> {
    c.execute("UPDATE courses SET origin_json = ?2 WHERE id = ?1", params![id, to_json(origin)])?;
    Ok(())
}

/// The published share of a course, with what never reaches the UI.
pub struct Published {
    pub info: ShareInfo,
    /// Edit token for the share service.
    pub token: String,
    /// `share::content_hash` of the published revision.
    pub hash: String,
}

/// Sets (or clears, with `None`) the course's published share.
pub fn set_course_share(c: &Connection, id: &str, p: Option<&Published>) -> ApiResult<()> {
    c.execute(
        "UPDATE courses SET share_json = ?2, share_token = ?3, share_hash = ?4 WHERE id = ?1",
        params![id, p.map(|p| to_json(&p.info)), p.map(|p| p.token.as_str()), p.map(|p| p.hash.as_str())],
    )?;
    Ok(())
}

/// Edit token and published content hash of the course's share.
pub fn share_secret(c: &Connection, id: &str) -> ApiResult<Option<(String, String)>> {
    let row: Option<(Option<String>, Option<String>)> = c
        .query_row("SELECT share_token, share_hash FROM courses WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    match row {
        None => Err(ApiErr::not_found("Course")),
        Some((Some(token), Some(hash))) => Ok(Some((token, hash))),
        Some(_) => Ok(None),
    }
}

// ───────────────────────────── account ─────────────────────────────

/// This computer's sign-in as stored.
#[derive(Debug, Clone, Default)]
pub struct AccountRow {
    pub token: Option<String>,
    pub me: Option<Me>,
    pub skipped: bool,
    /// With `picture` set when it has a photo.
    pub local: Option<LocalProfile>,
    /// The photo file's extension (`<data>/profile/photo.<ext>`), when there is one.
    pub photo: Option<String>,
    /// Ask whether to put the profile made here on the online one.
    pub profile_offer: bool,
}

/// Where the browser reads the local profile's photo; `rev` makes each upload a new URL.
fn photo_url(rev: i64) -> String {
    format!("/api/profile/local/photo?v={rev}")
}

pub fn account(c: &Connection) -> ApiResult<AccountRow> {
    Ok(c.query_row(
        "SELECT token, me_json, skipped, local_json, photo_ext, photo_rev, profile_offer FROM account WHERE id = 1",
        [],
        |r| {
            let photo: Option<String> = r.get(4)?;
            let mut local: Option<LocalProfile> = opt_json(r.get(3)?)?;
            if let Some(local) = &mut local {
                local.picture = if photo.is_some() { photo_url(r.get(5)?) } else { String::new() };
            }
            let token: Option<String> = r.get(0)?;
            let profile_offer = token.is_some() && r.get::<_, i64>(6)? == OFFER_ASK;
            Ok(AccountRow { token, me: opt_json(r.get(1)?)?, skipped: r.get(2)?, local, photo, profile_offer })
        },
    )?)
}

/// `account.profile_offer`: never asked, ask now, answered.
const OFFER_NEVER: i64 = 0;
const OFFER_ASK: i64 = 1;
const OFFER_ANSWERED: i64 = 2;

/// The learner answered whether to put the profile made here online; it isn't asked again.
pub fn answer_profile_offer(c: &Connection) -> ApiResult<()> {
    c.execute("UPDATE account SET profile_offer = ?1 WHERE id = 1", [OFFER_ANSWERED])?;
    Ok(())
}

/// Keeps the profile's words; its picture comes from the photo columns.
pub fn set_local(c: &Connection, local: &LocalProfile) -> ApiResult<()> {
    let words = LocalProfile { picture: String::new(), ..local.clone() };
    c.execute("UPDATE account SET local_json = ?1 WHERE id = 1", [to_json(&words)])?;
    Ok(())
}

/// A new photo (`Some(ext)`) or none; either way a new revision.
pub fn set_photo(c: &Connection, ext: Option<&str>) -> ApiResult<()> {
    c.execute("UPDATE account SET photo_ext = ?1, photo_rev = photo_rev + 1 WHERE id = 1", [ext])?;
    Ok(())
}

/// The learner's learning type, `None` until they set a dial or start from a type. Stored profiles of any version are
/// upgraded as they are read (`cram_core::learning::read_profile`).
pub fn learning(c: &Connection) -> ApiResult<Option<LearningProfile>> {
    let json: Option<String> = c.query_row("SELECT learning_json FROM account WHERE id = 1", [], |r| r.get(0))?;
    Ok(json.map(|s| cram_core::learning::read_profile(&s).map_err(conv)).transpose()?)
}

pub fn set_learning(c: &Connection, profile: &LearningProfile) -> ApiResult<()> {
    c.execute("UPDATE account SET learning_json = ?1 WHERE id = 1", [to_json(profile)])?;
    Ok(())
}

/// The tuning question asked after this chat, and whether it was answered.
pub fn tune(c: &Connection, chat_id: &str) -> ApiResult<Option<(TuneQuestion, bool)>> {
    Ok(c.query_row("SELECT question, answered_at IS NOT NULL FROM learning_tunes WHERE chat_id = ?1", [chat_id], |r| {
        Ok((from_json(r.get(0)?)?, r.get(1)?))
    })
    .optional()?)
}

pub fn insert_tune(c: &Connection, chat_id: &str, question: &TuneQuestion, at: Ms) -> ApiResult<()> {
    c.execute(
        "INSERT INTO learning_tunes (chat_id, question, asked_at) VALUES (?1, ?2, ?3)",
        params![chat_id, to_json(question), at],
    )?;
    Ok(())
}

pub fn answer_tune(c: &Connection, chat_id: &str, at: Ms) -> ApiResult<()> {
    c.execute("UPDATE learning_tunes SET answered_at = ?2 WHERE chat_id = ?1", params![chat_id, at])?;
    Ok(())
}

/// How far the dials have learned from this chat: `(through_at, checked_at)`.
pub fn learning_session(c: &Connection, chat_id: &str) -> ApiResult<Option<(Ms, Ms)>> {
    Ok(c.query_row("SELECT through_at, checked_at FROM learning_sessions WHERE chat_id = ?1", [chat_id], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .optional()?)
}

pub fn set_learning_session(c: &Connection, chat_id: &str, through_at: Ms, checked_at: Ms) -> ApiResult<()> {
    c.execute(
        "INSERT INTO learning_sessions (chat_id, through_at, checked_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(chat_id) DO UPDATE SET through_at = excluded.through_at, checked_at = excluded.checked_at",
        params![chat_id, through_at, checked_at],
    )?;
    Ok(())
}

/// Tutor chats with anything new since `after` and not looked at since: the ones a session pass reads.
pub fn tutor_chats_to_learn(c: &Connection, after: Ms) -> ApiResult<Vec<ChatRow>> {
    all(
        c,
        "SELECT ch.* FROM chats ch LEFT JOIN learning_sessions s ON s.chat_id = ch.id \
         WHERE ch.role = ?1 AND ch.updated_at > ?2 AND (s.checked_at IS NULL OR ch.updated_at > s.checked_at) \
         ORDER BY ch.updated_at",
        params![enc(&ChatRole::Tutor), after],
        chat_row,
    )
}

/// "Why does that work?" side threads opened from this chat after `after`.
pub fn why_branches(c: &Connection, chat_id: &str, after: Ms) -> ApiResult<u32> {
    Ok(c.query_row(
        "SELECT COUNT(*) FROM chats b WHERE b.parent_id = ?1 AND b.created_at > ?2 AND EXISTS \
         (SELECT 1 FROM chat_messages m WHERE m.chat_id = b.id AND m.author = ?3 AND m.text = ?4)",
        params![chat_id, after, enc(&Author::Learner), WHY_DOES_THAT_WORK],
        |r| r.get(0),
    )?)
}

/// What "Why does that work?" under a lesson step asks in its side thread.
pub const WHY_DOES_THAT_WORK: &str = "Why does that work?";

/// Signed in as `me` with `token` (skipping no longer applies). The first sign-in here with a profile made on this
/// computer asks what to do with it.
pub fn sign_in(c: &Connection, token: &str, me: &Me) -> ApiResult<()> {
    c.execute(
        "UPDATE account SET token = ?1, me_json = ?2, skipped = 0, \
         profile_offer = CASE WHEN profile_offer = ?3 AND local_json IS NOT NULL THEN ?4 ELSE profile_offer END \
         WHERE id = 1",
        params![token, to_json(me), OFFER_NEVER, OFFER_ASK],
    )?;
    Ok(())
}

pub fn set_me(c: &Connection, me: &Me) -> ApiResult<()> {
    c.execute("UPDATE account SET me_json = ?1 WHERE id = 1 AND token IS NOT NULL", [to_json(me)])?;
    Ok(())
}

pub fn sign_out(c: &Connection) -> ApiResult<()> {
    c.execute("UPDATE account SET token = NULL, me_json = NULL WHERE id = 1", [])?;
    Ok(())
}

pub fn skip_account(c: &Connection) -> ApiResult<()> {
    c.execute("UPDATE account SET skipped = 1 WHERE id = 1", [])?;
    Ok(())
}

// ───────────────────────────── profile listing queue ─────────────────────────────

/// What a profile listing should become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingAction {
    /// Listed with the course's current title, units and visibility.
    Put,
    /// Off the profile.
    Delete,
}

/// One waiting listing change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedListing {
    pub share_id: String,
    pub course_id: String,
    pub action: ListingAction,
    pub attempts: u32,
}

/// Queues `action` for the share, replacing whatever was waiting for it, to be tried at once.
pub fn queue_listing(c: &Connection, share_id: &str, course_id: &str, action: ListingAction) -> ApiResult<()> {
    let action = if action == ListingAction::Put { "put" } else { "delete" };
    c.execute(
        "INSERT INTO listing_queue (share_id, course_id, action) VALUES (?1, ?2, ?3) \
         ON CONFLICT(share_id) DO UPDATE SET course_id = ?2, action = ?3, attempts = 0, next_at = 0, error = ''",
        params![share_id, course_id, action],
    )?;
    Ok(())
}

/// The changes due by `now`, oldest share first.
pub fn due_listings(c: &Connection, now: Ms) -> ApiResult<Vec<QueuedListing>> {
    all(
        c,
        "SELECT share_id, course_id, action, attempts FROM listing_queue WHERE next_at <= ?1 ORDER BY next_at, share_id",
        [now],
        |r| {
            Ok(QueuedListing {
                share_id: r.get(0)?,
                course_id: r.get(1)?,
                action: if r.get::<_, String>(2)? == "put" { ListingAction::Put } else { ListingAction::Delete },
                attempts: r.get(3)?,
            })
        },
    )
}

/// The change went through, unless another was queued for the share since it was read.
pub fn listing_done(c: &Connection, done: &QueuedListing) -> ApiResult<()> {
    let action = if done.action == ListingAction::Put { "put" } else { "delete" };
    c.execute("DELETE FROM listing_queue WHERE share_id = ?1 AND action = ?2", params![done.share_id, action])?;
    Ok(())
}

/// Not this time: try again at `next_at`.
pub fn listing_failed(c: &Connection, share_id: &str, error: &str, next_at: Ms) -> ApiResult<()> {
    c.execute(
        "UPDATE listing_queue SET attempts = attempts + 1, next_at = ?2, error = ?3 WHERE share_id = ?1",
        params![share_id, next_at, error],
    )?;
    Ok(())
}

/// Drops whatever was waiting for the share (it was just done directly).
pub fn unqueue_listing(c: &Connection, share_id: &str) -> ApiResult<()> {
    c.execute("DELETE FROM listing_queue WHERE share_id = ?1", [share_id])?;
    Ok(())
}

/// Everything waiting is tried again now (after signing in).
pub fn retry_listings_now(c: &Connection) -> ApiResult<()> {
    c.execute("UPDATE listing_queue SET next_at = 0", [])?;
    Ok(())
}

pub fn pending_listings(c: &Connection) -> ApiResult<u32> {
    Ok(c.query_row("SELECT COUNT(*) FROM listing_queue", [], |r| r.get(0))?)
}

// ───────────────────────────── origins (sharing) ─────────────────────────────

/// Tables whose rows can come from a share.
#[derive(Debug, Clone, Copy)]
pub enum Shared {
    Units,
    Cards,
    Quizzes,
    Sources,
    Chats,
}

impl Shared {
    const ALL: [Shared; 5] = [Shared::Units, Shared::Cards, Shared::Quizzes, Shared::Sources, Shared::Chats];

    fn table(self) -> &'static str {
        match self {
            Shared::Units => "units",
            Shared::Cards => "cards",
            Shared::Quizzes => "quizzes",
            Shared::Sources => "sources",
            Shared::Chats => "chats",
        }
    }
}

/// Sets a row's origin (key, content hash), or clears it with `None` (the row becomes the learner's own).
pub fn set_origin(c: &Connection, t: Shared, id: &str, origin: Option<(&str, &str)>) -> ApiResult<()> {
    let sql = format!("UPDATE {} SET origin_key = ?2, origin_hash = ?3 WHERE id = ?1", t.table());
    c.prepare_cached(&sql)?.execute(params![id, origin.map(|o| o.0), origin.map(|o| o.1)])?;
    Ok(())
}

/// Every imported row of a course: local id → origin.
pub fn origins(c: &Connection, course_id: &str) -> ApiResult<cram_core::share::Origins> {
    let mut out = cram_core::share::Origins::new();
    for t in Shared::ALL {
        let sql = format!(
            "SELECT id, origin_key, origin_hash FROM {} WHERE course_id = ?1 AND origin_key IS NOT NULL",
            t.table()
        );
        let mut stmt = c.prepare_cached(&sql)?;
        let rows = stmt.query_map([course_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
        })?;
        for row in rows {
            let (id, key, hash) = row?;
            out.insert(id, cram_core::share::OriginRef { key, hash: hash.unwrap_or_default() });
        }
    }
    Ok(out)
}

// ───────────────────────────── sources ─────────────────────────────

pub fn sources(c: &Connection, course_id: &str) -> ApiResult<Vec<Source>> {
    all(c, "SELECT * FROM sources WHERE course_id = ?1 ORDER BY added_at, name", [course_id], source_row)
}

/// The sources agents may be told about and open: every file, and links the learner allowed that are public web
/// addresses ([`crate::links::check`]).
pub fn agent_sources(c: &Connection, course_id: &str) -> ApiResult<Vec<Source>> {
    Ok(sources(c, course_id)?.into_iter().filter(crate::links::agents_may_open).collect())
}

pub fn source(c: &Connection, id: &str) -> ApiResult<Source> {
    one(c, "SELECT * FROM sources WHERE id = ?1", [id], source_row, "Source")
}

pub fn insert_source(c: &Connection, x: &Source) -> ApiResult<()> {
    c.execute(
        "INSERT INTO sources (id, course_id, name, kind, path, bytes, added_at, accepted, priority, note) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            x.id,
            x.course_id,
            x.name,
            enc(&x.kind),
            x.path,
            i64::try_from(x.bytes).unwrap_or(i64::MAX),
            x.added_at,
            x.accepted,
            x.priority,
            x.note
        ],
    )?;
    Ok(())
}

/// The learner allowed agents to open this source.
pub fn accept_source(c: &Connection, id: &str) -> ApiResult<Source> {
    c.execute("UPDATE sources SET accepted = 1 WHERE id = ?1", [id])?;
    source(c, id)
}

/// The learner's marks on a source: a field left `None` stays as it was. The note arrives checked and trimmed.
pub fn set_source_marks(c: &Connection, id: &str, priority: Option<bool>, note: Option<&str>) -> ApiResult<Source> {
    c.execute(
        "UPDATE sources SET priority = COALESCE(?2, priority), note = COALESCE(?3, note) WHERE id = ?1",
        params![id, priority, note],
    )?;
    source(c, id)
}

pub fn delete_source(c: &Connection, id: &str) -> ApiResult<()> {
    c.execute("DELETE FROM sources WHERE id = ?1", [id])?;
    Ok(())
}

// ───────────────────────────── units and prereqs ─────────────────────────────

/// Units with their local flag (Must cover / Not on my exam) and whether the learner is struggling with it: marked on
/// its panel, or on one of its Find what you know questions.
const UNITS: &str = "SELECT u.*, f.flag AS flag, (u.marked_struggling = 1 OR EXISTS (SELECT 1 FROM priming_questions p \
     WHERE p.unit_id = u.id AND p.struggling = 1)) AS struggling FROM units u \
     LEFT JOIN course_unit_flags f ON f.unit_id = u.id";

pub fn units(c: &Connection, course_id: &str) -> ApiResult<Vec<Unit>> {
    all(c, &format!("{UNITS} WHERE u.course_id = ?1 ORDER BY u.created_at, u.rowid"), [course_id], unit_row)
}

pub fn unit(c: &Connection, id: &str) -> ApiResult<Unit> {
    one(c, &format!("{UNITS} WHERE u.id = ?1"), [id], unit_row, "Unit")
}

/// Sets (or clears, with `None`) a unit's flag.
pub fn set_unit_flag(c: &Connection, u: &Unit, flag: Option<UnitFlag>) -> ApiResult<()> {
    match flag {
        Some(f) => c.execute(
            "INSERT INTO course_unit_flags (unit_id, course_id, flag) VALUES (?1, ?2, ?3) \
             ON CONFLICT(unit_id) DO UPDATE SET flag = excluded.flag",
            params![u.id, u.course_id, enc(&f)],
        )?,
        None => c.execute("DELETE FROM course_unit_flags WHERE unit_id = ?1", [&u.id])?,
    };
    Ok(())
}

pub fn insert_unit(c: &Connection, u: &Unit) -> ApiResult<()> {
    c.execute(
        "INSERT INTO units (id, course_id, title, summary, objectives, est_minutes, weight, source_refs, module, pos, \
         tested_out, mastered_at, started_at, created_at, prior_json) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![
            u.id,
            u.course_id,
            u.title,
            u.summary,
            to_json(&u.objectives),
            u.est_minutes,
            u.weight,
            to_json(&u.source_refs),
            u.module,
            u.pos.as_ref().map(to_json),
            u.tested_out,
            u.mastered_at,
            u.started_at,
            u.created_at,
            u.prior.as_ref().map(to_json)
        ],
    )?;
    Ok(())
}

pub fn update_unit(c: &Connection, u: &Unit) -> ApiResult<()> {
    c.execute(
        "UPDATE units SET title=?2, summary=?3, objectives=?4, est_minutes=?5, weight=?6, source_refs=?7, module=?8, \
         pos=?9, tested_out=?10, mastered_at=?11, started_at=?12, prior_json=?13 WHERE id=?1",
        params![
            u.id,
            u.title,
            u.summary,
            to_json(&u.objectives),
            u.est_minutes,
            u.weight,
            to_json(&u.source_refs),
            u.module,
            u.pos.as_ref().map(to_json),
            u.tested_out,
            u.mastered_at,
            u.started_at,
            u.prior.as_ref().map(to_json)
        ],
    )?;
    Ok(())
}

/// Deletes a unit; its cards and prereqs cascade, and chats drop it from their attachments.
pub fn delete_unit(c: &Connection, u: &Unit) -> ApiResult<()> {
    c.execute("DELETE FROM units WHERE id = ?1", [&u.id])?;
    for mut row in chats(c, &u.course_id)? {
        if row.chat.unit_ids.contains(&u.id) {
            row.chat.unit_ids.retain(|x| x != &u.id);
            c.execute(
                "UPDATE chats SET unit_ids = ?2 WHERE id = ?1",
                params![row.chat.id, to_json(&row.chat.unit_ids)],
            )?;
        }
    }
    Ok(())
}

pub fn prereqs(c: &Connection, course_id: &str) -> ApiResult<Vec<Prereq>> {
    all(c, "SELECT from_id, to_id FROM prereqs WHERE course_id = ?1 ORDER BY rowid", [course_id], |r| {
        Ok(Prereq { from: r.get(0)?, to: r.get(1)? })
    })
}

pub fn insert_prereq(c: &Connection, course_id: &str, p: &Prereq) -> ApiResult<()> {
    c.execute(
        "INSERT OR IGNORE INTO prereqs (course_id, from_id, to_id) VALUES (?1, ?2, ?3)",
        params![course_id, p.from, p.to],
    )?;
    Ok(())
}

pub fn delete_prereq(c: &Connection, p: &Prereq) -> ApiResult<bool> {
    Ok(c.execute("DELETE FROM prereqs WHERE from_id = ?1 AND to_id = ?2", params![p.from, p.to])? > 0)
}

// ───────────────────────────── cards and logs ─────────────────────────────

pub fn cards(c: &Connection, course_id: &str) -> ApiResult<Vec<Card>> {
    all(c, "SELECT * FROM cards WHERE course_id = ?1 ORDER BY created_at, rowid", [course_id], card_row)
}

pub fn unit_cards(c: &Connection, unit_id: &str) -> ApiResult<Vec<Card>> {
    all(c, "SELECT * FROM cards WHERE unit_id = ?1 ORDER BY created_at, rowid", [unit_id], card_row)
}

pub fn card(c: &Connection, id: &str) -> ApiResult<Card> {
    one(c, "SELECT * FROM cards WHERE id = ?1", [id], card_row, "Card")
}

pub fn insert_card(c: &Connection, course_id: &str, x: &Card) -> ApiResult<()> {
    c.execute(
        "INSERT INTO cards (id, course_id, unit_id, kind, front, back, explanation, hint, source_locator, memory, \
         suspended, leech, origin, created_at, provenance_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![
            x.id,
            course_id,
            x.unit_id,
            enc(&x.kind),
            x.front,
            x.back,
            x.explanation,
            x.hint,
            x.source_locator,
            to_json(&x.memory),
            x.suspended,
            x.leech,
            enc(&x.origin),
            x.created_at,
            x.provenance.as_ref().map(to_json)
        ],
    )?;
    Ok(())
}

pub fn update_card(c: &Connection, x: &Card) -> ApiResult<()> {
    c.execute(
        "UPDATE cards SET kind=?2, front=?3, back=?4, explanation=?5, hint=?6, source_locator=?7, memory=?8, \
         suspended=?9, leech=?10, provenance_json=?11 WHERE id=?1",
        params![
            x.id,
            enc(&x.kind),
            x.front,
            x.back,
            x.explanation,
            x.hint,
            x.source_locator,
            to_json(&x.memory),
            x.suspended,
            x.leech,
            x.provenance.as_ref().map(to_json)
        ],
    )?;
    Ok(())
}

pub fn delete_card(c: &Connection, id: &str) -> ApiResult<()> {
    if c.execute("DELETE FROM cards WHERE id = ?1", [id])? == 0 {
        return Err(ApiErr::not_found("Card"));
    }
    Ok(())
}

pub fn card_course(c: &Connection, card_id: &str) -> ApiResult<String> {
    c.query_row("SELECT course_id FROM cards WHERE id = ?1", [card_id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| ApiErr::not_found("Card"))
}

pub fn logs(c: &Connection, course_id: &str) -> ApiResult<Vec<ReviewLog>> {
    all(c, "SELECT * FROM review_logs WHERE course_id = ?1 ORDER BY at", [course_id], log_row)
}

pub fn insert_log(c: &Connection, course_id: &str, l: &ReviewLog) -> ApiResult<()> {
    c.execute(
        "INSERT INTO review_logs (id, course_id, card_id, unit_id, at, rating, confidence, response, predicted, \
         elapsed_ms, confident_error) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            l.id,
            course_id,
            l.card_id,
            l.unit_id,
            l.at,
            enc(&l.rating),
            l.confidence.as_ref().map(enc),
            l.response,
            l.predicted,
            l.elapsed_ms,
            l.confident_error
        ],
    )?;
    Ok(())
}

/// Every course's review logs, oldest first: the learner's pooled history for fitting the scheduler.
pub fn all_logs(c: &Connection) -> ApiResult<Vec<ReviewLog>> {
    all(c, "SELECT * FROM review_logs ORDER BY at, rowid", [], log_row)
}

pub fn review_count(c: &Connection) -> ApiResult<u32> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM review_logs", [], |r| r.get(0))?;
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}

// ───────────────────────────── scheduler (app_settings) ─────────────────────────────

/// The learner's scheduler as stored: fitted weights (None = defaults), when and how much better they predict, and
/// the review count at the last fit.
#[derive(Debug, Clone)]
pub struct SchedulerRow {
    pub weights: Option<Weights>,
    pub fitted_at: Option<Ms>,
    pub improvement: Option<f64>,
    pub fit_reviews: u32,
}

pub fn scheduler(c: &Connection) -> ApiResult<SchedulerRow> {
    let (params, fitted_at, improvement, fit_reviews): (Option<String>, Option<Ms>, Option<f64>, i64) = c.query_row(
        "SELECT scheduler_params, fitted_at, improvement, fit_reviews FROM app_settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let weights = match params {
        None => None,
        Some(json) => {
            let w: Vec<f64> = serde_json::from_str(&json)
                .map_err(|e| ApiErr::internal(format!("Stored scheduler parameters are unreadable: {e}")))?;
            Some(Weights::try_from(w).map_err(|w| {
                ApiErr::internal(format!("Stored scheduler parameters have {} weights, not 34", w.len()))
            })?)
        }
    };
    Ok(SchedulerRow { weights, fitted_at, improvement, fit_reviews: u32::try_from(fit_reviews).unwrap_or(0) })
}

/// The learner's scheduler weights: fitted, else the FSRS-7 defaults.
pub fn weights(c: &Connection) -> ApiResult<Weights> {
    Ok(scheduler(c)?.weights.unwrap_or(fsrs::DEFAULT_WEIGHTS))
}

/// Records a fit: the review count it ran at, and the adopted weights if they beat the defaults.
pub fn record_fit(c: &Connection, fit_reviews: u32, adopted: Option<(&Weights, Ms, f64)>) -> ApiResult<()> {
    c.execute("UPDATE app_settings SET fit_reviews = ?1 WHERE id = 1", [fit_reviews])?;
    if let Some((w, at, improvement)) = adopted {
        c.execute(
            "UPDATE app_settings SET scheduler_params = ?1, fitted_at = ?2, improvement = ?3 WHERE id = 1",
            params![to_json(&w.to_vec()), at, improvement],
        )?;
    }
    Ok(())
}

// ───────────────────────────── quizzes ─────────────────────────────

pub fn quizzes(c: &Connection, course_id: &str) -> ApiResult<Vec<Quiz>> {
    all(c, "SELECT * FROM quizzes WHERE course_id = ?1 ORDER BY created_at DESC, rowid DESC", [course_id], quiz_row)
}

pub fn quiz(c: &Connection, id: &str) -> ApiResult<Quiz> {
    one(c, "SELECT * FROM quizzes WHERE id = ?1", [id], quiz_row, "Quiz")
}

pub fn insert_quiz(c: &Connection, q: &Quiz) -> ApiResult<()> {
    c.execute(
        "INSERT INTO quizzes (id, course_id, title, config, status, questions, answers, score, passed, created_at, \
         started_at, finished_at, error, plan) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![
            q.id,
            q.course_id,
            q.title,
            to_json(&q.config),
            enc(&q.status),
            to_json(&q.questions),
            to_json(&q.answers),
            q.score,
            q.passed,
            q.created_at,
            q.started_at,
            q.finished_at,
            q.error,
            to_json(&q.plan)
        ],
    )?;
    Ok(())
}

pub fn update_quiz(c: &Connection, q: &Quiz) -> ApiResult<()> {
    c.execute(
        "UPDATE quizzes SET title=?2, config=?3, status=?4, questions=?5, answers=?6, score=?7, passed=?8, \
         started_at=?9, finished_at=?10, error=?11, plan=?12 WHERE id=?1",
        params![
            q.id,
            q.title,
            to_json(&q.config),
            enc(&q.status),
            to_json(&q.questions),
            to_json(&q.answers),
            q.score,
            q.passed,
            q.started_at,
            q.finished_at,
            q.error,
            to_json(&q.plan)
        ],
    )?;
    Ok(())
}

pub fn delete_quiz(c: &Connection, id: &str) -> ApiResult<()> {
    if c.execute("DELETE FROM quizzes WHERE id = ?1", [id])? == 0 {
        return Err(ApiErr::not_found("Quiz"));
    }
    Ok(())
}

/// Quizzes left Writing by a previous run can never finish: mark them failed.
pub fn fail_orphaned_quizzes(c: &Connection) -> ApiResult<()> {
    c.execute(
        "UPDATE quizzes SET status = 'failed', error = 'CRAM was closed while the questions were being written.' \
         WHERE status = 'writing'",
        [],
    )?;
    Ok(())
}

// ───────────────────────────── chats ─────────────────────────────

pub fn chats(c: &Connection, course_id: &str) -> ApiResult<Vec<ChatRow>> {
    all(c, "SELECT * FROM chats WHERE course_id = ?1 ORDER BY created_at, rowid", [course_id], chat_row)
}

pub fn chat(c: &Connection, id: &str) -> ApiResult<ChatRow> {
    one(c, "SELECT * FROM chats WHERE id = ?1", [id], chat_row, "Chat")
}

pub fn insert_chat(c: &Connection, row: &ChatRow) -> ApiResult<()> {
    let x = &row.chat;
    c.execute(
        "INSERT INTO chats (id, course_id, title, role, unit_ids, parent_id, excerpt, branch_message_id, status, error, \
         session_file, created_at, updated_at, effort, mode, strictness) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            x.id,
            x.course_id,
            x.title,
            enc(&x.role),
            to_json(&x.unit_ids),
            x.parent_id,
            x.excerpt,
            x.branch_message_id,
            enc(&x.status),
            x.error,
            row.session_file,
            x.created_at,
            x.updated_at,
            enc(&x.effort),
            x.mode,
            x.strictness
        ],
    )?;
    Ok(())
}

pub fn update_chat(c: &Connection, x: &Chat) -> ApiResult<()> {
    c.execute(
        "UPDATE chats SET title=?2, unit_ids=?3, status=?4, error=?5, updated_at=?6, effort=?7, mode=?8, strictness=?9 \
         WHERE id=?1",
        params![
            x.id,
            x.title,
            to_json(&x.unit_ids),
            enc(&x.status),
            x.error,
            x.updated_at,
            enc(&x.effort),
            x.mode,
            x.strictness
        ],
    )?;
    Ok(())
}

/// Answers whether anything changed.
pub fn set_chat_status(c: &Connection, id: &str, status: ChatStatus, error: &str, at: Ms) -> ApiResult<bool> {
    let n = c.execute(
        "UPDATE chats SET status=?2, error=?3, updated_at=?4 WHERE id=?1 AND (status != ?2 OR error != ?3)",
        params![id, enc(&status), error, at],
    )?;
    Ok(n > 0)
}

pub fn set_session_file(c: &Connection, id: &str, file: &str) -> ApiResult<()> {
    c.execute("UPDATE chats SET session_file=?2 WHERE id=?1", params![id, file])?;
    Ok(())
}

/// The chat with every branch under it, as a recursive `tree(id)` CTE over `?1`.
const CHAT_TREE: &str = "WITH RECURSIVE tree(id) AS (SELECT id FROM chats WHERE id = ?1 \
                         UNION SELECT chats.id FROM chats JOIN tree ON chats.parent_id = tree.id)";

/// The pictures in the chat's messages and in every branch under it, to delete with them.
pub fn chat_tree_images(c: &Connection, id: &str) -> ApiResult<Vec<ChatImage>> {
    let lists = all(
        c,
        &format!("{CHAT_TREE} SELECT images FROM chat_messages WHERE chat_id IN tree AND images IS NOT NULL"),
        [id],
        |r| r.get::<_, String>(0),
    )?;
    let mut images = Vec::new();
    for list in lists {
        images.extend(serde_json::from_str::<Vec<ChatImage>>(&list)?);
    }
    Ok(images)
}

/// Deletes the chat and every branch under it; answers the deleted rows (the chat first).
pub fn delete_chat(c: &Connection, id: &str) -> ApiResult<Vec<ChatRow>> {
    let rows = all(
        c,
        &format!("{CHAT_TREE} SELECT * FROM chats WHERE id IN tree ORDER BY id != ?1, created_at"),
        [id],
        chat_row,
    )?;
    if rows.is_empty() {
        return Err(ApiErr::not_found("Chat"));
    }
    c.execute(&format!("{CHAT_TREE} DELETE FROM chats WHERE id IN tree"), [id])?;
    Ok(rows)
}

/// No process survives a restart: every chat starts Idle (errors are kept).
pub fn reset_chat_statuses(c: &Connection) -> ApiResult<()> {
    c.execute("UPDATE chats SET status = 'idle' WHERE status IN ('ready', 'working', 'asking')", [])?;
    Ok(())
}

pub fn messages(c: &Connection, chat_id: &str) -> ApiResult<Vec<ChatMessage>> {
    all(c, "SELECT * FROM chat_messages WHERE chat_id = ?1 ORDER BY seq", [chat_id], message_row)
}

pub fn message(c: &Connection, id: &str) -> ApiResult<ChatMessage> {
    one(c, "SELECT * FROM chat_messages WHERE id = ?1", [id], message_row, "Message")
}

pub fn message_by_widget(c: &Connection, widget_id: &str) -> ApiResult<ChatMessage> {
    one(c, "SELECT * FROM chat_messages WHERE widget_id = ?1", [widget_id], message_row, "Question")
}

pub fn message_by_lesson(c: &Connection, lesson_id: &str) -> ApiResult<ChatMessage> {
    one(c, "SELECT * FROM chat_messages WHERE lesson_id = ?1", [lesson_id], message_row, "Lesson step")
}

/// The chat's lesson plan message, if the tutor set one.
pub fn outline_message(c: &Connection, chat_id: &str) -> ApiResult<Option<ChatMessage>> {
    Ok(c.query_row(
        "SELECT * FROM chat_messages WHERE chat_id = ?1 AND outline IS NOT NULL ORDER BY seq DESC LIMIT 1",
        [chat_id],
        message_row,
    )
    .optional()?)
}

pub fn insert_message(c: &Connection, m: &ChatMessage) -> ApiResult<()> {
    c.execute(
        "INSERT INTO chat_messages (id, chat_id, author, text, tool, widget, widget_id, at, entry_id, lesson, \
         lesson_id, outline, images) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            m.id,
            m.chat_id,
            enc(&m.author),
            m.text,
            m.tool.as_ref().map(to_json),
            m.widget.as_ref().map(to_json),
            m.widget.as_ref().map(|w| w.id.clone()),
            m.at,
            m.entry_id,
            m.lesson.as_ref().map(to_json),
            m.lesson.as_ref().map(|l| l.id.clone()),
            m.outline.as_ref().map(to_json),
            (!m.images.is_empty()).then(|| to_json(&m.images)),
        ],
    )?;
    c.execute("UPDATE chats SET updated_at = ?2 WHERE id = ?1", params![m.chat_id, m.at])?;
    Ok(())
}

pub fn update_message(c: &Connection, m: &ChatMessage) -> ApiResult<()> {
    c.execute(
        "UPDATE chat_messages SET text=?2, tool=?3, widget=?4, entry_id=?5, lesson=?6, outline=?7 WHERE id=?1",
        params![
            m.id,
            m.text,
            m.tool.as_ref().map(to_json),
            m.widget.as_ref().map(to_json),
            m.entry_id,
            m.lesson.as_ref().map(to_json),
            m.outline.as_ref().map(to_json),
        ],
    )?;
    Ok(())
}

/// Keeps a chat question's right choice and why with it, so it can be graded whenever the answer comes.
pub fn set_widget_key(c: &Connection, widget_id: &str, key: &str, why: &str) -> ApiResult<()> {
    c.execute(
        "UPDATE chat_messages SET widget_key = ?2, widget_why = ?3 WHERE widget_id = ?1",
        params![widget_id, key, why],
    )?;
    Ok(())
}

/// A chat question's right choice and why; `None` when it has no key (free text, or asked before keys were kept).
pub fn widget_key(c: &Connection, widget_id: &str) -> ApiResult<Option<(String, String)>> {
    let row: Option<(String, String)> = c
        .query_row("SELECT widget_key, widget_why FROM chat_messages WHERE widget_id = ?1", [widget_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    Ok(row.filter(|(key, _)| !key.trim().is_empty()))
}

pub fn set_entry_id(c: &Connection, message_id: &str, entry_id: &str) -> ApiResult<()> {
    c.execute("UPDATE chat_messages SET entry_id=?2 WHERE id=?1", params![message_id, entry_id])?;
    Ok(())
}

// ───────────────────────────── day overrides ─────────────────────────────

pub fn overrides(c: &Connection, course_id: &str) -> ApiResult<Vec<DayOverride>> {
    all(c, "SELECT day, minutes FROM day_overrides WHERE course_id = ?1 ORDER BY day", [course_id], |r| {
        Ok(DayOverride { day: r.get(0)?, minutes: r.get(1)? })
    })
}

pub fn replace_overrides(c: &mut Connection, course_id: &str, list: &[DayOverride]) -> ApiResult<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM day_overrides WHERE course_id = ?1", [course_id])?;
    for o in list {
        tx.execute(
            "INSERT OR REPLACE INTO day_overrides (course_id, day, minutes) VALUES (?1, ?2, ?3)",
            params![course_id, o.day, o.minutes],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ───────────────────────────── priming ─────────────────────────────

/// A priming session as stored: the wire `PrimingSession` is built from it by `priming::session_out`.
#[derive(Debug, Clone)]
pub struct SessionRow {
    pub id: Id,
    pub course_id: Id,
    pub mode: PrimingMode,
    pub status: PrimingSessionStatus,
    pub unit_ids: Vec<Id>,
    pub beliefs: Vec<UnitBelief>,
    pub current_id: Option<Id>,
    /// Bank question ids asked so far, in order.
    pub asked: Vec<Id>,
    /// The course's priming status before the session.
    pub previous: PrimingStatus,
    pub plan_minutes_before: u32,
    pub error: String,
    pub created_at: Ms,
}

fn session_row(r: &Row) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        id: r.get("id")?,
        course_id: r.get("course_id")?,
        mode: dec(r.get("mode")?)?,
        status: dec(r.get("status")?)?,
        unit_ids: from_json(r.get("unit_ids")?)?,
        beliefs: from_json(r.get("beliefs")?)?,
        current_id: r.get("current_id")?,
        asked: from_json(r.get("asked")?)?,
        previous: dec(r.get("previous")?)?,
        plan_minutes_before: r.get("plan_minutes_before")?,
        error: r.get("error")?,
        created_at: r.get("created_at")?,
    })
}

pub fn insert_session(c: &Connection, s: &SessionRow) -> ApiResult<()> {
    c.execute(
        "INSERT INTO priming_sessions (id, course_id, mode, status, unit_ids, beliefs, current_id, asked, previous, \
         plan_minutes_before, error, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            s.id,
            s.course_id,
            enc(&s.mode),
            enc(&s.status),
            to_json(&s.unit_ids),
            to_json(&s.beliefs),
            s.current_id,
            to_json(&s.asked),
            enc(&s.previous),
            s.plan_minutes_before,
            s.error,
            s.created_at
        ],
    )?;
    Ok(())
}

pub fn update_session(c: &Connection, s: &SessionRow) -> ApiResult<()> {
    c.execute(
        "UPDATE priming_sessions SET status=?2, beliefs=?3, current_id=?4, asked=?5, error=?6 WHERE id=?1",
        params![s.id, enc(&s.status), to_json(&s.beliefs), s.current_id, to_json(&s.asked), s.error],
    )?;
    Ok(())
}

pub fn session(c: &Connection, id: &str) -> ApiResult<SessionRow> {
    one(c, "SELECT * FROM priming_sessions WHERE id = ?1", [id], session_row, "Priming session")
}

/// Sessions of a course still Preparing or Ready, newest first.
pub fn open_sessions(c: &Connection, course_id: &str) -> ApiResult<Vec<SessionRow>> {
    all(
        c,
        "SELECT * FROM priming_sessions WHERE course_id = ?1 AND status IN ('preparing', 'ready') \
         ORDER BY created_at DESC, rowid DESC",
        [course_id],
        session_row,
    )
}

fn bank_row(r: &Row) -> rusqlite::Result<cram_core::priming::BankQuestion> {
    Ok(cram_core::priming::BankQuestion {
        id: r.get("id")?,
        unit_id: r.get("unit_id")?,
        tier: dec(r.get("tier")?)?,
        kind: dec(r.get("kind")?)?,
        prompt: r.get("prompt")?,
        choices: from_json(r.get("choices")?)?,
        answer: r.get("answer")?,
        tolerance: r.get("tolerance")?,
        explanation: r.get("explanation")?,
        objective: r.get("objective")?,
    })
}

/// The course's whole priming question bank (stale questions included), in the order it was written.
pub fn bank(c: &Connection, course_id: &str) -> ApiResult<Vec<cram_core::priming::BankQuestion>> {
    all(c, "SELECT * FROM priming_questions WHERE course_id = ?1 ORDER BY created_at, rowid", [course_id], bank_row)
}

/// A bank question with what decides whether it is still fresh.
pub struct BankRow {
    pub question: cram_core::priming::BankQuestion,
    /// The unit's content hash when the question was written; '' for questions written before hashes existed.
    pub unit_hash: String,
    pub created_at: Ms,
    /// Some session has an answer to it (then it is kept even when stale: the answer still counts).
    pub answered: bool,
    /// The learner said they're struggling with it. The question is fine and can be asked again.
    pub struggling: bool,
}

fn bank_full_row(r: &Row) -> rusqlite::Result<BankRow> {
    Ok(BankRow {
        question: bank_row(r)?,
        unit_hash: r.get("unit_hash")?,
        created_at: r.get("created_at")?,
        answered: r.get("answered")?,
        struggling: r.get("struggling")?,
    })
}

pub fn bank_rows(c: &Connection, course_id: &str) -> ApiResult<Vec<BankRow>> {
    all(
        c,
        "SELECT q.*, EXISTS (SELECT 1 FROM priming_answers a WHERE a.question_id = q.id) AS answered \
         FROM priming_questions q WHERE q.course_id = ?1 ORDER BY q.created_at, q.rowid",
        [course_id],
        bank_full_row,
    )
}

pub fn insert_bank_question(
    c: &Connection,
    course_id: &str,
    q: &cram_core::priming::BankQuestion,
    unit_hash: &str,
    at: Ms,
) -> ApiResult<()> {
    c.execute(
        "INSERT INTO priming_questions (id, course_id, unit_id, tier, kind, prompt, choices, answer, tolerance, \
         explanation, objective, created_at, unit_hash) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            q.id,
            course_id,
            q.unit_id,
            enc(&q.tier),
            enc(&q.kind),
            q.prompt,
            to_json(&q.choices),
            q.answer,
            q.tolerance,
            q.explanation,
            q.objective,
            at,
            unit_hash
        ],
    )?;
    Ok(())
}

pub fn delete_bank_question(c: &Connection, id: &str) -> ApiResult<()> {
    c.execute("DELETE FROM priming_questions WHERE id = ?1", [id])?;
    Ok(())
}

pub fn set_bank_hash(c: &Connection, id: &str, unit_hash: &str) -> ApiResult<()> {
    c.execute("UPDATE priming_questions SET unit_hash = ?2 WHERE id = ?1", params![id, unit_hash])?;
    Ok(())
}

/// "I'm struggling with this" on a question: stored on the question, so the tutor knows where it got hard.
pub fn set_struggling(c: &Connection, id: &str, struggling: bool) -> ApiResult<()> {
    c.execute("UPDATE priming_questions SET struggling = ?2 WHERE id = ?1", params![id, struggling])?;
    Ok(())
}

/// Taking "I'm struggling with this" back: the mark comes off the question's whole unit, so no other question of it
/// (and not the unit's own mark) keeps the unit marked.
pub fn clear_unit_struggling(c: &Connection, question_id: &str) -> ApiResult<()> {
    let unit: Option<String> =
        c.query_row("SELECT unit_id FROM priming_questions WHERE id = ?1", [question_id], |r| r.get(0)).optional()?;
    if let Some(unit) = unit {
        set_unit_struggling(c, &unit, false)?;
    }
    Ok(())
}

/// "I'm struggling with this" on a whole unit (its panel). Taking it back clears every mark the unit has, on the unit
/// and on its questions.
pub fn set_unit_struggling(c: &Connection, unit_id: &str, struggling: bool) -> ApiResult<()> {
    c.execute("UPDATE units SET marked_struggling = ?2 WHERE id = ?1", params![unit_id, struggling])?;
    if !struggling {
        c.execute("UPDATE priming_questions SET struggling = 0 WHERE struggling = 1 AND unit_id = ?1", [unit_id])?;
    }
    Ok(())
}

/// The course's units the learner said they're struggling with (on the unit, or on any of its questions).
pub fn struggling_units(c: &Connection, course_id: &str) -> ApiResult<HashSet<Id>> {
    let mut stmt = c.prepare_cached(
        "SELECT unit_id FROM priming_questions WHERE course_id = ?1 AND struggling = 1 \
         UNION SELECT id FROM units WHERE course_id = ?1 AND marked_struggling = 1",
    )?;
    let ids = stmt.query_map([course_id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?;
    Ok(ids)
}

/// When agents edited units by title, from the chats' tool lines ("Updated <title>"): (at, title).
pub fn agent_unit_edits(c: &Connection, course_id: &str) -> ApiResult<Vec<(Ms, String)>> {
    let mut stmt = c.prepare_cached(
        "SELECT m.at, json_extract(m.tool, '$.summary') FROM chat_messages m JOIN chats ch ON ch.id = m.chat_id \
         WHERE ch.course_id = ?1 AND json_extract(m.tool, '$.name') = 'update_unit' \
         AND json_extract(m.tool, '$.ok') = 1",
    )?;
    let rows = stmt
        .query_map([course_id], |r| Ok((r.get::<_, Ms>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter_map(|(at, s)| s.strip_prefix("Updated ").map(|t| (at, t.to_owned()))).collect())
}

/// One answer in a priming session.
#[derive(Debug, Clone)]
pub struct PrimingAnswerRow {
    pub session_id: Id,
    pub question_id: Id,
    pub unit_id: Id,
    pub response: String,
    pub correct: bool,
    pub confidence: Option<Confidence>,
    /// How sure, 1–10, set before the reveal; `confidence` is its three-level reading.
    pub sure: Option<u8>,
    /// What they knew and what they didn't, in their words; '' when not given.
    pub note: String,
    pub dont_know: bool,
    /// "Not sure": seen it, can't answer it.
    pub not_sure: bool,
    pub elapsed_ms: u32,
    pub at: Ms,
}

fn priming_answer_row(r: &Row) -> rusqlite::Result<PrimingAnswerRow> {
    Ok(PrimingAnswerRow {
        session_id: r.get("session_id")?,
        question_id: r.get("question_id")?,
        unit_id: r.get("unit_id")?,
        response: r.get("response")?,
        correct: r.get("correct")?,
        confidence: r.get::<_, Option<String>>("confidence")?.map(dec).transpose()?,
        sure: r.get("sure")?,
        note: r.get("note")?,
        dont_know: r.get("dont_know")?,
        not_sure: r.get("not_sure")?,
        elapsed_ms: r.get("elapsed_ms")?,
        at: r.get("at")?,
    })
}

pub fn insert_priming_answer(c: &Connection, a: &PrimingAnswerRow) -> ApiResult<()> {
    c.execute(
        "INSERT OR REPLACE INTO priming_answers (session_id, question_id, unit_id, response, correct, confidence, \
         dont_know, elapsed_ms, at, sure, note, not_sure) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            a.session_id,
            a.question_id,
            a.unit_id,
            a.response,
            a.correct,
            a.confidence.as_ref().map(enc),
            a.dont_know,
            a.elapsed_ms,
            a.at,
            a.sure,
            a.note,
            a.not_sure
        ],
    )?;
    Ok(())
}

pub fn session_answers(c: &Connection, session_id: &str) -> ApiResult<Vec<PrimingAnswerRow>> {
    all(c, "SELECT * FROM priming_answers WHERE session_id = ?1 ORDER BY at", [session_id], priming_answer_row)
}

/// A unit's answers from finished priming sessions, oldest first.
pub fn unit_priming_answers(c: &Connection, unit_id: &str) -> ApiResult<Vec<PrimingAnswerRow>> {
    all(
        c,
        "SELECT a.* FROM priming_answers a JOIN priming_sessions s ON s.id = a.session_id \
         WHERE a.unit_id = ?1 AND s.status = 'done' ORDER BY a.at",
        [unit_id],
        priming_answer_row,
    )
}

pub fn bank_question(c: &Connection, id: &str) -> ApiResult<cram_core::priming::BankQuestion> {
    one(c, "SELECT * FROM priming_questions WHERE id = ?1", [id], bank_row, "Question")
}

pub fn set_prove_it(c: &Connection, quiz_id: &str) -> ApiResult<()> {
    c.execute("UPDATE quizzes SET prove_it = 1 WHERE id = ?1", [quiz_id])?;
    Ok(())
}

pub fn is_prove_it(c: &Connection, quiz_id: &str) -> ApiResult<bool> {
    Ok(c.query_row("SELECT prove_it FROM quizzes WHERE id = ?1", [quiz_id], |r| r.get(0)).optional()?.unwrap_or(false))
}

/// The course's Prove it quizzes not finished yet (Writing, Ready, Failed, In progress or Grading).
pub fn unfinished_prove_its(c: &Connection, course_id: &str) -> ApiResult<Vec<Quiz>> {
    all(
        c,
        "SELECT * FROM quizzes WHERE course_id = ?1 AND prove_it = 1 \
         AND status IN ('writing', 'ready', 'failed', 'inProgress', 'grading')",
        [course_id],
        quiz_row,
    )
}

/// A unit's cards that were seeded by priming and never reviewed since: memory past New with no review log.
pub fn seeded_unreviewed(c: &Connection, unit_id: &str) -> ApiResult<Vec<Card>> {
    let cards = all(
        c,
        "SELECT * FROM cards WHERE unit_id = ?1 \
         AND NOT EXISTS (SELECT 1 FROM review_logs l WHERE l.card_id = cards.id) ORDER BY created_at, rowid",
        [unit_id],
        card_row,
    )?;
    Ok(cards.into_iter().filter(|x| x.memory.reps > 0).collect())
}

/// The course's quizzes that can go into a share: all but Prove it quizzes.
pub fn shareable_quizzes(c: &Connection, course_id: &str) -> ApiResult<Vec<Quiz>> {
    all(
        c,
        "SELECT * FROM quizzes WHERE course_id = ?1 AND prove_it = 0 ORDER BY created_at DESC, rowid DESC",
        [course_id],
        quiz_row,
    )
}

// ───────────────────────────── time-aware planning ─────────────────────────────

/// When migration 006 moved the course from Strict to Auto gating, if it did.
pub fn gating_auto_at(c: &Connection, course_id: &str) -> ApiResult<Option<Ms>> {
    Ok(c.query_row("SELECT gating_auto_at FROM courses WHERE id = ?1", [course_id], |r| r.get(0)).optional()?.flatten())
}

fn cram_row(r: &Row) -> rusqlite::Result<CramSession> {
    Ok(CramSession {
        id: r.get("id")?,
        course_id: r.get("course_id")?,
        minutes: r.get("minutes")?,
        blocks: from_json(r.get("blocks")?)?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
    })
}

pub fn insert_cram(c: &Connection, s: &CramSession) -> ApiResult<()> {
    c.execute(
        "INSERT INTO cram_sessions (id, course_id, minutes, blocks, started_at, finished_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![s.id, s.course_id, s.minutes, to_json(&s.blocks), s.started_at, s.finished_at],
    )?;
    Ok(())
}

pub fn update_cram(c: &Connection, s: &CramSession) -> ApiResult<()> {
    c.execute(
        "UPDATE cram_sessions SET minutes = ?2, blocks = ?3, finished_at = ?4 WHERE id = ?1",
        params![s.id, s.minutes, to_json(&s.blocks), s.finished_at],
    )?;
    Ok(())
}

pub fn cram(c: &Connection, id: &str) -> ApiResult<CramSession> {
    one(c, "SELECT * FROM cram_sessions WHERE id = ?1", [id], cram_row, "Cram session")
}

/// The course's unfinished cram sessions, newest first.
pub fn open_crams(c: &Connection, course_id: &str) -> ApiResult<Vec<CramSession>> {
    all(
        c,
        "SELECT * FROM cram_sessions WHERE course_id = ?1 AND finished_at IS NULL ORDER BY started_at DESC, rowid DESC",
        [course_id],
        cram_row,
    )
}

/// A cram sheet section as stored: the agent-written body and the unit content hash it was written against.
#[derive(Debug, Clone)]
pub struct SheetRow {
    pub unit_id: Id,
    pub unit_hash: String,
    pub body: String,
    pub updated_at: Ms,
}

pub fn sheet_rows(c: &Connection, course_id: &str) -> ApiResult<Vec<SheetRow>> {
    all(c, "SELECT unit_id, unit_hash, body, updated_at FROM cram_sheets WHERE course_id = ?1", [course_id], |r| {
        Ok(SheetRow { unit_id: r.get(0)?, unit_hash: r.get(1)?, body: r.get(2)?, updated_at: r.get(3)? })
    })
}

pub fn upsert_sheet_row(c: &Connection, course_id: &str, row: &SheetRow) -> ApiResult<()> {
    c.execute(
        "INSERT INTO cram_sheets (course_id, unit_id, unit_hash, body, updated_at) VALUES (?1,?2,?3,?4,?5) \
         ON CONFLICT(course_id, unit_id) DO UPDATE SET unit_hash = excluded.unit_hash, body = excluded.body, \
         updated_at = excluded.updated_at",
        params![course_id, row.unit_id, row.unit_hash, row.body, row.updated_at],
    )?;
    Ok(())
}

/// A form of a unit's notes as stored.
#[derive(Debug, Clone)]
pub struct NoteRow {
    pub form: NotesForm,
    pub status: NoteStatus,
    pub body: String,
    pub error: String,
    pub written_at: Option<Ms>,
}

/// The forms of a unit's notes ever written or being written.
pub fn unit_notes(c: &Connection, unit_id: &str) -> ApiResult<Vec<NoteRow>> {
    all(c, "SELECT form, status, body, error, written_at FROM unit_notes WHERE unit_id = ?1", [unit_id], |r| {
        Ok(NoteRow {
            form: dec(r.get(0)?)?,
            status: dec(r.get(1)?)?,
            body: r.get(2)?,
            error: r.get(3)?,
            written_at: r.get(4)?,
        })
    })
}

/// A form's notes are being written: its last body stays, its last error goes.
pub fn set_note_writing(c: &Connection, unit_id: &str, form: NotesForm) -> ApiResult<()> {
    c.execute(
        "INSERT INTO unit_notes (unit_id, form, status) VALUES (?1, ?2, ?3) \
         ON CONFLICT(unit_id, form) DO UPDATE SET status = excluded.status, error = ''",
        params![unit_id, enc(&form), enc(&NoteStatus::Writing)],
    )?;
    Ok(())
}

/// The form's new notes, written at `at`.
pub fn set_note_written(c: &Connection, unit_id: &str, form: NotesForm, body: &str, at: Ms) -> ApiResult<()> {
    c.execute(
        "INSERT INTO unit_notes (unit_id, form, status, body, written_at) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(unit_id, form) DO UPDATE SET status = excluded.status, body = excluded.body, error = '', \
         written_at = excluded.written_at",
        params![unit_id, enc(&form), enc(&NoteStatus::Ready), body, at],
    )?;
    Ok(())
}

/// Writing the form failed for `error`; its last body stays.
pub fn set_note_failed(c: &Connection, unit_id: &str, form: NotesForm, error: &str) -> ApiResult<()> {
    c.execute(
        "INSERT INTO unit_notes (unit_id, form, status, error) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(unit_id, form) DO UPDATE SET status = excluded.status, error = excluded.error",
        params![unit_id, enc(&form), enc(&NoteStatus::Failed), error],
    )?;
    Ok(())
}
