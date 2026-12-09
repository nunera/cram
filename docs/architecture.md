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

Data dir: `$CRAM_DATA` or `$XDG_DATA_HOME/cram` (default `~/.local/share/cram`):
`cram.db`, `courses/<courseId>/sources/<file>`, `courses/<courseId>/chats/` (omp session files).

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
    pub fn default_config(kind: QuizKind, unit_ids: Vec<Id>, course: &Course) -> QuizConfig;
    /// Sets how sure (level and the 1–10 itself) and the comment on an answer, said on its feedback.
    pub fn reflect<'a>(answers: &'a mut [Answer], question_id: &str, sure: Option<u8>, note: &str)
        -> Result<&'a Answer, &'static str>;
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
    /// Day-by-day plan from today to the exam (exam day included, marked), or a rolling 14 days without one.
    /// See "Planner" below.
    pub fn build(view: &CourseView, overrides: &[DayOverride], logs: &[ReviewLog], clock: Clock) -> Plan;
}

pub mod insights {
    pub fn build(view: &CourseView, logs: &[ReviewLog], quizzes: &[Quiz], clock: Clock) -> Insights;
}
```

### Unit status rules
- `mastered_at` set or `tested_out` → Mastered, unless the unit has reviewed cards whose mean recall < target − 0.1 → Fading.
- Else any prerequisite not Mastered/Fading → Locked under Strict gating; under Soft it is Ready with `blocked_by` filled.
- Else `started_at` set or any card reviewed → Learning; else Ready.
- `mastery` = 0.6 × best checkpoint score (0 if none) + 0.4 × mean recall of reviewed cards (0 if none); Mastered with
  no cards = checkpoint score.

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
(`session::rebuild`). It runs from Settings › Scheduler (`POST /scheduler/fit`) once there are 1000 reviews, and on
its own after every 400 new reviews past that.

**FSRS-6 memories** (`Memory.model` 6, read from rows saved before FSRS-7) keep FSRS-6's power curve in `recall`.
At startup every such card is rebuilt by replaying its review logs (one transaction per course, idempotent); without
logs, New cards stay New and priming-seeded Known cards are seeded again at their seed time. Review logs are never
modified.

### Planner
1. Days: today … exam day. Available minutes per day = override or `daily_minutes[weekday]`; exam day = 0, marked.
2. Fixed slots: a **Mock** exam (`mock_exam_days_before` days out, 45 min), the day before the exam **Consolidate**
   (fading/weak units, light), no new learning in the last 2 days.
3. Reviews: forecast by simulating each reviewed card's due dates under Good grades (FSRS with the exam cap), plus cards
   of units planned to be learned (their `cards_new`, or 8 per unit estimated if none yet), 15 s each; Review item per day.
4. Learn: units not Mastered in `topo_order`, each `est_minutes` (default 45), followed by a **Checkpoint** (10 min) the
   same day if it fits, else next day. A unit's Learn may not precede its prerequisites' Learn days. Packed greedily
   into remaining minutes; a unit longer than a day's room splits across days ("Learn: Divergence (2/2)").
5. If learning does not finish before the no-new-learning window: `Over { short_minutes }`, and low-weight units move
   last (they are the ones dropped). Otherwise `Tight` when ≥ 85% of available minutes are used, else `Comfortable`.
6. `done` for today's items: Review done when nothing is due; Learn done when the unit was started today and has a
   passed checkpoint or Learning status changed; Checkpoint done when passed today.
7. `notes`: plain sentences about the important decisions.

## HTTP API (`/api`, JSON; errors are `ApiError` with 4xx/5xx)

| Method & path | Body → Response |
|---|---|
| GET `/agent` | → `AgentInfo` |
| GET `/courses` | → `Course[]` |
| POST `/courses` | `NewCourse` → `Course` |
| PATCH `/courses/:id` | `CoursePatch` → `Course` |
| DELETE `/courses/:id` | → 204 |
| GET `/courses/:id/graph` | → `CourseGraph` |
| POST `/courses/:id/sources` | multipart: `file` (repeatable), `kind` (SourceKind, optional; guessed from name) → `Source[]` |
| GET `/sources/:id/file` | → the file bytes (inline) |
| DELETE `/sources/:id` | → 204 |
| POST `/courses/:id/build` | `{ instructions: string }` → `Chat` (a Builder chat that reads all sources and builds the map) |
| POST `/courses/:id/units` | `UnitInput` → `Unit` |
| PATCH `/units/:id` | `UnitPatch` → `Unit` |
| DELETE `/units/:id` | → 204 (its cards, prereqs and chat attachments go too) |
| POST `/units/:id/start` | → `Unit` (sets `started_at` if unset) |
| POST `/prereqs` | `Prereq` → 204; 409 `ApiError` "That would make a loop" on cycle |
| DELETE `/prereqs` | `Prereq` → 204 |
| GET `/courses/:id/cards?unit=` | → `Card[]` |
| POST `/cards` | `CardInput` → `Card` |
| PATCH `/cards/:id` | `CardPatch` → `Card` |
| DELETE `/cards/:id` | → 204 |
| POST `/review/queue` | `ReviewQuery` → `ReviewQueue` |
| POST `/review/grade` | `GradeInput` → `GradeResult` (may start an automatic scheduler fit in the background) |
| GET `/scheduler` | → `SchedulerInfo` (the app-wide FSRS-7 scheduler: defaults or fitted, reviews so far and needed) |
| POST `/scheduler/fit` | → `SchedulerInfo` once the fit (and any rebuild) is done; 409 below 1000 reviews or while a fit runs |
| POST `/review/check` | `CheckRequest` → `CheckResult` (agent judges a typed answer; ≤ ~10 s) |
| GET `/courses/:id/quizzes` | → `Quiz[]` (newest first) |
| POST `/courses/:id/quizzes` | `QuizConfig` → `Quiz` (status Writing; an agent writes questions; `QuizChanged` when Ready/Failed) |
| GET `/quizzes/:id` | → `Quiz` (an unfinished quiz with unanswered non-mcq questions from before quizzes were all mcq goes Rewriting while the quiz writer turns just those into mcq, or without an agent a number answer gets slip distractors and the rest are dropped; back to Ready/InProgress with `QuizChanged`. Also run for every unfinished quiz at startup) |
| POST `/quizzes/:id/start` | → `Quiz` (InProgress, started_at) |
| POST `/quizzes/:id/answer` | `AnswerInput` → `Answer` (auto-graded now, or Pending and graded by an agent in the background; `pass` "Not sure" / "I don't know" stores an empty response, score 0 and the marker) |
| POST `/quizzes/:id/finish` | → `Quiz` (Grading until every answer is graded, then Done; a passed Checkpoint sets the unit's `mastered_at`, a passed Placement sets `tested_out`) |
| DELETE `/quizzes/:id` | → 204 |
| GET `/courses/:id/plan` | → `Plan` |
| PUT `/courses/:id/overrides` | `DayOverride[]` → `Plan` |
| GET `/courses/:id/insights` | → `Insights` |
| GET `/courses/:id/chats` | → `Chat[]` |
| POST `/chats` | `NewChat` → `Chat` |
| PATCH `/chats/:id` | `{ title?: string, unitIds?: Id[] }` → `Chat` |
| DELETE `/chats/:id` | → 204 |
| GET `/chats/:id/messages` | → `ChatMessage[]` |
| POST `/chats/:id/messages` | `SendMessage` → 202 (stream follows as events; while Working it is queued as a follow-up) |
| POST `/chats/:id/stop` | → 204 |
| POST `/chats/:id/branch` | `BranchChat` → `Chat` (new chat, parent = this; omp session forked at that message, or seeded with the transcript while the parent waits on the learner) |
| POST `/widgets/:id/reply` | `WidgetReply` → 204 (answers an agent's `ask_learner`; `stuck` instead of an answer climbs the stuck ladder) |
| POST `/lessons/:id/reply` | `LessonResponse` → 204 (a control under a `teach_step` lesson card; 409 once answered) |
| GET `/events` | SSE stream of `Event` (one JSON per `data:` line; `event: message`) |

Sharing routes (`/courses/:id/export`, `/courses/:id/publish`, `/courses/:id/update`, `/import/preview`,
`/import/:token`), the `.cram` bundle format, the `cram-core::share` merge rules and the share service at
`cram.songseeker.cc` (`share/`) are specified in [sharing.md](sharing.md).

Everything else serves the embedded SPA (`index.html` fallback). The server binds `127.0.0.1:7357` by default
(`cram --port`, `--listen`, `--data`, `--open`).

## Agents (omp RPC)

Each chat is one omp session, driven by an `omp --mode rpc --no-ui` child process:

```
omp --mode rpc --no-ui --no-title --no-skills --no-rules --no-context-files --no-extensions --no-lsp
    --cwd <data>/courses/<courseId>  --session-dir <data>/courses/<courseId>/chats
    --tools read,web_search  --system-prompt <prompt file for the role, rendered>
    [--model <course.settings.model>]  [--resume <chat.session_file>]
```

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
  the `quiz_writer` / `grader` prompts and one host tool each (`submit_questions`, `submit_grade`). A warm grader process
  is kept for `/review/check` latency (new_session between checks).
- Unavailable omp (not on PATH, no model): `AgentInfo.available = false` with the reason; every non-agent feature works.

### Host tools (JSON Schema params; results are JSON text)

| Tool | Roles | Does |
|---|---|---|
| `course_overview` | all | Course, exam date, days left, units with status/mastery/recall, prereqs, sources (id, name, kind, path). |
| `unit_detail` `{unitId}` | all | Unit, its cards, checkpoint history, its latest finished quiz in full (`latestQuiz`: `quiz::results` plus `comesBack` for sure misses already carded, counts per focus), weak objectives, recent mistakes and confident errors. |
| `learner_profile` | all | Calibration, recent mistakes, leeches, what is due, plan for today. |
| `create_units` `{units:[{key,title,summary,objectives,estMinutes,weight,module,sourceRefs:[{sourceId,locator}]}], prereqs:[{from,to}]}` | builder, guide | Creates units; `from`/`to` accept new keys or existing ids/titles. Cycles rejected per edge with a message. |
| `update_unit` `{unitId, ...UnitPatch}` | builder, guide, tutor | Edits a unit. |
| `delete_unit` `{unitId}` | builder, guide | Removes it. |
| `link_prereqs` / `unlink_prereqs` `{edges:[{from,to}]}` | builder, guide | Edits edges. |
| `add_cards` `{unitId, cards:[{kind,front,back,explanation,hint,sourceLocator}]}` | all | Creates cards (Origin Agent). |
| `update_card` `{cardId, ...CardPatch}` | all | Rewrites a card (leech repair). |
| `set_outline` `{steps:[{title,objective,minutes?}], current?}` | tutor, guide | The lesson plan, pinned over the chat (one per chat, replaced in place; `current` is 1-based). |
| `teach_step` `{title, explanation, picture?, workedExample?:[{step,why}], objective, outlineStep?, checkIn?}` | tutor, guide | A lesson card (stored as `ChatMessage.lesson`; always visible because it is the tool's arguments). With `checkIn` (default) it blocks until the learner presses Got it / Show me another example / Explain it differently / Let me try one, or types; returns `{choice, text, next}`. "Why does that work?" opens a branch instead. `outlineStep` moves the plan's marker. |
| `ask_learner` `{kind, prompt, choices?, answer?, askConfidence?, askThinking?}` | tutor, guide | Shows an inline widget; blocks until the learner replies; returns `{answer, confidence, thinking, stuck?, correct?, next?}` (`correct` when `answer` was given and matching can judge; `next` says how to teach). Refused with "Teach first: …" when the learner just said they don't know, was stuck or answered wrong and no `teach_step` or teaching text came since (see "Teach first" below). |
| `start_unit` `{unitId}` | tutor | Marks the unit started. |
| `make_quiz` `{kind, unitIds, count?, kinds?, difficulty?, instructions?}` | tutor, guide | Creates a quiz (the learner takes it in the Quiz view; the chat gets a link line). |
| `submit_questions` `{questions:[{unitId,kind,prompt,choices,answer,tolerance,explanation,objective,difficulty}]}` | quiz_writer | Delivers quiz questions. |
| `submit_grade` `{score, verdict, feedback}` | grader | Delivers a grade. |

Prompts live in `crates/cram-server/prompts/*.md` (`common`, `builder`, `tutor`, `guide`, `quiz_writer`, `grader`)
and are rendered with the course title, exam date and days left, and the chat's units.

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
| Dual coding | Agents draw mermaid diagrams and use KaTeX; rendered in chat. |
| Error log | Mistakes view; quiz answers they were sure about and got wrong become cards due within a day, "make cards from misses" for the rest; the tutor plans from the latest quiz (sure-and-wrong and their comments first); leeches routed to the tutor for rewriting. |
| Distributed practice planning | Planner spreads learning before the exam, reserves a mock exam and a consolidation day. |
| Short focused sessions | Session length setting; reviews end with a clear stop, no backlog guilt. |
