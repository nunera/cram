//! Studying a unit's notes (docs/notes.md § "Studying the notes"): Got it / Shaky on each part (shaky parts bring the
//! unit back in the plan), your highlights and the words you crossed out (anchored by their words, so they outlive a
//! rewrite), and the four-step path through a unit (Notes → Quiz → Fix → Level).

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{Id, Ms, Num};

/// How sure the learner is of one part of the notes.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PartMark {
    Got,
    /// The plan brings the unit back, opened at this part, before its next quiz.
    Shaky,
}

/// A part's mark. Parts are named by their title as written (`## <title> {goals …}`), so a mark follows a part that
/// keeps its title through a rewrite; a mark on a title the notes no longer have is not listed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotesMark {
    pub part: String,
    pub mark: PartMark,
    #[specta(type = Num)]
    pub at: Ms,
}

/// `POST /api/units/{id}/notes/marks`: mark a part, or clear its mark (`mark: null`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MarkPart {
    pub part: String,
    pub mark: Option<PartMark>,
}

/// A highlight, or words crossed out: the words and a little text either side (as read on the page, math as it shows),
/// found again by the words wherever they are in the notes. A highlight whose words are gone is listed apart, never
/// dropped.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotesHighlight {
    pub id: Id,
    pub quote: String,
    pub before: String,
    pub after: String,
    /// Crossed out rather than highlighted.
    pub crossed_out: bool,
    #[specta(type = Num)]
    pub created_at: Ms,
}

/// `POST /api/units/{id}/notes/highlights`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NewHighlight {
    pub quote: String,
    pub before: String,
    pub after: String,
    /// Cross the words out rather than highlight them.
    #[serde(default)]
    pub crossed_out: bool,
}

/// `GET /api/units/{id}/notes/study` (and every change's answer): the unit's part marks and highlights.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotesStudy {
    pub unit_id: Id,
    /// The marks on parts the Detailed notes have now, in no order.
    pub marks: Vec<NotesMark>,
    /// Words crossed out among them, oldest first.
    pub highlights: Vec<NotesHighlight>,
}

/// `GET /api/units/{id}/path`: the quizzes the four-step path stands on; the rest (notes, level, twins) the page
/// already reads.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnitPath {
    pub unit_id: Id,
    /// The latest checkpoint or practice quiz on just this unit, not a Fix quiz.
    pub quiz_id: Option<Id>,
    /// The latest Fix quiz (twins of misses) on this unit, made after `quiz_id`.
    pub fix_quiz_id: Option<Id>,
}
