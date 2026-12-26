//! Quick cram: go over one thing with the tutor without setting up a course. It is a light course (flagged `quick`,
//! no exam, nothing to place, no map to build) holding one unit, the topic in the learner's words. Their material
//! (files and links) goes in as its sources, and the usual Tutor chat teaches that unit with every tool it has; its
//! system prompt gains `prompts/quick.md`. It lists, opens and deletes like any course.
//!
//! Made in one go: the topic and every link are checked before anything exists, and if the material or the tutor
//! can't be set up, the course goes again, so no half-made quick cram is ever left behind.

use std::path::PathBuf;

use contract::*;

use crate::agent::chat::{self, clip};
use crate::api::guess_kind;
use crate::app::{AppRef, new_id, now_ms};
use crate::db;
use crate::error::{ApiErr, ApiResult};
use crate::ops::{default_settings, link_source};
use crate::platform;

/// The longest name the topic gets as the course and unit title; the whole topic stays in the unit's summary.
const TITLE_CHARS: usize = 60;
/// What a quick cram is sized for (the tutor is told 15 to 30 minutes).
const MINUTES: u16 = 20;
/// More links than this is a course, not a quick cram.
const MAX_LINKS: usize = 20;

/// A file the learner attached, already written to a staging folder: its name and where it sits.
pub struct Staged {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
}

/// Where uploads for a quick cram wait until the course exists.
pub fn staging_dir(app: &AppRef) -> PathBuf {
    app.data.join("imports").join(format!("quick-{}", new_id()))
}

pub async fn create(app: &AppRef, input: NewQuickCram, files: Vec<Staged>) -> ApiResult<QuickCram> {
    let topic = input.topic.split_whitespace().collect::<Vec<_>>().join(" ");
    if topic.is_empty() {
        return Err(ApiErr::bad("Say what you want to go over."));
    }
    if input.links.len() > MAX_LINKS {
        return Err(ApiErr::bad(format!("A quick cram takes up to {MAX_LINKS} links. Make a course for more.")));
    }
    let title = clip(&topic, TITLE_CHARS);
    let now = now_ms();
    let course = Course {
        id: new_id(),
        title: title.clone(),
        subject: String::new(),
        exam_at: None,
        exam_label: String::new(),
        settings: default_settings(),
        created_at: now,
        origin: None,
        share: None,
        priming: PrimingStatus::Skipped,
        visibility: Visibility::Private,
        quick: true,
    };
    // Every link is checked before anything is made; one that isn't a public web address says which.
    let mut sources = Vec::with_capacity(input.links.len() + files.len());
    for link in &input.links {
        let s = link_source(&course.id, link)
            .map_err(|e| ApiErr::bad(format!("{} ({})", e.message, clip(link.url.trim(), 60))))?;
        sources.push(s);
    }
    let unit = Unit {
        id: new_id(),
        course_id: course.id.clone(),
        title,
        summary: format!("What the learner wants to go over, in their words: “{topic}”"),
        objectives: Vec::new(),
        est_minutes: MINUTES,
        weight: 2,
        source_refs: Vec::new(),
        module: String::new(),
        pos: None,
        tested_out: false,
        mastered_at: None,
        started_at: None,
        prior: None,
        struggling: false,
        created_at: now,
    };
    match make(app, &course, &unit, sources, files, &topic).await {
        Ok((unit, chat)) => {
            app.emit(Event::CourseChanged { course_id: course.id.clone() });
            app.graph_changed(&course.id);
            Ok(QuickCram { course, unit, chat })
        }
        Err(e) => {
            chat::close_course(app, &course.id);
            let id = course.id.clone();
            if let Err(e) = app.db.call(move |c| db::delete_course(c, &id)).await
                && e.status != axum::http::StatusCode::NOT_FOUND
            {
                tracing::warn!("removing a quick cram that didn't finish: {e}");
            }
            platform::remove_dir(&app.course_dir(&course.id)).await;
            app.emit(Event::CourseChanged { course_id: course.id.clone() });
            Err(e)
        }
    }
}

/// The course, its unit and material in one transaction, then the Tutor chat (which starts the unit), and the unit
/// as it is stored after that.
async fn make(
    app: &AppRef,
    course: &Course,
    unit: &Unit,
    mut sources: Vec<Source>,
    files: Vec<Staged>,
    topic: &str,
) -> ApiResult<(Unit, Chat)> {
    for dir in [app.sources_dir(&course.id), app.chats_dir(&course.id), app.prompts_dir(&course.id)] {
        tokio::fs::create_dir_all(dir).await?;
    }
    let dir = app.sources_dir(&course.id);
    for f in files {
        let to = dir.join(&f.name);
        tokio::fs::rename(&f.path, &to).await?;
        sources.push(Source {
            id: new_id(),
            course_id: course.id.clone(),
            kind: guess_kind(&f.name, f.bytes),
            name: f.name,
            path: dunce::canonicalize(&to).unwrap_or(to).display().to_string(),
            bytes: f.bytes,
            added_at: course.created_at,
            accepted: true,
            priority: false,
            note: String::new(),
        });
    }
    let (c, u) = (course.clone(), unit.clone());
    app.db
        .call(move |db| {
            let tx = db.transaction()?;
            db::insert_course(&tx, &c)?;
            db::insert_unit(&tx, &u)?;
            for s in &sources {
                db::insert_source(&tx, s)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    // The topic is the chat's first message when an agent can answer it; without one the chat waits, and the topic
    // stays in the unit's summary for when the tutor is back.
    let message = if app.agents.info(app).await.available { topic.to_owned() } else { String::new() };
    let chat = chat::create(
        app,
        NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Tutor,
            unit_ids: vec![unit.id.clone()],
            message,
            excerpt: String::new(),
            effort: None,
        },
        Vec::new(),
    )
    .await?;
    let id = unit.id.clone();
    let unit = app.db.call(move |c| db::unit(c, &id)).await?;
    Ok((unit, chat))
}

#[cfg(test)]
mod tests;
