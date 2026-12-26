# CRAM architecture

CRAM turns a course's syllabus, textbooks and notes into a **map of units with prerequisites**, teaches each unit with
an **omp agent**, keeps it in memory with **exam-aware FSRS spaced repetition**, gates progress with **configurable
checkpoint quizzes**, and plans every day from today to the exam.

```
web/ (Svelte 5 SPA, static)  ──HTTP JSON + SSE──▶  cram-server (axum, one binary `cram`)
                                                     ├─ storage: SQLite (rusqlite) + files under the data dir
                                                     ├─ agents: omp --mode rpc child processes, host tools
                                                     └─ cram-core (pure logic)  ◀── contract (types, TS bindings)
```

- `crates/contract`: every wire type (`src/lib.rs`). TS bindings: `cargo run -p xtask -- bindings` →
  `web/src/lib/api/bindings.ts`. Never hand-edit bindings.
- `crates/cram-core`: pure functions, no IO, no clock (time is a parameter), no randomness (fuzz is hashed from ids).
- `crates/cram-server`: the `cram` binary. Storage, HTTP API, SSE, the omp driver, host tools, prompts, embedded UI.
- `web/`: SvelteKit static SPA (`adapter-static`, `ssr = false`), built into `web/build`, embedded by the server.
- `brand/`: the CRAM mark (a dithered C with the exam as a dot in its mouth) in every size: mark, coral tile,
  lockups, app icons, favicons and the animated mark. `brand/cram-mark.js` is the one drawing of it; the app's copy
  is generated into `web/src/lib/dx/cram-mark.mjs` (`<cram-mark>`, `Logo.svelte`) and the desktop icons come from it.

Data dir: `$CRAM_DATA` or `$XDG_DATA_HOME/cram` (default `~/.local/share/cram`):
`cram.db`, `courses/<courseId>/sources/<file>`, `courses/<courseId>/chats/` (omp session files), `agents.yml` (which
AI account the agents use, once one is connected in CRAM).

## cram-core API (exact signatures; server codes against these)

```rust
// crate root re-exports contract::* types it uses.
pub struct CourseView<'a> {
    pub course: &'a Course,
    pub units: &'a [Unit],
    pub prereqs: &'a [Prereq],
    pub cards: &'a [Card],
    /// Finished checkpoint/placement quizzes per unit: (unit_id, score 0–1, passed, finished_at).
    pub checkpoints: &'a [CheckpointResult],
    /// The learner's scheduler weights (fitted across courses, else the FSRS-7 defaults).
    pub weights: &'a fsrs::Weights,
}
impl CourseView<'_> {
    /// The learner's weights with the course's target retention.
    pub fn params(&self) -> fsrs::Params;
}
pub struct CheckpointResult { pub unit_id: Id, pub score: f64, pub passed: bool, pub at: Ms }

/// Local-time helper: the server passes the local UTC offset (minutes east) for "today" math.
#[derive(Clone, Copy)] pub struct Clock { pub now: Ms, pub offset_min: i32 }
impl Clock { pub fn today(&self) -> Day; pub fn day_of(&self, at: Ms) -> Day; pub fn start_of_day(&self, day: &Day) -> Ms }

pub mod fsrs {
    pub type Weights = [f64; 34];
    pub const DEFAULT_WEIGHTS: Weights;                         // fsrs-rs 7.0.0 defaults
    pub const MODEL: u8 = 7;                                   // `Memory.model` of every memory written
    pub struct Params { pub w: Weights, pub retention: f64, pub max_interval_days: f64 }
    impl Params {
        pub fn new(retention: f64) -> Self;                    // FSRS-7 default weights
        pub fn with_weights(w: Weights, retention: f64) -> Self;
        /// 1.0 for New; FSRS-7's two-trace curve (FSRS-6's single power curve for `model == 6` memories).
        pub fn recall(&self, mem: &Memory, at: Ms) -> f64;
    }
    pub fn new_memory(now: Ms) -> Memory;                      // phase New, due = now, model 7
    pub fn recall(mem: &Memory, at: Ms) -> f64;                // `Params::recall` with the default weights
    /// `exam`: when Some and in the future, intervals are capped so the card is reviewed at least once in the
    /// 36 h before the exam, and never scheduled so that recall on exam day falls below `retention`.
    pub fn review(mem: &Memory, rating: Rating, now: Ms, p: &Params, exam: Option<Ms>, fuzz_seed: u64) -> Memory;
    pub fn preview(mem: &Memory, now: Ms, p: &Params, exam: Option<Ms>, fuzz_seed: u64) -> NextDue;
    /// A never-reviewed card of a Known unit: one Good review at `now`, straight to Review.
    pub fn seed_known(mem: &Memory, now: Ms, p: &Params, exam: Option<Ms>, fuzz_seed: u64) -> Memory;
    pub fn seed(id: &str) -> u64;                              // stable hash for fuzz
}

pub mod graph {
    pub fn would_cycle(prereqs: &[Prereq], from: &str, to: &str) -> bool;
    /// Learning order: topological, ties broken by module order, then weight desc, then created_at.
    pub fn topo_order(units: &[Unit], prereqs: &[Prereq]) -> Vec<Id>;
    pub fn ancestors(prereqs: &[Prereq], id: &str) -> Vec<Id>;
    pub fn descendants(prereqs: &[Prereq], id: &str) -> Vec<Id>;
    pub fn unit_states(view: &CourseView, clock: Clock) -> Vec<UnitState>;
}

pub mod session {
    /// Builds a review session: due cards (recall ≤ target) first, ordered by lowest recall and exam weight,
    /// interleaved across units (never two cards of the same unit back to back when avoidable), then new cards
    /// from units being learned (Learning status, in topo order) up to `new_cards_per_day` minus `new_seen_today`,
    /// capped at `minutes` (15 s per review card, 30 s per new, 60 s per Explain/Problem card).
    /// `extra`: if nothing is due, fill with the lowest-recall reviewed cards (reason Extra).
    pub fn queue(view: &CourseView, q: &ReviewQuery, new_seen_today: u32, clock: Clock) -> ReviewQueue;
    /// Applies a grade: new Memory, the log row, requeue on Again (successive relearning), leech at 6 lapses.
    /// `confident_error`: confidence Sure and rating Again → the card's next due is also capped to 1 day.
    /// `weights`: the learner's scheduler weights.
    pub fn grade(card: &Card, unit_weight: u8, input: &GradeInput, course: &Course, weights: &fsrs::Weights,
        clock: Clock, log_id: Id) -> (Card, ReviewLog, GradeResult);
    /// A new card for a quiz answer the learner was sure about and got wrong: the memory after a confident error at
    /// `at` (learning steps, due within a day), so it is queued whatever the unit's status.
    pub fn seed_missed(at: Ms, params: &fsrs::Params, exam: Option<Ms>, card_id: &str) -> Memory;
    /// The memory grading the card's logs (oldest first) again in order would leave; without logs New stays New,
    /// a quiz-seeded confident miss is seeded again that way, and a priming-seeded card is seeded again at its seed
    /// time.
    pub fn rebuild(card: &Card, logs: &[&ReviewLog], params: &fsrs::Params, exam: Option<Ms>, now: Ms) -> Memory;
    pub fn new_seen_on(logs: &[ReviewLog], cards: &[Card], day: &Day, clock: Clock) -> u32;
}

pub mod quiz {
    /// Auto-gradable kinds (Mcq, MultiSelect, TrueFalse, Numeric, Cloze, Short when normalized text matches)
    /// → Some(score 0–1). Explain/Problem and non-matching Short → None (agent grades).
    pub fn auto_grade(q: &Question, response: &str) -> Option<f64>;
    /// Mean of scores (Pending answers excluded until graded); passed = score ≥ pass_mark when all graded.
    pub fn finalize(quiz: &Quiz) -> (Option<f64>, Option<bool>);
    /// How many questions per unit: proportional to unit weight, boosted for low mastery/weak objectives under
    /// Adaptive, plus prerequisites when `include_prereqs` (≈25% of the count). Sums to `config.count`.
    pub fn allocate(view: &CourseView, config: &QuizConfig, clock: Clock) -> Vec<(Id, u8)>;
    /// The units a quiz asks about: the scope (whole course when empty) and, apart, its prerequisites.
    pub fn scope(view: &CourseView, config: &QuizConfig) -> (Vec<Id>, Vec<Id>);
    /// Most points per unit in an Auto plan: 2 × objectives (+1 at exam weight 3) in scope, 1 per prerequisite.
    pub fn plan_limits(view: &CourseView, scope: &[Id], prereqs: &[Id]) -> HashMap<Id, usize>;
    /// An Auto quiz's plan as the writer sent it: 1..=ceiling points, units of `limits` and within each unit's
    /// limit, allowed kinds, no two testing the same thing.
    pub fn validate_plan(points: Vec<PlannedQuestion>, limits: &HashMap<Id, usize>, kinds: &[QuestionKind], ceiling: u8)
        -> Result<Vec<PlannedQuestion>, String>;
    /// Practice and mock exams default to Auto (`auto_count`, `count` = the kind's most as the ceiling).
    pub fn default_config(kind: QuizKind, unit_ids: Vec<Id>, course: &Course) -> QuizConfig;
    /// The comment the learner adds on an answer's feedback (trimmed, up to 2000 characters). How sure they were
    /// is set with the answer, before the reveal, and never changes after it.
    pub fn reflect<'a>(answers: &'a mut [Answer], question_id: &str, note: &str) -> Result<&'a Answer, &'static str>;
    /// The newest finished quiz, of any kind, with a question on the unit.
    pub fn latest<'a>(quizzes: &'a [Quiz], unit_id: &str) -> Option<&'a Quiz>;
    /// The unit's questions in a finished quiz, in teaching order: Focus FixFirst (sure, not right), Teach (missed,
    /// not sure), Reinforce (right on a guess or unsure), Skip (right and sure); a comment that asks something
    /// leads its group. Each with prompt, objective, response and correct answer as text, outcome, confidence,
    /// sure (1–10), note, asks, grader feedback.
    pub fn results(quiz: &Quiz, unit_id: &str) -> Vec<QuestionResult>;
    /// Sure and not fully right, once graded. On settling, each becomes a card (`card_input`, `seed_missed`).
    pub fn sure_misses(quiz: &Quiz) -> Vec<&Question>;
    pub fn card_input(q: &Question) -> CardInput;
}

pub mod plan {
    /// Adaptive day-by-day plan from today to the exam (exam day included, marked), or a rolling 14 days without one.
    /// See "Planner" below.
    pub fn build(view: &CourseView, logs: &[ReviewLog], clock: Clock) -> Plan;
}

pub mod insights {
    pub fn build(view: &CourseView, logs: &[ReviewLog], quizzes: &[Quiz], clock: Clock) -> Insights;
}

pub mod readiness {
    /// Exam-weighted mean proficiency over every unit on the exam (not started = 0); the formula is in the module docs.
    pub fn build(view: &CourseView, quizzes: &[Quiz], checks: &[TutorCheck], clock: Clock) -> Readiness;
}

pub mod learning {
    /// The eight study recipes, the four chat styles and the eight comfort settings.
    pub fn catalog() -> LearningCatalog;
    pub fn fresh(recipe: RecipeId, at: Ms) -> LearningProfile;
    /// A stored profile: parts it doesn't have read as a fresh profile's (tweaks as its recipe's).
    pub fn read_profile(json: &str) -> serde_json::Result<LearningProfile>;
    /// A patch, all or nothing: a new recipe brings its tweaks; at most 8 rules of at most 120 characters.
    pub fn apply(p: &mut LearningProfile, patch: LearningPatch, at: Ms) -> Result<(), String>;
    /// The one recipe switch to suggest from what CRAM saw, never one kept in the last two weeks.
    pub fn suggest(p: &LearningProfile, s: &Signals, now: Ms) -> Option<RecipeSuggestion>;
    /// Switch to the suggestion's recipe, or Keep (silent for two weeks).
    pub fn answer(p: &mut LearningProfile, kind: SuggestionKind, switch: bool, now: Ms);
    /// The `{{learner}}` prompt section: recipe, tweaks, rules, Simpler English; for a chat its style and strictness.
    pub fn learner_block(l: &Learner) -> String;
}

pub mod plan {
    /// The plan as the recipe has it: each unit's steps, review always kept (see "How you learn").
    pub fn follow_recipe(p: &mut Plan, view: &CourseView, recipe: RecipeId, tweaks: Tweaks, quizzes: &[QuizDone], clock: Clock);
    /// A "Shaky parts" step per unit with parts of its notes marked Shaky (docs/notes.md § "Studying the notes").
    pub fn bring_back(p: &mut Plan, view: &CourseView, shaky: &[ShakyUnit], clock: Clock);
}
```

### Unit status rules
- `mastered_at` set or `tested_out` → Mastered, unless the unit has reviewed cards whose mean recall < target − 0.1 → Fading.
- Else prior Known (Find what you know, or by hand) → Known, unless the course's pretest is off: nothing left to learn,
  Prove it still to confirm it.
- Else any prerequisite not Mastered/Fading/Known → Locked under Strict gating; under Soft it is Ready with `blocked_by` filled.
- Else `started_at` set or any card reviewed → Learning; else Ready.
- `mastery` = 0.6 × best checkpoint score (0 if none) + 0.4 × mean recall of reviewed cards (0 if none); Mastered with
  no cards = checkpoint score.
- Cards seeded by priming are not reviews: in a unit Known and not yet proven, a card still at its seeded single Good
  review counts toward no recall (or mastery) until it is reviewed again.

### FSRS
FSRS-7 (34 weights), ported to `f64` from the open-spaced-repetition reference, the `fsrs` crate 7.0.0
(<https://open-spaced-repetition.github.io/ts-fsrs/guide/model/fsrs-7>). Memory is a slow and a fast stability trace
plus difficulty; the forgetting curve mixes a power curve per trace with weights that depend on the state; elapsed time
is fractional days, so same-day reviews use the same formulas as long gaps; the interval for the target retention is
solved numerically on that curve; Again caps the fast trace at 0.8× the slow one; difficulty reverts 1% towards
`D0(Easy)` per review. `fsrs::tests::matches_fsrs_rs_7_reference_sequence` replays twelve grades (same-day ones
included) against values generated with `fsrs = "=7.0.0"`: recall, S, D, fast S and the 0.9 and 0.85 intervals agree
within 1e-4.

Learning steps: 1 min, 10 min; relearning: 10 min; graduating intervals are whole days (at least 1). Fuzz on intervals
≥ 2.5 days, deterministic from `fuzz_seed`. Exam cap as documented on `review`.

**Weights are the learner's**, one set for every course (`app_settings`, migration 007). Until they are fitted, the
published defaults. Fitting (cram-server `scheduler`, the `fsrs` crate's optimizer with its recency weighting and
FSRS-7 scheduling penalties) pools every course's review logs, one training item per review after a card's first.
It fits on all but the latest 20% of items and compares log loss on those with the defaults'; only if the fit predicts
them better is it refitted on everything and adopted, and every card's memory rebuilt from its logs
(`session::rebuild`). It runs from Settings › Memory (`POST /scheduler/fit`) once there are 1000 reviews, and on
its own after every 400 new reviews past that.

**FSRS-6 memories** (`Memory.model` 6, read from rows saved before FSRS-7) keep FSRS-6's power curve in `recall`.
At startup every such card is rebuilt by replaying its review logs (one transaction per course, idempotent); without
logs, New cards stay New and priming-seeded Known cards are seeded again at their seed time. Review logs are never
modified.

### Planner
There is no time budget: the plan counts units, not minutes, and is computed from what is done every time it is asked
for, so it adapts by itself.
1. Days: today … exam day (marked, nothing planned), or a rolling 14 days without an exam date.
2. Fixed slots: a **Mock** exam (`mock_exam_days_before` days out), the day before the exam **Consolidate**
   (fading/weak units, light), no new learning in the last 2 days.
3. Reviews: forecast by simulating each reviewed card's due dates under Good grades (FSRS with the exam cap), plus cards
   of units planned to be learned (their `cards_new`, or 8 per unit estimated if none yet); a "Review N cards" item a day.
4. Learn: units not Mastered in `topo_order` (touched today, then struggling, first), each one **Learn** and its
   **Checkpoint** on the same day, never split. Today gets its share of the units left this morning,
   `ceil(left / learning days left)` (without an exam a steady 2 a day); units finished today count toward it and stay
   on today, done. The rest is spread evenly over the learning days after today, larger shares first. So unfinished
   units roll forward and the days left rebalance, and finishing early pulls the next ones up; nothing is dropped.
5. `pace`: yesterday's share (from the units left yesterday morning, by `mastered_at`) against the units finished
   yesterday, plus any finished today beyond today's share: `OnTrack`, `Ahead { units }` or `Behind { units }`
   (already absorbed by step 4); `Done` when nothing is left to learn or prove, and after the exam (then the plan is
   today's due reviews only).
6. `done` for today's items: Review done when nothing is due; Learn done when the unit was started or mastered today;
   Checkpoint done when passed today (or the unit mastered today).
7. `notes`: plain sentences about the important decisions (for agents; no screen shows them).
8. After the recipe (below), a unit with parts of its notes marked Shaky gets a short **Shaky parts** step just before
   its next quiz in the plan (its checkpoint or a practice quiz on it), else first thing today; see
   [notes.md](notes.md) § "Studying the notes".

## HTTP API (`/api`, JSON; errors are `ApiError` with 4xx/5xx)

| Method & path | Body → Response |
|---|---|
| GET `/agent` | → `AgentInfo` |
| POST `/agent/key` | `AgentKey` → `AgentInfo`: an API key, told apart by how it starts (Anthropic, OpenAI, Google, OpenRouter), tried with its company, then kept by `omp auth import`; the agents are looked for again (`AgentChanged`). 400 with the reason when it isn't a key or the company refuses it, 503 when the company can't be reached; nothing is kept then |
| POST `/agent/sign-in` | `AgentSignIn` (ChatGPT; Anthropic doesn't let other apps offer Claude's) → 204: on Windows opens `omp login` in a window of its own, and looks for the agents again when it closes (`AgentChanged`); elsewhere 503 with the command to run |
| POST `/agent/signed-in` | `AgentSignIn` → `AgentInfo`: that sign-in was done in a terminal |
| GET `/courses` | → `Course[]` |
| POST `/courses` | `NewCourse` → `Course` |
| PATCH `/courses/:id` | `CoursePatch` → `Course` (going Only me takes the course off the profile first and fails with the reason, changing nothing, when that can't be done; switching Question types to Multiple choice rewrites unfinished quizzes' typed questions in the background, keeping each original when a rewrite fails) |
| DELETE `/courses/:id` | → 204 (a listed course comes off the profile first, failing closed the same way) |
| POST `/quick` | multipart: `quick` (`NewQuickCram` JSON: topic, links), `file` (repeatable) → `QuickCram` (course, unit, Tutor chat). Every link is checked first; if anything fails nothing is left behind. Without an agent the chat waits and the topic stays in the unit's summary |
| GET `/courses/:id/graph` | → `CourseGraph` (with `readiness`: the Home pane's Ready meter and Exam prep's road, a band per unit; `mapBuiltAt`: when a Builder turn last ended well, null until one has here) |
| POST `/courses/:id/sources` | multipart: `file` (repeatable), `kind` (SourceKind, optional; guessed from name) → `Source[]` |
| POST `/courses/:id/links` | `NewLink` → `Source` (kind Link; refused unless a public `http(s)` address, see "Links" below) |
| GET `/sources/:id/file` | → the file bytes (inline), or a redirect to a link's address (checked again) |
| GET `/sources/:id/thumb` | → a PNG of a PDF's first page, 200 px on its long side, for Sources: rendered once with poppler's `pdftoppm` (two at a time), kept as `<course>/thumbs/<sourceId>.png` until the source is removed, cached by the browser for good. 404 for anything else or a PDF that won't render |
| DELETE `/sources/:id` | → 204 |
| PATCH `/sources/:id` | `SourcePatch` `{priority?, note?, kind?}` → `Source` (the learner flags it as a priority, comments on it or changes its kind; all reach every agent's source list, and the marks stay local: never shared. 400 for a file made a link or a link made a file) |
| POST `/sources/:id/accept` | → `Source` (lets agents open a link that came in an imported course) |
| POST `/links/check` | `NewLink` → `CheckedLink` (url, host): the one link check, before a course exists (New course and Quick cram say what's wrong as a link is added); 400 with the reason |
| POST `/hear` | `HearRequest` → `Heard` (course, subject, exam day and time, topics, worries, material hints) from the hearer worker; 503 when omp is off or can't hear it, and New course goes on without |
| POST `/tts` | `TtsRequest` → `audio/wav`: the Cat tutor's words in Piper's voice (`tts.rs`: `PIPER_BIN` or `piper` on PATH, voice `CRAM_VOICE` or the first `.onnx` in `<data>/voices/`; at most 2000 characters; recent clips cached in memory); 503 without Piper or a voice, and the stage falls back to the browser's voice |
| GET `/transcribe` | `Transcriber`: whether voice (New course, the chat composer's mic) can be heard on this computer (`transcribe.rs`): `ready`, `missing` (whisper.cpp or ffmpeg isn't installed, or `CRAM_WHISPER_MODEL` names nothing; `message` says how to fix it), `noModel`, `downloading` (`done` of `total` bytes) or `failed`; never starts a download |
| POST `/transcribe/model` | Starts fetching the speech model once (`CRAM_WHISPER_MODEL` as a name, else `ggml-base.en.bin`, from whisper.cpp's Hugging Face repo into `<data>/models/` via a `.part` file, kept only when it starts with ggml's magic) → `Transcriber` |
| POST `/transcribe` | The audio itself as the body (webm/ogg/mp4, at most 16 MB) → `Transcript`: ffmpeg makes 16 kHz mono WAV, `whisper-cli -nt -np` hears it (`WHISPER_BIN` or `whisper-cli` on PATH, `FFMPEG_BIN` or `ffmpeg`; two at once; timeouts), non-speech marks dropped; under a third of a second is `""`. 503 with an install hint without the tools, or while the model is fetched (which this starts); 400 for empty or unreadable audio. The web sends the take so far every ~3 s while the learner talks, then the whole take at a pause, where the browser has no `SpeechRecognition` (Firefox, the desktop app) |
| POST `/courses/:id/build` | `BuildRequest` (instructions, videos, card kinds, effort) → `Chat` (a Builder chat that reads all sources and builds the map) |
| POST `/courses/:id/units` | `UnitInput` → `Unit` |
| PATCH `/units/:id` | `UnitPatch` → `Unit` |
| DELETE `/units/:id` | → 204 (its cards, prereqs and chat attachments go too) |
| POST `/units/:id/start` | → `Unit` (sets `started_at` if unset) |
| GET `/units/:id/notes` | → `UnitNotes`: status (missing / writing / ready / failed with `error`), the Detailed and Summary notes, the checker's report, the writer's progress lines. See [notes.md](notes.md) |
| POST `/units/:id/notes` | Generate notes / Rewrite → `UnitNotes` (Writing; `NotesChanged` when done, `NotesProgress` lines meanwhile). 409 while that unit's notes are being written, 503 without omp |
| POST `/units/:id/notes/explain` | `ExplainInput` (an explain-it-back block's prompt and key points, the answer) → `ExplainResult` (each key point covered or not, one line of feedback), from a grader at low effort. 400 for an empty answer, 503 without omp |
| GET `/sources/:id/pages/:n` | → `SourcePage`: PDF page `n`'s text from the page map's cache, its printed label and the book's page count (page peek). 400 for a source that isn't a PDF, 404 past the last page |
| GET `/units/:id/notes/study` | → `NotesStudy`: the Got it / Shaky marks on parts the Detailed notes have now, the highlights and the words crossed out (see [notes.md](notes.md) § "Studying the notes") |
| POST `/units/:id/notes/marks` | `MarkPart` `{part, mark: got \| shaky \| null}` → `NotesStudy` (400 for a part the notes don't have; `PlanChanged`) |
| POST `/units/:id/notes/highlights`, DELETE `/units/:id/notes/highlights/:hid` | `NewHighlight` `{quote, before, after, crossedOut?}` → `NotesHighlight` / → `NotesStudy` (404 for no such highlight) |
| GET `/units/:id/path` | → `UnitPath`: the latest checkpoint or practice quiz on just the unit (not a Fix) and the latest Fix since, for the four-step path |
| GET/POST/PATCH/DELETE `/courses/:id/voice` | The course's textbook voice card (`CourseVoice`): turn it on from a PDF book or rewrite it (`VoiceStart`; Writing, then `VoiceChanged`), edit it or its Tutor / Notes / Quizzes switches (`VoicePatch`), turn it off. See [voice.md](voice.md) |
| POST `/prereqs` | `Prereq` → 204; 409 `ApiError` "That would make a loop" on cycle |
| DELETE `/prereqs` | `Prereq` → 204 |
| GET `/courses/:id/cards?unit=` | → `Card[]` |
| POST `/cards` | `CardInput` → `Card` |
| PATCH `/cards/:id` | `CardPatch` → `Card` |
| POST `/cards/:id/rewrite` | `CardRewriteRequest{ask}` → `CardDraft` (kind, front, back, explanation, hint) from the card writer, **not saved** ("Use the new one" is the PATCH above); 400 for an empty or overlong ask, 503 when omp is off or can't rewrite it |
| DELETE `/cards/:id` | → 204 |
| POST `/review/queue` | `ReviewQuery` → `ReviewQueue` |
| POST `/review/grade` | `GradeInput` → `GradeResult` (may start an automatic scheduler fit in the background) |
| GET `/scheduler` | → `SchedulerInfo` (the app-wide FSRS-7 scheduler: defaults or fitted, reviews so far and needed) |
| POST `/scheduler/fit` | → `SchedulerInfo` once the fit (and any rebuild) is done; 409 below 1000 reviews or while a fit runs |
| POST `/review/check` | `CheckRequest` → `CheckResult` (agent judges a typed answer; ≤ ~10 s) |
| GET `/courses/:id/quizzes` | → `Quiz[]` (newest first) |
| POST `/courses/:id/quizzes` | `QuizConfig` → `Quiz` (status Writing; an agent writes questions of the kinds the course's Question types allow; with `autoCount` it first plans them with `plan_questions`: the accepted plan is stored in `Quiz.plan` and `config.count` becomes its length, `QuizChanged` then; `QuizChanged` when Ready/Failed) |
| GET `/quizzes/:id` | → `Quiz` |
| GET `/quizzes/:id/progress` | → `ProgressLine[]`: the writer's last 50 lines while the quiz is written (and after it failed, until the server restarts); each new one also arrives as `QuizProgress` |
| POST `/quizzes/:id/stop` | → `Quiz`: stops the writer (its omp is killed) and the quiz fails as stopped, keeping its progress log; a quiz Writing with no writer (the server restarted under it) fails the same way; one no longer Writing comes back unchanged. Deleting a quiz being written stops its writer too, whether it is deleted by hand, with its course, or replaced by a renewed Prove it quiz |
| POST `/quizzes/:id/start` | → `Quiz` (InProgress, started_at) |
| POST `/quizzes/:id/answer` | `AnswerInput` → `Answer` (`sure` 1–10 set before the reveal, required when the quiz asks how sure, except with `pass` "Not sure" / "I don't know", which store an empty response, score 0 and the marker; auto-graded now, or Pending and graded by an agent in the background (also any `typed` answer to a choice question: Typed answers); with feedback after each question the first answer stands, with feedback at the end it can change until Finish) |
| POST `/quizzes/:id/reflect` | `AnswerReflection` → `Answer` (the optional comment on an answer's feedback) |
| POST `/quizzes/:id/finish` | → `Quiz` (Grading until every answer is graded, then Done; a passed Checkpoint sets the unit's `mastered_at`, a Placement decides each unit on its own questions: `tested_out`, or to learn again; sure misses become tutor-made cards with their choices) |
| DELETE `/quizzes/:id` | → 204 (its answers go with it, so they stop counting toward readiness; levels and mastered units stay; one being written stops) |
| GET `/courses/:id/levels`, GET `/units/:id/level` | → `UnitLevel[]` / `UnitLevel`: each unit's level 0–5 and what its next step needs (see [levels.md](levels.md)) |
| POST `/units/:id/level` | `LevelMove` (`up` = Move up anyway, `stay` = Stay here, `release`) → `UnitLevel` |
| POST `/units/:id/level/fix` | → `Quiz`: Ready, made of the unit's ready twins (409 when none is ready) |
| POST `/units/:id/level/quiz` | → `Quiz`: "Quiz me", five questions written at the unit's next step |
| GET `/quizzes/:id/made` | → `MadeQuestion[]`: which questions CRAM made (twin or New one like this), at which step and which way |
| POST `/quizzes/:id/questions/:qid/like`, POST `/widgets/:id/like` | `LikeThis {way: same \| harder \| combo \| exam}` → `Question` / `ChatMessage`: New one like this, answered once it is taken from the spares or made and checked, then put after the question (quiz, progress as `QuizProgress`) or asked as a new card (chat) |
| POST `/quizzes/:id/questions/:qid/flag`, POST `/widgets/:id/flag`, POST `/priming/:id/questions/:qid/flag` | `QuestionFlag` (`flagged`) → `Quiz` / `ChatMessage` / `PrimingSession`: Flag: wrong or unclear, or Unflag (see "Flagged questions" below) |
| GET `/courses/:id/plan` | → `Plan` |
| GET `/courses/:id/insights` | → `Insights` |
| PUT `/units/:id/struggling` | `UnitStruggling` → `Unit` ("I'm struggling with this" in the unit page's More menu; see [priming.md](priming.md) "Struggling") |
| `/courses/:id/priming`, `/priming/:id/…`, PATCH `/units/:id/prior` | Find what you know: see [priming.md](priming.md) |
| GET `/courses/:id/sheet`, POST `/courses/:id/sheet` | → `CramSheet`: the cram sheet (one section per unit, highest exam weight first, with the learner's confident misses; written by `sheet_writer` agents, assembled from card backs until then), and rewriting it (`SheetChanged` when it lands) |
| GET `/courses/:id/chats` | → `Chat[]` |
| GET `/courses/:id/lessons` | → `LessonProgress[]` (each chat's latest lesson plan: its step and length; chats with no plan are left out) |
| POST `/chats` | multipart, like a message: `chat` (`NewChat`) and up to six `image` files of the first message, which may be pictures alone → `Chat` (a Tutor with no `unitIds` teaches any topic: titled "Learning <first message>", or "Tutor" until it attaches a unit; with an `excerpt`, a passage of the notes, it goes to the agent with the first message, which names the chat) |
| PATCH `/chats/:id` | `ChatPatch` `{title?, unitIds?, effort?, style?, strictness?, clearTeaching?, role?}` → `Chat` (`style`: `teach` / `socratic` / `drill` / `answer` for this chat; `strictness` 0–100 over the profile's; `clearTeaching` follows the profile again; an effort or teaching change closes an idle process so the next turn resumes with it; `role` only while the chat has no messages and no agent at it, else 409; a chat still named for its role and units is renamed for the new ones) |
| DELETE `/chats/:id` | → 204 (every branch under it goes too: agents stopped, session files and their messages' pictures removed; open cram blocks forget it) |
| GET `/chats/:id/messages` | → `ChatMessage[]` (a learner message lists its `images`) |
| POST `/chats/:id/messages` | multipart: `message` (`SendMessage` JSON) + up to six `image` files → 202 (stream follows as events; while Working it is queued as a follow-up). Pictures are known by their bytes (PNG, JPEG, WebP, GIF; 10 MB each, 24 MB together), kept without metadata in `courses/<id>/chat-images/<message id>-<n>.<ext>` and sent to omp as the prompt's `images` (`ImageContent`: base64 `data` + `mimeType`); a model whose `input` lacks `image` gets a quiet line saying so. Text may be empty when there is a picture. The browser scales pictures to 2000 px and re-encodes them first (`web/src/lib/pictures.ts`) |
| GET `/chats/:id/images/:name` | → the picture (only a name one of this chat's messages lists) |
| POST `/chats/:id/stop` | → 204 |
| POST `/chats/:id/tell` | → 204 ("Just tell me", Tutor or Guide: posts those words as the learner's and, for that turn only, CRAM tells the tutor to explain directly with `teach_step`, then ask one check question; an open question or lesson step is answered with it) |
| POST `/chats/:id/branch` | `BranchChat` → `Chat` (new chat, parent = this; omp session forked at that message, or seeded with the transcript while the parent waits on the learner; with an empty message it waits for the learner's question) |
| POST `/chats/:id/quiz/:quiz` | → 204 ("Learn with the tutor" after a quiz: CRAM tells the unit's open Tutor chat in its own voice, never as the learner) |
| POST `/widgets/:id/reply` | `WidgetReply` → 204 (answers an agent's `ask_learner`; a choice question is graded on the card at once with the key stored with the question, so it still grades after a restart; `stuck` instead of an answer climbs the stuck ladder) |
| POST `/lessons/:id/reply` | `LessonResponse` → 204 (a control under a `teach_step` lesson card; 409 once answered) |
| GET `/together` | → `TogetherState` (role none/host/guest, the room as this member sees it, the invite while hosting, a notice); each change also arrives whole as `TogetherChanged`. See "Together" below |
| GET `/together/addresses` | → `RoomAddress[]`: this computer's addresses a friend could reach, Tailscale (100.64.0.0/10) first, then the local network |
| POST `/together/host` | `HostRoom { courseId, addresses }` → `TogetherState` (opens the room listener on those addresses; 409 while in a room or when the port is taken) |
| POST `/together/join` | `JoinRoom { invite }` (`cram-room://ip:port/CODE`, or address and code) → `TogetherState`; the host's refusal comes back in its words (401 wrong code, 409 full, 429 too many tries, 410 ended, 502 unreachable) |
| POST `/together/leave` | → `TogetherState` (the host ends the room for everyone; a guest leaves) |
| POST `/together/progress` | `RoomProgress { done, total, course }` → 204 (this member's own review, counted on their computer) |
| POST `/together/chat` | `RoomSay { text }` → 204 (at most 280 characters; the room keeps the last 50) |
| POST `/together/timer` | `RoomTimerChange { action: start/pause/restart, minutes? }` → `TogetherState` (the host only) |
| POST `/together/duel` | `StartDuel { courseId, quizId }` → `TogetherState` (the host only: five of the quiz's multiple-choice questions, or with no quiz five of their cards as four-choice questions; 400 when there aren't five) |
| POST `/together/duel/rematch` | → `TogetherState` (the host only: five new questions from the same source) |
| POST `/together/duel/answer` | `DuelAnswer { round, index, choice }` → 204 (final once given) |
| GET `/learning/catalog` | → `LearningCatalog` (the eight recipes with their steps and tweaks, the four chat styles, the eight comfort settings, the ten tutor habits, the rules limits; the one copy, in `cram_core::learning` and `cram_core::habits`) |
| GET `/learning` | → `LearningProfile \| null` (how the learner learns, `account.learning_json`; local only, never shared; null until a recipe is picked) |
| PATCH `/learning` | `LearningPatch` `{recipe?, tweaks?, rules?, comfort?, devilsAdvocate?, habits?, strictness?}` → `LearningProfile` (all or nothing; a new recipe brings its own tweaks unless `tweaks` comes with it; at most 8 rules; `habits` is the whole list that is on; the first patch makes the profile; `LearningChanged`) |
| GET `/learning/suggestion` | → `RecipeSuggestion \| null` (the one recipe switch CRAM suggests now with its reason; see "How you learn") |
| POST `/learning/suggestion` | `SuggestionAnswer` `{kind, switch}` → `LearningProfile` (Switch: the suggested recipe with its tweaks; Keep: that suggestion is silent for two weeks; `LearningChanged`) |
| GET `/events` | SSE stream of `Event` (one JSON per `data:` line; `event: message`) |
| GET `/version` | → `BuildInfo` (`build`: a hash over every file of the embedded web build; `Cache-Control: no-store`). A tab remembers the build it booted with and asks again on focus, every minute while the event stream is up and when the stream reconnects; another build shows "CRAM was updated · Reload" at the top (`build.svelte.ts`). Never in the dev server or the demo |

Sharing routes (`/courses/:id/export`, `/courses/:id/publish`, `/courses/:id/update`, `/import/preview`,
`/import/:token` with an optional `ImportChoice { acceptLinks }`), the `.cram` bundle format (version 2 when it carries
links, in a separate `links.json`; readers accept 1 and 2 and an older CRAM says "made with a newer CRAM"), the
`cram-core::share` merge rules and the share service at `cram.songseeker.cc` (`share/`) are specified in
[sharing.md](sharing.md). So are the optional account routes (`/account…`, `/auth/start|status|signout`,
`/profile/…`, `/users/:id`, `/friends…` with invites and blocks, `/inbox…`, `/courses/:id/send`).

### Flagged questions

The ⋯ at the top right of a question (a quiz question, an answered chat question card, the Find what you know question
on screen) holds **Flag: wrong or unclear**, beside "I'm struggling with this", which stays the learner's own signal
about a unit. A flag says the question is bad (`flags.rs`, `QuestionFlag`, migration 040):

- **It doesn't count.** A quiz's flagged questions (`Quiz.flagged`) are left out of its score and pass
  (`cram_core::quiz::counts`), its level first tries, readiness, insights, the tutor's latest-quiz results and the
  cards made from sure misses. A flagged chat card (`Widget.flagged`) loses its level first try (and the twins it
  queued) and is no tutor check for readiness. In Find what you know the answer on screen is dropped before it counts.
- **It is never asked again.** A flagged quiz question can't be answered while flagged, is skipped when the quiz
  resumes, gets no twin and no "New one like this", and stays on its unit's seen list. A flagged bank question
  (`priming_questions.flagged_in`) is never asked in any session.
- **It is replaced where CRAM writes its own.** Find what you know rewrites the unit's unasked questions when the
  session still needs the unit and an agent can write, the writer shown the flagged ones as what not to write; a
  flagged twin is dropped so its miss gets a fresh one. In a quiz the question stays in place, marked, and the results
  say how many were flagged.
- **It can come off** until the quiz is finished or the session ends (a chat card's flag any time). Taking a chat
  card's flag off records its answer again.

Right and wrong answers are marked by fixed hues in every look (`--dx-right` purple, `--dx-wrong` orange, with `-ink`
text variants in `lab.css`), never derived from the accent, and always with a second cue: a right choice is solid with
a check, a wrong pick dashed with a cross.

### Accounts are optional

Every feature but friends and sending courses works without an account, offline, forever. A library with courses
opens straight to Home; the sign-in page offers itself once, on a first launch with no courses, with "Use without an
account" beside Google. Signing in is a **device sign-in**: `POST /auth/start` returns a short code and the page
`cram.songseeker.cc/link`; the learner types the code there on any device (the desktop app and a phone over the
tailnet work the same) and signs in with Google; the server, which holds a secret verifier, polls the share service
and collects the session (`GET /auth/status` for the UI, `Event::AccountChanged` when it lands). The session token
stays in `cram.db` (owner-only, 0600). Profile listings change through a background queue (`listing_queue`, retried,
reconciled on sign-in), so editing never waits on the network; going private or deleting fails closed. Details in
[sharing.md](sharing.md) "Accounts".

### Links

Web pages and videos are sources of kind `link` (`links.rs`). One check for every way a link comes in (the Sources
page, the agent's `add_link`, quick cram, imports, the redirect when opening one): `http(s)` only, at most 2048
characters, no user name or password, and a public host: never a file path, `file:`, localhost, loopback, private,
link-local, carrier-grade NAT or tailnet ranges, `.local`/`.lan`/`.internal`/`.ts.net`, or a single-word host.
`add_link` with a `unitId` adds the link to that unit's `sourceRefs`; `update_unit` merges `sourceRefs` unless
`replaceSourceRefs` is set. A link that arrives in an imported course has `accepted = false` (migration 016 closes
links imported before it too): the import preview lists links with "Let the agents open these links", the Sources
page has **Allow**, and until then agents are not given it.

Everything else serves the embedded SPA (`index.html` fallback). The server binds `127.0.0.1:7357` by default
(`cram --port`, `--listen`, `--data`, `--open`).

Only the server's own pages may use it (`guard.rs`), since any website open in a browser on this computer can send
requests to `127.0.0.1`:

- `Host` must be `127.0.0.1:<port>`, `localhost:<port>`, `[::1]:<port>`, or the `--listen` address and port when
  that is a specific address elsewhere (a Tailscale IP); anything else is 403. This stops DNS rebinding.
- Every method but GET, HEAD and OPTIONS needs an `Origin` that is one of those addresses (as `http://host:port`),
  or, with no `Origin` (or `null`), `Sec-Fetch-Site: same-origin` or `none`; anything else is 403 with an
  `ApiError`. Top-level GETs from other sites, like a share page's **Open in CRAM** link to `/import?share=`, still
  work.
- HTML responses carry `Content-Security-Policy: frame-ancestors 'none'` and `X-Frame-Options: DENY`.
- `CRAM_DEV_ORIGIN` (for example `http://127.0.0.1:5173`) adds one more trusted origin and its host, for the UI dev
  server, whose proxy forwards the browser's `Host` and `Origin` unchanged.

### Together (`together.rs`)

A study room and a quiz duel, directly between two (up to four) CRAM servers on the same Wi-Fi or tailnet; no cloud
service, since the share worker can't do realtime. The room lives in the host's memory (`together/room.rs`: members,
the timer, the chat strip, the duel; pure state, tested on its own); nothing is stored.

- **Host**: Start a room opens a **second listener** only while hosting, on port `CRAM_ROOM_PORT` (default 7400), bound
  only to the addresses the host ticks from `/together/addresses` (never `0.0.0.0`; loopback only with
  `CRAM_ROOM_LOOPBACK=1`, for two servers on one computer). It serves `/room/*` and nothing else
  (`together/wire.rs`): `join`, `events` (SSE: the member's whole view on every change), `progress`, `chat`,
  `duel/answer`, `leave`. The main API keeps answering this computer alone (`guard.rs` is unchanged).
- **Guest**: Join a friend sends the invite to the guest's own server, which joins over HTTP (reqwest, never through
  a proxy), forwards its browser's actions, and reads the room's event stream, relaying each view to its browser as
  `TogetherChanged`. Browsers only ever talk to their own server. A dropped stream is retried with backoff; after five
  minutes unreachable, or when the host says the room is gone, the guest shows it as ended.
- **Timer**: host-authoritative `leftMs` + `runningSince`, starting when the first friend joins (25 minutes); every view
  carries the host's `at`, and a guest's server shifts the times into its own clock, so both screens read the same.
- **Duel**: the same five multiple-choice questions for everyone in the room when it starts (quiz `mcq`/`trueFalse`
  questions, or basic cards with short, distinct answers plus three other cards' answers, the same unit's first).
  Answers and other players' picks stay hidden until everyone has finished; grading is by choice index on the host,
  never by an agent. A rematch asks five the last round didn't, where the pool has them.

Security: every room request carries the room code (`x-cram-room`, 8 characters from 32 letters and digits, 40 bits
from the OS) and, after joining, the member's own 128-bit token (`x-cram-member`); both are compared in constant time.
Five wrong codes from one address in a minute and it is refused unread; fifty in all and nobody new gets in. At most
four members. Requests carrying `Origin` or `Sec-Fetch-Site` (any web page) are refused, so a site can't reach the
room from a browser on the network. Bodies are capped at 16 KB, names at 40 characters, photos to `https://` URLs.
The code is never logged. The listener closes when the host ends the room or after two hours with nothing happening.
Over the same Wi-Fi the traffic is plain HTTP (anyone on that network could read the code and the chat); Tailscale
encrypts it, which is why its address comes first.

## The web app's shell

- **Sidebar** (`routes/c/[id]/(shell)/+layout.svelte`): the CRAM mark with search, share and the profile; the course
  as a block that switches courses; **Begin**; the sections; Collapse (`[`). Under 1140 px (or folded by hand) it
  floats as a slim rail of icons. On phones a top row holds the course and Begin and the sections move to a tab bar.
- **Begin** is the one entry point: it continues the last unfinished thing (a tutor lesson, a review, a quiz, Find
  what you know), else starts today's first open plan item. Its arrow opens **What's next**: the
  units open now, by the server's unit status (so the gating is respected), in the planner's order, then the ones
  a step away; it never repeats what Begin already offers and shows no counts.
- **Connect your AI** (`components/ai/ConnectAi.svelte`): one box for an API key, which pasting into is enough, where to
  get one, and signing in with ChatGPT instead. A first launch shows it once, after the welcome
  (`ConnectFirst.svelte`); later it is a sheet (`ui.connect`) behind the banner that shows while the agents are off,
  the palette and Your AI on the profile. The app says "CRAM" or "the agents" everywhere: a learner needn't know omp.
- **The agent dock** (`components/dock/`, state in `lib/dock.svelte.ts`) on the right: the course's chats and views
  (Find what you know) as tabs; sizes closed (×), beside the screen (drag its edge), half and half, and full screen;
  remembered per course on this computer. Its Full screen button also asks the browser for real fullscreen (the
  Fullscreen API); leaving it (Esc) puts the dock back beside the screen, any other size leaves it, and a refusal
  keeps the in-page full size. At full screen the sidebar hides and comes back at the left edge, where a faint accent
  strip always shows it is there; from about 240 px away it brightens and swells smoothly with a handle level with the
  pointer (`components/dock/edge.ts`). `/` opens it with the cursor in its box. The composer's mic, under Send, opens a
  full-screen listening view (`ListenView.svelte`, phases in `listen.ts`; speech from `lib/speech/`, shared with New
  course): the dithered wave moves with the voice, the words arrive live, Done puts them in the box and Cancel or Esc
  drops them. Screens open things there with `ui.dock.open(…)`; on phones every open size is a full-screen layer.
  Quick cram lands in it. A new chat (+, All chats, the palette, Chat about these on the map) opens at once as a draft
  tab (`ui.dock.open({ draft })`, `new-chat.ts`): nothing exists on the server until its first message creates it, so
  no agent runs and All chats never fills with empty chats. The role chip on top of a chat is a button (Tutor, Guide,
  Builder): before the first message it switches the role (and units attach beside it); after, it opens a new chat
  of that role on the same units. All chats ticks many chats to delete at once (`chat-select.ts`): shift-click for a
  range, tick all, one confirmation; a branch under a ticked chat goes with it.
- **Map** (`components/map/`): the units top to bottom by prerequisites, modules as glows. A unit's chats hang from
  its card as one tab (titles on hover, a click opens the newest); chats about no unit sit in the **Course chats**
  tray in the corner (`chats.ts`). One accent path runs from **You are here** (the lesson last open, else the unit
  started most recently) to **Next** (the plan's next lesson, the unit Begin teaches), or marks **Start here**
  (`route.ts`); it steps aside while Find what you know asks in the dock.
- **Tutor page** (`routes/c/[id]/(shell)/tutor`, grouping in `lib/tutorhome.ts`): the sidebar's Tutor. Topics are the
  units with tutor or guide chats, in map order under their module (no headings with one module), plus Whole course
  for chats on no unit; builder chats stay in the dock's All chats. A topic lists its sessions newest first, with
  where each lesson stopped (`/courses/:id/lessons`) and whether it is finished (as Begin judges it); a session opens
  in the dock. New session per topic, a filter and Continue last session on top; on phones the topics and one topic's
  sessions take turns (`?topic=`).
- **Unit page** (`routes/c/[id]/(shell)/unit/[uid]`, `components/unit/`): clicking a unit on the map (Shift-click
  still selects), the palette, the plan and a chat's unit links open `/c/{id}/unit/{uid}`. A short head: the level
  chip (opens the staircase), marks (known, struggling), the title, chapter · time · weight, the one next step
  (`goals.ts` `nextStep`: fix misses, cards ready, Prove it, Learn, then a quiz for the next level) and **More**
  (Review / Learn, then every way to study it: check what I still know, Prove it, checkpoint, practice, pretest, review
  all; then Edit: details, needs and unlocks, a new card, the struggling switch, delete). Then the summary (two lines,
  More), the goals folded, the bar of the notes' parts (see [notes.md](notes.md)), the notes and the **Cards**, folded
  under one line unless this device kept them open (`cram.unit.cards`; the Cards pill opens them; each with its state;
  a row opens to edit, pause or delete it, and Add a card uses the card editor). Wide, or a centred readable column on
  this device (`theme.width`). Its Map link returns with `?from=` so the map starts at that unit and marks it.
- **Sources page** (`routes/c/[id]/(shell)/sources`, logic in `components/sources/arrange.ts` and `shelves.ts`): the
  course's material in a box per kind (Textbooks, Syllabus, Slides, Notes, Past exams, Links, Other), each a band of
  its colour's dither over a pane like a course on Home, previewing its three most recently added rows (a priority
  always among them) with Show all for the rest. A run of pictures numbered one after another (a phone's photos) is
  one row with the pictures in it; each picture opens in the reader and the row unfolds to a row per photo. In front
  of every source a tiny picture (`SourceThumb`): a PDF's first page (`GET /sources/:id/thumb`), a photo itself, a
  small text's first lines as a page, else a tile for its kind; links and videos are always a tile, so nothing is
  asked of another site. A row's actions (Prioritize, Comment, Voice, its kind, Remove) show on hover and focus, always
  on touch; at rest only what is set shows (the lit flag, the comment's mark, the voice). Adding: a bar on top takes a
  link or text (text opens a sheet for its title and keeps it as a Markdown note), Choose files, or files dropped
  anywhere on the page (a dashed outline and "Drop to add to <course>"), uploaded at once with their kind guessed.
  Rebuild the map is a bar along the foot: how many sources were added since the map was built (only when
  `mapBuiltAt` is known), a note, Effort and the button. Sort by newest, oldest, name, size or type (inside each box);
  show all, one file type (PDF, image, text, video, link, other file) or one label; both remembered per course on
  this computer (`cram.sources.<courseId>`). Rows select with their box (on their picture, shown on hover and focus)
  or a click on their empty space, Shift-click for a run, the top box for all shown, a row's date for everything
  added that day, or By date (on, before, after a day). "N selected · Remove" asks once with the count and removes
  them through `DELETE /sources/:id` each; changing the filter clears the selection.
- **Source reader** (`routes/c/[id]/(shell)/sources/[sid]`, `components/sources/`): every name on the Sources page
  opens it. A source picker and pager on top; the source on the left: a PDF as scrolling pages (pdf.js, drawn only
  near the view, dark paper, with its text layer), a text file as one sheet, a picture as itself, a link as an Open
  the page card. Passages cards came from (`Card.provenance`, migration 021) are highlighted in their unit's colour,
  found by `quote.ts` (whitespace, hyphen, dash, case and ligature insensitive). The right column lists the units
  the page in view feeds with those cards (a click goes to the passage), the pages cards came from, and the units
  that cite the source with their cards that have no passage (older and hand-made cards). `?page=` and `?card=`.
- **Question types** (`CourseSettings.questionTypes`): Multiple choice (the default) or Mixed (typed, numeric, cloze,
  explain and problem questions too). Quizzes, the tutor and Find what you know follow it; the quiz sheet's type
  picker offers what Mixed allows.
- **How you study** (`CourseSettings.flashcards`, `CourseSettings.pretest`, both on by default; Settings and the new
  course's study step; `lib/options.ts`): with flashcards off, `CourseView::studied` leaves the cards out of unit
  states, the review queue, insights, readiness and the plan (no review or consolidation items),
  agents get no card tools and quiz sure misses make no card; the sidebar drops Review and the unit page its
  cards. With the pretest off the plan ignores priors (every unit learned in full) and offers no Find what you know or
  Prove it, agents can't make pretest or placement quizzes, and nothing in the app offers them. Nothing is deleted:
  turning an option back on restores everything.
- **How you learn** (`components/learning/HowYouLearn.svelte` on You, `#learn`; pure parts in `lib/learning.ts`, the
  shared store in `lib/learning.svelte.ts`): with no recipe yet, the recipe deck (`RecipeDeck.svelte`: the eight as a
  carousel, flick, wheel or arrow keys, the middle card flips to its tweaks; then the comfort tiles; then the recipe
  revealed with its steps lighting up; Save). After that, three panes: the recipe with its steps, tweak chips and
  Change recipe (the deck in a sheet), the rules (add, edit in place, remove; at most 8), the comfort tiles with how
  strict; under them the tutor habits, one switch each with a short line, devil's advocate last. CRAM's one suggestion
  sits above them with Switch and Keep. The fold control
  folds the whole block to one line (recipe · rules · comfort), remembered on this computer. Bigger text sets
  `data-text="big"` on the root (one zoom step app-wide, `routes/+layout.svelte`); the other comfort settings are
  under "Comfort" below. A tutor chat's header has the two-half chip (`dock/StyleChip.svelte`): the style (Teach ·
  Socratic · Drill · Just answer) and the strictness, each its own menu, for that chat only, with "Use my recipe
  here".
- **Comfort** (`lib/comfort/`: `comfort.svelte.ts` the settings in force, read by every screen they change; pure
  parts in `typed.ts`, `calm.ts`, `bursts.ts`; components in `components/comfort/`). Simpler English is in the
  agents' prompts (`learner_block`); the rest is in the web app:
  - *Read it to me*: tutor messages (`dock/ChatView.svelte`), lesson steps (`LessonCard.svelte`) and unit notes get
    Read it to me, then Pause / Go on and Stop (`ReadAloud.svelte`). `speech/reader.svelte.ts` reads the words on
    screen (each formula as one word, said from its LaTeX, `data-tex`, the way `speech/speakable.ts` says maths; code
    blocks, pictures, a figure's labels and navigation skipped), lighting the word being said with the CSS Custom
    Highlight API (`::highlight(cram-reading)`) and keeping it in view; `speech/words.ts` maps where the voice is to
    the word on screen. The voice is the Cat tutor's (`speech/voice.ts`, shared with `cat/teacher.svelte.ts`): Piper
    from `/api/tts`, else the browser's Web Speech voice (which reports each word), else a silent clock at a reading
    pace, a formula lit for as long as its words take.
  - *Short bursts*: study screens (a quiz, a review, a tutor chat open in the dock) count the minutes studied, once
    however many are open (`bursts.ts` `Pacer`, kept per tab); after 10 the next natural stop (a question answered, a
    card graded, the tutor's turn over) opens the break screen (`BurstBreak.svelte`: a 2-minute break, Back to it
    whenever). The plan is unchanged.
  - *Calm mode*: no clocks or countdowns, softer words. Where: the course's line under its name and Home's exam
    headline (the date, not "in N days"), Exam prep's exam line, the bell's exam reminder (the weekday), a quiz's time
    limit (taken away, as with No timers) and its "written for 1:23" clock, the unit notes' writing clock, a study
    room's shared countdown, the burst break's minutes; "Not yet" for "Not quite" (quiz, chat questions, Find what you
    know), a practice quiz below the pass mark is "a practice round", a leech card "comes back often" (card list and
    review), not "keeps slipping". CRAM has no streaks.
  - *Typed answers*: choice questions in quizzes, chat question cards and Find what you know take a text box
    (`TypedChoice.svelte`; the choices stay hidden until "Show the choices", to read, not click). `typed.ts`
    `matchTyped` matches what was typed to the choices without an agent, strongest first: the same text (case,
    spacing, a closing stop, typographic minus, superscripts, LaTeX taken out), the right side of an `=`, the same
    value (numbers, fractions, percentages, and small expressions checked at a few points). Exactly one choice fitting
    is sent as the pick; two or more, or none, are unsure: a quiz sends the words with `AnswerInput.typed` and the
    grader judges them (`gradedBy` agent; shown as typed), a chat question sends them and the tutor judges (no
    verdict on the card), and Find what you know (no agent mid-session) asks which of the fitting choices was meant.
  - *No timers*: a quiz never counts down or ends itself (`timeLimitMin` ignored), and the New quiz sheet has no time
    limit (a mock exam starts without one). Calm mode does the same.
  - *Focus mode*: a tutor chat in the dock fills the screen (no sidebar, no tabs: its name and Show everything), and
    a quiz or review leaves out the study-together bar, the room chat and the
    title; Esc (or Show everything) is the one way out, for that one study (`comfort.leave`).
- **Look** (`dx/palettes.ts` the palettes as data, `dx/theme.svelte.ts` the choice): Profile → Look picks the app's
  palette from live previews (`LookPicker.svelte`), its accent and the chat colour, saved on this computer.
  `CourseSettings.look` gives a course a palette of its own: `routes/c/[id]/+layout.svelte` sets `theme.course` while
  the course is open, so CSS variables and every canvas reading `ink` follow it, and Home's `CourseTint.svelte` wears
  it around the course's pane (scoped `--dx-*` variables, `provideLook` for the canvases inside).
- **Sky and mark** (`dx/Sky.svelte`, its pure parts in `dx/sky.ts`): the Milky Way behind every page in the
  palette's own accent and the chat colour (never the Cat tutor's rainbow), painted once per window size and colours
  in three depths. The band and the faint stars hold still; brighter stars slide left, the nearest fastest, moved by
  the compositor one dot at a time (`DRIFT`, `driftLoop`), and a shooting star crosses every two to five minutes
  (`shootingStar`). Paused while the tab is hidden; still under reduced motion (the system's, or Settings › This
  device). The mark (`theme.mark`: `Logo.svelte` and the favicon) is the main colour dissolving into the chat colour.
- **Course settings** (`routes/c/[id]/(shell)/settings`, `components/settings/sections.ts`): an index of sections on
  the left, one showing; the URL's hash names it (`#general`, `#exam`, `#study`, `#sharing`, `#look`, `#sessions`,
  `#memory`, `#unlocking`, `#agents`, `#device`, `#account`, `#delete`), so a link lands on its section. One Save
  sends every section's edits, a hidden section's too, and the index marks the sections with unsaved edits.
- **Cat tutor** (an easter egg, `lib/cat/`): nine clicks on the CRAM mark within four seconds, or typing `meow`
  outside a text field, turns it on (confetti, a toast) or off; once found it has a switch in Look and the palette.
  While on, the accent turns round the hue wheel (`spinRainbow` in `dx/theme.svelte.ts`: a step 15 times a second,
  held while a pointer is down or the wheel turns, still under reduced motion; the map's baked glows keep the chosen
  accent) and every tutor chat the learner opens (`ui.dock.open`, a dock tab) shows on the cat's stage
  (`CatStage.svelte`) over the course: the same chat (`ChatSession`, shared with ChatView), the tutor's words written
  on a whiteboard as the cat says them (`teacher.svelte.ts`, in the voice Read it to me uses: `speech/voice.ts`,
  `speech/speakable.ts`), hopping per word; silent and paced by a clock where there is no speech. Esc goes back to the dock on that chat.

## Agents (omp RPC)

Each chat is one omp session, driven by an `omp --mode rpc --no-ui` child process:

```
omp --mode rpc --no-ui --no-title --no-skills --no-rules --no-context-files --no-extensions --no-lsp
    --cwd <data>/courses/<courseId>  --session-dir <data>/courses/<courseId>/chats
    --tools read,web_search  --system-prompt <prompt file for the role, rendered>
    [--config <data>/agents.yml]  [--model <course.settings.model>]  --thinking <effort level>
    [--resume <chat.session_file>]
```

- `agents.yml` (`agent/connect.rs`) is written when an account is connected in CRAM and holds for CRAM's agents alone:
  the account connected last is used, so the others CRAM can connect are disabled, and a Google key starts on a model
  its free plan includes, which omp's own pick isn't. A chat already open moves to a newly connected account with its
  next turn, its history kept, and a course set to a model that account doesn't have runs on the account's own.

- After `ready`: negotiate protocol v2, `set_host_tools` (role's tool set), `get_state` → store `sessionFile`.
- Process pool: at most 3 live chat processes; least-recently-used idle ones are closed (stdin EOF) and resume later
  with `--resume`. Chat status: Idle (no process) / Ready / Working / Asking / Error.
- Streaming: `message_update` text deltas → `Event::ChatDelta`; `message_end` (assistant) → stored `ChatMessage`
  (`Event::ChatMessage`); host tool calls → stored `ToolNote` system messages with a human summary.
- Entry ids: after each turn, `get_entries` maps stored messages to omp entry ids (for branching).
- **Branching** (`/chats/:id/branch`): in the process holding the parent (spawn one with `--resume` if none), send
  `fork { entryId }`, `get_state` (new `sessionFile`), then `switch_session` back to the parent file. The new chat stores
  the forked file and is resumed with `--resume`. Its first prompt: the excerpt quoted as the focus plus the learner's
  question. A branch is a map node linked to its parent chat and to the parent's units.
- **Workers** (no chat, no session): quiz writing and answer grading run in short-lived `--no-session` processes with
  the `quiz_writer` / `grader` prompts and one host tool each (`submit_questions`, `submit_grade`); an Auto quiz's
  writer also has `plan_questions`, called once before any question is written. A warm grader process
  is kept for `/review/check` latency (new_session between checks). The **hearer** (`hear.rs`, prompt `hearer.md`) reads
  what the learner said on New course's first step and answers with `submit_heard`; it runs before any course exists,
  so it has no sources, no course model and no built-in tools (`--no-tools`, `--thinking low`), and its arguments are
  checked (a real `examAt` today or later, minutes 0–600, lists cleaned) with one chance to fix them. The **card
  writer** (`rewrite.rs`, prompt `card_writer.md`) behind "Change this card" gets one card, its unit, objectives and
  cited sections, and the learner's ask, and answers with `submit_card` (`read` only, `--thinking low`, at most 2 at
  once); the card is checked (a front, a back unless cloze, every cloze blank closed and filled, figures that draw, not
  the card unchanged) with two chances to fix it, and nothing is saved. The **question maker** (`levels/maker.rs`,
  prompts `question_maker.md` and `solver.md`) writes one question (a twin, a combo with a linked unit, an exam-style
  one, or a fresh spare) with `submit_question` (10 min), has a second process solve it blind with `submit_solution`
  (5 min), and throws out a disagreement and writes once more (see [levels.md](levels.md)). The **voice writer**
  (`voice.rs`, prompt `voice_writer.md`) gets 18 sample pages of a book and answers with `submit_voice`
  (`WRITE_TIMEOUT`, two chances to fix a card missing a part); the card it writes is added to the tutor's, guide's,
  quiz writer's and question maker's system prompts and the notes writer's message, each behind its switch (see
  [voice.md](voice.md)). The **title writer** (`titles.rs`, prompt `title_writer.md`) runs once per course at startup
  while omp is available, only when a unit title or module name breaks the short-title rule (below): it gets the
  course's modules and units (summaries, objectives, the long ones marked) and answers with `submit_titles`
  (`--thinking low`, 5 min, two chances to fix an answer that breaks the rule, leaves one out or repeats a name).
  Module numbers ("3.") are kept. A good answer is applied to units still named as asked, keeping pretest questions and
  cram sheet sections fresh (`priming::renamed`) and renaming chats still named for their units; then the course is
  marked (`courses.titles_checked_at`, migration 041) so it never runs again. A failed run changes nothing and tries
  again at the next start.
- **How long a worker may take** (`workers::Patience`): the quiz writer, which the learner can stop while it plans or
  writes, takes as long as it needs (`Unlimited`): a quiet agent is thinking, not stuck, so it ends early only when
  omp's process exits (the error quotes its last stderr lines), the model reports an error, or it is stopped. Writers
  nobody can stop (priming questions, cram sheet, the multiple-choice rewrite) give up after `WRITE_TIMEOUT` (20 min),
  so a stuck one frees its writer slot. Grading (90 s), checking (30 s), the hearer (90 s) and the card writer (3 min), which someone waits on,
  keep one fixed deadline (`Within`).
- **Quiz writing progress** (`agent/progress.rs`): the quiz writer's frames become `ProgressLine`s, a thinking
  paragraph each, each built-in tool call in the words of its intent (`Reading Stewart §2.3 p. 95`), a running count
  while `submit_questions` streams (`Writing question 4 of 12`, counted on the streamed `unitId` keys; a count replaces
  the one before), and CRAM's own notes (started, sent back to be fixed, delivered). A quiz over 20 questions is
  written in batches of about 15 by one writer with no time limit (each batch told what is already written, a repeat
  sent back); each batch opens with a note (`Writing questions 16–30 of 100`), its count goes on from there, and the
  questions so far are stored on the Writing quiz so the page says how many are written (a stopped or failed quiz
  keeps none). Lines are kept in memory per quiz (last 50, dropped once the quiz is Ready) and streamed as
  `Event::QuizProgress`; the quiz page shows them under See progress, and on the failure page.
- Unavailable omp (not on PATH, so `installed = false`, or no account): `AgentInfo.available = false` with the reason;
  every non-agent feature works.
- **Effort** (`Effort`: Low / Medium / Normal / Extra high / Max; the course default in `CourseSettings.effort`, per
  chat in `Chat.effort`, per run on builds and quizzes): always passed as `--thinking`, with Normal at omp's own
  default `high` so the steps really are ordered: Low → `low`, Medium → `medium`, Normal → `high`, Extra high →
  `xhigh`, Max → `max`. The old stored "more" (already `xhigh`) reads as Extra high. `AgentInfo.noThinking` lists
  models that ignore it, so the UI can say so. Migration 015 renamed the old Thinking setting (its "high" read as
  Normal).

### Host tools (JSON Schema params; results are JSON text)

| Tool | Roles | Does |
|---|---|---|
| `course_overview` | all | Course, exam date, days left, units with status/mastery/recall, prereqs, sources (id, name, kind, path, priority, the learner's note). |
| `unit_detail` `{unitId}` | all | Unit, its cards, checkpoint history, its latest finished quiz in full (`latestQuiz`: `quiz::results` plus `comesBack` for sure misses already carded, counts per focus), weak objectives, recent mistakes and confident errors, its prior, Find what you know answers with notes, and the questions the learner said they're `struggling` with. |
| `learner_profile` | all | Calibration, recent mistakes, leeches, what is due, plan for today. |
| `create_units` `{units:[{key,title,summary,objectives,estMinutes,weight,module,sourceRefs:[{sourceId,locator}]}], prereqs:[{from,to}]}` | builder, guide | Creates units; `from`/`to` accept new keys or existing ids/titles. Cycles rejected per edge with a message. A title or module breaking the short-title rule refuses the whole call. |
| `update_unit` `{unitId, ...UnitPatch, replaceSourceRefs?}` | builder, guide, tutor | Edits a unit; `sourceRefs` are added to the unit's own unless `replaceSourceRefs` is set. Refused when a new title or module breaks the short-title rule. |
| `add_link` `{url, title, unitId?, locator?}` | builder, guide | Adds a public web page or video as a source (the one link check), and with `unitId` cites it on that unit. |
| `delete_unit` `{unitId}` | builder, guide | Removes it. |
| `link_prereqs` / `unlink_prereqs` `{edges:[{from,to}]}` | builder, guide | Edits edges. |
| `add_cards` `{unitId, cards:[{kind,front,back,explanation,hint,sourceLocator,provenance?:{sourceId,page?,quote}}]}` | all | Creates cards (Origin Agent). `provenance` is where the card came from (a course source, its 1-based PDF page, a short verbatim quote, cut to 300 characters); the reader highlights it. |
| `update_card` `{cardId, ...CardPatch}` | all | Rewrites a card (leech repair); `provenance` replaces the card's. |
| `set_outline` `{steps:[{title,objective,minutes?}], current?}` | tutor, guide | The lesson plan, pinned over the chat (one per chat, replaced in place; `current` is 1-based). |
| `teach_step` `{title, explanation, picture?, workedExample?:[{step,why}], objective, outlineStep?, checkIn?}` | tutor, guide | A lesson card (stored as `ChatMessage.lesson`; always visible because it is the tool's arguments). With `checkIn` (default) it blocks until the learner presses Got it / Show me another example / Explain it differently / Let me try one, or types; returns `{choice, text, next}`. "Why does that work?" opens a branch instead. `outlineStep` moves the plan's marker. |
| `ask_learner` `{kind, prompt, choices?, answer?, askConfidence?, askThinking?}` | tutor, guide | Shows an inline widget; blocks until the learner replies; returns `{answer, confidence, thinking, stuck?, correct?, next?}` (`correct` when `answer` was given and matching can judge; `next` says how to teach). Refused with "Teach first: …" when the learner just said they don't know, was stuck or answered wrong and no `teach_step` or teaching text came since (see "Teach first" below). |
| `start_unit` `{unitId}` | tutor | Marks the unit started. |
| `attach_unit` `{unitId}` | tutor | Links this chat to the unit it teaches (a Tutor started without one), so its cards, mastery and checkpoint land there; a chat still called "Tutor" takes the unit's name. Only units of the chat's course. |
| `make_quiz` `{kind, unitIds, count?, kinds?, difficulty?, instructions?}` | tutor, guide | Creates a quiz (the learner takes it in the Quiz view; the chat gets a link line). |
| `new_question` `{unitId, harder?}` | tutor | A checked question from the levels bank (a spare, else made now; see [levels.md](levels.md)) at the unit's current step or the next, asked as a card and answered like `ask_learner`. Refused like `ask_learner` while teaching is owed. |
| `submit_questions` `{questions:[{unitId,kind,prompt,choices,answer,tolerance,explanation,objective,difficulty}]}` | quiz_writer | Delivers quiz questions. |
| `submit_grade` `{score, verdict, feedback}` | grader | Delivers a grade. |
| `submit_heard` `{course, subject, examAt, examLabel, minutesPerDay, topics, worries, materialHints}` | hearer | Delivers what the learner said about a new course. |
| `submit_card` `{kind, front, back, explanation, hint}` | card_writer | Delivers a rewritten card (shown before/after, not saved). |
| `submit_titles` `{units:[{unitId,title}], modules:[{from,title}]}` | title_writer | Delivers short names for the titles marked rename. |

**Short-title rule** (`cram_core::titles`): a unit title is at most 4 words, a module name at most 4 after its leading
number ("3."), and neither cites textbook sections ("(§4.1, 4.3)", "(Ch. 3)"). Words are what spaces and slashes
separate, counting only pieces with a letter or digit ("Increasing/decreasing" is two, "&" none). Agents are held to
it; the learner's own names are not.

Prompts live in `crates/cram-server/prompts/*.md` (`common`, `builder`, `tutor`, `guide`, `quiz_writer`, `grader`, `card_writer`, and
`hearer`, which stands alone with today's date)
and are rendered with the course title, exam date and days left, and the chat's units. A Tutor chat without a unit
also gets `tutor_open.md`: ask what to learn (or take the first message as the topic), find its unit and `attach_unit`.
Teaching roles (Tutor, Guide, and so quick crams) and the quiz and card writers get `{{learner}}` in `common.md`, see
"How you learn" below; the builder and the other workers don't.

### How you learn (`cram_core::learning`, `cram_core::plan::recipe`, `learning.rs`)

The learner picks one of eight **study recipes**, the steps a unit is studied in: Deep notes (in-depth notes, quiz,
fix mistakes, level up; no flashcards), Quiz first, Show me then let me (the default), Socratic sparring, Flashcard
heavy, Last-minute cram, Solo no chat, Problem ladder. Each starts with its own **tweaks** (`notes`: each unit starts
with its notes; `cards`: flashcards; `chat`: tutor lessons) and its chats' style; the learner can flip them. The
profile also keeps up to 8 **rules** in their own words (at most 120 characters each), the eight **comfort**
settings, **devil's advocate** (on by default), the **tutor habits** (below) and a strictness for tutor chats.

**The plan follows the recipe** (`plan::follow_recipe`, applied by `ops::plan_in` after `plan::build`). Each unit's
Learn and Checkpoint become the recipe's steps: Deep notes and Solo a `Notes` step (the unit page at `#notes`; done
once the unit is started; when the recipe starts with notes, the plan's Notes step opens the four-step path through the
unit instead, docs/notes.md), Quiz first a practice quiz then "Learn the misses", Show me and Socratic the tutor lesson as
before, Flashcard heavy a short lesson, Last-minute cram a once-over, Problem ladder three practice quizzes rising
(easier, mixed, harder); the checkpoint ends every unit. `chat` off turns every lesson into Notes, so Solo plans no
tutor step (and Continue never resumes a tutor chat); `notes` on puts a Notes step in front. **Review is always
kept**: with flashcards (the recipe's tweak and the course's Flashcards switch, which wins) card reviews stay as
planned; without them, no card review of any kind and a review quiz weighted toward misses (`adaptive`) every other
day once something is learned, and a sure miss makes no card. Flashcard heavy adds a weekly quiz; Last-minute cram
puts "Sure-but-wrong first" on every day with material and a mock exam when the course has none. Today's practice
steps are done by a practice quiz of their difficulty finished today; a later step of a unit done marks the earlier
ones done. Show me with its own tweaks is exactly the plan `plan::build` makes.

**Suggestions** (`learning::suggest`, facts from `learning::signals` over the last two weeks): the first that holds of
an exam within 3 days → Last-minute cram; 3+ quiz misses the learner was sure of, at least half of all misses → Quiz
first; "Just tell me" pressed 3+ times → Show me, then let me; 5+ times studied (quizzes finished plus days with
reviews) without one message to the tutor, chat on → Solo. Never the recipe in use, one at a time, with its reason.
Switch takes the recipe with its tweaks; Keep silences that suggestion for 14 days (`LearningProfile.kept`).

**The prompt.** `learner_block` renders the `{{learner}}` section: the recipe with its steps and how it orders the
teaching, the tweaks that differ from the recipe's own, Simpler English when it is on, and the rules word for word;
a teaching chat adds the tutor habits said in the prompt, its style (its own, else the recipe's), its strictness
(gentle / firm / strict) and devil's advocate on or off; the writers get only Five kinds of questions. The section is
written into the system prompt at every spawn, so a change closes idle teaching chats and their next turn resumes
with it.

Storage: `account.learning_json` (022) and `chats.strictness`; migration 030 maps each old learning-type profile to
the recipe of its nearest type (Sparring → Socratic, Apprentice → Show me, Cartographer and Storyteller → Deep notes,
Tinkerer → Quiz first, Sprinter → Flashcard heavy, else Show me) keeping its push dial as the strictness, turns
`chats.mode` into `chats.style`, and drops the dials, the tuning questions (`learning_tunes`) and the session passes
(`learning_sessions`).

### Tutor habits (`cram_core::habits`, `habits.rs`)

Ten switches on the profile (`LearningProfile.habits`, the ones on), all on by default except Check what you know
first; a profile stored before them reads as the defaults. Devil's advocate stays its own switch and "levels need
proof twice" is the levels rule (docs/levels.md).

- **Said in the prompt while on** (`habits::line`): Ask before teaching (quick answer or a lesson first), Check what
  you know first (3 questions easy to hard before teaching), One question at a time, Five kinds of questions (predict,
  explain why, find the flaw, apply, connect; also told to the quiz, card and notes writers), Re-test from a new angle,
  No flattery.
- **This session** (`habits::session_block`, appended to a Tutor chat's system prompt at every spawn by
  `habits::session`; not when the chat is set to just answer):
  - *Mistake memory*: each of the chat's units' remembered misses, to start from.
  - *Level 5: teach it back*: for a chat unit at level 5 or mastered, one level-up round: an edge case, then explain
    it back (`ask_learner` kind `explainBack`, which the tutor judges; in a message when the course asks multiple
    choice only).
  - *Surprise review*: one question from the studied unit outside the chat that has gone longest without a first try,
    at least 3 calendar days (`levels::SURPRISE_DAYS`, the drop rule's gap); a tie goes to the earlier unit; at most one
    a day per chat. The tutor asks it with `ask_learner` `surprise: true`; that card's answer counts as a first try on
    the older unit instead of the chat's (`surprise_reviews`), so a miss drops it a level.
- **Mistake memory** (`mistake_notes`): every first-try miss that is not a twin's or a card review's is kept while the
  habit is on: the question, what they answered, the right answer and the grader's feedback or the explanation, the
  newest 5 per unit. A twin of it answered right removes it. Only the tutor reads them; nothing lists them on screen.
- **Final mixed test**: a checkpoint is written from CRAM's own plan (`habits::checkpoint_plan`): per unit one question
  per objective, then one problem joining them (difficulty 3; a problem, else explain, else the allowed kind) when there
  are two or more, over the set count; more than a checkpoint may hold is written as before. The results list the
  objectives weakest first and mark the weakest three (`lib/habits.ts`).

Storage: migration 037 (`mistake_notes`, `surprise_reviews`).

### Teach first (`agent/lesson.rs`)

The tutor explains with `teach_step` lesson cards and asks with `ask_learner`, never the other way round:

- **Lesson cards** (`ChatMessage.lesson`, migration 005): explanation, picture, worked example revealed one step at a
  time (Space / Next step / Show all), then the learner's controls. The plan (`ChatMessage.outline`) is pinned over the
  chat with the current step and the minutes left; old chats have neither and render as before. Shared chats carry
  both as markdown text (`cram_core::lesson`).
- **Stuck ladder**: every `ask_learner` card has "I'm stuck", replying `{stuck}` with the next rung: hint → next step →
  solution (the UI climbs it across the tutor's retries of a problem and starts again after a solution). The tool
  result's `next` tells the tutor exactly what to do for the rung.
- **Guard**: a widget reply that is empty or "I don't know"/"I forgot"/"idk"/"stuck", a stuck rung, a reply graded
  wrong against the tutor's `answer`, a lesson response asking for another example or explanation, or a typed chat
  message saying they don't know marks teaching as owed. Until a `teach_step` is shown or about 40 visible
  characters of reply text stream, `ask_learner` returns the "Teach first" tool error instead of showing a question.

### Figures (```figure blocks)

Agents draw by writing a fenced ```` ```figure ```` block of JSON anywhere they write Markdown. The spec is
`contract::Figure` (generated into `bindings.ts`):

- Frame: `kind` (`plot` | `numberline`), `x`, `y` (`[min, max]`, fitted to the items at the sliders' starting values
  when absent: curves by their middle 90% so a pole doesn't flatten the window, 0 pulled in when near), `grid`,
  `axes` (default true), `aspect` (width/height; default equal scales when there are vectors, circles, polygons or
  angles, else 1.6), `title`, `caption`.
- `items` (`FigureItem` = `FigureShape` tagged by `type`, plus `label`, `color` ∈ a1 a2 a3 accent ink muted,
  `dashed`): function `{fn, domain?}`, parametric `{x, y, t}`, point `{at}`, vector `{to, from?}`, segment, line
  `{through}`, polygon `{points}`, circle `{center, r}`, area `{under | between, from, to}`, tangent `{fn, at}`,
  secant `{fn, at: [a, b]}`, text `{at, text}`, angle `{at, from, to}`. A number line has `points` (`{at, open?}`) and
  `intervals` (`{from?, to?, ends: "[]" | "[)" | "(]" | "()"}`; a missing end is infinite).
- `sliders` `{name, min, max, step?, value?, label?}`: their names are variables in every expression.
- Expressions (`FigureExpr` = number or string): numbers, `+ - * / ^`, unary minus, parentheses, implicit products
  (`2x`, `x(x+1)`), sin cos tan asin acos atan sinh cosh tanh exp ln log(10) sqrt abs floor ceil sign min max, pi, e;
  `x` in curves, `t` in parametric, slider names everywhere. One grammar, written twice:
  `cram_core::figure::Expr` (Rust) and `web/src/lib/components/figure/expr.ts` (hand-written parser compiled to
  closures; no `eval`/`Function`). Both suggest fixes (`sinx` → `sin(x)`, `ax` → `a*x`, `x2` → `x^2`).

**Validation reaches the agent.** `cram_core::figure::check_args` walks every string of a host tool call's arguments
(chat tools in `agent/chat.rs` before dispatch; worker deliveries in `Worker::run`, as a rejection with a retry) and
checks each block: JSON shape, unknown fields and types, expressions, finite coordinates at the sliders' starting
values, curves that draw something in their window, a single backslash that JSON turned into a control character.
The error names the place: `` `picture`, figure 1: item 3 `function`: `fn` = "sinx": unknown name `sinx` at column 1;
did you mean sin(x)? ``. Free chat text can't be refused, so the UI runs the same checks (`figure.ts` `load`) and shows
"This figure couldn't be drawn: …" quietly instead of crashing. `prompts::tests` keeps the prompt's examples valid.

**Drawing** (`Figure.svelte`, mounted by `Markdown.svelte` into the `<div class="figure">` that `markdown.ts` leaves
for each block; lifted before math so `$` in labels stays the figure's, kept alive while text streams around it):
SVG in the figure's own CSS pixels (a `viewBox` the measured width, max 440px tall), hairline axes and grid, Geist Mono
ticks, curves sampled adaptively (`sample.ts`: split while the midpoint strays 0.3px from the chord, broken where
undefined or at a pole between neighbours on opposite sides of the box), regions filled with an SVG pattern of the
8×8 Bayer matrix at a fixed density (no filters), arrowheads, open/closed dots, KaTeX labels as HTML over the SVG,
placed by `place.ts` (each item offers candidate spots, nearest first: along its curve, the eight compass points
round a point or vector, beside a vline's ends or along an hline, inside a region; labels are measured once per set
of texts and placed greedily, most constrained first, clear of other labels, of every drawn stroke (curves, vlines and
hlines, and every dot, open or closed, as a small square), of the tick labels and inside the frame; a label
with no clean spot or over 28 characters goes to a legend under the plot; while a slider moves, labels follow their
chosen spot each frame and are placed anew at most ten times a second and on release),
a crosshair readout of the nearest function, and `Slider.svelte` rows that redraw it per frame. Colours are CSS
variables (`--fig-a1` … from the palette), so themes, the Cat tutor's rainbow and its whiteboard markers just work;
on the board a figure is one write unit. Mermaid is themed from the same variables (resolved to hex for mermaid).

## Learning strategies (what each feature is for)

| Strategy | Where |
|---|---|
| Spaced repetition at the forgetting point | FSRS-7, fitted to the learner's reviews once there are enough; a card comes back when predicted recall falls to the target retention. |
| Exam-aware spacing | Intervals capped so every card is reviewed in the 36 h before the exam and recall on exam day ≥ target. |
| Retrieval practice | Reviews are recall-first; optional typed answers; Explain cards graded by an agent. |
| Successive relearning | A lapsed card returns in the same session until recalled. |
| Interleaving | Sessions mix units; quizzes sample prerequisites; mock exams mix everything. |
| Mastery learning | Prerequisite gating; checkpoint quizzes with a pass mark unlock what depends on a unit. |
| Pretesting | Pretest quiz before a unit primes what to notice. |
| Testing out | Placement quiz for units the learner already knows. |
| Metacognition / calibration | Confidence before reveal; calibration chart; Sure-but-wrong errors flagged (hypercorrection) and rescheduled within a day. |
| Elaboration & self-explanation | Tutor asks why/how; ExplainBack widgets; card explanations shown after every answer. |
| Generation / prediction | Predict widgets before explanations; cloze cards. |
| Worked examples → faded problems | `teach_step` lesson cards with step-by-step worked examples; faded then independent `ask_learner` problems; the stuck ladder (hint → next step → solution). |
| Dual coding | Agents draw ```figure blocks (plots, tangents, areas, vectors, number lines, with sliders) and mermaid flows, with KaTeX; rendered wherever they write. |
| Error log | Mistakes view; quiz answers they were sure about and got wrong become cards due within a day, "make cards from misses" for the rest; the tutor plans from the latest quiz (sure-and-wrong and their comments first); leeches routed to the tutor for rewriting. |
| Distributed practice planning | Planner spreads learning before the exam, reserves a mock exam and a consolidation day. |
| Short focused sessions | Session length setting; reviews end with a clear stop, no backlog guilt. |
