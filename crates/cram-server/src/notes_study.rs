//! Studying a unit's notes (docs/notes.md § "Studying the notes"): Got it / Shaky on each part, the plan step shaky
//! parts make (`cram_core::plan::bring_back`), your highlights and crossed-out words, and the quizzes the four-step
//! path stands on. Marks name a part by its title as written, so only marks on parts the Detailed notes have now are
//! listed or planned. Highlights are kept as the words and a little text either side; the page finds them again
//! (`study.ts`).

use std::collections::{BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use contract::*;
use cram_core::plan::{self, ShakyUnit};
use cram_core::{Clock, Plan};
use rusqlite::{Connection, OptionalExtension, params};

use crate::app::{AppRef, Snapshot, new_id, now_ms};
use crate::db;
use crate::error::{ApiErr, ApiResult};

/// The most a highlight keeps: of its words, and of the text either side.
const MAX_QUOTE: usize = 2000;
const MAX_CONTEXT: usize = 64;

/// The part titles of a unit's Detailed notes now; `None` when it has none (or they don't read as notes).
fn parts_now(c: &Connection, unit_id: &str) -> ApiResult<Option<BTreeSet<String>>> {
    let Some(row) = db::unit_notes(c, unit_id)? else { return Ok(None) };
    Ok(cram_core::notes::parse(&row.detailed).ok().map(|n| n.parts.into_iter().map(|p| p.title).collect()))
}

/// A mark row: the part, got or shaky, when last marked Shaky, when marked.
type MarkRow = (String, String, Option<Ms>, Ms);

fn mark_rows(c: &Connection, unit_id: &str) -> ApiResult<Vec<MarkRow>> {
    let mut stmt = c.prepare_cached(
        "SELECT part, mark, shaky_at, marked_at FROM notes_marks WHERE unit_id = ?1 ORDER BY marked_at, rowid",
    )?;
    let rows = stmt.query_map([unit_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn mark_of(s: &str) -> PartMark {
    if s == "shaky" { PartMark::Shaky } else { PartMark::Got }
}

fn read(c: &Connection, unit_id: &str) -> ApiResult<NotesStudy> {
    db::unit(c, unit_id)?;
    let parts = parts_now(c, unit_id)?.unwrap_or_default();
    let marks = mark_rows(c, unit_id)?
        .into_iter()
        .filter(|(part, ..)| parts.contains(part))
        .map(|(part, mark, _, at)| NotesMark { part, mark: mark_of(&mark), at })
        .collect();
    let mut stmt = c.prepare_cached(
        "SELECT id, quote, before, after, crossed_out, created_at FROM notes_highlights WHERE unit_id = ?1 \
         ORDER BY created_at, rowid",
    )?;
    let highlights = stmt
        .query_map([unit_id], |r| {
            Ok(NotesHighlight {
                id: r.get(0)?,
                quote: r.get(1)?,
                before: r.get(2)?,
                after: r.get(3)?,
                crossed_out: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(NotesStudy { unit_id: unit_id.to_owned(), marks, highlights })
}

/// Marks a part (or takes its mark off). Got it keeps when the part was last Shaky, for the plan's done step.
fn set_mark(c: &Connection, unit_id: &str, m: &MarkPart) -> ApiResult<()> {
    db::unit(c, unit_id)?;
    if !parts_now(c, unit_id)?.is_some_and(|p| p.contains(&m.part)) {
        return Err(ApiErr::bad(format!("The notes have no part “{}”.", m.part)));
    }
    let at = now_ms();
    match m.mark {
        None => c.execute("DELETE FROM notes_marks WHERE unit_id = ?1 AND part = ?2", params![unit_id, m.part])?,
        Some(PartMark::Shaky) => c.execute(
            "INSERT INTO notes_marks (unit_id, part, mark, shaky_at, marked_at) VALUES (?1, ?2, 'shaky', ?3, ?3) \
             ON CONFLICT(unit_id, part) DO UPDATE SET mark = 'shaky', shaky_at = ?3, marked_at = ?3",
            params![unit_id, m.part, at],
        )?,
        Some(PartMark::Got) => c.execute(
            "INSERT INTO notes_marks (unit_id, part, mark, marked_at) VALUES (?1, ?2, 'got', ?3) \
             ON CONFLICT(unit_id, part) DO UPDATE SET mark = 'got', marked_at = ?3",
            params![unit_id, m.part, at],
        )?,
    };
    Ok(())
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn insert_highlight(c: &Connection, unit_id: &str, h: NewHighlight) -> ApiResult<NotesHighlight> {
    db::unit(c, unit_id)?;
    if h.quote.trim().is_empty() {
        return Err(ApiErr::bad("No words are selected."));
    }
    if h.quote.chars().count() > MAX_QUOTE {
        return Err(ApiErr::bad("That is too much to mark at once."));
    }
    let before: String = {
        let n = h.before.chars().count();
        h.before.chars().skip(n.saturating_sub(MAX_CONTEXT)).collect()
    };
    let out = NotesHighlight {
        id: new_id(),
        quote: h.quote,
        before,
        after: clip(&h.after, MAX_CONTEXT),
        crossed_out: h.crossed_out,
        created_at: now_ms(),
    };
    c.execute(
        "INSERT INTO notes_highlights (id, unit_id, quote, before, after, crossed_out, created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![out.id, unit_id, out.quote, out.before, out.after, out.crossed_out, out.created_at],
    )?;
    Ok(out)
}

fn delete_highlight(c: &Connection, unit_id: &str, id: &str) -> ApiResult<()> {
    let n = c.execute("DELETE FROM notes_highlights WHERE id = ?1 AND unit_id = ?2", params![id, unit_id])?;
    if n == 0 {
        return Err(ApiErr::not_found("Highlight"));
    }
    Ok(())
}

/// Every question of the quiz is a twin of a miss (what Fix serves).
fn is_fix(c: &Connection, q: &Quiz) -> ApiResult<bool> {
    if q.questions.is_empty() {
        return Ok(false);
    }
    let mut stmt = c.prepare_cached("SELECT root IS NOT NULL FROM level_twins WHERE id = ?1")?;
    for question in &q.questions {
        let twin: Option<bool> = stmt.query_row([&question.id], |r| r.get(0)).optional()?;
        if twin != Some(true) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The latest checkpoint or practice quiz on just this unit that isn't a Fix, and the latest Fix since it.
fn path(c: &Connection, unit_id: &str) -> ApiResult<UnitPath> {
    let unit = db::unit(c, unit_id)?;
    let mut quiz_id = None;
    let mut fix_quiz_id = None;
    // newest first
    for q in db::quizzes(c, &unit.course_id)? {
        if q.status == QuizStatus::Failed
            || q.config.unit_ids != [unit.id.as_str()]
            || !matches!(q.config.kind, QuizKind::Checkpoint | QuizKind::Practice)
        {
            continue;
        }
        if is_fix(c, &q)? {
            fix_quiz_id.get_or_insert(q.id);
        } else {
            quiz_id = Some(q.id);
            break;
        }
    }
    Ok(UnitPath { unit_id: unit.id, quiz_id, fix_quiz_id })
}

/// The course's units with shaky parts (on parts their notes have now), or whose last shaky part was cleared.
fn shaky_units(c: &Connection, s: &Snapshot) -> ApiResult<Vec<ShakyUnit>> {
    let mut stmt = c.prepare_cached(
        "SELECT m.unit_id, m.part, m.mark, m.shaky_at, m.marked_at FROM notes_marks m \
         JOIN units u ON u.id = m.unit_id WHERE u.course_id = ?1 AND m.shaky_at IS NOT NULL ORDER BY m.rowid",
    )?;
    let rows: Vec<(String, MarkRow)> = stmt
        .query_map([&s.course.id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))?
        .collect::<Result<_, _>>()?;
    let mut by_unit: HashMap<String, Vec<MarkRow>> = HashMap::new();
    for (unit, row) in rows {
        by_unit.entry(unit).or_default().push(row);
    }
    let mut out = Vec::new();
    for u in &s.units {
        let Some(rows) = by_unit.remove(&u.id) else { continue };
        let parts = parts_now(c, &u.id)?.unwrap_or_default();
        let rows: Vec<MarkRow> = rows.into_iter().filter(|(p, ..)| parts.contains(p)).collect();
        if rows.is_empty() {
            continue;
        }
        let shaky: Vec<String> = rows.iter().filter(|r| r.1 == "shaky").map(|r| r.0.clone()).collect();
        let cleared_at = rows.iter().filter(|r| r.1 == "got").map(|r| r.3).max();
        out.push(ShakyUnit { unit_id: u.id.clone(), parts: shaky, cleared_at });
    }
    Ok(out)
}

/// Puts the course's "Shaky parts" steps in its plan.
pub(crate) fn bring_back(c: &Connection, s: &Snapshot, p: &mut Plan, clk: Clock) -> ApiResult<()> {
    let shaky = shaky_units(c, s)?;
    plan::bring_back(p, &s.view(), &shaky, clk);
    Ok(())
}

// ───────────────────────────── routes ─────────────────────────────

type S = State<AppRef>;
type J<T> = ApiResult<Json<T>>;

/// The notes-study routes, merged into `/api`.
pub fn routes() -> Router<AppRef> {
    Router::new()
        .route("/units/{id}/notes/study", get(study))
        .route("/units/{id}/notes/marks", post(mark_part))
        .route("/units/{id}/notes/highlights", post(add_highlight))
        .route("/units/{id}/notes/highlights/{hid}", delete(remove_highlight))
        .route("/units/{id}/path", get(unit_path))
}

async fn study(State(app): S, Path(id): Path<String>) -> J<NotesStudy> {
    Ok(Json(app.db.call(move |c| read(c, &id)).await?))
}

/// Got it / Shaky changes the plan: it says so.
async fn mark_part(State(app): S, Path(id): Path<String>, Json(m): Json<MarkPart>) -> J<NotesStudy> {
    let (study, course_id) = app
        .db
        .call(move |c| {
            set_mark(c, &id, &m)?;
            Ok((read(c, &id)?, db::unit(c, &id)?.course_id))
        })
        .await?;
    app.emit(Event::PlanChanged { course_id });
    Ok(Json(study))
}

async fn add_highlight(State(app): S, Path(id): Path<String>, Json(h): Json<NewHighlight>) -> J<NotesHighlight> {
    Ok(Json(app.db.call(move |c| insert_highlight(c, &id, h)).await?))
}

async fn remove_highlight(State(app): S, Path((id, hid)): Path<(String, String)>) -> J<NotesStudy> {
    Ok(Json(
        app.db
            .call(move |c| {
                delete_highlight(c, &id, &hid)?;
                read(c, &id)
            })
            .await?,
    ))
}

async fn unit_path(State(app): S, Path(id): Path<String>) -> J<UnitPath> {
    Ok(Json(app.db.call(move |c| path(c, &id)).await?))
}

#[cfg(test)]
mod tests;
