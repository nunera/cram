//! The HTTP API (`/api`), the SSE stream and the embedded SPA.

use std::convert::Infallible;
use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post};
use contract::*;
use cram_core::share::MAX_BUNDLE_BYTES;
use futures_util::{Stream, StreamExt};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::account;
use crate::agent::{chat, workers};
use crate::app::{AppRef, new_id, now_ms};
use crate::db;
use crate::error::{ApiErr, ApiResult};
use crate::priming;
use crate::share;
use crate::{cram, quick, scheduler, sheet};

type S = State<AppRef>;
type J<T> = ApiResult<Json<T>>;

pub fn router(app: AppRef) -> Router {
    let api = Router::new()
        .route("/agent", get(agent))
        .route("/courses", get(courses).post(create_course))
        .route("/courses/{id}", patch(patch_course).delete(delete_course))
        .route("/quick", post(create_quick))
        .route("/courses/{id}/graph", get(graph))
        .route("/courses/{id}/sources", post(upload).layer(DefaultBodyLimit::disable()))
        .route("/courses/{id}/links", post(add_link))
        .route("/hear", post(hear))
        .route("/sources/{id}/file", get(source_file))
        .route("/sources/{id}", axum::routing::delete(delete_source))
        .route("/courses/{id}/build", post(build))
        .route("/courses/{id}/units", post(create_unit))
        .route("/units/{id}", patch(patch_unit).delete(delete_unit))
        .route("/units/{id}/start", post(start_unit))
        .route("/prereqs", post(link).delete(unlink))
        .route("/courses/{id}/cards", get(cards))
        .route("/cards", post(create_card))
        .route("/cards/{id}", patch(patch_card).delete(delete_card))
        .route("/review/queue", post(queue))
        .route("/review/grade", post(grade))
        .route("/review/check", post(check))
        .route("/scheduler", get(scheduler_info))
        .route("/scheduler/fit", post(fit_scheduler))
        .route("/courses/{id}/quizzes", get(quizzes).post(create_quiz))
        .route("/quizzes/{id}", get(quiz).delete(delete_quiz))
        .route("/quizzes/{id}/start", post(start_quiz))
        .route("/quizzes/{id}/answer", post(answer))
        .route("/quizzes/{id}/reflect", post(reflect))
        .route("/quizzes/{id}/finish", post(finish_quiz))
        .route("/courses/{id}/plan", get(plan))
        .route("/courses/{id}/overrides", axum::routing::put(overrides))
        .route("/courses/{id}/insights", get(insights))
        .route("/courses/{id}/priming", get(current_priming).post(start_priming))
        .route("/courses/{id}/priming/skip", post(skip_priming))
        .route("/priming/{id}", get(priming_session))
        .route("/priming/{id}/answer", post(priming_answer))
        .route("/priming/{id}/confidence", post(priming_confidence))
        .route("/priming/{id}/flag", post(priming_flag))
        .route("/priming/{id}/rate", post(priming_rate))
        .route("/priming/{id}/finish", post(finish_priming))
        .route("/priming/{id}/abandon", post(abandon_priming))
        .route("/units/{id}/prior", patch(patch_prior))
        .route("/units/{id}/flag", axum::routing::put(set_flag))
        .route("/courses/{id}/cram", get(current_cram).post(start_cram))
        .route("/cram/{id}/block/{i}/start", post(start_block))
        .route("/cram/{id}/block/{i}/done", post(block_done))
        .route("/cram/{id}/block/{i}/skip", post(block_skip))
        .route("/cram/{id}/stop", post(stop_cram))
        .route("/courses/{id}/sheet", get(cram_sheet).post(regenerate_sheet))
        .route("/courses/{id}/chats", get(chats))
        .route("/chats", post(create_chat))
        .route("/chats/{id}", patch(patch_chat).delete(delete_chat))
        .route("/chats/{id}/messages", get(messages).post(send))
        .route("/chats/{id}/stop", post(stop))
        .route("/chats/{id}/branch", post(branch))
        .route("/widgets/{id}/reply", post(widget_reply))
        .route("/widgets/{id}/check", post(widget_check))
        .route("/lessons/{id}/reply", post(lesson_reply))
        .route("/courses/{id}/export", post(export))
        .route("/courses/{id}/publish", post(publish).delete(unpublish))
        .route("/courses/{id}/update", get(check_update).post(apply_update))
        .route(
            "/import/preview",
            post(import_preview).layer(DefaultBodyLimit::max(MAX_BUNDLE_BYTES as usize + 1024 * 1024)),
        )
        .route("/import/{token}", post(import))
        .route("/account", get(account))
        .route("/account/me", patch(patch_me))
        .route("/account/skip", post(skip_account))
        .route("/profile/local", get(local_profile).put(put_local_profile))
        .route("/profile/local/photo", get(local_photo).put(put_local_photo).delete(delete_local_photo))
        .route("/auth/start", post(auth_start))
        .route("/auth/callback", get(auth_callback))
        .route("/auth/signout", post(sign_out))
        .route("/users/{id}", get(user))
        .route("/friends", get(friends))
        .route("/friends/requests", post(add_friend))
        .route("/friends/requests/{id}/accept", post(accept_friend))
        .route("/friends/requests/{id}/decline", post(decline_friend))
        .route("/friends/{id}", axum::routing::delete(unfriend))
        .route("/inbox", get(inbox))
        .route("/inbox/{id}", axum::routing::delete(dismiss_inbox))
        .route("/inbox/{id}/open", post(open_inbox))
        .route("/courses/{id}/send", post(send_course))
        .route("/events", get(events))
        .fallback(|| async { ApiErr::not_found("API route") });
    Router::new().nest("/api", api).fallback(spa).with_state(app)
}

// ───────────────────────────── agent and courses ─────────────────────────────

async fn agent(State(app): S) -> Json<AgentInfo> {
    Json(app.agents.info(&app).await)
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

async fn create_quick(State(app): S, Json(b): Json<NewQuickCram>) -> J<QuickCram> {
    Ok(Json(quick::create(&app, b).await?))
}

async fn patch_course(State(app): S, Path(id): Path<String>, Json(b): Json<CoursePatch>) -> J<Course> {
    Ok(Json(app.patch_course(id, b).await?))
}

async fn delete_course(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    chat::close_course(&app, &id);
    let cid = id.clone();
    if let Ok(course) = app.db.call(move |c| db::course(c, &cid)).await {
        app.unlist_quietly(&course).await;
    }
    let cid = id.clone();
    app.db.call(move |c| db::delete_course(c, &cid)).await?;
    let dir = app.course_dir(&id);
    if let Err(e) = tokio::fs::remove_dir_all(&dir).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing {}: {e}", dir.display());
    }
    app.emit(Event::CourseChanged { course_id: id });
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
    if clean.is_empty() { "upload".to_owned() } else { clean }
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
            path: std::fs::canonicalize(&path).unwrap_or(path).display().to_string(),
            bytes,
            added_at: now,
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
    Ok(Json(sources))
}

async fn add_link(State(app): S, Path(course_id): Path<String>, Json(b): Json<NewLink>) -> J<Source> {
    Ok(Json(app.add_link(course_id, b).await?))
}

async fn hear(Json(b): Json<HearRequest>) -> J<Heard> {
    Ok(Json(cram_core::heard::hear(&b.text, crate::app::clock())))
}

async fn source_file(State(app): S, Path(id): Path<String>) -> ApiResult<Response> {
    let s = app.db.call(move |c| db::source(c, &id)).await?;
    if s.kind == SourceKind::Link {
        return Ok(axum::response::Redirect::to(&s.path).into_response());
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

async fn delete_source(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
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

/// Opening a quiz that still has typed questions turns them into multiple choice first.
async fn quiz(State(app): S, Path(id): Path<String>) -> J<Quiz> {
    let q = app.db.call(move |c| db::quiz(c, &id)).await?;
    Ok(Json(workers::ensure_mcq(&app, q).await?))
}

async fn delete_quiz(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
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

async fn overrides(State(app): S, Path(id): Path<String>, Json(list): Json<Vec<DayOverride>>) -> J<Plan> {
    Ok(Json(app.set_overrides(id, list).await?))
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

async fn priming_confidence(
    State(app): S,
    Path(id): Path<String>,
    Json(b): Json<PrimingConfidence>,
) -> J<PrimingSession> {
    Ok(Json(priming::confidence(&app, id, b).await?))
}

async fn priming_flag(State(app): S, Path(id): Path<String>, Json(b): Json<FlagPrimingQuestion>) -> J<PrimingSession> {
    Ok(Json(priming::flag(&app, id, b).await?))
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

// ───────────────────────────── time-aware planning ─────────────────────────────

async fn set_flag(State(app): S, Path(id): Path<String>, Json(b): Json<UnitFlagPatch>) -> J<Unit> {
    Ok(Json(app.set_unit_flag(id, b).await?))
}

async fn start_cram(State(app): S, Path(id): Path<String>, Json(b): Json<StartCram>) -> J<CramSession> {
    Ok(Json(cram::start(&app, id, b).await?))
}

async fn current_cram(State(app): S, Path(id): Path<String>) -> J<Option<CramSession>> {
    Ok(Json(cram::current(&app, id).await?))
}

async fn start_block(State(app): S, Path((id, i)): Path<(String, usize)>) -> J<CramSession> {
    Ok(Json(cram::start_block(&app, id, i).await?))
}

async fn block_done(State(app): S, Path((id, i)): Path<(String, usize)>) -> J<CramSession> {
    Ok(Json(cram::finish_block(&app, id, i, CramBlockStatus::Done).await?))
}

async fn block_skip(State(app): S, Path((id, i)): Path<(String, usize)>) -> J<CramSession> {
    Ok(Json(cram::finish_block(&app, id, i, CramBlockStatus::Skipped).await?))
}

async fn stop_cram(State(app): S, Path(id): Path<String>) -> J<CramSession> {
    Ok(Json(cram::stop(&app, id).await?))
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

async fn create_chat(State(app): S, Json(b): Json<NewChat>) -> J<Chat> {
    Ok(Json(chat::create(&app, b).await?))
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

async fn send(State(app): S, Path(id): Path<String>, Json(b): Json<SendMessage>) -> ApiResult<StatusCode> {
    chat::send(&app, &id, b.text).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn stop(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    chat::stop(&app, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn branch(State(app): S, Path(id): Path<String>, Json(b): Json<BranchChat>) -> J<Chat> {
    Ok(Json(chat::branch(&app, id, b).await?))
}

async fn widget_check(State(app): S, Path(id): Path<String>, Json(r): Json<WidgetCheck>) -> J<WidgetChecked> {
    Ok(Json(chat::widget_check(&app, id, &r.answer).await?))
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

async fn export(State(app): S, Path(id): Path<String>, Json(o): Json<ShareOptions>) -> ApiResult<Response> {
    let (title, bytes) = app.export_file(id, o).await?;
    let name = format!("{}.cram", title.trim().replace(['/', '\\'], "-"));
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, attachment(&name))
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(Body::from(bytes))
        .map_err(|e| ApiErr::internal(e.to_string()))
}

async fn publish(State(app): S, Path(id): Path<String>, Json(o): Json<ShareOptions>) -> J<PublishResult> {
    Ok(Json(app.publish(id, o).await?))
}

async fn unpublish(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.unpublish(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn check_update(State(app): S, Path(id): Path<String>) -> J<UpdateCheck> {
    Ok(Json(app.check_update(id).await?))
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
        let mut bytes = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(bad)? {
            if (bytes.len() + chunk.len()) as u64 > MAX_BUNDLE_BYTES {
                return Err(ApiErr::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "This file is over 50 MB; CRAM opens shared courses up to 50 MB.",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(Json(app.preview_file(bytes).await?));
    }
    Err(ApiErr::bad("Attach a .cram file (form field `file`)."))
}

async fn import(State(app): S, Path(token): Path<String>) -> J<Course> {
    let course = app.import(token).await?;
    // Importing a share already here merges into that course, which can rewrite units' content.
    priming::content_changed(&app, &course.id);
    Ok(Json(course))
}

// ───────────────────────────── accounts ─────────────────────────────

async fn account(State(app): S) -> J<Account> {
    Ok(Json(app.account().await?))
}

async fn auth_start(State(app): S, headers: HeaderMap) -> J<AuthStart> {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    Ok(Json(app.auth_start(host).await?))
}

/// Where Google's answer comes back (through the share service); the browser lands on the app either way.
async fn auth_callback(State(app): S, Query(back): Query<account::Callback>) -> Redirect {
    let to = app.auth_callback(back).await;
    if to == "/" {
        let app = AppRef::clone(&app);
        tokio::spawn(async move { app.sync_all_listings().await });
    }
    Redirect::to(&to)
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
