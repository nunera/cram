//! Folders on Home (migration 043): which courses sit together. A course is in at most one folder; the folder goes
//! when its last course leaves (a trigger, so deleting a course tidies up too).

use contract::{Folder, Id, Ms};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{ApiErr, ApiResult};

/// Longest a folder's name goes, in characters.
pub const NAME_MAX: usize = 60;
/// What a folder made without a name is called.
pub const DEFAULT_NAME: &str = "Folder";

/// A name as kept: runs of space become one, cut to [`NAME_MAX`]. Nothing left is an error.
pub fn tidy_name(raw: &str) -> ApiResult<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(ApiErr::bad("Give the folder a name."));
    }
    Ok(name.chars().take(NAME_MAX).collect())
}

/// Every folder, oldest first, each with its courses in the order they were put there.
pub fn folders(c: &Connection) -> ApiResult<Vec<Folder>> {
    let mut stmt = c.prepare_cached(
        "SELECT f.id, f.name, f.created_at, m.course_id FROM folders f JOIN folder_courses m ON m.folder_id = f.id \
         ORDER BY f.created_at, f.rowid, m.added_at, m.rowid",
    )?;
    let mut rows = stmt.query([])?;
    let mut out: Vec<Folder> = Vec::new();
    while let Some(r) = rows.next()? {
        let (id, course): (Id, Id) = (r.get(0)?, r.get(3)?);
        match out.last_mut() {
            Some(f) if f.id == id => f.course_ids.push(course),
            _ => out.push(Folder { id, name: r.get(1)?, course_ids: vec![course], created_at: r.get(2)? }),
        }
    }
    Ok(out)
}

pub fn folder(c: &Connection, id: &str) -> ApiResult<Folder> {
    folders(c)?.into_iter().find(|f| f.id == id).ok_or_else(|| ApiErr::not_found("Folder"))
}

fn check_course(c: &Connection, id: &str) -> ApiResult<()> {
    let found: Option<i64> = c.query_row("SELECT 1 FROM courses WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    found.map(|_| ()).ok_or_else(|| ApiErr::not_found("Course"))
}

/// Makes folder `id` of `course_ids` (kept in that order, each once). A course already in another folder leaves it.
pub fn create_folder(c: &mut Connection, id: &str, name: &str, course_ids: &[Id], at: Ms) -> ApiResult<Folder> {
    if course_ids.is_empty() {
        return Err(ApiErr::bad("A folder needs a course."));
    }
    let name = if name.trim().is_empty() { DEFAULT_NAME.to_owned() } else { tidy_name(name)? };
    let tx = c.transaction()?;
    for course in course_ids {
        check_course(&tx, course)?;
    }
    tx.execute("INSERT INTO folders (id, name, created_at) VALUES (?1, ?2, ?3)", params![id, name, at])?;
    for course in course_ids {
        tx.execute("DELETE FROM folder_courses WHERE course_id = ?1", [course])?;
        tx.execute(
            "INSERT INTO folder_courses (course_id, folder_id, added_at) VALUES (?1, ?2, ?3)",
            params![course, id, at],
        )?;
    }
    tx.commit()?;
    folder(c, id)
}

pub fn rename_folder(c: &Connection, id: &str, name: &str) -> ApiResult<Folder> {
    let name = tidy_name(name)?;
    if c.execute("UPDATE folders SET name = ?2 WHERE id = ?1", params![id, name])? == 0 {
        return Err(ApiErr::not_found("Folder"));
    }
    folder(c, id)
}

/// Puts `course_id` in folder `id`; from another folder it moves, in this one it stays where it is. The folder it
/// left goes if that was its last.
pub fn add_to_folder(c: &mut Connection, id: &str, course_id: &str, at: Ms) -> ApiResult<Folder> {
    let tx = c.transaction()?;
    let here: Option<String> = tx
        .query_row("SELECT folder_id FROM folder_courses WHERE course_id = ?1", [course_id], |r| r.get(0))
        .optional()?;
    if here.as_deref() != Some(id) {
        let found: Option<i64> = tx.query_row("SELECT 1 FROM folders WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        if found.is_none() {
            return Err(ApiErr::not_found("Folder"));
        }
        check_course(&tx, course_id)?;
        tx.execute("DELETE FROM folder_courses WHERE course_id = ?1", [course_id])?;
        tx.execute(
            "INSERT INTO folder_courses (course_id, folder_id, added_at) VALUES (?1, ?2, ?3)",
            params![course_id, id, at],
        )?;
    }
    tx.commit()?;
    folder(c, id)
}

/// Takes `course_id` out of folder `id`; the folder goes with its last course.
pub fn remove_from_folder(c: &Connection, id: &str, course_id: &str) -> ApiResult<()> {
    let gone =
        c.execute("DELETE FROM folder_courses WHERE folder_id = ?1 AND course_id = ?2", params![id, course_id])?;
    if gone == 0 {
        return Err(ApiErr::not_found("That course in the folder"));
    }
    Ok(())
}

/// Removes the folder; its courses are not touched and go back on Home.
pub fn delete_folder(c: &Connection, id: &str) -> ApiResult<()> {
    if c.execute("DELETE FROM folders WHERE id = ?1", [id])? == 0 {
        return Err(ApiErr::not_found("Folder"));
    }
    Ok(())
}
