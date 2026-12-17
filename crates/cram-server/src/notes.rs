//! Unit notes: skeleton.

use contract::*;

use crate::app::AppRef;
use crate::db;
use crate::error::{ApiErr, ApiResult};

pub async fn get(_app: &AppRef, _unit_id: Id) -> ApiResult<Vec<UnitNote>> {
    Err(ApiErr::internal("not yet"))
}

pub async fn write(_app: &AppRef, _unit_id: &str, _form: NotesForm) -> ApiResult<UnitNote> {
    let _ = db::unit_notes;
    Err(ApiErr::internal("not yet"))
}

fn message(_unit: &Unit, _sources: &[Source], _form: NotesForm, _detailed: Option<&str>) -> String {
    String::new()
}

#[cfg(test)]
mod tests;
