//! The cram sheet (docs/crunch.md § 6): one section per covered unit, in exam-value order, with the learner's own
//! confident misses. Sections are written by `sheet_writer` agents in batches (like the priming bank), stored with
//! the unit's content hash, and rewritten when the unit changes. Without agents, or until a section is written, it
//! is assembled from the unit's card backs.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use contract::*;
use cram_core::{insights, plan};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::agent::prompts::Prompt;
use crate::agent::tools::args;
use crate::agent::workers::{Patience, WRITE_TIMEOUT, Worker};
use crate::app::{AppRef, Snapshot, clock, now_ms};
use crate::db::{self, SheetRow};
use crate::error::{ApiErr, ApiResult};
use crate::priming::{self, content_hash};

const TOOL: &str = "submit_sheet_sections";
/// Units per writer.
const BATCH: usize = 8;
/// Confident misses shown per section.
const MISSES: usize = 3;
/// After a failed write, opening the sheet doesn't start writers again for this long (Regenerate still does).
const RETRY_AFTER_MS: Ms = 10 * 60 * 1000;
/// At most two sheet writers at once.
static WRITERS: Semaphore = Semaphore::const_new(2);
/// Per course: units whose section is being written.
static FLIGHTS: LazyLock<Mutex<HashMap<Id, HashSet<Id>>>> = LazyLock::new(Mutex::default);
/// Per course: when a sheet writer last failed.
static FAILED: LazyLock<Mutex<HashMap<Id, Ms>>> = LazyLock::new(Mutex::default);

fn failed_recently(course_id: &str) -> bool {
    let failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    failed.get(course_id).is_some_and(|at| now_ms() - at < RETRY_AFTER_MS)
}

fn flights() -> std::sync::MutexGuard<'static, HashMap<Id, HashSet<Id>>> {
    FLIGHTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn writing(course_id: &str) -> bool {
    flights().get(course_id).is_some_and(|f| !f.is_empty())
}

/// What a sheet is built from, loaded in one go.
struct Loaded {
    snap: Snapshot,
    /// Units on the sheet, in exam-value order.
    units: Vec<Id>,
    rows: Vec<SheetRow>,
    misses: HashMap<Id, Vec<String>>,
}

/// The units the sheet covers: the plan's covered units (else every unit not excluded), highest weight first,
/// learning order within a weight.
fn sheet_units(s: &Snapshot, p: &Plan) -> Vec<Id> {
    let mut ids: Vec<Id> = p.units.iter().filter(|u| u.depth.is_some()).map(|u| u.unit_id.clone()).collect();
    if ids.is_empty() {
        ids = s.units.iter().filter(|u| u.flag != Some(UnitFlag::Excluded)).map(|u| u.id.clone()).collect();
    }
    let weight = |id: &Id| s.unit(id).map_or(0, |u| u.weight);
    ids.sort_by_key(|id| std::cmp::Reverse(weight(id)));
    ids
}

/// "prompt: you said X; it's Y." from priming and from reviews and quizzes, newest first, without repeats.
fn confident_misses(c: &Connection, s: &Snapshot, units: &[Id]) -> ApiResult<HashMap<Id, Vec<String>>> {
    let mut out: HashMap<Id, Vec<String>> = HashMap::new();
    let mut push = |unit: &Id, line: String| {
        let list = out.entry(unit.clone()).or_default();
        if list.len() < MISSES && !list.contains(&line) {
            list.push(line);
        }
    };
    let logs = db::logs(c, &s.course.id)?;
    let ins = insights::build(&s.view(), &logs, &s.quizzes, clock());
    for m in ins.mistakes.iter().filter(|m| m.confident && units.contains(&m.unit_id)) {
        let said = if m.response.trim().is_empty() {
            "you were sure".to_owned()
        } else {
            format!("you said {}", m.response.trim())
        };
        push(&m.unit_id, format!("{}: {said}; it's {}.", m.prompt.trim(), m.correct.trim()));
    }
    for unit in units {
        for a in db::unit_priming_answers(c, unit)?.iter().rev().filter(|a| priming::confident_miss(a)) {
            if let Ok(q) = db::bank_question(c, &a.question_id) {
                let line = format!(
                    "{}: you said {}; it's {}.",
                    q.prompt.trim(),
                    priming::shown(&q, &a.response),
                    priming::shown(&q, &q.answer)
                );
                push(unit, line);
            }
        }
    }
    Ok(out)
}

fn load(c: &Connection, course_id: &str) -> ApiResult<Loaded> {
    let snap = Snapshot::load(c, course_id)?;
    let p = plan::build(&snap.view(), &db::overrides(c, course_id)?, &db::logs(c, course_id)?, clock());
    let units = sheet_units(&snap, &p);
    let misses = confident_misses(c, &snap, &units)?;
    Ok(Loaded { rows: db::sheet_rows(c, course_id)?, units, misses, snap })
}

/// A section from the unit's cards: each front with its back; the objectives when it has no cards.
fn plain_body(u: &Unit, cards: &[Card]) -> String {
    let lines: Vec<String> = cards
        .iter()
        .filter(|c| c.unit_id == u.id && !c.suspended && !c.back.trim().is_empty())
        .map(|c| format!("- **{}** {}", c.front.trim(), c.back.trim()))
        .collect();
    if !lines.is_empty() {
        return lines.join("\n");
    }
    let mut body = u.summary.trim().to_owned();
    for o in &u.objectives {
        body.push_str(&format!("\n- {o}"));
    }
    body.trim().to_owned()
}

/// The sheet, and the units whose section is missing or stale.
fn assemble(l: &Loaded) -> (CramSheet, Vec<Id>) {
    let mut sections = Vec::with_capacity(l.units.len());
    let mut stale = Vec::new();
    let mut written = !l.units.is_empty();
    let mut updated_at = 0;
    for id in &l.units {
        let Some(u) = l.snap.unit(id) else { continue };
        let row = l.rows.iter().find(|r| &r.unit_id == id && r.unit_hash == content_hash(u));
        let body = match row {
            Some(r) => {
                updated_at = updated_at.max(r.updated_at);
                r.body.clone()
            }
            None => {
                stale.push(id.clone());
                written = false;
                plain_body(u, &l.snap.cards)
            }
        };
        sections.push(SheetSection {
            unit_id: id.clone(),
            title: u.title.clone(),
            body,
            your_misses: l.misses.get(id).cloned().unwrap_or_default(),
        });
    }
    let sheet = CramSheet {
        course_id: l.snap.course.id.clone(),
        sections,
        written,
        updating: false,
        updated_at: if updated_at == 0 { now_ms() } else { updated_at },
    };
    (sheet, stale)
}

/// The course's sheet. Missing or stale sections are written in the background when agents are available.
pub async fn get(app: &AppRef, course_id: String) -> ApiResult<CramSheet> {
    let id = course_id.clone();
    let loaded = app.db.call(move |c| load(c, &id)).await?;
    let (mut sheet, stale) = assemble(&loaded);
    if !stale.is_empty() && !failed_recently(&course_id) && app.agents.info(app).await.available {
        write(app, &course_id, stale);
    }
    sheet.updating = writing(&course_id);
    Ok(sheet)
}

/// Rewrites every section.
pub async fn regenerate(app: &AppRef, course_id: String) -> ApiResult<CramSheet> {
    let info = app.agents.info(app).await;
    if !info.available {
        return Err(ApiErr::unavailable(format!(
            "The sheet is written by an agent, and omp is unavailable: {}",
            info.error
        )));
    }
    let id = course_id.clone();
    let loaded = app.db.call(move |c| load(c, &id)).await?;
    write(app, &course_id, loaded.units.clone());
    let (mut sheet, _) = assemble(&loaded);
    sheet.updating = writing(&course_id);
    app.emit(Event::SheetChanged { course_id });
    Ok(sheet)
}

/// Starts writers for `units` not already being written, in exam-value order, `BATCH` at a time.
fn write(app: &AppRef, course_id: &str, units: Vec<Id>) {
    let fresh: Vec<Id> = {
        let mut f = flights();
        let flight = f.entry(course_id.to_owned()).or_default();
        let fresh: Vec<Id> = units.into_iter().filter(|u| !flight.contains(u)).collect();
        flight.extend(fresh.iter().cloned());
        fresh
    };
    let app = Arc::clone(app);
    let course_id = course_id.to_owned();
    tokio::spawn(async move {
        for batch in fresh.chunks(BATCH).map(<[Id]>::to_vec) {
            let permit = match WRITERS.acquire().await {
                Ok(p) => p,
                Err(e) => return tracing::warn!("sheet writers closed: {e}"),
            };
            let app = Arc::clone(&app);
            let course_id = course_id.clone();
            tokio::spawn(async move {
                let mut result = write_batch(&app, &course_id, &batch).await;
                if let Err(e) = &result {
                    tracing::warn!("cram sheet for {} units, retrying: {e}", batch.len());
                    result = write_batch(&app, &course_id, &batch).await;
                }
                drop(permit);
                store(&app, &course_id, &batch, result).await;
            });
        }
    });
}

async fn store(app: &AppRef, course_id: &str, batch: &[Id], result: Result<Vec<SheetRow>, String>) {
    let stored = match result {
        Ok(rows) => {
            let id = course_id.to_owned();
            app.db
                .call(move |c| {
                    let tx = c.transaction()?;
                    let units: HashSet<Id> = db::units(&tx, &id)?.into_iter().map(|u| u.id).collect();
                    for r in rows.iter().filter(|r| units.contains(&r.unit_id)) {
                        db::upsert_sheet_row(&tx, &id, r)?;
                    }
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.message)
        }
        Err(e) => Err(e),
    };
    if let Err(e) = stored {
        FAILED.lock().unwrap_or_else(PoisonError::into_inner).insert(course_id.to_owned(), now_ms());
        tracing::warn!("cram sheet for {} units: {e}", batch.len());
    }
    {
        let mut f = flights();
        if let Some(flight) = f.get_mut(course_id) {
            for u in batch {
                flight.remove(u);
            }
            if flight.is_empty() {
                f.remove(course_id);
            }
        }
    }
    app.emit(Event::SheetChanged { course_id: course_id.to_owned() });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SectionArg {
    unit_id: String,
    body: String,
}

#[derive(Deserialize)]
struct SectionsArgs {
    sections: Vec<SectionArg>,
}

/// Checks a `submit_sheet_sections` call: one non-empty section for every unit asked for.
fn validate(v: Value, units: &[Unit]) -> Result<Vec<(Id, String)>, String> {
    let a: SectionsArgs = args(TOOL, v)?;
    let mut out = Vec::with_capacity(units.len());
    for u in units {
        let body = a
            .sections
            .iter()
            .find(|s| s.unit_id == u.id || s.unit_id.trim().eq_ignore_ascii_case(&u.title))
            .map(|s| s.body.trim())
            .filter(|b| !b.is_empty())
            .ok_or_else(|| format!("There is no section for “{}” (unitId {}).", u.title, u.id))?;
        out.push((u.id.clone(), body.to_owned()));
    }
    Ok(out)
}

async fn write_batch(app: &AppRef, course_id: &str, unit_ids: &[Id]) -> Result<Vec<SheetRow>, String> {
    let id = course_id.to_owned();
    let ids = unit_ids.to_vec();
    let (snap, sources, misses) = app
        .db
        .call(move |c| {
            let snap = Snapshot::load(c, &id)?;
            let misses = confident_misses(c, &snap, &ids)?;
            Ok((snap, db::agent_sources(c, &id)?, misses))
        })
        .await
        .map_err(|e| e.message)?;
    let units: Vec<Unit> = unit_ids.iter().filter_map(|u| snap.unit(u)).cloned().collect();
    if units.is_empty() {
        return Ok(Vec::new());
    }
    let hashes: HashMap<Id, String> = units.iter().map(|u| (u.id.clone(), content_hash(u))).collect();
    let mut message = format!("Write the cram sheet sections for these {} units, one per unit.\n", units.len());
    for u in &units {
        message.push_str(&format!(
            "\n## “{}” (unitId: {}, weight {})\n{}\nObjectives:\n",
            u.title, u.id, u.weight, u.summary
        ));
        for o in &u.objectives {
            message.push_str(&format!("- {o}\n"));
        }
        let cards: Vec<&Card> = snap.cards.iter().filter(|c| c.unit_id == u.id && !c.suspended).collect();
        if !cards.is_empty() {
            message.push_str("Cards:\n");
            for c in cards {
                message.push_str(&format!("- Q: {} A: {}\n", c.front.trim(), c.back.trim()));
            }
        }
        if let Some(m) = misses.get(&u.id).filter(|m| !m.is_empty()) {
            message.push_str("The learner was sure and wrong on:\n");
            for line in m {
                message.push_str(&format!("- {line}\n"));
            }
        }
        for r in &u.source_refs {
            if let Some(s) = sources.iter().find(|s| s.id == r.source_id) {
                let path = if s.path.is_empty() { "(file not on this machine)" } else { s.path.as_str() };
                message.push_str(&format!("Source: {} ({path}), {}\n", s.name, r.locator));
            }
        }
    }
    message.push_str(&format!("\nCall `{TOOL}` once with every section."));
    let mut worker = Worker::spawn(app, course_id, Prompt::SheetWriter, &[TOOL], None).await?;
    let result = worker.run(&message, TOOL, Patience::Within(WRITE_TIMEOUT), 1, |v| validate(v, &units)).await;
    worker.close();
    let now = now_ms();
    Ok(result?
        .into_iter()
        .filter_map(|(unit_id, body)| {
            let unit_hash = hashes.get(&unit_id)?.clone();
            Some(SheetRow { unit_id, unit_hash, body, updated_at: now })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(id: &str, title: &str) -> Unit {
        Unit {
            id: id.into(),
            course_id: "c".into(),
            title: title.into(),
            summary: "About it".into(),
            objectives: vec!["Do it".into()],
            est_minutes: 30,
            weight: 2,
            source_refs: vec![],
            module: String::new(),
            pos: None,
            tested_out: false,
            mastered_at: None,
            started_at: None,
            prior: None,
            flag: None,
            struggling: false,
            level: 1,
            created_at: 0,
        }
    }

    #[test]
    fn validate_wants_a_section_per_unit() {
        let units = [unit("a", "Limits"), unit("b", "Chain rule")];
        let both = serde_json::json!({ "sections": [
            { "unitId": "a", "body": "$\\lim$" },
            { "unitId": "Chain Rule", "body": "$f(g(x))' = f'(g(x))g'(x)$" },
        ]});
        let got = validate(both, &units).expect("valid");
        assert_eq!(got[1].0, "b");
        let one = serde_json::json!({ "sections": [{ "unitId": "a", "body": "x" }, { "unitId": "b", "body": " " }] });
        assert!(validate(one, &units).unwrap_err().contains("Chain rule"));
    }

    #[test]
    fn plain_body_uses_card_backs_then_objectives() {
        let u = unit("a", "Limits");
        assert_eq!(plain_body(&u, &[]), "About it\n- Do it");
    }
}
