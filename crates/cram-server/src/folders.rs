//! Folders on Home: the `/api/folders` routes. Storage is `db::folders`; every change emits
//! [`Event::FoldersChanged`] so Home on every device regroups.

#[cfg(test)]
mod tests;

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use contract::*;

use crate::app::{AppRef, new_id, now_ms};
use crate::db;
use crate::error::ApiResult;

type S = State<AppRef>;
type J<T> = ApiResult<Json<T>>;

/// The folder routes, merged into `/api`.
pub fn routes() -> Router<AppRef> {
    Router::new()
        .route("/folders", get(list).post(create))
        .route("/folders/{id}", patch(rename).delete(dissolve))
        .route("/folders/{id}/courses", post(add))
        .route("/folders/{id}/courses/{course_id}", delete(remove))
}

async fn list(State(app): S) -> J<Vec<Folder>> {
    Ok(Json(app.db.call(|c| db::folders(c)).await?))
}

async fn create(State(app): S, Json(b): Json<NewFolder>) -> J<Folder> {
    let folder = app.db.call(move |c| db::create_folder(c, &new_id(), &b.name, &b.course_ids, now_ms())).await?;
    app.emit(Event::FoldersChanged);
    Ok(Json(folder))
}

async fn rename(State(app): S, Path(id): Path<String>, Json(b): Json<FolderPatch>) -> J<Folder> {
    let folder = app.db.call(move |c| db::rename_folder(c, &id, &b.name)).await?;
    app.emit(Event::FoldersChanged);
    Ok(Json(folder))
}

async fn add(State(app): S, Path(id): Path<String>, Json(b): Json<FolderAdd>) -> J<Folder> {
    let folder = app.db.call(move |c| db::add_to_folder(c, &id, &b.course_id, now_ms())).await?;
    app.emit(Event::FoldersChanged);
    Ok(Json(folder))
}

async fn remove(State(app): S, Path((id, course_id)): Path<(String, String)>) -> ApiResult<StatusCode> {
    app.db.call(move |c| db::remove_from_folder(c, &id, &course_id)).await?;
    app.emit(Event::FoldersChanged);
    Ok(StatusCode::NO_CONTENT)
}

async fn dissolve(State(app): S, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.db.call(move |c| db::delete_folder(c, &id)).await?;
    app.emit(Event::FoldersChanged);
    Ok(StatusCode::NO_CONTENT)
}
