//! Every type that crosses the HTTP/SSE boundary between `cram-server` and the Svelte UI, and the values the core
//! computes over. Serialization derives only; no logic, no storage rows.
//!
//! Conventions:
//! - IDs are opaque strings (ULIDs).
//! - Instants are JavaScript-safe epoch milliseconds (`Ms`), exported as TS `number`.
//! - Calendar days are local `YYYY-MM-DD` strings (`Day`).
//! - Every `f64` is exported as TS `number` (`#[specta(type = Num)]`); the server never serializes NaN.

use serde::{Deserialize, Serialize};
use specta::Type;

/// TypeScript `number` marker for values that are always finite / JS-safe.
pub type Num = specta_typescript::Number;
pub type Id = String;
/// Epoch milliseconds; invariant: within JavaScript's safe integer range.
pub type Ms = i64;
/// Local calendar day, `YYYY-MM-DD`.
pub type Day = String;

// ───────────────────────────── courses and sources ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    pub id: Id,
    pub title: String,
    /// Free text: "MATH 251 — Calculus III".
    pub subject: String,
    /// When the exam (or study deadline) is. `None`: open-ended review.
    #[specta(type = Option<Num>)]
    pub exam_at: Option<Ms>,
    /// "Final exam", "Midterm 2", "Study deadline".
    pub exam_label: String,
    pub settings: CourseSettings,
    #[specta(type = Num)]
    pub created_at: Ms,
    /// Imported from a share or file; `None` for courses made here.
    pub origin: Option<CourseOrigin>,
    /// Published as a share link from here.
    pub share: Option<ShareInfo>,
    /// "Find what you know" state. Courses made before priming existed read as NotStarted.
    pub priming: PrimingStatus,
    /// Who can see it on your profile (once published). Private by default.
    #[serde(default)]
    pub visibility: Visibility,
    /// A quick cram: one topic to go over with the tutor, no map, exam or plan to build. Its single unit is the
    /// topic and its Tutor chat is the usual one. Courses made before quick crams existed read as false.
    #[serde(default)]
    pub quick: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseSettings {
    /// FSRS desired retention, 0.70–0.97. Higher = more reviews.
    #[specta(type = Num)]
    pub target_retention: f64,
    /// Minutes available per weekday, Monday first. 0 = rest day.
    pub daily_minutes: [u16; 7],
    /// Score (0–1) a checkpoint quiz needs to mark its unit mastered.
    #[specta(type = Num)]
    pub mastery_threshold: f64,
    /// Strict: a unit stays locked until every prerequisite is mastered. Soft: shown as "not ready" but openable.
    pub gating: Gating,
    /// New cards introduced per day across the course.
    pub new_cards_per_day: u16,
    /// Preferred length of one study session, minutes.
    pub session_minutes: u16,
    /// Days before the exam reserved for a cumulative mock exam (0 = none).
    pub mock_exam_days_before: u8,
    /// Ask for a confidence rating before revealing an answer (calibration, hypercorrection).
    pub ask_confidence: bool,
    /// Review answers are typed and checked (stronger retrieval) instead of flip-and-grade.
    pub typed_answers: bool,
    /// Model pattern passed to omp (`--model`); empty = omp's default.
    pub model: String,
    /// When the learner goes to bed, `HH:MM` local. The plan never schedules over sleep.
    #[serde(default = "default_bedtime")]
    pub bedtime: String,
    /// When the learner wakes, `HH:MM` local.
    #[serde(default = "default_wake")]
    pub wake: String,
}

fn default_bedtime() -> String {
    "23:30".into()
}
fn default_wake() -> String {
    "07:30".into()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Gating {
    Strict,
    Soft,
    /// Strict while the plan fits with 4+ days left; when time is short a planned unit never stays locked and its
    /// unmet prerequisites become a short refresher inside its lesson.
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: Id,
    pub course_id: Id,
    pub name: String,
    pub kind: SourceKind,
    /// Absolute path on disk (agents read it with omp's `read`, which extracts PDFs).
    pub path: String,
    #[specta(type = Num)]
    pub bytes: u64,
    #[specta(type = Num)]
    pub added_at: Ms,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Syllabus,
    Textbook,
    Slides,
    Notes,
    PastExam,
    Other,
    /// A web page or video: `path` holds its `http(s)` address and `bytes` is 0. Agents read it with `read`.
    Link,
}

// ───────────────────────────── the unit graph ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    pub id: Id,
    pub course_id: Id,
    pub title: String,
    /// Two or three sentences, markdown.
    pub summary: String,
    /// "By the end you can …" statements; checkpoint questions are written against these.
    pub objectives: Vec<String>,
    /// Estimated first-pass learning time, minutes.
    pub est_minutes: u16,
    /// Exam weight 1 (minor) – 3 (central). Drives planning and mock-exam sampling.
    pub weight: u8,
    /// Where in the sources this is taught: "Stewart ch. 14.3, pp. 912–920".
    pub source_refs: Vec<SourceRef>,
    /// Groups units visually (syllabus module / chapter), free text.
    pub module: String,
    /// User-pinned map position; `None` = automatic layout.
    pub pos: Option<Pos>,
    /// The learner said they already know it and passed the placement check.
    pub tested_out: bool,
    /// Set when the unit's checkpoint quiz was passed.
    #[specta(type = Option<Num>)]
    pub mastered_at: Option<Ms>,
    /// When learning started (first tutor session or first card review).
    #[specta(type = Option<Num>)]
    pub started_at: Option<Ms>,
    /// What the learner already knew, from a priming session or set by hand. `None`: never primed (treated as New,
    /// which is how every course behaved before priming existed).
    pub prior: Option<Prior>,
    /// Must cover / Not on my exam (local, never shared).
    #[serde(default)]
    pub flag: Option<UnitFlag>,
    #[specta(type = Num)]
    pub created_at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceRef {
    pub source_id: Id,
    /// Human locator: chapter, section, pages, slide numbers.
    pub locator: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq)]
pub struct Pos {
    #[specta(type = Num)]
    pub x: f64,
    #[specta(type = Num)]
    pub y: f64,
}

/// `from` must be mastered before `to`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Prereq {
    pub from: Id,
    pub to: Id,
}

/// Where a unit stands, derived by the core from prerequisites, cards and checkpoint results.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UnitStatus {
    /// A prerequisite is not mastered (Strict gating).
    Locked,
    /// Every prerequisite is mastered; not started.
    Ready,
    /// Started, checkpoint not yet passed.
    Learning,
    /// Checkpoint passed (or tested out) and its cards are holding.
    Mastered,
    /// Was mastered, but its cards' predicted recall fell below the target: needs review.
    Fading,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitState {
    pub unit_id: Id,
    pub status: UnitStatus,
    /// 0–1: checkpoint score blended with current card recall.
    #[specta(type = Num)]
    pub mastery: f64,
    /// Mean predicted recall of the unit's reviewed cards right now, 0–1; `None` before any review.
    #[specta(type = Option<Num>)]
    pub recall: Option<f64>,
    /// Predicted recall on exam day if nothing else is reviewed; `None` without an exam or reviews.
    #[specta(type = Option<Num>)]
    pub recall_at_exam: Option<f64>,
    pub cards_total: u32,
    pub cards_due: u32,
    pub cards_new: u32,
    /// Prerequisites still blocking this unit.
    pub blocked_by: Vec<Id>,
    /// Best checkpoint score so far.
    #[specta(type = Option<Num>)]
    pub best_checkpoint: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseGraph {
    pub course: Course,
    pub sources: Vec<Source>,
    pub units: Vec<Unit>,
    pub prereqs: Vec<Prereq>,
    pub states: Vec<UnitState>,
    /// Chats as map nodes, attached to units and to their parent chat.
    pub chats: Vec<Chat>,
}

// ───────────────────────────── cards and memory ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: Id,
    pub unit_id: Id,
    pub kind: CardKind,
    /// Markdown + KaTeX (`$…$`). Cloze: blanks written `{{answer}}`.
    pub front: String,
    pub back: String,
    /// Why the answer is right: shown after grading (elaboration).
    pub explanation: String,
    /// A concrete example or mnemonic, optional.
    pub hint: String,
    pub source_locator: String,
    pub memory: Memory,
    pub suspended: bool,
    /// Lapsed often (≥ 6): the tutor is asked to rewrite or split it.
    pub leech: bool,
    pub origin: Origin,
    #[specta(type = Num)]
    pub created_at: Ms,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CardKind {
    /// Question → answer.
    Basic,
    /// A passage with `{{blanks}}`.
    Cloze,
    /// "Explain why/how …": free recall, graded by an agent against the back.
    Explain,
    /// A worked problem: solve, then compare with the worked solution on the back.
    Problem,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Agent,
    User,
}

/// FSRS memory state of one card.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub phase: Phase,
    /// Stability in days: FSRS-7's slow trace (FSRS-6: days until recall falls to 90%). 0 for new cards.
    #[specta(type = Num)]
    pub stability: f64,
    /// 1 (easy) – 10 (hard). 0 for new cards.
    #[specta(type = Num)]
    pub difficulty: f64,
    #[specta(type = Num)]
    pub due: Ms,
    #[specta(type = Option<Num>)]
    pub last_review: Option<Ms>,
    pub reps: u32,
    pub lapses: u32,
    /// FSRS-7's fast-trace stability in days (`stability` is the slow trace). 0 for FSRS-6 memories and new cards.
    #[serde(default)]
    #[specta(type = Num)]
    pub stability_fast: f64,
    /// Scheduler model that produced this state: 6 or 7. Cards saved before FSRS-7 read as 6 and are rebuilt.
    #[serde(default = "model_six")]
    pub model: u8,
}

fn model_six() -> u8 {
    6
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    New,
    Learning,
    Review,
    Relearning,
}

/// FSRS grade. The UI shows Again/Good by default with Hard/Easy one key away.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

/// How sure the learner was before seeing the answer.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    Guess,
    Unsure,
    Sure,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewLog {
    pub id: Id,
    pub card_id: Id,
    pub unit_id: Id,
    #[specta(type = Num)]
    pub at: Ms,
    pub rating: Rating,
    pub confidence: Option<Confidence>,
    /// What the learner typed, when typed answers are on.
    pub response: String,
    /// Recall probability the model predicted just before this review (calibration data).
    #[specta(type = Num)]
    pub predicted: f64,
    pub elapsed_ms: u32,
    /// Sure + wrong: the hypercorrection case, surfaced in the mistakes log.
    pub confident_error: bool,
}

/// One item of a review session, chosen by the core.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    pub card: Card,
    pub unit_title: String,
    pub reason: ReviewReason,
    /// Predicted recall right now, 0–1 (1 for new cards: nothing to forget yet).
    #[specta(type = Num)]
    pub recall: f64,
    /// When the card would come back for each grade, for the grade buttons ("in 3 days").
    pub next: NextDue,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReviewReason {
    /// Predicted recall reached the target: the forgetting point.
    Due,
    /// Lapsed earlier in this session; must be recalled again before it ends (successive relearning).
    Relearn,
    /// First time seen, from a unit being learned.
    New,
    /// Pulled forward so recall stays above target on exam day.
    BeforeExam,
    /// Optional extra practice the learner asked for (not due).
    Extra,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NextDue {
    #[specta(type = Num)]
    pub again: Ms,
    #[specta(type = Num)]
    pub hard: Ms,
    #[specta(type = Num)]
    pub good: Ms,
    #[specta(type = Num)]
    pub easy: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewQueue {
    pub items: Vec<ReviewItem>,
    /// Estimated minutes for the queue.
    pub minutes: u16,
    /// Due items left after this session's cap (never shown as a scary number; the UI words it).
    pub more_due: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewQuery {
    pub course_id: Id,
    /// Restrict to these units (a branch of the map); empty = whole course.
    pub unit_ids: Vec<Id>,
    /// Session length cap in minutes; `None` = course setting.
    pub minutes: Option<u16>,
    /// Include not-yet-due cards (cram / extra practice).
    pub extra: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GradeInput {
    pub card_id: Id,
    pub rating: Rating,
    pub confidence: Option<Confidence>,
    pub response: String,
    pub elapsed_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GradeResult {
    pub card: Card,
    /// The card comes back in this session (lapse → relearn to criterion).
    pub requeue: bool,
    /// Became a leech with this lapse.
    pub became_leech: bool,
}

/// Ask an agent to judge a typed answer (Explain cards, short answers).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckRequest {
    pub card_id: Id,
    pub response: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub verdict: Verdict,
    /// One or two sentences: what was right, what was missing.
    pub feedback: String,
    /// Suggested grade; the learner confirms or overrides.
    pub suggested: Rating,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Correct,
    Partial,
    Incorrect,
}

// ───────────────────────────── quizzes ─────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum QuizKind {
    /// Gate at the end of a unit; passing masters it.
    Checkpoint,
    /// Before learning: primes attention, finds what is already known (pretesting effect).
    Pretest,
    /// "I already know this": passing tests the unit out.
    Placement,
    /// Any scope, any time.
    Practice,
    /// Cumulative, exam-like, weighted by unit weight.
    Mock,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum QuestionKind {
    Mcq,
    MultiSelect,
    TrueFalse,
    Short,
    Numeric,
    Cloze,
    Explain,
    /// Multi-step problem, graded by an agent against a worked solution.
    Problem,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Difficulty {
    Easier,
    Mixed,
    Harder,
    /// Weighted toward the learner's weakest objectives and confident errors.
    Adaptive,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FeedbackTiming {
    /// After each question (learning).
    Immediate,
    /// Only at the end (exam conditions).
    End,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuizConfig {
    pub kind: QuizKind,
    /// Units in scope; empty = whole course (Mock).
    pub unit_ids: Vec<Id>,
    /// Also sample from prerequisites of the scope (interleaving, cumulative review).
    pub include_prereqs: bool,
    pub count: u8,
    pub kinds: Vec<QuestionKind>,
    pub difficulty: Difficulty,
    pub time_limit_min: Option<u16>,
    #[specta(type = Num)]
    pub pass_mark: f64,
    pub feedback: FeedbackTiming,
    pub ask_confidence: bool,
    /// Shuffle question order and choices.
    pub shuffle: bool,
    /// Free-text steer for the question writer ("focus on proofs", "like the past exam").
    pub instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: Id,
    pub unit_id: Id,
    pub kind: QuestionKind,
    /// Markdown + KaTeX.
    pub prompt: String,
    /// Mcq / MultiSelect / TrueFalse choices.
    pub choices: Vec<String>,
    /// Mcq/TrueFalse: index as text ("2"); MultiSelect: indices "0,2"; Numeric: the number; others: model answer.
    pub answer: String,
    /// Numeric: accepted relative tolerance (0.01 = 1%).
    #[specta(type = Num)]
    pub tolerance: f64,
    /// Why; shown after answering.
    pub explanation: String,
    /// Which objective of the unit this tests (verbatim), for weak-spot tracking.
    pub objective: String,
    /// 1–3.
    pub difficulty: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum QuizStatus {
    /// An agent is writing the questions.
    Writing,
    Ready,
    /// Unanswered questions an older quiz asked to be typed are being rewritten as multiple choice; it goes back
    /// to Ready (not started) or InProgress after.
    Rewriting,
    InProgress,
    /// Submitted; agent-graded answers may still be pending.
    Grading,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Quiz {
    pub id: Id,
    pub course_id: Id,
    pub title: String,
    pub config: QuizConfig,
    pub status: QuizStatus,
    pub questions: Vec<Question>,
    pub answers: Vec<Answer>,
    #[specta(type = Option<Num>)]
    pub score: Option<f64>,
    pub passed: Option<bool>,
    #[specta(type = Num)]
    pub created_at: Ms,
    #[specta(type = Option<Num>)]
    pub started_at: Option<Ms>,
    #[specta(type = Option<Num>)]
    pub finished_at: Option<Ms>,
    /// Error text when status is Failed.
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub question_id: Id,
    pub response: String,
    /// How sure they were, as said on the feedback: the level the rules use.
    pub confidence: Option<Confidence>,
    /// The same as the 1–10 they picked; `None` when not asked (and on answers given before it was kept).
    #[serde(default)]
    pub sure: Option<u8>,
    /// 0–1; `None` while an agent is grading it.
    #[specta(type = Option<Num>)]
    pub score: Option<f64>,
    pub feedback: String,
    pub graded_by: GradedBy,
    pub elapsed_ms: u32,
    /// What the learner added on the feedback ("I mixed up the sign"); the tutor reads it with their mistakes.
    #[serde(default)]
    pub note: String,
    /// Said "Not sure" or "I don't know" instead of picking: `response` is empty and it counts as wrong.
    #[serde(default)]
    pub pass: Option<AnswerPass>,
}

/// Instead of a choice, like Find what you know: "Not sure" (seen it, can't answer it) or "I don't know".
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AnswerPass {
    NotSure,
    DontKnow,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GradedBy {
    Auto,
    Agent,
    Pending,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnswerInput {
    pub question_id: Id,
    pub response: String,
    pub elapsed_ms: u32,
    /// "Not sure" / "I don't know" instead of a choice (`response` is then ignored).
    #[serde(default)]
    #[specta(optional)]
    pub pass: Option<AnswerPass>,
}

/// What the learner says on the feedback after an answer (`POST /quizzes/{id}/reflect`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnswerReflection {
    pub question_id: Id,
    /// How sure they were, 1–10 (1–3 counts as a guess, 4–6 unsure, 7–10 sure); `None` when not asked.
    pub sure: Option<u8>,
    /// Anything they want to add (up to 2000 characters).
    #[serde(default)]
    pub note: String,
}

// ───────────────────────────── plan ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub course_id: Id,
    #[specta(type = Num)]
    pub generated_at: Ms,
    pub days: Vec<PlanDay>,
    pub fit: PlanFit,
    /// Plain-language notes: "Two units moved to the weekend", "Mock exam on Dec 12".
    pub notes: Vec<String>,
    /// The shape of the plan, chosen from usable minutes and nights left. Old clients may ignore it.
    #[serde(default)]
    pub mode: PlanMode,
    /// Study minutes between now and the exam, minus sleep and a buffer. 0 without an exam.
    #[serde(default)]
    pub usable_minutes: u32,
    /// 0–1: share of "what's left on the exam" (weight × gap) this plan covers.
    #[serde(default)]
    #[specta(type = Num)]
    pub coverage: f64,
    /// How deep each unit not yet known gets covered, in learning order.
    #[serde(default)]
    pub units: Vec<UnitCoverage>,
    /// One plain sentence for the top of the plan ("You have about 9 h before Thursday 8:00…").
    #[serde(default)]
    pub headline: String,
    /// The unit one more hour would add or deepen next.
    #[serde(default)]
    pub one_more_hour: Option<Id>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanDay {
    pub day: Day,
    /// Minutes available that day (from settings or a per-day override).
    pub available: u16,
    pub items: Vec<PlanItem>,
    pub is_exam_day: bool,
    /// Sleep window that day, `HH:MM`, shown as the bedtime line.
    #[serde(default)]
    pub bedtime: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub kind: PlanItemKind,
    pub unit_id: Option<Id>,
    pub title: String,
    pub minutes: u16,
    pub done: bool,
    /// How deep a Learn/Sprint item goes; `None` for other kinds.
    #[serde(default)]
    pub depth: Option<Depth>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlanItemKind {
    /// First pass through a unit with the tutor.
    Learn,
    /// Spaced review (forecast from FSRS due dates).
    Review,
    Checkpoint,
    Mock,
    /// Light review of fading/weak units before the exam.
    Consolidate,
    Rest,
    /// "Find what you know": suggested first step for a course that was never primed.
    Prime,
    /// One short quiz proving the units marked "you know this" (day 1 or 2).
    ProveIt,
    /// A once-over: essentials of one unit (cram-sheet section, one worked example, two recall cards).
    OnceOver,
    /// Short recall of what was just learned.
    Recap,
    /// Last look before the exam: the cram sheet, then rapid recall.
    LastLook,
    /// Exam-morning warm-up.
    Warmup,
    /// A short mock over the covered units, the evening before.
    MiniMock,
    Break,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum PlanFit {
    /// Everything fits with room to spare.
    Comfortable,
    /// Fits, using most available time.
    Tight,
    /// Does not fit; this many more minutes are needed. The plan still orders by exam weight.
    Over { short_minutes: u32 },
    /// No exam date: a rolling 14-day plan.
    Open,
}

/// Per-day availability override (e.g. a day with another exam).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DayOverride {
    pub day: Day,
    pub minutes: u16,
}

// ───────────────────────────── insights ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Insights {
    /// Predicted course-wide recall for each day from today to the exam (or 30 days), without further study.
    pub forecast: Vec<ForecastPoint>,
    /// Calibration: per confidence level, how often the learner was actually right.
    pub calibration: Vec<CalibrationBin>,
    /// Recent mistakes, confident errors first.
    pub mistakes: Vec<Mistake>,
    /// Objectives with the lowest quiz scores.
    pub weak_objectives: Vec<WeakObjective>,
    /// Reviews per day over the last 30 days.
    pub activity: Vec<ActivityPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ForecastPoint {
    pub day: Day,
    #[specta(type = Num)]
    pub recall: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationBin {
    pub confidence: Confidence,
    pub total: u32,
    pub correct: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Mistake {
    pub unit_id: Id,
    /// Card front or question prompt.
    pub prompt: String,
    pub response: String,
    pub correct: String,
    pub confident: bool,
    #[specta(type = Num)]
    pub at: Ms,
    /// The card or question it came from.
    pub card_id: Option<Id>,
    pub question_id: Option<Id>,
    /// What the learner added on a quiz answer's feedback; empty for cards.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WeakObjective {
    pub unit_id: Id,
    pub objective: String,
    #[specta(type = Num)]
    pub score: f64,
    pub attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityPoint {
    pub day: Day,
    pub reviews: u32,
    pub minutes: u16,
}

// ───────────────────────────── agents ─────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChatRole {
    /// Reads the sources and builds/edits the unit map and cards.
    Builder,
    /// Teaches one unit: probe → explain → check, Socratic, writes cards as it goes.
    Tutor,
    /// Open conversation about the course with full tool access.
    Guide,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChatStatus {
    /// No process; resumes on the next message.
    Idle,
    /// Process up, waiting for the learner.
    Ready,
    /// Generating.
    Working,
    /// Waiting on the learner to answer an inline question widget.
    Asking,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: Id,
    pub course_id: Id,
    pub title: String,
    pub role: ChatRole,
    /// Units this chat is attached to on the map.
    pub unit_ids: Vec<Id>,
    /// The chat this was branched from.
    pub parent_id: Option<Id>,
    /// The text selected when branching: the branch's focus.
    pub excerpt: String,
    /// Message in the parent the branch starts after.
    pub branch_message_id: Option<Id>,
    pub status: ChatStatus,
    pub error: String,
    #[specta(type = Num)]
    pub created_at: Ms,
    #[specta(type = Num)]
    pub updated_at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: Id,
    pub chat_id: Id,
    pub author: Author,
    /// Markdown + KaTeX + ```mermaid blocks.
    pub text: String,
    /// Tool activity shown as a quiet line ("Added 4 cards to Divergence").
    pub tool: Option<ToolNote>,
    /// An interactive question the agent posed inline.
    pub widget: Option<Widget>,
    #[specta(type = Num)]
    pub at: Ms,
    /// omp session entry id, for branching.
    pub entry_id: String,
    /// A lesson step the tutor taught (`teach_step`). Absent on messages from before lessons.
    #[serde(default)]
    #[specta(optional)]
    pub lesson: Option<Box<LessonStep>>,
    /// The lesson plan (`set_outline`): shown pinned over the chat, not in the log. One per chat, updated in place.
    #[serde(default)]
    #[specta(optional)]
    pub outline: Option<LessonOutline>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Author {
    Learner,
    Agent,
    /// Tool notes and system lines.
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolNote {
    pub name: String,
    /// One human line.
    pub summary: String,
    pub ok: bool,
}

/// An inline question an agent asks during teaching (`ask_learner` host tool). The learner's answer becomes the
/// tool result. Learnharness-style: predict first, say how sure you are, think out loud.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Widget {
    pub id: Id,
    pub kind: WidgetKind,
    pub prompt: String,
    pub choices: Vec<String>,
    pub ask_confidence: bool,
    /// Show a "think out loud" field for reasoning.
    pub ask_thinking: bool,
    /// Filled once answered.
    pub reply: Option<WidgetReply>,
    /// The right choice's index, revealed once answered (never sent before).
    #[serde(default)]
    #[specta(optional)]
    pub answer: Option<u16>,
    /// Why the right choice is right, revealed once answered; '' when the tutor gave none.
    #[serde(default)]
    #[specta(optional)]
    pub explanation: Option<String>,
}

/// An answer to check before it's sent (`POST /widgets/{id}/check`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetCheck {
    pub answer: String,
}

/// The feedback before "how sure were you": right or wrong when the server holds the right choice, else `None`
/// (no tutor waiting). Checking fixes the pick: the reply must send the same one.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetChecked {
    pub correct: Option<bool>,
    /// The right choice's index, when graded.
    #[serde(default)]
    #[specta(optional)]
    pub answer: Option<u16>,
    /// Why the right choice is right, when graded and the tutor gave one.
    #[serde(default)]
    #[specta(optional)]
    pub explanation: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    /// Pick one of `choices`.
    Choice,
    /// Free text.
    Text,
    /// Predict what happens before the explanation (generation effect).
    Predict,
    /// Explain it back in your own words (Feynman / self-explanation).
    ExplainBack,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetReply {
    pub answer: String,
    /// The level `sure` reads as (set by the server from `sure`).
    pub confidence: Option<Confidence>,
    /// How confident, 1–10 (the chat's slider); 1–3 counts as a guess, 4–6 unsure, 7–10 sure.
    #[serde(default)]
    #[specta(optional)]
    pub sure: Option<u8>,
    pub thinking: String,
    /// "I'm stuck" instead of an answer: the rung of help asked for (`answer` holds any work so far).
    #[serde(default)]
    #[specta(optional)]
    pub stuck: Option<StuckRung>,
    /// Set by the server when it grades the pick: whether it was the right choice.
    #[serde(default)]
    #[specta(optional)]
    pub correct: Option<bool>,
}

/// The stuck ladder under every tutor problem: each press asks for more help than the last.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StuckRung {
    /// One hint, then the same problem again.
    Hint,
    /// The next step worked out, then they finish it.
    Step,
    /// The full worked solution, then a similar problem.
    Solution,
}

/// One step of a lesson (`teach_step` host tool): what the tutor explains, always visible because it is the tool's
/// arguments, never the model's private reasoning.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LessonStep {
    pub id: Id,
    pub title: String,
    /// Markdown + KaTeX.
    pub explanation: String,
    /// A ```mermaid diagram or a short described sketch (markdown); empty when none.
    pub picture: String,
    /// Revealed one step at a time.
    pub worked_example: Vec<WorkedStep>,
    /// What the learner can do after this step.
    pub objective: String,
    /// The outline step (0-based) this teaches, when the chat has an outline.
    pub outline_step: Option<u16>,
    /// The tutor is waiting for the learner's response to this step.
    pub awaits: bool,
    /// Filled once the learner responded.
    pub response: Option<LessonResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkedStep {
    /// Markdown + KaTeX.
    pub step: String,
    /// One line: why this step.
    pub why: String,
}

/// The learner-driven controls under a lesson step that answer it ("Why does that work?" opens a branch instead).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LessonChoice {
    GotIt,
    AnotherExample,
    Differently,
    TryOne,
}

/// The learner's response to a lesson step: a control, or words typed while the step waited.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LessonResponse {
    pub choice: Option<LessonChoice>,
    pub text: String,
}

/// The lesson plan (`set_outline` host tool).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LessonOutline {
    pub steps: Vec<OutlineStep>,
    /// The step being taught (0-based); `steps.len()` once every step is done.
    pub current: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutlineStep {
    pub title: String,
    pub objective: String,
    /// The tutor's estimate.
    pub minutes: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewChat {
    pub course_id: Id,
    pub role: ChatRole,
    pub unit_ids: Vec<Id>,
    /// Optional first message from the learner.
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BranchChat {
    /// Message in the parent chat containing the selection; the branch includes everything up to it.
    pub message_id: Id,
    /// The selected text.
    pub excerpt: String,
    /// What the learner wants to ask about it (optional).
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    pub text: String,
}

// ───────────────────────────── live events (SSE) ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "type")]
pub enum Event {
    /// Streamed assistant words for a message being written.
    ChatDelta { chat_id: Id, message_id: Id, delta: String },
    /// A message was added or finished (replaces any streamed text for that id).
    ChatMessage { message: ChatMessage },
    ChatStatus { chat_id: Id, status: ChatStatus, error: String },
    ChatCreated { chat: Chat },
    /// Units, prereqs, sources or chat attachments changed: refetch the graph.
    GraphChanged { course_id: Id },
    CardsChanged { course_id: Id, unit_id: Option<Id> },
    QuizChanged { course_id: Id, quiz_id: Id },
    PlanChanged { course_id: Id },
    CourseChanged { course_id: Id },
    /// A priming session changed (questions ready, answer recorded, finished).
    PrimingChanged { course_id: Id, session_id: Id },
    /// A cram session changed (started, block done, re-planned, stopped).
    CramChanged { course_id: Id, session_id: Id },
    /// The cram sheet was (re)written.
    SheetChanged { course_id: Id },
}

// ───────────────────────────── requests ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewCourse {
    pub title: String,
    pub subject: String,
    #[specta(type = Option<Num>)]
    pub exam_at: Option<Ms>,
    pub exam_label: String,
    pub settings: Option<CourseSettings>,
    #[serde(default)]
    #[specta(optional)]
    pub visibility: Option<Visibility>,
}

/// "Quick cram" (`POST /quick`): what the learner wants to go over, in their words. Sources are added to the course
/// it returns the usual way, then a Tutor chat starts on its unit.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NewQuickCram {
    pub topic: String,
}

/// A new quick cram: the light course and its one unit, the topic.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCram {
    pub course: Course,
    pub unit: Unit,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CoursePatch {
    #[specta(optional)]
    pub title: Option<String>,
    #[specta(optional)]
    pub subject: Option<String>,
    #[specta(optional, type = Option<Num>)]
    pub exam_at: Option<Ms>,
    /// Removes the exam date (open-ended review).
    #[specta(optional)]
    pub clear_exam: Option<bool>,
    #[specta(optional)]
    pub exam_label: Option<String>,
    #[specta(optional)]
    pub settings: Option<CourseSettings>,
    #[specta(optional)]
    pub visibility: Option<Visibility>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitInput {
    pub title: String,
    pub summary: String,
    pub objectives: Vec<String>,
    pub est_minutes: u16,
    pub weight: u8,
    pub module: String,
    pub source_refs: Vec<SourceRef>,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UnitPatch {
    #[specta(optional)]
    pub title: Option<String>,
    #[specta(optional)]
    pub summary: Option<String>,
    #[specta(optional)]
    pub objectives: Option<Vec<String>>,
    #[specta(optional)]
    pub est_minutes: Option<u16>,
    #[specta(optional)]
    pub weight: Option<u8>,
    #[specta(optional)]
    pub module: Option<String>,
    #[specta(optional)]
    pub source_refs: Option<Vec<SourceRef>>,
    #[specta(optional)]
    pub pos: Option<Pos>,
    /// Returns the unit to automatic layout.
    #[specta(optional)]
    pub clear_pos: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardInput {
    pub unit_id: Id,
    pub kind: CardKind,
    pub front: String,
    pub back: String,
    pub explanation: String,
    pub hint: String,
    pub source_locator: String,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CardPatch {
    #[specta(optional)]
    pub front: Option<String>,
    #[specta(optional)]
    pub back: Option<String>,
    #[specta(optional)]
    pub explanation: Option<String>,
    #[specta(optional)]
    pub hint: Option<String>,
    #[specta(optional)]
    pub kind: Option<CardKind>,
    #[specta(optional)]
    pub suspended: Option<bool>,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatPatch {
    #[specta(optional)]
    pub title: Option<String>,
    #[specta(optional)]
    pub unit_ids: Option<Vec<Id>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BuildRequest {
    /// Extra steer for the map builder ("only chapters 10–16 are on the final").
    pub instructions: String,
    /// Whether the builder finds YouTube videos for each unit and adds them as Link sources.
    pub videos: Videos,
    /// The card kinds the builder seeds; empty = its own mix of all four.
    pub card_kinds: Vec<CardKind>,
}

/// Videos the map builder adds to each unit.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Videos {
    /// None.
    #[default]
    Off,
    /// A few short ones (under about ten minutes).
    Short,
    /// A few of any length.
    Any,
}

/// A web page or video added as a source (`POST /courses/{id}/links`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NewLink {
    /// `http(s)://` address.
    pub url: String,
    /// What to call it; empty = the address without its scheme.
    pub title: String,
}

/// Spoken or typed words about a new course (`POST /hear`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HearRequest {
    pub text: String,
}

/// What `POST /hear` picked out of the words; empty / `None` where nothing was said about it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    /// Course code, as "MATH 251".
    pub code: String,
    /// The course's name: "Calc III".
    pub title: String,
    /// "Exam 2", "Midterm", "Final exam".
    pub exam_label: String,
    /// Local exam day, `YYYY-MM-DD`, never in the past.
    pub exam_day: Option<String>,
    /// Exam time, `HH:MM`.
    pub exam_time: Option<String>,
    pub topics: Vec<String>,
    /// What the learner is worried about.
    pub worries: Vec<String>,
    /// Minutes a day they can study.
    pub minutes: Option<u16>,
}

/// Error body for every non-2xx response.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub message: String,
}

/// Agent runtime status for the header.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    /// `omp` found on PATH and answered `ready`.
    pub available: bool,
    pub version: String,
    /// Models omp can use (`provider/id`).
    pub models: Vec<String>,
    pub running: u32,
    pub error: String,
}

// ───────────────────────────── sharing ─────────────────────────────

/// What goes into a shared course. Progress (card memory, reviews, quiz attempts, mastery) never does.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShareOptions {
    /// Units to share (with their cards); empty = the whole course. Prerequisites outside the set are dropped.
    pub unit_ids: Vec<Id>,
    /// Question sets of quizzes that reached Ready or later (no answers).
    pub include_quizzes: bool,
    /// The uploaded files themselves. Off by default: textbooks are often copyrighted. Page refs are always kept.
    pub include_sources: bool,
    /// Chat transcripts, read-only on the other side.
    pub include_chats: bool,
    /// Classmates usually share the exam; on by default.
    pub include_exam_date: bool,
    /// Shown to people who open the share ("Michael").
    pub author: String,
    /// Optional note shown on the share page and import preview.
    pub note: String,
}

/// This course was imported from a share; updates come from there.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseOrigin {
    /// Share id on the share service; empty for a course imported from a file.
    pub share_id: String,
    /// The share page, e.g. https://cram.songseeker.cc/s/k3x9…; empty for a file.
    pub url: String,
    pub author: String,
    /// Revision last applied.
    pub revision: u32,
    #[specta(type = Num)]
    pub imported_at: Ms,
}

/// This course is published as a share link by this machine (the edit token stays in the server's database).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShareInfo {
    pub share_id: String,
    pub url: String,
    pub revision: u32,
    #[specta(type = Num)]
    pub published_at: Ms,
    /// The options the last revision was published with (reused by "Publish update").
    pub options: ShareOptions,
    /// Course content changed since the last published revision.
    pub stale: bool,
}

/// What a `.cram` file or share link contains, shown before importing.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    /// Pass to `POST /import/:token` to import; valid for one hour.
    pub token: String,
    pub title: String,
    pub subject: String,
    pub author: String,
    pub note: String,
    pub exam_label: String,
    #[specta(type = Option<Num>)]
    pub exam_at: Option<Ms>,
    pub units: u32,
    pub modules: Vec<String>,
    pub cards: u32,
    pub quizzes: u32,
    pub sources: u32,
    /// The source files themselves are inside (else only their names and page references).
    pub sources_included: bool,
    pub chats: u32,
    pub revision: u32,
    #[specta(type = Num)]
    pub bytes: u64,
    /// A course on this machine already imported from the same share: importing updates it instead.
    pub existing_course_id: Option<Id>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportFromUrl {
    /// A share page URL, a bare share id, or a direct `.cram` URL.
    pub url: String,
}

/// Result of checking the origin share for a newer revision.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub available: bool,
    pub current: u32,
    pub latest: u32,
    /// What applying it would do; empty when not available.
    pub changes: Option<MergeReport>,
    /// Why it couldn't check (offline, share removed); empty when fine.
    pub error: String,
}

/// What an import update did (or would do). Your progress is always kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeReport {
    pub units_added: Vec<String>,
    pub units_updated: Vec<String>,
    /// Gone upstream and removed here (no progress on them).
    pub units_removed: Vec<String>,
    /// Gone upstream but kept because you started them or edited them.
    pub units_kept: Vec<String>,
    pub cards_added: u32,
    pub cards_updated: u32,
    /// Gone upstream: deleted if never reviewed, else suspended.
    pub cards_removed: u32,
    /// Changed both here and upstream: your version kept.
    pub kept_local_edits: u32,
    pub prereqs_added: u32,
    pub prereqs_removed: u32,
    pub quizzes_added: u32,
    pub sources_added: u32,
    pub chats_added: u32,
}

/// Success of a publish: the link to send.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PublishResult {
    pub share: ShareInfo,
}

// ───────────────────────────── accounts, friends, profiles ─────────────────────────────

/// Who can see a course on your profile. Only published courses are listed; `Private` lists nothing.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Private,
    Friends,
    Public,
}

/// The signed-in account (`GET /v1/me` on the share service).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub id: Id,
    pub name: String,
    pub email: String,
    /// Photo URL from Google; empty when none.
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub school: String,
    #[serde(default)]
    pub major: String,
    /// How many friends.
    #[serde(default)]
    pub friends: u32,
}

/// `GET /api/account`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub signed_in: bool,
    /// Present when signed in.
    #[serde(default)]
    #[specta(optional)]
    pub me: Option<Me>,
    /// The learner chose "Use without an account" on this computer.
    #[serde(default)]
    pub skipped: bool,
    /// The profile kept on this computer only, signed in or not.
    #[serde(default)]
    #[specta(optional)]
    pub local: Option<LocalProfile>,
}

/// `GET`/`PUT /api/profile/local`: who the learner is, kept on this computer without an online account. Signing in
/// with Google later fills the online profile's empty fields from it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalProfile {
    pub name: String,
    pub school: String,
    pub major: String,
    /// The photo uploaded on this computer (`/api/profile/local/photo?v=<rev>`, a new URL per upload); empty when none
    /// (the face is the name's initials). Set by the server; ignored in a `PUT`.
    #[serde(default)]
    pub picture: String,
}

/// `POST /api/auth/start`: where to send the browser to sign in with Google.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuthStart {
    pub url: String,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MePatch {
    #[specta(optional)]
    pub name: Option<String>,
    #[specta(optional)]
    pub school: Option<String>,
    #[specta(optional)]
    pub major: Option<String>,
}

/// Someone else, as friends lists and the inbox show them.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub school: String,
}

/// A course listed on a profile.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileCourse {
    pub share_id: String,
    /// Course code or subject ("MATH 251").
    pub code: String,
    pub title: String,
    pub units: u32,
    pub visibility: Visibility,
    #[specta(type = Num)]
    pub updated_at: Ms,
    /// Title of the viewer's own listed course this one resembles.
    #[serde(default)]
    #[specta(optional)]
    pub similar_to: Option<String>,
    /// 0–1: how much of it matches the viewer's course.
    #[serde(default)]
    #[specta(optional, type = Option<Num>)]
    pub overlap: Option<f64>,
}

/// `GET /api/users/:id`: courses already filtered to what the viewer may see, similar ones first.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub school: String,
    #[serde(default)]
    pub major: String,
    #[serde(default)]
    pub friends: u32,
    pub is_friend: bool,
    pub is_me: bool,
    pub courses: Vec<ProfileCourse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FriendRequest {
    pub id: Id,
    pub person: Person,
    #[specta(type = Num)]
    pub at: Ms,
}

/// `GET /api/friends`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Friends {
    pub friends: Vec<Person>,
    /// Asked you.
    pub incoming: Vec<FriendRequest>,
    /// You asked.
    pub outgoing: Vec<FriendRequest>,
}

/// `POST /api/friends/requests`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AddFriend {
    pub email: String,
}

/// A course a friend sent you (`GET /api/inbox`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: Id,
    pub from: Person,
    pub share_id: String,
    pub code: String,
    pub title: String,
    #[serde(default)]
    pub note: String,
    #[specta(type = Num)]
    pub at: Ms,
    /// Made by CRAM rather than a friend.
    #[serde(default)]
    pub prebaked: bool,
}

/// `POST /api/courses/:id/send`: publishes the course when needed, then sends it to each friend.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SendCourse {
    /// Friends' user ids.
    pub to: Vec<Id>,
    pub note: String,
}

/// What `POST /api/courses/:id/send` did.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SentCourse {
    pub sent: u32,
    /// The course with its (possibly new) share.
    pub course: Course,
}

macro_rules! register {
    ($($t:ty),* $(,)?) => {
        specta::Types::default()$(.register::<$t>())*
    };
}

/// Writes `bindings.ts` for the web UI. Called by `cargo run -p xtask -- bindings`.
pub fn write_bindings(path: impl AsRef<std::path::Path>) -> Result<(), specta_typescript::Error> {
    let types = register!(
        Course, CourseSettings, Gating, Source, SourceKind, Unit, SourceRef, Pos, Prereq, UnitStatus, UnitState,
        CourseGraph, Card, CardKind, Origin, Memory, Phase, Rating, Confidence, ReviewLog, ReviewItem, ReviewReason,
        NextDue, ReviewQueue, ReviewQuery, GradeInput, GradeResult, CheckRequest, CheckResult, Verdict, QuizKind,
        QuestionKind, Difficulty, FeedbackTiming, QuizConfig, Question, QuizStatus, Quiz, Answer, AnswerPass, GradedBy,
        AnswerInput, AnswerReflection, Plan, PlanDay, PlanItem, PlanItemKind, PlanFit, DayOverride, Insights, ForecastPoint,
        CalibrationBin, Mistake, WeakObjective, ActivityPoint, ChatRole, ChatStatus, Chat, ChatMessage, Author,
        ToolNote, Widget, WidgetKind, WidgetReply, WidgetCheck, WidgetChecked, StuckRung, LessonStep, WorkedStep, LessonChoice, LessonResponse,
        LessonOutline, OutlineStep, NewChat, BranchChat, SendMessage, Event, NewCourse, NewQuickCram, QuickCram,
        CoursePatch,
        UnitInput, UnitPatch, CardInput, CardPatch, ChatPatch, BuildRequest, Videos, NewLink, HearRequest, Heard,
        ApiError, AgentInfo, ShareOptions,
        CourseOrigin, ShareInfo, ImportPreview, ImportFromUrl, UpdateCheck, MergeReport, PublishResult, Familiarity,
        PriorSource, Prior, PrimingStatus, PrimingMode, PrimingSessionStatus, PrimingTier, PrimingQuestion,
        UnitBelief, PrimingSession, StartPriming, PrimingAnswer, PrimingFeedback, PrimingConfidence,
        FlagPrimingQuestion, SelfRating, ConfidentMiss, PrimingResult, PriorPatch,
        PlanMode, Depth, UnitCoverage, CramSession, CramBlock, CramBlockStatus, StartCram, CramSheet, SheetSection,
        UnitFlag, UnitFlagPatch, SchedulerInfo, Visibility, Me, Account, LocalProfile, AuthStart, MePatch, Person,
        ProfileCourse, Profile, FriendRequest, Friends, AddFriend, InboxItem, SendCourse, SentCourse,
    );
    specta_typescript::Typescript::default().export_to(path, &types, specta_serde::Format)
}

/// The spaced-repetition scheduler, shared by every course on this machine.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerInfo {
    /// "FSRS-7".
    pub model: String,
    /// Fitted to this learner's reviews (pooled across courses), else the published defaults.
    pub fitted: bool,
    /// Reviews available for fitting (across all courses).
    pub reviews: u32,
    /// Reviews needed before fitting is worth it.
    pub needed: u32,
    #[specta(type = Option<Num>)]
    pub fitted_at: Option<Ms>,
    /// How much better the fitted parameters predict this learner's recall than the defaults (log-loss drop, 0–1).
    #[specta(type = Option<Num>)]
    pub improvement: Option<f64>,
    /// A fit is running.
    pub fitting: bool,
    pub error: String,
}

// ───────────────────────────── time-aware planning (docs/crunch.md) ─────────────────────────────

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlanMode {
    /// Under an hour, or the exam starts within 90 minutes: no new topics.
    LastLook,
    /// Exam today.
    Sprint,
    /// Exam tomorrow.
    OneNight,
    /// 2–3 nights.
    Short,
    /// 4+ nights and it fits: the classic plan.
    #[default]
    Full,
    /// 4+ nights and it doesn't fit: classic rituals, triaged.
    FullOver,
    /// No exam date: rolling plan.
    Open,
    /// The exam is over.
    After,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Depth {
    /// ~6–8 min: essentials, one worked example, two recall cards.
    OnceOver,
    /// One explanation, one worked example, one problem.
    Condensed,
    /// The full lesson.
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitCoverage {
    pub unit_id: Id,
    /// `None`: skipped (only when even once-overs of everything don't fit).
    pub depth: Option<Depth>,
    pub minutes: u16,
    /// Unmet prerequisites folded into this unit's lesson as a short refresher.
    pub refreshers: Vec<Id>,
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CramBlockStatus {
    Pending,
    Active,
    Done,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CramBlock {
    /// OnceOver, Learn (with depth), Recap, Break, LastLook, Warmup, MiniMock, Review.
    pub kind: PlanItemKind,
    pub unit_id: Option<Id>,
    pub title: String,
    pub minutes: u16,
    pub depth: Option<Depth>,
    pub status: CramBlockStatus,
    /// The tutor chat working on this block, once started.
    pub chat_id: Option<Id>,
    #[specta(type = Option<Num>)]
    pub started_at: Option<Ms>,
}

/// What Begin starts: a timeline sized to "how long do you have right now".
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CramSession {
    pub id: Id,
    pub course_id: Id,
    pub minutes: u16,
    pub blocks: Vec<CramBlock>,
    #[specta(type = Num)]
    pub started_at: Ms,
    #[specta(type = Option<Num>)]
    pub finished_at: Option<Ms>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartCram {
    /// "How long do you have right now?"
    pub minutes: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SheetSection {
    pub unit_id: Id,
    pub title: String,
    /// Markdown + KaTeX: formulas, the method skeleton, traps.
    pub body: String,
    /// The learner's own confident misses on this unit.
    pub your_misses: Vec<String>,
}

/// The one-page cram sheet for a course.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CramSheet {
    pub course_id: Id,
    /// Units in exam-value order.
    pub sections: Vec<SheetSection>,
    /// Agent-written; false when assembled from card backs (no agents).
    pub written: bool,
    /// Some sections are being (re)written.
    pub updating: bool,
    #[specta(type = Num)]
    pub updated_at: Ms,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UnitFlag {
    /// Must cover: planned first, never skipped.
    Pinned,
    /// Not on my exam: never planned.
    Excluded,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitFlagPatch {
    /// `None` clears it.
    pub flag: Option<UnitFlag>,
}

// ───────────────────────────── priming ("Find what you know") ─────────────────────────────

/// How much of a unit the learner already knows.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Familiarity {
    /// Full lesson, full plan time.
    New,
    /// Refresher on the missed objectives only, ~40% of the plan time.
    Partial,
    /// No lesson; a short "Prove it" check; unlocks dependents right away.
    Known,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PriorSource {
    /// Asked directly in a priming session.
    Asked,
    /// Settled without asking, from an answer on a prerequisite or dependent.
    Inferred,
    /// The learner sorted it themselves (no agents, or changed it by hand).
    SelfRated,
    /// Confirmed by the Prove it quiz.
    Proven,
    /// Never reached before the learner stopped the session.
    Unreached,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Prior {
    pub level: Familiarity,
    pub source: PriorSource,
    /// Objectives (verbatim) the learner missed: what a Partial refresher teaches.
    pub missed_objectives: Vec<String>,
    #[specta(type = Num)]
    pub at: Ms,
}

/// Whether the course has been primed. Existing courses start NotStarted.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PrimingStatus {
    NotStarted,
    /// "Skip, teach me everything": every unit stays New; no more prompts.
    Skipped,
    InProgress,
    Done,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PrimingMode {
    /// Adaptive questions written by an agent.
    Questions,
    /// The learner sorts units themselves (the fallback without agents).
    SelfSort,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PrimingSessionStatus {
    /// An agent is writing the question bank.
    Preparing,
    Ready,
    Done,
    Abandoned,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum PrimingTier {
    /// Basic recall of the unit's core fact or definition.
    Recall,
    /// Apply the unit's central idea.
    Core,
    /// A harder application.
    Stretch,
}

/// A question as the learner sees it (the answer stays on the server).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingQuestion {
    pub id: Id,
    pub unit_id: Id,
    pub unit_title: String,
    pub tier: PrimingTier,
    /// Mcq, TrueFalse or Numeric only: graded instantly, no agent mid-session.
    pub kind: QuestionKind,
    pub prompt: String,
    pub choices: Vec<String>,
}

/// The session's current picture of one unit.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitBelief {
    pub unit_id: Id,
    /// `None` while nothing is known about it yet.
    pub level: Option<Familiarity>,
    /// No more questions needed for it.
    pub settled: bool,
    pub source: PriorSource,
    pub asked: u32,
    pub missed_objectives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingSession {
    pub id: Id,
    pub course_id: Id,
    pub mode: PrimingMode,
    pub status: PrimingSessionStatus,
    /// Units in scope (whole course, or a unit/branch for "Check what I still know").
    pub unit_ids: Vec<Id>,
    pub beliefs: Vec<UnitBelief>,
    /// The question to answer now; `None` when Preparing, Done, or every unit is settled.
    pub current: Option<PrimingQuestion>,
    /// The answer just given, waiting for "How confident were you?" before it counts (`PrimingConfidence`). While
    /// it is here no other question can be answered.
    pub feedback: Option<PrimingFeedback>,
    pub answered: u32,
    /// Rough number of questions left, for "about 6 more".
    pub remaining_estimate: u32,
    /// Planned learning minutes before the session and with the current beliefs applied.
    pub plan_minutes_before: u32,
    pub plan_minutes_now: u32,
    pub error: String,
    #[specta(type = Num)]
    pub created_at: Ms,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StartPriming {
    /// Empty = the whole course.
    pub unit_ids: Vec<Id>,
    /// `None`: Questions when agents are available, else SelfSort.
    #[specta(optional)]
    pub mode: Option<PrimingMode>,
}

/// An answer to the current question. How confident the learner was comes after the feedback (`PrimingConfidence`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingAnswer {
    pub question_id: Id,
    pub response: String,
    /// "I haven't learned this yet".
    pub dont_know: bool,
    /// "Not sure": seen it but can't answer it (the unit leans Partial). Never with `dont_know`.
    #[serde(default)]
    pub not_sure: bool,
    pub elapsed_ms: u32,
}

/// An answer graded and shown back: right or wrong, the answer and why. It counts once the learner says how confident
/// they were.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingFeedback {
    /// The question answered (it may no longer be `current`: a question can go stale while its feedback shows).
    pub question: PrimingQuestion,
    /// As sent: the choice index for mcq/true-false, else the number typed; '' for "I haven't learned this yet" and
    /// "Not sure".
    pub response: String,
    pub correct: bool,
    pub dont_know: bool,
    #[serde(default)]
    pub not_sure: bool,
    /// The answer key, like `response`: the choice index for mcq/true-false, else the number.
    pub answer: String,
    /// Why, when the question has one.
    pub explanation: String,
}

/// "How confident were you?", after the feedback: makes the answer count and moves on.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingConfidence {
    pub question_id: Id,
    /// 1–10; `None` when not given (and after "I haven't learned this yet" or "Not sure"). 1–3 counts as a guess,
    /// 4–6 unsure, 7–10 sure (`cram_core::priming::confidence`).
    pub sure: Option<u8>,
    /// What they knew and what they didn't, in their words (optional, up to 2000 characters; trimmed). The tutor
    /// reads it.
    #[serde(default)]
    pub note: String,
}

/// Flags a question as wrong or unclear: it never counts or gets asked again, and its unit's questions are rewritten
/// when the session still needs them.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlagPrimingQuestion {
    pub question_id: Id,
}

/// Sort or correct one unit by hand (self-sort mode, or "actually, I've forgotten this" on the result).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SelfRating {
    pub unit_id: Id,
    pub level: Familiarity,
}

/// Answered "Sure" and got it wrong: shown at the end and where the tutor starts.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfidentMiss {
    pub unit_id: Id,
    pub prompt: String,
    pub response: String,
    pub answer: String,
    pub explanation: String,
    /// What they said they knew and didn't (`PrimingConfidence::note`); '' when they wrote nothing.
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingResult {
    pub session: PrimingSession,
    pub known: u32,
    pub partial: u32,
    pub new: u32,
    pub confident_misses: Vec<ConfidentMiss>,
    /// The Prove it quiz covering the Known units (taken from the plan on day 1–2); `None` when nothing is Known.
    pub prove_it_quiz_id: Option<Id>,
    /// Plan finish dates before and after, when there's an exam ("You'll be ready by Dec 15").
    pub ready_before: Option<Day>,
    pub ready_after: Option<Day>,
}

/// Change a unit's prior from the map ("I know this" / "I've forgotten this").
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PriorPatch {
    /// `None` clears it back to never-primed.
    pub level: Option<Familiarity>,
}
