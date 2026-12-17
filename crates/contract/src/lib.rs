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
    /// How much effort agents put in by default (omp's `--thinking` level); a run can override it.
    #[serde(default)]
    pub effort: Effort,
    /// The kinds of question tutors, quizzes and Find what you know ask: multiple choice (fast to answer) or a
    /// mix that includes typed, number, fill-in, explain and worked-problem questions.
    #[serde(default)]
    pub question_types: QuestionTypes,
    /// When the learner goes to bed, `HH:MM` local. The plan never schedules over sleep.
    #[serde(default = "default_bedtime")]
    pub bedtime: String,
    /// When the learner wakes, `HH:MM` local.
    #[serde(default = "default_wake")]
    pub wake: String,
    /// The course's own look: its palette inside the course and on its pane on Home, over the app's. None follows
    /// the app. A palette this build doesn't know (saved by a newer one) reads as none.
    #[serde(default, deserialize_with = "lenient_look")]
    #[specta(type = Option<PaletteId>)]
    pub look: Option<PaletteId>,
}

/// The app's palettes (web/src/lib/dx/palettes.ts holds their colours).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PaletteId {
    Dusk,
    Ember,
    Tide,
    Moss,
    Plum,
}

fn lenient_look<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<PaletteId>, D::Error> {
    Ok(match Option::<String>::deserialize(d)?.as_deref() {
        Some("dusk") => Some(PaletteId::Dusk),
        Some("ember") => Some(PaletteId::Ember),
        Some("tide") => Some(PaletteId::Tide),
        Some("moss") => Some(PaletteId::Moss),
        Some("plum") => Some(PaletteId::Plum),
        _ => None,
    })
}

fn default_bedtime() -> String {
    "23:30".into()
}
fn default_wake() -> String {
    "07:30".into()
}
fn allowed() -> bool {
    true
}

/// What kinds of question a course asks while learning.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum QuestionTypes {
    /// Pick one of four: quick to answer, like most college exams.
    #[default]
    MultipleChoice,
    /// Multiple choice plus typed answers, numbers, fill-in-the-blank, explain-it and worked problems.
    Mixed,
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
    /// Agents may open it. Links that arrive in an imported course or an update wait for the learner to allow them
    /// (the import preview lists them; `POST /sources/:id/accept`); everything added on this computer is allowed.
    #[serde(default = "allowed")]
    pub accepted: bool,
    /// The learner flagged it as a priority: agents lean on it first (`PATCH /sources/:id`). Local, never shared.
    #[serde(default)]
    pub priority: bool,
    /// The learner's comment on it, for the agents: what to use it for, which parts matter. Local, never shared.
    #[serde(default)]
    pub note: String,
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
    /// The learner said "I'm struggling with this", on the unit's panel or on one of its Find what you know
    /// questions: the plan teaches it earlier and the tutor starts there (local, never shared).
    #[serde(default)]
    pub struggling: bool,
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
    /// The passage this card was written from, when the agent said so. `None`: older cards and hand-made ones, which
    /// fall back to their unit's `source_refs`.
    #[serde(default)]
    pub provenance: Option<Provenance>,
    pub memory: Memory,
    pub suspended: bool,
    /// Lapsed often (≥ 6): the tutor is asked to rewrite or split it.
    pub leech: bool,
    pub origin: Origin,
    #[specta(type = Num)]
    pub created_at: Ms,
}

/// Where in a source a card came from: the reader highlights `quote` on `page`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub source_id: Id,
    /// 1-based page of a PDF; `None` for sources without pages.
    pub page: Option<u32>,
    /// A short verbatim excerpt of the passage, as printed (may be empty).
    pub quote: String,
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
    /// The most questions with `auto_count`, else exactly how many. Once an Auto quiz's plan is accepted it is the
    /// plan's length.
    pub count: u8,
    /// Auto: the quiz writer first plans one question per distinct testable point in scope (no repeats, no
    /// padding, at most `count`), then writes exactly those.
    #[serde(default)]
    pub auto_count: bool,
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
    /// How much effort the question writer puts in; `None` = the course's setting.
    #[serde(default)]
    #[specta(optional)]
    pub effort: Option<Effort>,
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

/// One point an Auto quiz tests, as the quiz writer planned it before writing: one question each.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedQuestion {
    pub unit_id: Id,
    /// The unit objective it tests (verbatim).
    pub objective: String,
    /// What exactly the question tests: the one skill, fact or facet no other point covers.
    pub tests: String,
    pub kind: QuestionKind,
    /// 1–3.
    pub difficulty: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum QuizStatus {
    /// An agent is writing the questions.
    Writing,
    Ready,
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
    /// An Auto quiz's plan, one point per question; empty while it is being planned, and for a quiz of a set count.
    #[serde(default)]
    pub plan: Vec<PlannedQuestion>,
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

/// One line of what the agent writing a quiz is doing, shown while it writes and after it fails. The server keeps a
/// quiz's last 50 in memory (`GET /quizzes/:id/progress`) and streams each new one (`QuizProgress`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProgressLine {
    pub kind: ProgressKind,
    /// One human line.
    pub text: String,
    #[specta(type = Num)]
    pub at: Ms,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProgressKind {
    /// A paragraph of the agent's thinking (or of its words).
    Thought,
    /// A tool it used ("Reading Stewart §2.3 p. 95").
    Step,
    /// How far through the questions it is ("Writing question 4 of 12"). A count right after a count replaces it.
    Count,
    /// What CRAM did with its work ("Question 3 went back to be fixed: …").
    Note,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub question_id: Id,
    pub response: String,
    /// How sure they were before the answer was revealed: the level the rules use (`None` when not asked, and for
    /// "Not sure" / "I don't know").
    pub confidence: Option<Confidence>,
    /// The 1–10 they set; `None` when not asked (and on answers given before it was kept).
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
    /// The review card this answer became (a sure miss is carded when the quiz is settled); `None` when it has none,
    /// as for every answer of a quiz finished before such cards were made.
    #[serde(default)]
    pub card_id: Option<Id>,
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
    /// How sure, 1–10, set before the answer is revealed (1–4 counts as a guess, 5–7 unsure, 8–10 sure); `None`
    /// when the quiz doesn't ask, and ignored with `pass`.
    #[serde(default)]
    #[specta(optional)]
    pub sure: Option<u8>,
    /// "Not sure" / "I don't know" instead of a choice (`response` is then ignored).
    #[serde(default)]
    #[specta(optional)]
    pub pass: Option<AnswerPass>,
}

/// What the learner adds on the feedback after an answer (`POST /quizzes/{id}/reflect`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnswerReflection {
    pub question_id: Id,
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
    /// Reviewed, unsuspended cards due within the next seven days (overdue included).
    pub due_week: u32,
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
    /// How much effort this chat's agent puts in; follow-ups keep it.
    pub effort: Effort,
    /// The learning type this chat teaches like, for this chat only (a `LearningTypeDef.id`); `None` follows the
    /// learner's profile (`GET /api/learning`).
    #[serde(default)]
    pub mode: Option<String>,
    /// How strict the tutor is in this chat only (0–100, overrides the profile's `push` dial); `None` follows the profile.
    #[serde(default)]
    pub strictness: Option<u8>,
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
    /// Pictures the learner put in the message (pasted, dropped or picked), in order. Absent on older messages.
    #[serde(default)]
    #[specta(optional)]
    pub images: Vec<ChatImage>,
}

/// A picture in a chat message, kept in the course's folder and served at `GET /api/chats/{chatId}/images/{name}`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    /// The file name: `<message id>-<n>.<png|jpg|webp|gif>`.
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    pub mime: String,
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
    /// How sure, 1–10, set before the pick is revealed; 1–4 counts as a guess, 5–7 unsure, 8–10 sure.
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
    /// A ```figure block (or a ```mermaid one for a flow), as markdown; empty when none.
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
    /// How much effort the agent puts in; `None` = the course's setting.
    #[serde(default)]
    #[specta(optional)]
    pub effort: Option<Effort>,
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

/// `POST /chats/{id}/messages` (multipart): this as JSON in the `message` field, plus up to six `image` fields (PNG,
/// JPEG, WebP or GIF, known by their bytes). The text may be empty when there is a picture.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    pub text: String,
}

// ───────────────────────────── figures ─────────────────────────────
//
// What agents draw: a fenced ```figure block of JSON anywhere they write Markdown. The server checks every block an
// agent sends through a host tool (cram_core::figure) and the UI draws it (web/src/lib/components/figure). Missing
// fields take the defaults described here; expressions use one small grammar on both sides (see `FigureExpr`).

/// A number, or an expression in the figure grammar: numbers, `+ - * / ^`, parentheses, implicit products (`2x`,
/// `x(x+1)`), the functions sin cos tan asin acos atan sinh cosh tanh exp ln log sqrt abs floor ceil sign min max,
/// the constants pi and e, and the slider names. Coordinates may use slider names; curves also use `x` (or `t`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(untagged)]
pub enum FigureExpr {
    Num(#[specta(type = Num)] f64),
    Text(String),
}

/// A point `[x, y]`.
pub type FigurePoint = [FigureExpr; 2];

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FigureKind {
    /// Axes in the plane.
    #[default]
    Plot,
    /// One axis: points and intervals.
    Numberline,
}

/// The palette's sweep and inks, so every theme (and the Cat tutor's board) draws a figure in its own colours.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FigureColor {
    A1,
    A2,
    A3,
    Accent,
    Ink,
    Muted,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Figure {
    /// `plot` (default) or `numberline`.
    #[serde(default)]
    #[specta(optional)]
    pub kind: Option<FigureKind>,
    /// Markdown + KaTeX, over the figure.
    #[serde(default)]
    #[specta(optional)]
    pub title: Option<String>,
    /// Markdown + KaTeX, under it.
    #[serde(default)]
    #[specta(optional)]
    pub caption: Option<String>,
    /// `[min, max]`; fitted to the items when absent.
    #[serde(default)]
    #[specta(optional)]
    pub x: Option<FigurePoint>,
    #[serde(default)]
    #[specta(optional)]
    pub y: Option<FigurePoint>,
    /// A faint grid at the ticks (default false).
    #[serde(default)]
    #[specta(optional)]
    pub grid: Option<bool>,
    /// Axes with ticks (default true).
    #[serde(default)]
    #[specta(optional)]
    pub axes: Option<bool>,
    /// Width over height. Default: equal scales when the figure has geometry (vectors, circles, polygons, angles),
    /// else 1.6.
    #[serde(default)]
    #[specta(optional, type = Option<Num>)]
    pub aspect: Option<f64>,
    /// What a plot draws, in order (later on top).
    #[serde(default)]
    #[specta(optional)]
    pub items: Option<Vec<FigureItem>>,
    /// A number line's marked points.
    #[serde(default)]
    #[specta(optional)]
    pub points: Option<Vec<FigureMark>>,
    /// A number line's intervals.
    #[serde(default)]
    #[specta(optional)]
    pub intervals: Option<Vec<FigureInterval>>,
    /// Values the learner drags; their names may appear in any expression.
    #[serde(default)]
    #[specta(optional)]
    pub sliders: Option<Vec<FigureSlider>>,
}

/// One thing a plot draws, with its label (Markdown + KaTeX), colour (default: the sweep, in turn) and dashing.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FigureItem {
    #[serde(flatten)]
    pub shape: FigureShape,
    #[serde(default)]
    #[specta(optional)]
    pub label: Option<String>,
    #[serde(default)]
    #[specta(optional)]
    pub color: Option<FigureColor>,
    #[serde(default)]
    #[specta(optional)]
    pub dashed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "type")]
pub enum FigureShape {
    /// y = fn(x), over `domain` (default: the whole window), with a hollow dot on the curve at each x in `open` and a
    /// filled one at each x in `closed`: a piecewise function's ends, a hole. Where fn is undefined at that x (a hole
    /// like (x^2-4)/(x-2) at 2) the dot sits at its limit.
    Function {
        #[serde(rename = "fn")]
        f: String,
        #[serde(default)]
        #[specta(optional)]
        domain: Option<FigurePoint>,
        #[serde(default)]
        #[specta(optional)]
        open: Option<Vec<FigureExpr>>,
        #[serde(default)]
        #[specta(optional)]
        closed: Option<Vec<FigureExpr>>,
    },
    /// (x(t), y(t)) for t in `t`.
    Parametric {
        x: String,
        y: String,
        t: FigurePoint,
    },
    /// A filled dot, or a hollow one when `open`.
    Point {
        at: FigurePoint,
        #[serde(default)]
        #[specta(optional)]
        open: Option<bool>,
    },
    /// The vertical line x = `x` (an asymptote, a bound), across the window.
    Vline {
        x: FigureExpr,
    },
    /// The horizontal line y = `y`, across the window.
    Hline {
        y: FigureExpr,
    },
    /// An arrow from `from` (default the origin) to `to`.
    Vector {
        to: FigurePoint,
        #[serde(default)]
        #[specta(optional)]
        from: Option<FigurePoint>,
    },
    Segment {
        from: FigurePoint,
        to: FigurePoint,
    },
    /// The infinite line through two points.
    Line {
        through: [FigurePoint; 2],
    },
    Polygon {
        points: Vec<FigurePoint>,
    },
    Circle {
        center: FigurePoint,
        r: FigureExpr,
    },
    /// The region under `under` (down to the x-axis), or `between` a top and a bottom curve, from `from` to `to`.
    Area {
        #[serde(default)]
        #[specta(optional)]
        under: Option<String>,
        #[serde(default)]
        #[specta(optional)]
        between: Option<[String; 2]>,
        from: FigureExpr,
        to: FigureExpr,
    },
    /// The tangent line to `fn` at x = `at`, with its point.
    Tangent {
        #[serde(rename = "fn")]
        f: String,
        at: FigureExpr,
    },
    /// The secant line of `fn` through x = at[0] and x = at[1], with both points.
    Secant {
        #[serde(rename = "fn")]
        f: String,
        at: FigurePoint,
    },
    /// Markdown + KaTeX placed at a point.
    Text {
        at: FigurePoint,
        text: String,
    },
    /// The angle at `at` from the ray toward `from` to the ray toward `to` (a square when it is right).
    Angle {
        at: FigurePoint,
        from: FigurePoint,
        to: FigurePoint,
    },
}

/// A number line point: a closed dot, or an open one.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FigureMark {
    pub at: FigureExpr,
    #[serde(default)]
    #[specta(optional)]
    pub open: Option<bool>,
    #[serde(default)]
    #[specta(optional)]
    pub label: Option<String>,
    #[serde(default)]
    #[specta(optional)]
    pub color: Option<FigureColor>,
}

/// Which ends of an interval belong to it, in interval notation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
pub enum FigureEnds {
    #[serde(rename = "[]")]
    Closed,
    #[serde(rename = "[)")]
    ClosedOpen,
    #[serde(rename = "(]")]
    OpenClosed,
    #[serde(rename = "()")]
    Open,
}

/// A number line interval; a missing end runs off that side (to infinity).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FigureInterval {
    #[serde(default)]
    #[specta(optional)]
    pub from: Option<FigureExpr>,
    #[serde(default)]
    #[specta(optional)]
    pub to: Option<FigureExpr>,
    /// Default `[]`.
    #[serde(default)]
    #[specta(optional)]
    pub ends: Option<FigureEnds>,
    #[serde(default)]
    #[specta(optional)]
    pub label: Option<String>,
    #[serde(default)]
    #[specta(optional)]
    pub color: Option<FigureColor>,
}

/// A value the learner drags under the figure.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FigureSlider {
    /// A short identifier (`h`, `c`, `a1`), not a function, constant, `x` or `t`.
    pub name: String,
    #[specta(type = Num)]
    pub min: f64,
    #[specta(type = Num)]
    pub max: f64,
    /// Default (max − min) / 100.
    #[serde(default)]
    #[specta(optional, type = Option<Num>)]
    pub step: Option<f64>,
    /// The starting value; default `min`.
    #[serde(default)]
    #[specta(optional, type = Option<Num>)]
    pub value: Option<f64>,
    /// Markdown + KaTeX; default the name.
    #[serde(default)]
    #[specta(optional)]
    pub label: Option<String>,
}

// ───────────────────────────── live events (SSE) ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "type")]
pub enum Event {
    /// Streamed assistant words for a message being written.
    ChatDelta {
        chat_id: Id,
        message_id: Id,
        delta: String,
    },
    /// A message was added or finished (replaces any streamed text for that id).
    ChatMessage {
        message: ChatMessage,
    },
    ChatStatus {
        chat_id: Id,
        status: ChatStatus,
        error: String,
    },
    ChatCreated {
        chat: Chat,
    },
    /// Units, prereqs, sources or chat attachments changed: refetch the graph.
    GraphChanged {
        course_id: Id,
    },
    CardsChanged {
        course_id: Id,
        unit_id: Option<Id>,
    },
    QuizChanged {
        course_id: Id,
        quiz_id: Id,
    },
    /// The agent writing a quiz did something: one more line for its progress log.
    QuizProgress {
        course_id: Id,
        quiz_id: Id,
        line: ProgressLine,
    },
    PlanChanged {
        course_id: Id,
    },
    CourseChanged {
        course_id: Id,
    },
    /// A priming session changed (questions ready, answer recorded, finished).
    PrimingChanged {
        course_id: Id,
        session_id: Id,
    },
    /// A cram session changed (started, block done, re-planned, stopped).
    CramChanged {
        course_id: Id,
        session_id: Id,
    },
    /// The cram sheet was (re)written.
    SheetChanged {
        course_id: Id,
    },
    /// A form of a unit's notes started, finished or failed being written: refetch `/api/units/:id/notes`.
    NotesChanged {
        course_id: Id,
        unit_id: Id,
    },
    /// The agent writing a unit's notes did something: one more line for that form's progress.
    NotesProgress {
        course_id: Id,
        unit_id: Id,
        form: NotesForm,
        line: ProgressLine,
    },
    /// Signed in or out, the account changed, or a sign-in moved on: refetch `/api/account` (and
    /// `/api/auth/status` while one waits).
    AccountChanged,
    /// The study room changed (someone joined, said something, the timer or a duel moved on), or this computer
    /// left one: the whole state as `GET /api/together` answers it.
    TogetherChanged {
        together: TogetherState,
    },
    /// The learning profile changed (a dial turned, a type loaded, a move undone, a tuning answer, a session the dials
    /// learned from): refetch `/api/learning`.
    LearningChanged,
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

/// "Quick cram" (`POST /quick`, multipart: this as the `quick` field, plus any `file` fields): what the learner wants to
/// go over, in their words, and any links to go from. Everything is checked before anything is made, and the course,
/// its material and the Tutor chat are made together or not at all.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NewQuickCram {
    pub topic: String,
    pub links: Vec<NewLink>,
}

/// A new quick cram: the light course, its one unit (the topic), and the Tutor chat already teaching it.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCram {
    pub course: Course,
    pub unit: Unit,
    pub chat: Chat,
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
    #[serde(default)]
    #[specta(optional)]
    pub provenance: Option<Provenance>,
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
    /// Replaces the card's provenance.
    #[specta(optional)]
    pub provenance: Option<Provenance>,
}

/// Absent fields stay unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatPatch {
    #[specta(optional)]
    pub title: Option<String>,
    #[specta(optional)]
    pub unit_ids: Option<Vec<Id>>,
    /// Applies from the next omp start (the live one is restarted).
    #[specta(optional)]
    pub effort: Option<Effort>,
    /// Teach this chat like this learning type (applies from the next omp start, like `effort`).
    #[specta(optional)]
    pub mode: Option<String>,
    /// This chat's strictness, 0–100 (overrides the profile's `push` dial).
    #[specta(optional)]
    pub strictness: Option<u8>,
    /// Drop this chat's `mode` and `strictness`: follow the learner's profile again. Applied before `mode`/`strictness`.
    #[specta(optional)]
    pub clear_teaching: Option<bool>,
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
    /// How much effort the builder puts in; `None` = the course's setting.
    #[specta(optional)]
    pub effort: Option<Effort>,
}

/// How much effort an agent puts in: omp's `--thinking` level. Each step thinks longer than the one before, which
/// is slower and uses more of the learner's plan.
#[derive(Debug, Clone, Copy, Default, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Effort {
    /// `low`.
    Low,
    /// `medium`.
    Medium,
    /// omp's own default level, `high`.
    #[default]
    Normal,
    /// `xhigh`.
    ExtraHigh,
    /// `max` (models without it use their highest level).
    Max,
}

/// Hand-written so the old stored "more" (which already ran `xhigh`) reads as Extra high: specta can't export a
/// `#[serde(alias)]`.
impl<'de> Deserialize<'de> for Effort {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        const NAMES: &[&str] = &["low", "medium", "normal", "extraHigh", "max"];
        let s = String::deserialize(d)?;
        Ok(match s.as_str() {
            "low" => Effort::Low,
            "medium" => Effort::Medium,
            "normal" => Effort::Normal,
            "extraHigh" | "more" => Effort::ExtraHigh,
            "max" => Effort::Max,
            other => return Err(serde::de::Error::unknown_variant(other, NAMES)),
        })
    }
}

impl Effort {
    /// The `--thinking` level omp gets. Always explicit, so each step is what it says whatever omp's configured
    /// default is.
    pub fn omp_level(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::Normal => "high",
            Effort::ExtraHigh => "xhigh",
            Effort::Max => "max",
        }
    }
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

/// A link that would be accepted as a source (`POST /links/check`, the same check every link gets), before there
/// is a course to add it to.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckedLink {
    /// The address as it will be stored.
    pub url: String,
    /// Its host without `www.`, for the row: "khanacademy.org".
    pub host: String,
}

/// Spoken or typed words about a new course (`POST /hear`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HearRequest {
    pub text: String,
}

/// What to change about a card (`POST /cards/{id}/rewrite`): "Make this easier", or the learner's own words.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CardRewriteRequest {
    pub ask: String,
}

/// A card omp proposes in place of one (`POST /cards/{id}/rewrite`). Not saved: the learner keeps theirs or applies
/// this through `PATCH /cards/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardDraft {
    pub kind: CardKind,
    pub front: String,
    pub back: String,
    pub explanation: String,
    pub hint: String,
}

/// Words for the Cat tutor to say in a real voice (`POST /tts`, answered with `audio/wav` from Piper).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TtsRequest {
    pub text: String,
}

/// Words heard in a stretch of recorded speech (`POST /transcribe`, the audio itself as the body): New course's voice
/// where the browser has no speech recognition of its own. Empty when nothing was said.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
}

/// Whether this computer can turn speech into words (`GET /transcribe`; `POST /transcribe/model` fetches the model).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Transcriber {
    pub state: TranscriberState,
    /// What to tell the learner: how to install what's missing, or why the model didn't come. Empty when ready.
    pub message: String,
    /// The model's file name: "ggml-base.en.bin".
    pub model: String,
    /// Bytes of the model fetched so far, while downloading.
    #[specta(type = Num)]
    pub done: u64,
    /// The model's size in bytes, once known (0 before).
    #[specta(type = Num)]
    pub total: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TranscriberState {
    /// whisper.cpp, ffmpeg and the model are all here.
    Ready,
    /// whisper.cpp or ffmpeg isn't installed (`message` says how to install it).
    Missing,
    /// The tools are here but the model isn't downloaded yet.
    NoModel,
    /// The model is downloading (`done` of `total` bytes).
    Downloading,
    /// The last download failed (`message` says why); asking again retries.
    Failed,
}

/// What the hearer (an omp worker behind `POST /hear`) picked out of the words; empty / `None` where nothing was said
/// about it. Each field is one of New course's chips.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    /// The course's code or short name, the way it would be titled: "MATH 251".
    pub course: String,
    /// What it is about, in words: "Calculus III".
    pub subject: String,
    /// "Exam 2", "Midterm", "Final exam".
    pub exam_label: String,
    /// Local exam day, `YYYY-MM-DD`, today or later.
    pub exam_day: Option<String>,
    /// Exam time, `HH:MM`.
    pub exam_time: Option<String>,
    /// Minutes a day they can study.
    pub minutes_per_day: Option<u16>,
    pub topics: Vec<String>,
    /// What the learner is worried about.
    pub worries: Vec<String>,
    /// Material they mentioned: "Stewart, chapters 12 to 16", "the lecture slides".
    pub material_hints: Vec<String>,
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
    /// Listed models that cannot think harder (omp ignores `--thinking` for them).
    pub no_thinking: Vec<String>,
    pub running: u32,
    pub error: String,
}

/// The running server's web build (`GET /version`). An open tab compares it with the one it loaded with; a different
/// one means CRAM was rebuilt under it, and the tab offers a reload.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    /// A hash over every file of the embedded web build.
    pub build: String,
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
    /// The web links in it (public `http(s)` addresses only). Agents open them only if the learner allows it when
    /// importing (`ImportChoice.accept_links`) or later on the Sources page.
    #[serde(default)]
    pub links: Vec<PreviewLink>,
    /// Links left out because they aren't public web addresses (a file path, this computer, a private network).
    #[serde(default)]
    pub links_left_out: u32,
}

/// A web link in a course being imported.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLink {
    pub name: String,
    pub url: String,
    /// "youtube.com".
    pub host: String,
}

/// `POST /import/:token` (optional body).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportChoice {
    /// Let agents open the course's web links.
    pub accept_links: bool,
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
    /// Photo URL (uploaded, else Google's); empty when none.
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub school: String,
    #[serde(default)]
    pub major: String,
    /// How many friends.
    #[serde(default)]
    pub friends: u32,
    /// "Let people find me by email": off unless turned on; friends otherwise add each other with invite codes.
    #[serde(default)]
    pub findable: bool,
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
    /// Signed in for the first time on this computer with a profile made here: ask whether to put its name, school,
    /// major and photo on the online profile (`POST /api/account/profile-offer`). Nothing is uploaded until then.
    #[serde(default)]
    pub profile_offer: bool,
    /// Profile listing changes waiting to reach the account service (retried in the background).
    #[serde(default)]
    pub pending_listings: u32,
}

/// `POST /api/account/profile-offer`: the answer to "Use your profile from this computer online?".
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileOffer {
    /// Put the name, school, major and photo made on this computer on the online profile.
    pub upload: bool,
}

/// `GET`/`PUT /api/profile/local`: who the learner is, kept on this computer without an online account. On the first
/// sign-in CRAM asks before putting any of it on the online profile (`Account.profile_offer`).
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

// ───────────────────────────── learning type ─────────────────────────────

/// One of the twelve dials a learning type is made of. Each picks between two evidence-backed teaching methods (not
/// "visual / auditory" matching).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum DialId {
    /// How a new idea starts: worked example first (0) or a question first (100).
    Start,
    /// What leads: words and symbols (0) or the picture (100).
    See,
    /// Why or how first: mechanics (0) or why it matters (100).
    Hook,
    /// Chunk size: bite-sized (0) or deep dive (100).
    Pace,
    /// Before teaching: jump right in (0) or a short diagnostic to find their level first (100).
    Place,
    /// How you prove it: drill (0) or explain it back (100).
    Prove,
    /// When they're right: move on (0) or defend it under pressure, devil's advocate (100).
    Defend,
    /// Review: stay on this topic (0) or surprise questions on earlier ones (100).
    Review,
    /// How hard it pushes: build momentum (0) or earn every level (100).
    Push,
    /// When they're stuck: explain after one try (0) or narrower questions, explain after three (100).
    Stuck,
    /// Feedback: encouraging (0) or blunt, no flattery (100).
    Tone,
    /// Show progress: keep it out of the way (0) or a 0–5 skill map after each level change (100).
    Map,
}

/// Where a learner (or a type) sits on each dial, 0–100. Profiles stored before a dial existed are upgraded on read
/// (`cram_core::learning::read_profile`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Dials {
    pub start: u8,
    pub see: u8,
    pub hook: u8,
    pub pace: u8,
    pub place: u8,
    pub prove: u8,
    pub defend: u8,
    pub review: u8,
    pub push: u8,
    pub stuck: u8,
    pub tone: u8,
    pub map: u8,
}

/// One end of a dial: its short label and what the tutor then does.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DialPole {
    pub label: String,
    pub does: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DialDef {
    pub id: DialId,
    pub name: String,
    pub low: DialPole,
    pub high: DialPole,
    /// Why the dial exists, in a line.
    pub evidence: String,
}

/// Dials shown together on You ("How it teaches"), in the catalog's order.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DialGroup {
    pub name: String,
    pub dials: Vec<DialId>,
}

/// A named learning type: where it sits on each dial and what the tutor promises it.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearningTypeDef {
    /// "sparring" | "apprentice" | "cartographer" | "storyteller" | "tinkerer" | "sprinter".
    pub id: String,
    pub name: String,
    pub motto: String,
    pub dials: Dials,
    /// Three things the tutor will do, in its voice.
    pub promises: Vec<String>,
    /// The teaching tradition it comes from.
    pub lineage: String,
}

/// `GET /api/learning/catalog`: the dials, their groups and the named types (the one copy; the web never hard-codes
/// them).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearningCatalog {
    pub dials: Vec<DialDef>,
    pub groups: Vec<DialGroup>,
    pub types: Vec<LearningTypeDef>,
}

/// One of the two types nearest the learner's dials; the two shares sum to 100.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TypeShare {
    pub type_id: String,
    pub share: u8,
}

/// Something the tutor promises this learner, written from their current dials and fed to its system prompt word for
/// word.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Promise {
    pub id: String,
    pub text: String,
    /// The dial it comes from, if any.
    pub dial: Option<DialId>,
    /// A type id, or "you" for one written from the learner's own dials.
    pub origin: String,
}

/// Who turned a dial.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MoveSource {
    /// The learner, on You (or undoing a move): their choice wins over sessions for a while.
    Hand,
    /// Loading a named type's dials as a starting point.
    Preset,
    /// The learner's answer to the tuning question after a session: their choice too.
    Tune,
    /// Worked out from what happened in a tutor session.
    Session,
}

/// A dial turned: by hand on the profile, from a type, by a tuning answer, or from a tutor session.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DialMove {
    /// Unique within the profile: what Undo names.
    pub id: String,
    pub dial: DialId,
    pub from: u8,
    pub to: u8,
    #[specta(type = Num)]
    pub at: Ms,
    pub why: String,
    pub source: MoveSource,
    /// The tutor chat a session or tuning move came from.
    pub chat_id: Option<Id>,
    /// The learner undid it.
    pub undone: bool,
}

/// `GET /api/learning`: the learner's own learning type, kept on this computer only.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearningProfile {
    pub dials: Dials,
    /// The nearest two named types, nearest first.
    pub mix: Vec<TypeShare>,
    /// What the tutor will do, written from the current dials on every change.
    pub promises: Vec<Promise>,
    /// Every dial turn, oldest first (the last 100).
    pub moves: Vec<DialMove>,
    /// Tutor sessions after this count toward the dials (when the profile was made).
    #[specta(type = Num)]
    pub since: Ms,
    #[specta(type = Num)]
    pub updated_at: Ms,
}

/// `PATCH /api/learning`: turn dials, start from a named type, or undo a move.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearningPatch {
    #[serde(default)]
    #[specta(optional)]
    pub dials: Option<Dials>,
    /// A `LearningTypeDef.id`: load that type's dials as a starting point (a `Preset` move each).
    #[serde(default)]
    #[specta(optional)]
    pub preset: Option<String>,
    /// A `DialMove.id` to undo: its dial goes back by what it moved.
    #[serde(default)]
    #[specta(optional)]
    pub undo: Option<String>,
    /// Recorded on every `DialMove` this makes ("You moved it").
    #[serde(default)]
    pub why: String,
}

/// `GET /api/learning/tune?chat=<id>`: the one question asked after a tutor session.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TuneQuestion {
    pub id: String,
    pub dial: DialId,
    pub question: String,
    pub choices: Vec<TuneChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TuneChoice {
    /// "Yes, show me sooner".
    pub label: String,
    /// How far it turns the question's dial (0 = leave it).
    pub delta: i8,
}

/// `POST /api/learning/tune`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TuneAnswer {
    pub id: String,
    pub chat_id: Id,
    /// Index into `TuneQuestion.choices`.
    pub choice: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TuneResult {
    pub profile: LearningProfile,
    /// The dial the answer turned; `None` when it left things as they were.
    pub moved: Option<DialMove>,
}

/// `POST /api/auth/start`: a sign-in waiting for the learner. They open `url` on any device (this computer, or their
/// phone), type `code` and sign in with Google there; CRAM finishes on its own (`GET /api/auth/status`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuthStart {
    /// "KQTM-BXPD": eight letters to type on the sign-in page.
    pub code: String,
    /// The sign-in page, e.g. `https://cram.songseeker.cc/link`.
    pub url: String,
    #[specta(type = Num)]
    pub expires_at: Ms,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SignInState {
    /// No sign-in started (or the last one was cancelled).
    #[default]
    Idle,
    /// The code is showing; waiting for the learner to sign in on the page.
    Waiting,
    /// Signed in.
    Done,
    /// Ten minutes passed without a sign-in.
    Expired,
    /// Cancelled at Google, or the service refused; `message` says why.
    Failed,
}

/// `GET /api/auth/status`: where the sign-in started here stands.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignInStatus {
    pub state: SignInState,
    /// While waiting: the code and page to show.
    #[specta(optional)]
    pub start: Option<AuthStart>,
    pub message: String,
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
    /// "Let people find me by email".
    #[specta(optional)]
    pub findable: Option<bool>,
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

/// Someone who asked to be your friend: they chose to show who they are.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FriendRequest {
    pub id: Id,
    pub person: Person,
    #[specta(type = Num)]
    pub at: Ms,
}

/// A request you sent by email: only what you typed shows, whoever has that address, until they accept.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingRequest {
    pub id: Id,
    pub label: String,
    #[specta(type = Num)]
    pub at: Ms,
}

/// An invite code you made that nobody used yet (the code itself is shown once, when made).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenInvite {
    pub id: Id,
    #[specta(type = Num)]
    pub at: Ms,
    #[specta(type = Num)]
    pub expires_at: Ms,
}

/// `GET /api/friends`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Friends {
    pub friends: Vec<Person>,
    /// Asked you.
    pub incoming: Vec<FriendRequest>,
    /// You asked, by email.
    pub outgoing: Vec<OutgoingRequest>,
    /// People you blocked.
    pub blocked: Vec<Person>,
    pub invites: Vec<OpenInvite>,
}

/// `POST /api/friends/requests`: answered the same whether or not anyone has that address.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AddFriend {
    pub email: String,
}

/// `POST /api/friends/invites`: a code that makes whoever uses it your friend, once, within a week.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    pub id: Id,
    /// "KQTM-BXPD".
    pub code: String,
    /// A page to send instead of the code (`<service>/f/<code>`).
    pub url: String,
    #[specta(type = Num)]
    pub expires_at: Ms,
}

/// `POST /api/friends/invites/redeem`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RedeemInvite {
    pub code: String,
}

/// `POST /api/friends/blocks`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BlockPerson {
    pub user_id: Id,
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
    /// The course brings ready-made placement questions (read by the share service from the course itself).
    #[serde(default)]
    pub prebaked: bool,
}

/// `POST /api/courses/:id/send`: sends the course's share link to each friend, with a note only they see.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SendCourse {
    /// Friends' user ids.
    pub to: Vec<Id>,
    /// For these friends only; never the share's public note.
    pub note: String,
    /// Publish (or bring the link up to date) with these choices first, as shown to the learner. Without it, a course
    /// that isn't published is refused, and a published one is sent as last published.
    #[specta(optional)]
    pub publish: Option<ShareOptions>,
}

/// What `POST /api/courses/:id/send` did.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SentCourse {
    pub sent: u32,
    /// The course with its share.
    pub course: Course,
}

// ───────────────────────────── together: study room and quiz duel ─────────────────────────────

/// `GET /api/together`: this computer's part in a study room (also sent whole as `Event::TogetherChanged`). The room
/// lives on the host's computer; a guest's server relays it, so the browser only ever talks to its own server.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TogetherState {
    pub role: RoomRole,
    /// The room as this member sees it; `None` when not in one.
    pub room: Option<RoomView>,
    /// While hosting: what a friend types to join.
    pub invite: Option<RoomInvite>,
    /// Why the room went away, or that the host can't be reached right now; '' when all is well.
    pub notice: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RoomRole {
    None,
    Host,
    Guest,
}

/// One member's view of the room. Times are in this computer's clock (a guest's server shifts the host's).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomView {
    /// The host's course (an id on the host's computer).
    pub course_id: Id,
    pub course_title: String,
    /// This member's id.
    pub me: Id,
    /// The host first, then in joining order.
    pub members: Vec<RoomMember>,
    pub timer: RoomTimer,
    /// The last 50 messages, oldest first.
    pub chat: Vec<RoomMessage>,
    pub duel: Option<DuelView>,
    /// The host ended the room, or it closed after two hours without anything happening.
    pub ended: bool,
    /// When this view was made.
    #[specta(type = Num)]
    pub at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomMember {
    pub id: Id,
    /// From the account or the profile made on that computer, else "Friend".
    pub name: String,
    /// A photo URL anyone can load (the online account's); '' for initials.
    pub picture: String,
    pub host: bool,
    /// Connected right now.
    pub online: bool,
    /// Cards reviewed so far in this sitting, of `total`.
    pub done: u32,
    pub total: u32,
    /// The course they're reviewing on their own computer; '' before they start.
    pub course: String,
}

/// The shared timer, kept by the host. Time left now: `left_ms`, less the time since `running_since` while running.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomTimer {
    pub minutes: u16,
    /// Left when it last started or paused.
    #[specta(type = Num)]
    pub left_ms: Ms,
    /// Running since then; `None` while paused (or before it first starts, when a friend joins).
    #[specta(type = Option<Num>)]
    pub running_since: Option<Ms>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomMessage {
    pub id: Id,
    /// The member who said it.
    pub from: Id,
    pub name: String,
    pub text: String,
    #[specta(type = Num)]
    pub at: Ms,
}

/// The same multiple-choice questions for everyone, graded on the host by choice index. Nobody sees an answer, or
/// anyone else's picks, until everyone has finished.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuelView {
    /// 1 for the first duel in the room, one more each rematch.
    pub round: u32,
    /// "Pointers" (the quiz), or "Five from Ann's cards".
    pub title: String,
    pub questions: Vec<DuelQuestion>,
    /// Everyone playing, the host first.
    pub players: Vec<DuelPlayer>,
    pub finished: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuelQuestion {
    pub kind: QuestionKind,
    /// Markdown + KaTeX.
    pub prompt: String,
    pub choices: Vec<String>,
    /// The right choice, once everyone has finished.
    pub answer: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuelPlayer {
    pub member: Id,
    pub name: String,
    pub answered: u8,
    /// Per question: this member's own picks as they go; everyone's once the duel is finished, else empty.
    pub picks: Vec<Option<u16>>,
    /// Per question, once finished: right or not.
    pub marks: Vec<bool>,
    /// Once finished: how many right.
    pub score: Option<u8>,
}

/// An address of this computer a room can listen on (`GET /api/together/addresses`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomAddress {
    pub ip: String,
    pub kind: AddressKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AddressKind {
    /// 100.64.0.0/10: reachable from the same tailnet anywhere, and encrypted on the way.
    Tailscale,
    /// A private network address: the same Wi-Fi.
    Lan,
    /// This computer only (testing).
    Loopback,
    Other,
}

/// What a friend types into Join a friend: one of the links, or the address and the code.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomInvite {
    /// The room's secret, 8 letters and digits; every request to the room carries it.
    pub code: String,
    pub port: u16,
    pub links: Vec<RoomLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomLink {
    pub kind: AddressKind,
    /// `ip:port`.
    pub addr: String,
    /// `cram-room://ip:port/CODE`.
    pub url: String,
}

/// `POST /api/together/host`: open a room on these of this computer's addresses (`GET /api/together/addresses`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostRoom {
    pub course_id: Id,
    pub addresses: Vec<String>,
}

/// `POST /api/together/join`: a `cram-room://ip:port/CODE` link, or `ip:port` and the code separated by a space.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JoinRoom {
    pub invite: String,
}

/// `POST /api/together/progress`: how far this member is in the review they're doing.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomProgress {
    pub done: u32,
    pub total: u32,
    pub course: String,
}

/// `POST /api/together/chat`: at most 280 characters.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomSay {
    pub text: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TimerAction {
    Start,
    Pause,
    /// From the top: `minutes` when given, else the same length.
    Restart,
}

/// `POST /api/together/timer` (the host).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomTimerChange {
    pub action: TimerAction,
    #[serde(default)]
    #[specta(optional)]
    pub minutes: Option<u16>,
}

/// `POST /api/together/duel` (the host): five multiple-choice questions from one of the course's quizzes, or with no
/// quiz, five of the host's cards turned into four-choice questions.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartDuel {
    pub course_id: Id,
    pub quiz_id: Option<Id>,
}

/// `POST /api/together/duel/answer`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuelAnswer {
    pub round: u32,
    pub index: u8,
    pub choice: u16,
}

macro_rules! register {
    ($($t:ty),* $(,)?) => {
        specta::Types::default()$(.register::<$t>())*
    };
}

/// Writes `bindings.ts` for the web UI. Called by `cargo run -p xtask -- bindings`.
pub fn write_bindings(path: impl AsRef<std::path::Path>) -> Result<(), specta_typescript::Error> {
    let types = register!(
        Course,
        CourseSettings,
        Gating,
        Source,
        SourceKind,
        Unit,
        SourceRef,
        Pos,
        Prereq,
        UnitStatus,
        UnitState,
        CourseGraph,
        Card,
        CardKind,
        Origin,
        Memory,
        Phase,
        Rating,
        Confidence,
        ReviewLog,
        ReviewItem,
        ReviewReason,
        NextDue,
        ReviewQueue,
        ReviewQuery,
        GradeInput,
        GradeResult,
        CheckRequest,
        CheckResult,
        Verdict,
        QuizKind,
        QuestionKind,
        Difficulty,
        FeedbackTiming,
        QuizConfig,
        Question,
        PlannedQuestion,
        QuizStatus,
        Quiz,
        ProgressLine,
        ProgressKind,
        Answer,
        AnswerPass,
        GradedBy,
        AnswerInput,
        AnswerReflection,
        Plan,
        PlanDay,
        PlanItem,
        PlanItemKind,
        PlanFit,
        DayOverride,
        Insights,
        ForecastPoint,
        CalibrationBin,
        Mistake,
        WeakObjective,
        ActivityPoint,
        ChatRole,
        ChatStatus,
        Chat,
        ChatMessage,
        ChatImage,
        Author,
        ToolNote,
        Widget,
        WidgetKind,
        WidgetReply,
        StuckRung,
        LessonStep,
        WorkedStep,
        LessonChoice,
        LessonResponse,
        LessonOutline,
        OutlineStep,
        FigureExpr,
        FigureKind,
        FigureColor,
        Figure,
        FigureItem,
        FigureShape,
        FigureMark,
        FigureEnds,
        FigureInterval,
        FigureSlider,
        NewChat,
        BranchChat,
        SendMessage,
        Event,
        NewCourse,
        NewQuickCram,
        QuickCram,
        CoursePatch,
        UnitInput,
        UnitPatch,
        CardInput,
        CardPatch,
        ChatPatch,
        BuildRequest,
        Videos,
        Effort,
        QuestionTypes,
        NewLink,
        CheckedLink,
        HearRequest,
        CardRewriteRequest,
        CardDraft,
        Heard,
        TtsRequest,
        Transcript,
        Transcriber,
        TranscriberState,
        ApiError,
        AgentInfo,
        BuildInfo,
        ShareOptions,
        CourseOrigin,
        ShareInfo,
        ImportPreview,
        ImportFromUrl,
        UpdateCheck,
        MergeReport,
        PublishResult,
        Familiarity,
        PriorSource,
        Prior,
        PrimingStatus,
        PrimingMode,
        PrimingSessionStatus,
        PrimingTier,
        PrimingQuestion,
        UnitBelief,
        PrimingSession,
        StartPriming,
        PrimingAnswer,
        PrimingFeedback,
        PrimingNext,
        StrugglingWith,
        SelfRating,
        ConfidentMiss,
        PrimingResult,
        PriorPatch,
        PlanMode,
        Depth,
        UnitCoverage,
        CramSession,
        CramBlock,
        CramBlockStatus,
        StartCram,
        CramSheet,
        SheetSection,
        NotesForm,
        NoteStatus,
        UnitNote,
        WriteNotes,
        UnitFlag,
        UnitFlagPatch,
        UnitStruggling,
        SourcePatch,
        SchedulerInfo,
        Visibility,
        Me,
        Account,
        LocalProfile,
        DialId,
        Dials,
        DialPole,
        DialDef,
        LearningTypeDef,
        LearningCatalog,
        MoveSource,
        TypeShare,
        Promise,
        DialMove,
        LearningProfile,
        DialGroup,
        LearningPatch,
        TuneQuestion,
        TuneChoice,
        TuneAnswer,
        TuneResult,
        ProfileOffer,
        AuthStart,
        SignInState,
        SignInStatus,
        MePatch,
        Person,
        ProfileCourse,
        Profile,
        FriendRequest,
        OutgoingRequest,
        OpenInvite,
        Friends,
        AddFriend,
        Invite,
        RedeemInvite,
        BlockPerson,
        InboxItem,
        SendCourse,
        SentCourse,
        PreviewLink,
        ImportChoice,
        TogetherState,
        RoomRole,
        RoomView,
        RoomMember,
        RoomTimer,
        RoomMessage,
        DuelView,
        DuelQuestion,
        DuelPlayer,
        RoomAddress,
        AddressKind,
        RoomInvite,
        RoomLink,
        HostRoom,
        JoinRoom,
        RoomProgress,
        RoomSay,
        TimerAction,
        RoomTimerChange,
        StartDuel,
        DuelAnswer,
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

/// "I'm struggling with this" on a whole unit (its panel), or taking it back. Marked, the plan teaches it earlier and
/// the tutor starts there; taken back, the mark also comes off every Find what you know question of the unit.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitStruggling {
    pub struggling: bool,
}

/// The learner's own marks on a source (`PATCH /sources/:id`): flag it as a priority, or comment on it. A field left
/// out stays as it was; an empty or blank note clears it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourcePatch {
    #[specta(optional)]
    pub priority: Option<bool>,
    #[specta(optional)]
    pub note: Option<String>,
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
    /// Mcq or TrueFalse, plus Numeric when the course asks mixed question types: graded instantly, no agent
    /// mid-session.
    pub kind: QuestionKind,
    pub prompt: String,
    pub choices: Vec<String>,
    /// Its unit is marked "I'm struggling with this" (on this question or another of the unit's).
    #[serde(default)]
    pub struggling: bool,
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
    /// The answer just given, shown graded until the learner goes on (`PrimingNext`), which makes it count. While it
    /// is here no other question can be answered.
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

/// An answer to the current question, with how sure the learner was before seeing whether it was right.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingAnswer {
    pub question_id: Id,
    pub response: String,
    /// How sure, 1–10, set before the reveal: 1–4 counts as a guess, 5–7 unsure, 8–10 sure
    /// (`cram_core::priming::confidence`). Ignored with `dont_know` or `not_sure`, which have none.
    #[serde(default)]
    #[specta(optional)]
    pub sure: Option<u8>,
    /// "I haven't learned this yet".
    pub dont_know: bool,
    /// "Not sure": seen it but can't answer it (the unit leans Partial). Never with `dont_know`.
    #[serde(default)]
    pub not_sure: bool,
    pub elapsed_ms: u32,
}

/// An answer graded and shown back: right or wrong, the answer and why. It counts once the learner goes on.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingFeedback {
    /// The question answered (it may no longer be `current`: a question can go stale while its feedback shows).
    pub question: PrimingQuestion,
    /// As sent: the choice index for mcq/true-false, else the number typed; '' for "I haven't learned this yet" and
    /// "Not sure".
    pub response: String,
    /// The 1–10 they set before the reveal; `None` after "I haven't learned this yet" or "Not sure".
    #[serde(default)]
    pub sure: Option<u8>,
    pub correct: bool,
    pub dont_know: bool,
    #[serde(default)]
    pub not_sure: bool,
    /// The answer key, like `response`: the choice index for mcq/true-false, else the number.
    pub answer: String,
    /// Why, when the question has one.
    pub explanation: String,
}

/// Going on from the feedback: the answer counts, with what they knew and didn't in their words, and the next
/// question comes.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrimingNext {
    pub question_id: Id,
    /// Optional, up to 2000 characters; trimmed. The tutor reads it.
    #[serde(default)]
    pub note: String,
}

/// "I'm struggling with this" on a question, or taking it back. Nothing is wrong with the question: its unit moves
/// up the plan and the tutor starts there. Marking stores it on the question (the tutor sees where it got hard);
/// taking it back clears the whole unit's mark.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StrugglingWith {
    pub question_id: Id,
    pub struggling: bool,
}

/// Sort or correct one unit by hand (self-sort mode, or "actually, I've forgotten this" on the result).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SelfRating {
    pub unit_id: Id,
    pub level: Familiarity,
}

/// Answered sure (8–10, before the reveal) and got it wrong: shown at the end and where the tutor starts.
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfidentMiss {
    pub unit_id: Id,
    pub prompt: String,
    pub response: String,
    pub answer: String,
    pub explanation: String,
    /// What they said they knew and didn't (`PrimingNext::note`); '' when they wrote nothing.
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

// ───────────────────────────── unit notes ─────────────────────────────

/// The three ways a unit's notes are written (`docs/architecture.md` § "Unit notes"). Each is written and stored on
/// its own, so writing one never touches another.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum NotesForm {
    /// Everything the exam needs, organized: definitions, every method step by step, worked examples, formulas,
    /// common mistakes.
    Detailed,
    /// The short version.
    Summary,
    /// The detailed content with worked examples revealed a step at a time and self-check questions.
    Interactive,
}

impl NotesForm {
    pub const ALL: [NotesForm; 3] = [NotesForm::Detailed, NotesForm::Summary, NotesForm::Interactive];
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum NoteStatus {
    /// Never written.
    Missing,
    /// An agent is writing it now; `progress` says what it is doing.
    Writing,
    Ready,
    /// The last write failed (`error`); `body` keeps any notes written before.
    Failed,
}

/// One form of a unit's notes (`GET /units/:id/notes` lists all three).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitNote {
    pub unit_id: Id,
    pub form: NotesForm,
    pub status: NoteStatus,
    /// Markdown + KaTeX, with `:::example` and `:::check` blocks and citations as `[label](source:<id>?page=N)`
    /// links. The last notes written: kept while a rewrite runs and after one fails; '' when never written.
    pub body: String,
    /// Why the last write failed; '' otherwise.
    pub error: String,
    /// The writer's lines while it writes, and after it failed (until the server restarts).
    pub progress: Vec<ProgressLine>,
    /// When `body` was written.
    #[specta(type = Option<Num>)]
    pub updated_at: Option<Ms>,
}

/// "Write notes" / "Rewrite" (`POST /units/:id/notes`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WriteNotes {
    pub form: NotesForm,
}
