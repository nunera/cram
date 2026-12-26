//! The HTTP API (`/api`), the SSE stream and the embedded SPA.

use std::convert::Infallible;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, LazyLock};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use contract::*;
use cram_core::share::MAX_BUNDLE_BYTES;
use futures_util::{Stream, StreamExt};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::account;
use crate::agent::{chat, connect, workers};
use crate::app::{AppRef, new_id, now_ms};
use crate::bundle;
use crate::db;
use crate::error::{ApiErr, ApiResult};
use crate::guard::{self, Guard};
use crate::learning;
use crate::platform;
use crate::priming;
use crate::share;
use crate::{chat_images, notes, pagemap, quick, scheduler, sheet};

type S = State<AppRef>;
type J<T> = ApiResult<Json<T>>;

/// The API, the SSE stream and the SPA, behind [`guard::check`].
pub fn router(app: AppRef, guard: Guard) -> Router {
    let api = Router::new()
        .route("/agent", get(agent))
        .route("/agent/key", post(agent_key))
        .route("/agent/sign-in", post(agent_sign_in))
        .route("/agent/signed-in", post(agent_signed_in))
        .route("/courses", get(courses).post(create_course))
        .route("/courses/{id}", patch(patch_course).delete(delete_course))
        .route("/quick", post(create_quick).layer(DefaultBodyLimit::disable()))
        .route("/courses/{id}/graph", get(graph))
        .route("/courses/{id}/sources", post(upload).layer(DefaultBodyLimit::disable()))
        .route("/courses/{id}/voice", get(voice).post(write_voice).patch(patch_voice).delete(voice_off))
        .route("/courses/{id}/links", post(add_link))
        .route("/links/check", post(check_link))
        .route("/hear", post(hear))
        .route("/tts", post(tts))
        .route(
            "/transcribe",
            get(transcriber).post(transcribe).layer(DefaultBodyLimit::max(crate::transcribe::MAX_BYTES)),
        )
        .route("/transcribe/model", post(fetch_transcriber))
        .route("/sources/{id}/file", get(source_file))
        .route("/sources/{id}/thumb", get(source_thumb))
        .route("/sources/{id}", patch(patch_source).delete(delete_source))
        .route("/sources/{id}/accept", post(accept_source))
        .route("/courses/{id}/build", post(build))
        .route("/courses/{id}/units", post(create_unit))
        .route("/units/{id}", patch(patch_unit).delete(delete_unit))
        .route("/units/{id}/start", post(start_unit))
        .route("/units/{id}/notes", get(unit_notes).post(write_notes))
        .route("/units/{id}/notes/explain", post(explain_back))
        .route("/sources/{id}/pages/{n}", get(source_page))
        .route("/prereqs", post(link).delete(unlink))
        .route("/courses/{id}/cards", get(cards))
        .route("/cards", post(create_card))
        .route("/cards/{id}", patch(patch_card).delete(delete_card))
        .route("/cards/{id}/rewrite", post(rewrite_card))
        .route("/review/queue", post(queue))
        .route("/review/grade", post(grade))
        .route("/review/check", post(check))
        .route("/scheduler", get(scheduler_info))
        .route("/scheduler/fit", post(fit_scheduler))
        .route("/courses/{id}/quizzes", get(quizzes).post(create_quiz))
        .route("/quizzes/{id}", get(quiz).delete(delete_quiz))
        .route("/quizzes/{id}/progress", get(quiz_progress))
        .route("/quizzes/{id}/stop", post(stop_quiz))
        .route("/quizzes/{id}/start", post(start_quiz))
        .route("/quizzes/{id}/answer", post(answer))
        .route("/quizzes/{id}/reflect", post(reflect))
        .route("/quizzes/{id}/finish", post(finish_quiz))
        .route("/courses/{id}/plan", get(plan))
        .route("/courses/{id}/insights", get(insights))
        .route("/courses/{id}/priming", get(current_priming).post(start_priming))
        .route("/courses/{id}/priming/skip", post(skip_priming))
        .route("/priming/{id}", get(priming_session))
        .route("/priming/{id}/answer", post(priming_answer))
        .route("/priming/{id}/next", post(priming_next))
        .route("/priming/{id}/struggling", post(priming_struggling))
        .route("/priming/{id}/rate", post(priming_rate))
        .route("/priming/{id}/finish", post(finish_priming))
        .route("/priming/{id}/abandon", post(abandon_priming))
        .route("/units/{id}/prior", patch(patch_prior))
        .route("/units/{id}/struggling", axum::routing::put(set_unit_struggling))
        .route("/courses/{id}/sheet", get(cram_sheet).post(regenerate_sheet))
        .route("/courses/{id}/chats", get(chats))
        .route("/courses/{id}/lessons", get(lessons))
        .route("/chats", post(create_chat).layer(DefaultBodyLimit::max(chat_images::MAX_MESSAGE_BYTES + 1024 * 1024)))
        .route("/chats/{id}", patch(patch_chat).delete(delete_chat))
        .route(
            "/chats/{id}/messages",
            get(messages).post(send).layer(DefaultBodyLimit::max(chat_images::MAX_MESSAGE_BYTES + 1024 * 1024)),
        )
        .route("/chats/{id}/images/{name}", get(chat_image))
        .route("/chats/{id}/stop", post(stop))
        .route("/chats/{id}/tell", post(tell))
        .route("/chats/{id}/branch", post(branch))
        .route("/chats/{id}/quiz/{quiz}", post(go_over_quiz))
        .route("/widgets/{id}/reply", post(widget_reply))
        .route("/lessons/{id}/reply", post(lesson_reply))
        .route("/courses/{id}/export", post(export))
        .route("/courses/{id}/publish", post(publish).delete(unpublish))
        .route("/courses/{id}/update", get(check_update).post(apply_update))
        .route("/courses/{id}/probes", get(probe_bank).post(make_probes))
        .route(
            "/import/preview",
            post(import_preview).layer(DefaultBodyLimit::max(MAX_BUNDLE_BYTES as usize + 1024 * 1024)),
        )
        .route("/import/{token}", post(import))
        .route("/account", get(account).delete(delete_account))
        .route("/account/me", patch(patch_me))
        .route("/account/skip", post(skip_account))
        .route("/account/profile-offer", post(profile_offer))
        .route("/profile/local", get(local_profile).put(put_local_profile))
        .route("/learning", get(learning_profile).patch(patch_learning))
        .route("/learning/catalog", get(learning_catalog))
        .route("/learning/suggestion", get(learning_suggestion).post(answer_suggestion))
        .route("/profile/local/photo", get(local_photo).put(put_local_photo).delete(delete_local_photo))
        .route("/profile/courses/{share_id}", axum::routing::delete(remove_from_profile))
        .route("/auth/start", post(auth_start).delete(auth_cancel))
        .route("/auth/status", get(auth_status))
        .route("/auth/signout", post(sign_out))
        .route("/users/{id}", get(user))
        .route("/friends", get(friends))
        .route("/friends/requests", post(add_friend))
        .route("/friends/requests/{id}/accept", post(accept_friend))
        .route("/friends/requests/{id}/decline", post(decline_friend))
        .route("/friends/invites", post(create_invite))
        .route("/friends/invites/redeem", post(redeem_invite))
        .route("/friends/invites/{id}", axum::routing::delete(cancel_invite))
        .route("/friends/blocks", post(block))
        .route("/friends/blocks/{id}", axum::routing::delete(unblock))
        .route("/friends/{id}", axum::routing::delete(unfriend))
        .route("/inbox", get(inbox))
        .route("/inbox/{id}", axum::routing::delete(dismiss_inbox))
        .route("/inbox/{id}/open", post(open_inbox))
        .route("/courses/{id}/send", post(send_course))
        .route("/together", get(together))
        .route("/together/addresses", get(together_addresses))
        .route("/together/host", post(host_room))
        .route("/together/join", post(join_room))
        .route("/together/leave", post(leave_room))
        .route("/together/progress", post(room_progress))
        .route("/together/chat", post(room_say))
        .route("/together/timer", post(room_timer))
        .route("/together/duel", post(start_duel))
        .route("/together/duel/rematch", post(rematch))
        .route("/together/duel/answer", post(duel_answer))
        .route("/events", get(events))
        .route("/version", get(version))
        .merge(crate::levels::routes())
        .merge(crate::notes_study::routes())
        .merge(crate::flags::routes())
        .merge(crate::folders::routes())
        .fallback(|| async { ApiErr::not_found("API route") });
    let router = Router::new().nest("/api", api).fallback(spa).with_state(app);
    guard::protect(router, guard)
}

// ───────────────────────────── agent and courses ─────────────────────────────

async fn agent(State(app): S) -> Json<AgentInfo> {
    Json(app.agents.info(&app).await)
}

async fn agent_key(State(app): S, Json(b): Json<AgentKey>) -> J<AgentInfo> {
    Ok(Json(connect::use_key(&app, &b.key).await?))
}

async fn agent_sign_in(State(app): S, Json(b): Json<AgentSignIn>) -> ApiResult<StatusCode> {
    connect::sign_in(&app, b.account)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn agent_signed_in(State(app): S, Json(b): Json<AgentSignIn>) -> Json<AgentInfo> {
    Json(connect::check(&app, b.account).await)
}

async fn courses(State(app): S) -> J<Vec<Course>> {
    Ok(Json(
        app.db
            .call(|c| db::courses(c)?.into_iter().map(|x| share::course_out(c, x)).collect::<ApiResult<Vec<_>>>())
            .await?,
    ))
}

async fn create_course(State(app): S, Json(b): Json<NewCourse>) -> J<Course> {
    Ok(Json(app.create_course(b).await?))
}

/// `POST /quick` (multipart): the `quick` field (`NewQuickCram` as JSON) and any `file` fields. Files wait in a staging
/// folder until the course exists; whatever happens, the folder goes.
async fn create_quick(State(app): S, mut form: Multipart) -> J<QuickCram> {
    let dir = quick::staging_dir(&app);
    let made = async {
        tokio::fs::create_dir_all(&dir).await?;
        let bad = |e: axum::extract::multipart::MultipartError| ApiErr::bad(format!("The upload broke off: {e}"));
        let mut input: Option<NewQuickCram> = None;
        let mut files = Vec::new();
        while let Some(mut field) = form.next_field().await.map_err(bad)? {
            match field.name() {
                Some("quick") => {
                    let text = field.text().await.map_err(bad)?;
                    let parsed =
                        serde_json::from_str(&text).map_err(|e| ApiErr::bad(format!("The quick cram: {e}")))?;
                    input = Some(parsed);
                }
                Some("file") => {
                    let (name, path, mut file) = create_unique(&dir, &safe_name(field.file_name())).await?;
                    let mut bytes = 0u64;
                    while let Some(chunk) = field.chunk().await.map_err(bad)? {
                        bytes += chunk.len() as u64;
                        file.write_all(&chunk).await?;
                    }
                    file.flush().await?;
                    files.push(quick::Staged { name, path, bytes });
                }
                _ => {}
            }
        }
        let input = input.ok_or_else(|| ApiErr::bad("Say what you want to go over (form field `quick`)."))?;
        quick::create(&app, input, files).await
    }
    .await;
    platform::remove_dir(&dir).await;
    Ok(Json(made?))
}

/// Switching the course's question types to multiple choice rewrites its unfinished quizzes' typed questions in the
/// background (`workers::rewrite_as_choices`); nothing else ever rewrites them.
async fn patch_course(State(app): S, Path(id): Path<String>, Json(b): Json<CoursePatch>) -> J<Course> {
    let cid = id.clone();
    let before = app.db.call(move |c| Ok(db::course(c, &cid)?.settings.question_types)).await?;
    let course = app.patch_course(id, b).await?;
    if before != course.settings.question_types {
        if course.settings.question_types == QuestionTypes::MultipleChoice {
            let (app, id) = (Arc::clone(&app), course.id.clone());
            tokio::spawn(async move { workers::rewrite_as_choices(&app, &id).await });
        }
        // Find what you know asks only the kinds the setting allows.
        priming::content_changed(&app, &course.id);
    }
    Ok(Json(course))
}

/// Deletes the course and its files. A course on the profile comes off it first; if that can't be done, nothing is
/// deleted and the error says why.
async fn delete_course(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let cid = id.clone();
    let (course, quizzes) = app.db.call(move |c| Ok((db::course(c, &cid)?, db::quizzes(c, &cid)?))).await?;
    app.unlist_first(&course).await?;
    chat::close_course(&app, &id);
    let cid = id.clone();
    app.db.call(move |c| db::delete_course(c, &cid)).await?;
    for q in &quizzes {
        app.agents.stop_writing(&q.id);
        app.agents.progress_clear(&q.id);
    }
    platform::remove_dir(&app.course_dir(&id)).await;
    app.emit(Event::CourseChanged { course_id: id });
    // it may have been in a folder, and the folder goes with its last course
    app.emit(Event::FoldersChanged);
    Ok(StatusCode::NO_CONTENT)
}

async fn graph(State(app): S, Path(id): Path<String>) -> J<CourseGraph> {
    Ok(Json(app.graph(id).await?))
}

// ───────────────────────────── sources ─────────────────────────────

/// From the file name (and size), per the spec's rules.
pub fn guess_kind(name: &str, bytes: u64) -> SourceKind {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let book = n.ends_with(".pdf") || n.ends_with(".epub");
    if has(&["syllabus"]) {
        SourceKind::Syllabus
    } else if has(&["slides", "lecture"]) {
        SourceKind::Slides
    } else if has(&["exam", "midterm", "final", "practice"]) {
        SourceKind::PastExam
    } else if (book && bytes > 5 * 1024 * 1024) || has(&["textbook", "chapter"]) {
        SourceKind::Textbook
    } else if has(&["notes"]) {
        SourceKind::Notes
    } else {
        SourceKind::Other
    }
}

fn safe_name(raw: Option<&str>) -> String {
    let base = raw.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String =
        base.chars().filter(|c| !c.is_control()).collect::<String>().trim().trim_start_matches('.').to_owned();
    if clean.is_empty() { "upload".to_owned() } else { platform::file_name(clean) }
}

/// Creates `dir/name`, or `name (2).ext`, … when taken.
async fn create_unique(dir: &FsPath, name: &str) -> std::io::Result<(String, PathBuf, tokio::fs::File)> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1.. {
        let candidate = if n == 1 { name.to_owned() } else { format!("{stem} ({n}){ext}") };
        let path = dir.join(&candidate);
        match tokio::fs::OpenOptions::new().write(true).create_new(true).open(&path).await {
            Ok(f) => return Ok((candidate, path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free file name"))
}

async fn upload(State(app): S, Path(course_id): Path<String>, mut form: Multipart) -> J<Vec<Source>> {
    let cid = course_id.clone();
    app.db.call(move |c| db::course(c, &cid)).await?;
    let dir = app.sources_dir(&course_id);
    tokio::fs::create_dir_all(&dir).await?;
    let mut saved: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut kind: Option<SourceKind> = None;
    let bad = |e: axum::extract::multipart::MultipartError| ApiErr::bad(format!("The upload broke off: {e}"));
    while let Some(mut field) = form.next_field().await.map_err(bad)? {
        match field.name() {
            Some("file") => {
                let (name, path, mut file) = create_unique(&dir, &safe_name(field.file_name())).await?;
                let mut bytes = 0u64;
                let written: ApiResult<()> = async {
                    while let Some(chunk) = field.chunk().await.map_err(bad)? {
                        bytes += chunk.len() as u64;
                        file.write_all(&chunk).await?;
                    }
                    file.flush().await?;
                    Ok(())
                }
                .await;
                if let Err(e) = written {
                    let _ = tokio::fs::remove_file(&path).await;
                    for (_, p, _) in &saved {
                        let _ = tokio::fs::remove_file(p).await;
                    }
                    return Err(e);
                }
                saved.push((name, path, bytes));
            }
            Some("kind") => {
                let text = field.text().await.map_err(bad)?;
                if !text.trim().is_empty() {
                    kind = Some(
                        serde_json::from_value(Value::String(text.trim().to_owned()))
                            .map_err(|_| ApiErr::bad(format!("“{text}” is not a source kind.")))?,
                    );
                }
            }
            _ => {}
        }
    }
    if saved.is_empty() {
        return Err(ApiErr::bad("Attach at least one file (form field `file`)."));
    }
    if kind == Some(SourceKind::Link) {
        for (_, p, _) in &saved {
            let _ = tokio::fs::remove_file(p).await;
        }
        return Err(ApiErr::bad("A file can't be a link. Add web addresses with POST /courses/{id}/links."));
    }
    let now = now_ms();
    let sources: Vec<Source> = saved
        .into_iter()
        .map(|(name, path, bytes)| Source {
            id: new_id(),
            course_id: course_id.clone(),
            kind: kind.unwrap_or_else(|| guess_kind(&name, bytes)),
            name,
            path: dunce::canonicalize(&path).unwrap_or(path).display().to_string(),
            bytes,
            added_at: now,
            accepted: true,
            priority: false,
            note: String::new(),
        })
        .collect();
    let copy = sources.clone();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            for s in &copy {
                db::insert_source(&tx, s)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.emit(Event::GraphChanged { course_id });
    pagemap::soon(&app);
    Ok(Json(sources))
}

async fn add_link(State(app): S, Path(course_id): Path<String>, Json(b): Json<NewLink>) -> J<Source> {
    Ok(Json(app.add_link(course_id, b).await?))
}

async fn accept_source(State(app): S, Path(id): Path<String>) -> J<Source> {
    Ok(Json(app.accept_source(id).await?))
}

async fn patch_source(State(app): S, Path(id): Path<String>, Json(b): Json<SourcePatch>) -> J<Source> {
    Ok(Json(app.patch_source(id, b).await?))
}

async fn hear(State(app): S, Json(b): Json<HearRequest>) -> J<Heard> {
    Ok(Json(crate::hear::hear(&app, &b.text).await?))
}

/// The Cat tutor's words in Piper's voice (`tts.rs`): a WAV, or 503 when Piper or a voice is missing.
async fn tts(State(app): S, Json(b): Json<TtsRequest>) -> ApiResult<Response> {
    let wav = crate::tts::speak(&app.data, &crate::tts::Lookup::env(), &b.text).await?;
    Ok(([(header::CONTENT_TYPE, "audio/wav"), (header::CACHE_CONTROL, "no-store")], wav).into_response())
}

/// Whether this computer can turn speech into words (`transcribe.rs`), with the model download's progress.
async fn transcriber(State(app): S) -> Json<Transcriber> {
    Json(crate::transcribe::status(&app.data, &crate::transcribe::Lookup::env()))
}

/// Starts fetching the speech model once; the state after.
async fn fetch_transcriber(State(app): S) -> Json<Transcriber> {
    Json(crate::transcribe::fetch(&app.data, &crate::transcribe::Lookup::env()))
}

/// A take of recorded speech (the body, any format ffmpeg reads) as words, by whisper.cpp: 503 with how to install it
/// when whisper.cpp or ffmpeg is missing.
async fn transcribe(State(app): S, audio: axum::body::Bytes) -> J<Transcript> {
    Ok(Json(crate::transcribe::transcribe(&app.data, &crate::transcribe::Lookup::env(), audio).await?))
}

/// The one link check (`links::check`), asked before a course exists, so New course can say what's wrong as a link
/// is added instead of at Build.
async fn check_link(Json(b): Json<NewLink>) -> J<CheckedLink> {
    let url = crate::links::check(&b.url).map_err(ApiErr::bad)?;
    Ok(Json(CheckedLink { host: crate::links::host(&url), url: url.to_string() }))
}

async fn source_file(State(app): S, Path(id): Path<String>) -> ApiResult<Response> {
    let s = app.db.call(move |c| db::source(c, &id)).await?;
    if s.kind == SourceKind::Link {
        // Only to a public web address, whatever an older row holds.
        let url = crate::links::check(&s.path).map_err(ApiErr::bad)?;
        return Ok(axum::response::Redirect::to(url.as_str()).into_response());
    }
    let file = tokio::fs::File::open(&s.path).await.map_err(|_| ApiErr::not_found("The source file"))?;
    let mime = mime_guess::from_path(&s.name).first_or_octet_stream();
    let ascii: String =
        s.name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).filter(|c| *c != '"').collect();
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CONTENT_DISPOSITION, format!("inline; filename=\"{ascii}\""))
        .header(header::CONTENT_LENGTH, s.bytes)
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(file)))
        .map_err(|e| ApiErr::internal(e.to_string()))
}

/// A small PNG of a PDF source's first page (`thumbs`), for its row on Sources. It never changes for a source (a
/// file added again is a new source), so the browser may keep it for good; 404 for anything else.
pub(crate) async fn source_thumb(State(app): S, Path(id): Path<String>) -> ApiResult<Response> {
    let png = crate::thumbs::thumb(&app, id).await?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], png)
        .into_response())
}

pub(crate) async fn delete_source(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let s = app
        .db
        .call(move |c| {
            let s = db::source(c, &id)?;
            db::delete_source(c, &id)?;
            Ok(s)
        })
        .await?;
    if s.kind != SourceKind::Link {
        let _ = tokio::fs::remove_file(&s.path).await;
        pagemap::forget(&app, &s).await;
        crate::thumbs::forget(&app, &s).await;
    }
    app.emit(Event::GraphChanged { course_id: s.course_id });
    Ok(StatusCode::NO_CONTENT)
}

async fn build(State(app): S, Path(id): Path<String>, body: Option<Json<BuildRequest>>) -> J<Chat> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    Ok(Json(chat::build(&app, id, req).await?))
}

// ───────────────────────────── units, prereqs, cards ─────────────────────────────

async fn create_unit(State(app): S, Path(id): Path<String>, Json(b): Json<UnitInput>) -> J<Unit> {
    let unit = app.create_unit(id, b).await?;
    priming::content_changed(&app, &unit.course_id);
    Ok(Json(unit))
}

async fn patch_unit(State(app): S, Path(id): Path<String>, Json(b): Json<UnitPatch>) -> J<Unit> {
    let unit = app.patch_unit(id, b).await?;
    priming::content_changed(&app, &unit.course_id);
    Ok(Json(unit))
}

async fn delete_unit(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let unit = app.delete_unit(id).await?;
    priming::content_changed(&app, &unit.course_id);
    Ok(StatusCode::NO_CONTENT)
}

async fn start_unit(State(app): S, Path(id): Path<String>) -> J<Unit> {
    Ok(Json(app.start_unit(id).await?))
}

async fn link(State(app): S, Json(p): Json<Prereq>) -> ApiResult<StatusCode> {
    app.link(p).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unlink(State(app): S, Json(p): Json<Prereq>) -> ApiResult<StatusCode> {
    app.unlink(p).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CardsQuery {
    unit: Option<String>,
}

async fn cards(State(app): S, Path(id): Path<String>, Query(q): Query<CardsQuery>) -> J<Vec<Card>> {
    Ok(Json(app.list_cards(id, q.unit.filter(|u| !u.is_empty())).await?))
}

async fn create_card(State(app): S, Json(b): Json<CardInput>) -> J<Card> {
    let unit = b.unit_id.clone();
    let mut cards = app.create_cards(unit, vec![b], Origin::User).await?;
    cards.pop().map(Json).ok_or_else(|| ApiErr::internal("no card created"))
}

async fn patch_card(State(app): S, Path(id): Path<String>, Json(b): Json<CardPatch>) -> J<Card> {
    Ok(Json(app.patch_card(id, b).await?))
}

/// `POST /cards/{id}/rewrite`: the card as omp would change it, not saved (503 when omp is off).
async fn rewrite_card(State(app): S, Path(id): Path<String>, Json(b): Json<CardRewriteRequest>) -> J<CardDraft> {
    Ok(Json(crate::rewrite::rewrite(&app, &id, &b.ask).await?))
}

async fn delete_card(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.delete_card(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ───────────────────────────── review ─────────────────────────────

async fn queue(State(app): S, Json(q): Json<ReviewQuery>) -> J<ReviewQueue> {
    Ok(Json(app.queue(q).await?))
}

async fn grade(State(app): S, Json(g): Json<GradeInput>) -> J<GradeResult> {
    let result = app.grade(g).await?;
    scheduler::after_review(&app).await;
    Ok(Json(result))
}

async fn scheduler_info(State(app): S) -> J<SchedulerInfo> {
    Ok(Json(scheduler::info(&app).await?))
}

async fn fit_scheduler(State(app): S) -> J<SchedulerInfo> {
    Ok(Json(scheduler::fit(&app).await?))
}

async fn check(State(app): S, Json(r): Json<CheckRequest>) -> J<CheckResult> {
    Ok(Json(workers::check(&app, r).await?))
}

// ───────────────────────────── quizzes ─────────────────────────────

async fn quizzes(State(app): S, Path(id): Path<String>) -> J<Vec<Quiz>> {
    Ok(Json(
        app.db
            .call(move |c| {
                db::course(c, &id)?;
                db::quizzes(c, &id)
            })
            .await?,
    ))
}

async fn create_quiz(State(app): S, Path(id): Path<String>, Json(cfg): Json<QuizConfig>) -> J<Quiz> {
    Ok(Json(workers::create_quiz(&app, id, cfg).await?))
}

async fn quiz(State(app): S, Path(id): Path<String>) -> J<Quiz> {
    Ok(Json(app.db.call(move |c| db::quiz(c, &id)).await?))
}

async fn quiz_progress(State(app): S, Path(id): Path<String>) -> J<Vec<ProgressLine>> {
    Ok(Json(app.agents.progress(&id)))
}

async fn stop_quiz(State(app): S, Path(id): Path<String>) -> J<Quiz> {
    Ok(Json(workers::stop_writing(&app, id).await?))
}

async fn delete_quiz(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.agents.stop_writing(&id);
    app.agents.progress_clear(&id);
    app.delete_quiz(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_quiz(State(app): S, Path(id): Path<String>) -> J<Quiz> {
    Ok(Json(app.start_quiz(id).await?))
}

async fn reflect(State(app): S, Path(id): Path<String>, Json(r): Json<AnswerReflection>) -> J<Answer> {
    Ok(Json(workers::reflect(&app, id, r).await?))
}

async fn answer(State(app): S, Path(id): Path<String>, Json(a): Json<AnswerInput>) -> J<Answer> {
    Ok(Json(workers::answer(&app, id, a).await?))
}

async fn finish_quiz(State(app): S, Path(id): Path<String>) -> J<Quiz> {
    Ok(Json(workers::finish(&app, id).await?))
}

// ───────────────────────────── plan and insights ─────────────────────────────

async fn plan(State(app): S, Path(id): Path<String>) -> J<Plan> {
    Ok(Json(app.plan(id).await?))
}

async fn insights(State(app): S, Path(id): Path<String>) -> J<Insights> {
    Ok(Json(app.insights(id).await?))
}

// ───────────────────────────── priming ─────────────────────────────

async fn start_priming(State(app): S, Path(id): Path<String>, body: Option<Json<StartPriming>>) -> J<PrimingSession> {
    Ok(Json(priming::start(&app, id, body.map(|Json(b)| b).unwrap_or_default()).await?))
}

async fn current_priming(State(app): S, Path(id): Path<String>) -> J<Option<PrimingSession>> {
    Ok(Json(priming::current(&app, id).await?))
}

async fn skip_priming(State(app): S, Path(id): Path<String>) -> J<Course> {
    Ok(Json(priming::skip(&app, id).await?))
}

async fn priming_session(State(app): S, Path(id): Path<String>) -> J<PrimingSession> {
    Ok(Json(priming::get(&app, id).await?))
}

async fn priming_answer(State(app): S, Path(id): Path<String>, Json(b): Json<PrimingAnswer>) -> J<PrimingSession> {
    Ok(Json(priming::answer(&app, id, b).await?))
}

async fn priming_next(State(app): S, Path(id): Path<String>, Json(b): Json<PrimingNext>) -> J<PrimingSession> {
    Ok(Json(priming::next(&app, id, b).await?))
}

async fn priming_struggling(State(app): S, Path(id): Path<String>, Json(b): Json<StrugglingWith>) -> J<PrimingSession> {
    Ok(Json(priming::struggling(&app, id, b).await?))
}

async fn priming_rate(State(app): S, Path(id): Path<String>, Json(b): Json<SelfRating>) -> J<PrimingSession> {
    Ok(Json(priming::rate(&app, id, b).await?))
}

async fn finish_priming(State(app): S, Path(id): Path<String>) -> J<PrimingResult> {
    Ok(Json(priming::finish(&app, id).await?))
}

async fn abandon_priming(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    priming::abandon(&app, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn patch_prior(State(app): S, Path(id): Path<String>, Json(b): Json<PriorPatch>) -> J<Unit> {
    Ok(Json(priming::patch_prior(&app, id, b).await?))
}

async fn set_unit_struggling(State(app): S, Path(id): Path<String>, Json(b): Json<UnitStruggling>) -> J<Unit> {
    Ok(Json(app.set_unit_struggling(id, b).await?))
}

async fn voice(State(app): S, Path(id): Path<String>) -> J<CourseVoice> {
    Ok(Json(crate::voice::get(&app, id).await?))
}

async fn write_voice(State(app): S, Path(id): Path<String>, Json(b): Json<VoiceStart>) -> J<CourseVoice> {
    Ok(Json(crate::voice::write(&app, id, b.source_id).await?))
}

async fn patch_voice(State(app): S, Path(id): Path<String>, Json(b): Json<VoicePatch>) -> J<CourseVoice> {
    Ok(Json(crate::voice::patch(&app, id, b).await?))
}

async fn voice_off(State(app): S, Path(id): Path<String>) -> J<CourseVoice> {
    Ok(Json(crate::voice::turn_off(&app, id).await?))
}

async fn unit_notes(State(app): S, Path(id): Path<String>) -> J<UnitNotes> {
    Ok(Json(notes::get(&app, id).await?))
}

async fn write_notes(State(app): S, Path(id): Path<String>) -> J<UnitNotes> {
    Ok(Json(notes::write(&app, id).await?))
}

async fn explain_back(State(app): S, Path(id): Path<String>, Json(b): Json<ExplainInput>) -> J<ExplainResult> {
    Ok(Json(notes::blocks::explain(&app, id, b).await?))
}

async fn source_page(State(app): S, Path((id, n)): Path<(String, u32)>) -> J<SourcePage> {
    Ok(Json(notes::blocks::source_page(&app, id, n).await?))
}

async fn cram_sheet(State(app): S, Path(id): Path<String>) -> J<CramSheet> {
    Ok(Json(sheet::get(&app, id).await?))
}

async fn regenerate_sheet(State(app): S, Path(id): Path<String>) -> J<CramSheet> {
    Ok(Json(sheet::regenerate(&app, id).await?))
}

// ───────────────────────────── chats ─────────────────────────────

async fn chats(State(app): S, Path(id): Path<String>) -> J<Vec<Chat>> {
    let rows = app
        .db
        .call(move |c| {
            db::course(c, &id)?;
            db::chats(c, &id)
        })
        .await?;
    Ok(Json(rows.into_iter().map(|r| r.chat).collect()))
}

/// `GET /courses/{id}/lessons`: where each chat's lesson plan stands, for the Tutor page's sessions.
async fn lessons(State(app): S, Path(id): Path<String>) -> J<Vec<LessonProgress>> {
    let progress = app
        .db
        .call(move |c| {
            db::course(c, &id)?;
            db::lesson_progress(c, &id)
        })
        .await?;
    Ok(Json(progress))
}

/// `POST /chats` (multipart): the `chat` field (`NewChat` as JSON) and its first message's pictures.
async fn create_chat(State(app): S, form: Multipart) -> J<Chat> {
    let (input, pictures) = with_pictures(form, "chat").await?;
    Ok(Json(chat::create(&app, input, pictures).await?))
}

async fn patch_chat(State(app): S, Path(id): Path<String>, Json(b): Json<ChatPatch>) -> J<Chat> {
    Ok(Json(chat::patch(&app, id, b).await?))
}

async fn delete_chat(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    chat::delete(&app, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn messages(State(app): S, Path(id): Path<String>) -> J<Vec<ChatMessage>> {
    Ok(Json(
        app.db
            .call(move |c| {
                db::chat(c, &id)?;
                db::messages(c, &id)
            })
            .await?,
    ))
}

/// `POST /chats/{id}/messages` (multipart): the `message` field (`SendMessage` as JSON) and its pictures.
async fn send(State(app): S, Path(id): Path<String>, form: Multipart) -> ApiResult<StatusCode> {
    let (input, pictures): (SendMessage, _) = with_pictures(form, "message").await?;
    chat::send(&app, &id, input.text, pictures).await?;
    Ok(StatusCode::ACCEPTED)
}

/// A message's form: the JSON field `name`, and up to six `image` files.
async fn with_pictures<T: DeserializeOwned>(
    mut form: Multipart,
    name: &str,
) -> ApiResult<(T, Vec<chat_images::Picture>)> {
    let bad = |e: axum::extract::multipart::MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            chat_images::too_big()
        } else {
            ApiErr::bad(format!("The message broke off: {e}"))
        }
    };
    let mut input: Option<T> = None;
    let mut files: Vec<Vec<u8>> = Vec::new();
    let mut total = 0;
    while let Some(mut field) = form.next_field().await.map_err(bad)? {
        match field.name() {
            Some(n) if n == name => {
                let text = field.text().await.map_err(bad)?;
                input = Some(serde_json::from_str(&text).map_err(|e| ApiErr::bad(format!("The message: {e}")))?);
            }
            Some("image") => {
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(bad)? {
                    total += chunk.len();
                    if total > chat_images::MAX_MESSAGE_BYTES {
                        return Err(chat_images::too_big());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                files.push(bytes);
            }
            _ => {}
        }
    }
    let input = input.ok_or_else(|| ApiErr::bad(format!("The message has no form field `{name}`.")))?;
    Ok((input, chat_images::check_all(&files)?))
}

/// A picture from one of the chat's messages (`ChatImage::name`), from its course folder.
async fn chat_image(State(app): S, Path((id, name)): Path<(String, String)>) -> ApiResult<Response> {
    let mime = chat_images::mime_for(&name).ok_or_else(|| ApiErr::not_found("Picture"))?;
    let (row, ours) = app
        .db
        .call({
            let name = name.clone();
            move |c| {
                let row = db::chat(c, &id)?;
                let message_id = name.rsplit_once('-').map_or("", |(m, _)| m);
                let ours = db::message(c, message_id)
                    .is_ok_and(|m| m.chat_id == row.chat.id && m.images.iter().any(|i| i.name == name));
                Ok((row, ours))
            }
        })
        .await?;
    if !ours {
        return Err(ApiErr::not_found("Picture"));
    }
    let bytes = tokio::fs::read(app.chat_images_dir(&row.chat.course_id).join(&name))
        .await
        .map_err(|_| ApiErr::not_found("Picture"))?;
    // a stored picture never changes: its name is its message's
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes)
        .into_response())
}

async fn stop(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    chat::stop(&app, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Just tell me": the tutor explains directly this turn, then asks one check question.
async fn tell(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    chat::tell(&app, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn branch(State(app): S, Path(id): Path<String>, Json(b): Json<BranchChat>) -> J<Chat> {
    Ok(Json(chat::branch(&app, id, b).await?))
}

/// "Learn with the tutor" after a newer quiz: CRAM tells the tutor to go over it (never in the learner's name).
async fn go_over_quiz(State(app): S, Path((id, quiz)): Path<(String, String)>) -> ApiResult<StatusCode> {
    chat::go_over_quiz(&app, id, quiz).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn widget_reply(State(app): S, Path(id): Path<String>, Json(r): Json<WidgetReply>) -> ApiResult<StatusCode> {
    chat::widget_reply(&app, id, r).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn lesson_reply(State(app): S, Path(id): Path<String>, Json(r): Json<LessonResponse>) -> ApiResult<StatusCode> {
    chat::lesson_reply(&app, id, r).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ───────────────────────────── sharing ─────────────────────────────

/// `attachment` with an ASCII fallback name and the exact UTF-8 one (RFC 6266).
fn attachment(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' })
        .filter(|c| *c != '"' && *c != '\\')
        .collect();
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// The `.cram` streams from disk; its file is unlinked once open, so it is gone when the response is.
async fn export(State(app): S, Path(id): Path<String>, Json(o): Json<ShareOptions>) -> ApiResult<Response> {
    let (title, cram) = app.export_file(id, o).await?;
    let file = tokio::fs::File::open(&cram.path).await?;
    let len = cram.bytes;
    drop(cram);
    let name = format!("{}.cram", title.trim().replace(['/', '\\'], "-"));
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, attachment(&name))
        .header(header::CONTENT_LENGTH, len)
        .body(Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024)))
        .map_err(|e| ApiErr::internal(e.to_string()))
}

async fn publish(State(app): S, Path(id): Path<String>, Json(o): Json<ShareOptions>) -> J<PublishResult> {
    Ok(Json(app.publish(id, o).await?))
}

async fn unpublish(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.unpublish(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `?force=true`: ask the share service now ("Check now"); otherwise a recent check answers.
#[derive(Deserialize)]
struct UpdateQuery {
    #[serde(default)]
    force: bool,
}

async fn probe_bank(State(app): S, Path(id): Path<String>) -> J<ProbeBank> {
    Ok(Json(share::probe_bank(&app, id).await?))
}

async fn make_probes(State(app): S, Path(id): Path<String>) -> J<ProbeBank> {
    Ok(Json(share::make_probes(&app, id).await?))
}

async fn check_update(State(app): S, Path(id): Path<String>, Query(q): Query<UpdateQuery>) -> J<UpdateCheck> {
    Ok(Json(app.check_update(id, q.force).await?))
}

async fn apply_update(State(app): S, Path(id): Path<String>) -> J<MergeReport> {
    let report = app.apply_update(id.clone()).await?;
    // The merge can rewrite units' content.
    priming::content_changed(&app, &id);
    Ok(Json(report))
}

/// Multipart `file` (a `.cram`), or JSON `ImportFromUrl`.
async fn import_preview(State(app): S, req: Request) -> J<ImportPreview> {
    let multipart = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("multipart/form-data"));
    if !multipart {
        let Json(body) =
            Json::<ImportFromUrl>::from_request(req, &app).await.map_err(|e| ApiErr::bad(e.body_text()))?;
        return Ok(Json(app.preview_url(body).await?));
    }
    let mut form = Multipart::from_request(req, &app).await.map_err(|e| ApiErr::bad(e.body_text()))?;
    let bad = |e: axum::extract::multipart::MultipartError| ApiErr::bad(format!("The upload broke off: {e}"));
    while let Some(mut field) = form.next_field().await.map_err(bad)? {
        if field.name() != Some("file") {
            continue;
        }
        // Saved as it arrives (the file goes away with `cram` unless the preview takes it over).
        let mut cram = app.temp_cram().await?;
        let mut out = tokio::io::BufWriter::new(tokio::fs::File::create(&cram.path).await?);
        while let Some(chunk) = field.chunk().await.map_err(bad)? {
            cram.bytes += chunk.len() as u64;
            if cram.bytes > MAX_BUNDLE_BYTES {
                return Err(bundle::too_big_to_open(cram.bytes));
            }
            out.write_all(&chunk).await?;
        }
        out.flush().await?;
        return Ok(Json(app.preview_file(cram).await?));
    }
    Err(ApiErr::bad("Attach a .cram file (form field `file`)."))
}

/// The body (`ImportChoice`) may be left out: links then stay closed to agents until allowed.
async fn import(State(app): S, Path(token): Path<String>, body: axum::body::Bytes) -> J<Course> {
    let choice: ImportChoice = if body.iter().all(u8::is_ascii_whitespace) {
        ImportChoice::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiErr::bad(format!("The import choice didn't read: {e}")))?
    };
    let course = app.import(token, choice).await?;
    // Importing a share already here merges into that course, which can rewrite units' content.
    priming::content_changed(&app, &course.id);
    Ok(Json(course))
}

// ───────────────────────────── accounts ─────────────────────────────

async fn account(State(app): S) -> J<Account> {
    Ok(Json(app.account().await?))
}

async fn delete_account(State(app): S) -> ApiResult<StatusCode> {
    app.delete_account().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn profile_offer(State(app): S, Json(b): Json<ProfileOffer>) -> J<Account> {
    Ok(Json(app.answer_profile_offer(b).await?))
}

async fn remove_from_profile(State(app): S, Path(share_id): Path<String>) -> ApiResult<StatusCode> {
    app.remove_from_profile(share_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn auth_start(State(app): S) -> J<AuthStart> {
    Ok(Json(app.auth_start().await?))
}

async fn auth_status(State(app): S) -> Json<SignInStatus> {
    Json(app.auth_status())
}

async fn auth_cancel(State(app): S) -> StatusCode {
    app.auth_cancel();
    app.emit(Event::AccountChanged);
    StatusCode::NO_CONTENT
}

async fn sign_out(State(app): S) -> ApiResult<StatusCode> {
    app.sign_out().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn skip_account(State(app): S) -> ApiResult<StatusCode> {
    app.skip_account().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn local_profile(State(app): S) -> J<Option<LocalProfile>> {
    Ok(Json(app.local_profile().await?))
}

async fn put_local_profile(State(app): S, Json(b): Json<LocalProfile>) -> J<LocalProfile> {
    Ok(Json(app.put_local_profile(b).await?))
}

async fn learning_catalog() -> Json<LearningCatalog> {
    Json(cram_core::learning::catalog())
}

async fn learning_profile(State(app): S) -> J<Option<LearningProfile>> {
    Ok(Json(learning::profile(&app).await?))
}

async fn patch_learning(State(app): S, Json(b): Json<LearningPatch>) -> J<LearningProfile> {
    Ok(Json(learning::patch(&app, b).await?))
}

async fn learning_suggestion(State(app): S) -> J<Option<RecipeSuggestion>> {
    Ok(Json(learning::suggestion(&app).await?))
}

async fn answer_suggestion(State(app): S, Json(b): Json<SuggestionAnswer>) -> J<LearningProfile> {
    Ok(Json(learning::answer_suggestion(&app, b).await?))
}

/// `?v=<rev>` names one photo for good; the bare URL is whatever is there now.
async fn local_photo(State(app): S, uri: Uri) -> ApiResult<Response> {
    let (bytes, mime) = app.local_photo().await?;
    let pinned = uri.query().is_some_and(|q| q.split('&').any(|p| p.starts_with("v=")));
    let cache = if pinned { "private, max-age=31536000, immutable" } else { "no-cache" };
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)], bytes).into_response())
}

/// The raw picture as the body; one byte over the limit is enough to say it is too big.
async fn put_local_photo(State(app): S, body: Body) -> J<LocalProfile> {
    let bytes = axum::body::to_bytes(body, account::MAX_PHOTO_BYTES + 1)
        .await
        .map_err(|_| ApiErr::new(StatusCode::PAYLOAD_TOO_LARGE, account::PHOTO_TOO_BIG))?;
    Ok(Json(app.put_local_photo(&bytes).await?))
}

async fn delete_local_photo(State(app): S) -> J<Option<LocalProfile>> {
    Ok(Json(app.delete_local_photo().await?))
}

async fn patch_me(State(app): S, Json(b): Json<MePatch>) -> J<Me> {
    Ok(Json(app.patch_me(b).await?))
}

async fn user(State(app): S, Path(id): Path<String>) -> J<Profile> {
    Ok(Json(app.profile(id).await?))
}

async fn friends(State(app): S) -> J<Friends> {
    Ok(Json(app.friends().await?))
}

async fn add_friend(State(app): S, Json(b): Json<AddFriend>) -> J<Friends> {
    Ok(Json(app.add_friend(b).await?))
}

async fn accept_friend(State(app): S, Path(id): Path<String>) -> J<Friends> {
    Ok(Json(app.answer_request(id, true).await?))
}

async fn decline_friend(State(app): S, Path(id): Path<String>) -> J<Friends> {
    Ok(Json(app.answer_request(id, false).await?))
}

async fn unfriend(State(app): S, Path(id): Path<String>) -> J<Friends> {
    Ok(Json(app.unfriend(id).await?))
}

async fn create_invite(State(app): S) -> J<Invite> {
    Ok(Json(app.create_invite().await?))
}

async fn redeem_invite(State(app): S, Json(b): Json<RedeemInvite>) -> J<Friends> {
    Ok(Json(app.redeem_invite(b).await?))
}

async fn cancel_invite(State(app): S, Path(id): Path<String>) -> J<Friends> {
    Ok(Json(app.cancel_invite(id).await?))
}

async fn block(State(app): S, Json(b): Json<BlockPerson>) -> J<Friends> {
    Ok(Json(app.block(b).await?))
}

async fn unblock(State(app): S, Path(id): Path<String>) -> J<Friends> {
    Ok(Json(app.unblock(id).await?))
}

async fn inbox(State(app): S) -> J<Vec<InboxItem>> {
    Ok(Json(app.inbox().await?))
}

async fn open_inbox(State(app): S, Path(id): Path<String>) -> J<ImportPreview> {
    Ok(Json(app.open_inbox(id).await?))
}

async fn dismiss_inbox(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.dismiss_inbox(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_course(State(app): S, Path(id): Path<String>, Json(b): Json<SendCourse>) -> J<SentCourse> {
    Ok(Json(app.send_course(id, b).await?))
}

// ───────────────────────────── together ─────────────────────────────

async fn together(State(app): S) -> Json<TogetherState> {
    Json(app.together.state())
}

async fn together_addresses(State(app): S) -> Json<Vec<RoomAddress>> {
    Json(app.together.addresses())
}

async fn host_room(State(app): S, Json(b): Json<HostRoom>) -> J<TogetherState> {
    Ok(Json(app.together.host(&app, b).await?))
}

async fn join_room(State(app): S, Json(b): Json<JoinRoom>) -> J<TogetherState> {
    Ok(Json(app.together.join(&app, b).await?))
}

async fn leave_room(State(app): S) -> J<TogetherState> {
    Ok(Json(app.together.leave(&app).await?))
}

async fn room_progress(State(app): S, Json(b): Json<RoomProgress>) -> ApiResult<StatusCode> {
    app.together.progress(b).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn room_say(State(app): S, Json(b): Json<RoomSay>) -> ApiResult<StatusCode> {
    app.together.say(b).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn room_timer(State(app): S, Json(b): Json<RoomTimerChange>) -> J<TogetherState> {
    Ok(Json(app.together.timer(b)?))
}

async fn start_duel(State(app): S, Json(b): Json<StartDuel>) -> J<TogetherState> {
    Ok(Json(app.together.duel(&app, b).await?))
}

async fn rematch(State(app): S) -> J<TogetherState> {
    Ok(Json(app.together.rematch()?))
}

async fn duel_answer(State(app): S, Json(b): Json<DuelAnswer>) -> ApiResult<StatusCode> {
    app.together.answer(b).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ───────────────────────────── events ─────────────────────────────

async fn events(State(app): S) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let live = BroadcastStream::new(app.events.subscribe()).filter_map(|e| async move {
        let e = e.ok()?;
        let json = serde_json::to_string(&e).ok()?;
        Some(Ok(SseEvent::default().event("message").data(json)))
    });
    // A comment right away so the response (and its headers) flush before the first real event.
    let stream = futures_util::stream::once(async { Ok(SseEvent::default().comment("connected")) })
        .chain(live)
        .take_until(app.shutdown.clone().cancelled_owned());
    Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15)))
}

// ───────────────────────────── the SPA ─────────────────────────────

#[derive(RustEmbed)]
#[folder = "../../web/build"]
#[allow_missing = true]
struct Ui;

/// The embedded web build's id: [`web_build_hash`] of its files, computed once.
static BUILD_ID: LazyLock<String> = LazyLock::new(|| {
    web_build_hash(
        Ui::iter().filter_map(|name| Ui::get(&name).map(|f| (name.into_owned(), f.metadata.sha256_hash()))).collect(),
    )
});

fn build_id() -> &'static str {
    &BUILD_ID
}

/// A short hash over every file's name and content hash, in name order: any change to the built web app changes it.
fn web_build_hash(mut files: Vec<(String, [u8; 32])>) -> String {
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut hash = Sha256::new();
    for (name, sha) in &files {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(sha);
    }
    hash.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// `GET /version`: never cached, so a tab asking again always hears the running server.
async fn version() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-store")], Json(BuildInfo { build: build_id().to_owned() }))
}

async fn spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (file, name) = match Ui::get(path).filter(|_| !path.is_empty()) {
        Some(f) => (f, path),
        None => match Ui::get("index.html") {
            Some(f) => (f, "index.html"),
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    "The CRAM web UI is not built. Run `npm run build` in web/ and rebuild cram.",
                )
                    .into_response();
            }
        },
    };
    let cache = if name.starts_with("_app/immutable/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    (
        [(header::CONTENT_TYPE, mime.as_ref().to_owned()), (header::CACHE_CONTROL, cache.to_owned())],
        file.data.into_owned(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_id_is_present_and_stable_within_a_build() {
        let id = build_id();
        assert_eq!(id.len(), 16, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert_eq!(build_id(), id);
        assert!(std::ptr::eq(build_id(), id), "computed once per process");
        let files = Ui::iter().filter_map(|name| Ui::get(&name).map(|f| (name.into_owned(), f.metadata.sha256_hash())));
        assert_eq!(web_build_hash(files.collect()), id, "the hash of the embedded files");
    }

    #[test]
    fn the_build_id_follows_every_file_of_the_web_build() {
        let build = || vec![("index.html".to_owned(), [1u8; 32]), ("_app/immutable/a.js".to_owned(), [2u8; 32])];
        let id = web_build_hash(build());
        let mut reordered = build();
        reordered.reverse();
        assert_eq!(web_build_hash(reordered), id, "order doesn't matter");
        let mut changed = build();
        changed[1].1[0] = 3;
        assert_ne!(web_build_hash(changed), id, "a changed file");
        let mut renamed = build();
        renamed[1].0 = "_app/immutable/b.js".to_owned();
        assert_ne!(web_build_hash(renamed), id, "a renamed file");
        let mut more = build();
        more.push(("robots.txt".to_owned(), [0u8; 32]));
        assert_ne!(web_build_hash(more), id, "an added file");
        assert_eq!(web_build_hash(Vec::new()).len(), 16, "even with no web build");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_version_route_answers_the_build_id_uncached() {
        let app = crate::share::tests::app("http://127.0.0.1:9", "api-version");
        let (base, client) = crate::guard::tests::serve(&app).await;
        let res = client.build().expect("client").get(format!("{base}/api/version")).send().await.expect("get");
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let info: BuildInfo = res.json().await.expect("BuildInfo");
        assert_eq!(info.build, build_id());
        std::fs::remove_dir_all(&app.data).ok();
    }

    /// The path is what agents, pdftotext and qpdf are given, so it must be one other programs can open.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_is_kept_whole_under_a_path_other_programs_can_open() {
        let app = crate::share::tests::app("http://127.0.0.1:9", "api-upload");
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
        let (base, client) = crate::guard::tests::serve(&app).await;
        // a phone's file name, uploaded to CRAM on any computer
        let body = "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Week 3: limits?.txt\"\r\n\r\n\
                    lim x\r\n--x--\r\n";
        let res = client
            .build()
            .expect("client")
            .post(format!("{base}/api/courses/{}/sources", course.id))
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
            .body(body)
            .send()
            .await
            .expect("post");
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let kept: Vec<Source> = res.json().await.expect("sources");
        let path = FsPath::new(&kept[0].path);
        assert_eq!(std::fs::read(path).expect("file"), b"lim x");
        assert_eq!(path.parent(), Some(app.sources_dir(&course.id).as_path()));
        assert!(!kept[0].path.starts_with(r"\\?\"), "{}", kept[0].path);
        std::fs::remove_dir_all(&app.data).ok();
    }

    /// The Tutor page's "Step 2 of 5": per chat of the course with a lesson plan, its latest plan; chats with no plan
    /// and other courses' chats are left out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_lessons_route_answers_where_each_planned_chat_stands() {
        let app = crate::share::tests::app("http://127.0.0.1:9", "api-lessons");
        let course = |title: &str| NewCourse {
            title: title.into(),
            subject: String::new(),
            exam_at: None,
            exam_label: String::new(),
            settings: None,
            visibility: None,
        };
        let mine = app.create_course(course("C++")).await.expect("course");
        let other = app.create_course(course("MATH 151")).await.expect("course");
        let chat = |course_id: &str, title: &str| Chat {
            id: new_id(),
            course_id: course_id.into(),
            title: title.into(),
            role: ChatRole::Tutor,
            unit_ids: vec![],
            parent_id: None,
            excerpt: String::new(),
            branch_message_id: None,
            effort: Effort::Normal,
            style: None,
            strictness: None,
            status: ChatStatus::Idle,
            error: String::new(),
            created_at: 1,
            updated_at: 1,
        };
        let plan = |current: u16, steps: usize| {
            let step = OutlineStep { title: "Step".into(), objective: String::new(), minutes: 5 };
            LessonOutline { steps: vec![step; steps], current }
        };
        let message = |chat_id: &str, at: i64, outline: Option<LessonOutline>| ChatMessage {
            id: new_id(),
            chat_id: chat_id.into(),
            author: Author::Agent,
            text: String::new(),
            tool: None,
            widget: None,
            at,
            entry_id: String::new(),
            lesson: None,
            outline,
            images: vec![],
        };
        let (planned, replanned, unplanned, elsewhere) =
            (chat(&mine.id, "Functions"), chat(&mine.id, "Pointers"), chat(&mine.id, "Ask"), chat(&other.id, "Limits"));
        let seed = [
            message(&planned.id, 2, Some(plan(1, 5))),
            message(&planned.id, 3, None),
            message(&replanned.id, 2, Some(plan(0, 3))),
            message(&replanned.id, 4, Some(plan(3, 3))),
            message(&unplanned.id, 2, None),
            message(&elsewhere.id, 2, Some(plan(2, 4))),
        ];
        let (want_planned, want_replanned) = (planned.id.clone(), replanned.id.clone());
        app.db
            .call(move |c| {
                for chat in [planned, replanned, unplanned, elsewhere] {
                    db::insert_chat(c, &db::ChatRow { chat, session_file: String::new(), origin_key: None })?;
                }
                seed.iter().try_for_each(|m| db::insert_message(c, m))
            })
            .await
            .expect("seed");

        let (base, client) = crate::guard::tests::serve(&app).await;
        let client = client.build().expect("client");
        let res = client.get(format!("{base}/api/courses/{}/lessons", mine.id)).send().await.expect("get");
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let mut got: Vec<LessonProgress> = res.json().await.expect("LessonProgress list");
        got.sort_by_key(|p| p.steps);
        assert_eq!(
            got,
            vec![
                LessonProgress { chat_id: want_replanned, current: 3, steps: 3 },
                LessonProgress { chat_id: want_planned, current: 1, steps: 5 },
            ],
            "the latest plan of each planned chat, finished or not"
        );
        let gone = client.get(format!("{base}/api/courses/nope/lessons")).send().await.expect("get");
        assert_eq!(gone.status(), reqwest::StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(&app.data).ok();
    }
}
