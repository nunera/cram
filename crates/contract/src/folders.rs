//! Folders on Home: courses grouped the way an iPhone groups apps. A course is in at most one folder; a folder
//! with no course left is gone. Local, never shared.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{Id, Ms, Num};

/// A folder of courses (`GET /folders`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: Id,
    pub name: String,
    /// The courses in it, in the order they were put there.
    pub course_ids: Vec<Id>,
    #[specta(type = Num)]
    pub created_at: Ms,
}

/// Make a folder of these courses (`POST /folders`): dropping one course on another. A course that was in another
/// folder leaves it.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewFolder {
    /// Left empty, the folder is called "Folder".
    #[serde(default)]
    pub name: String,
    pub course_ids: Vec<Id>,
}

/// Rename a folder (`PATCH /folders/:id`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderPatch {
    pub name: String,
}

/// Put a course in a folder (`POST /folders/:id/courses`); it leaves the folder it was in.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderAdd {
    pub course_id: Id,
}
