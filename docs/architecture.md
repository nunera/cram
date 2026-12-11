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
| PATCH `/courses/:id` | `CoursePatch` → `Course` (going Only me takes the course off the profile first and fails with the reason, changing nothing, when that can't be done; switching Question types to Multiple choice rewrites unfinished quizzes' typed questions in the background, keeping each original when a rewrite fails) |
| DELETE `/courses/:id` | → 204 (a listed course comes off the profile first, failing closed the same way) |
| POST `/quick` | multipart: `quick` (`NewQuickCram` JSON: topic, links), `file` (repeatable) → `QuickCram` (course, unit, Tutor chat). Every link is checked first; if anything fails nothing is left behind. Without an agent the chat waits and the topic stays in the unit's summary |
| GET `/courses/:id/graph` | → `CourseGraph` |
| POST `/courses/:id/sources` | multipart: `file` (repeatable), `kind` (SourceKind, optional; guessed from name) → `Source[]` |
| POST `/courses/:id/links` | `NewLink` → `Source` (kind Link; refused unless a public `http(s)` address, see "Links" below) |
| GET `/sources/:id/file` | → the file bytes (inline), or a redirect to a link's address (checked again) |
| DELETE `/sources/:id` | → 204 |
| POST `/sources/:id/accept` | → `Source` (lets agents open a link that came in an imported course) |
| POST `/links/check` | `NewLink` → `CheckedLink` (url, host): the one link check, before a course exists (New course and Quick cram say what's wrong as a link is added); 400 with the reason |
| POST `/hear` | `HearRequest` → `Heard` (course, subject, exam day and time, minutes a day, topics, worries, material hints) from the hearer worker; 503 when omp is off or can't hear it, and New course goes on without |
| POST `/tts` | `TtsRequest` → `audio/wav`: the Cat tutor's words in Piper's voice (`tts.rs`: `PIPER_BIN` or `piper` on PATH, voice `CRAM_VOICE` or the first `.onnx` in `<data>/voices/`; at most 2000 characters; recent clips cached in memory); 503 without Piper or a voice, and the stage falls back to the browser's voice |
| POST `/courses/:id/build` | `BuildRequest` (instructions, videos, card kinds, effort) → `Chat` (a Builder chat that reads all sources and builds the map) |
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
| POST `/courses/:id/quizzes` | `QuizConfig` → `Quiz` (status Writing; an agent writes questions of the kinds the course's Question types allow; `QuizChanged` when Ready/Failed) |
| GET `/quizzes/:id` | → `Quiz` |
| GET `/quizzes/:id/progress` | → `ProgressLine[]`: the writer's last 50 lines while the quiz is written (and after it failed, until the server restarts); each new one also arrives as `QuizProgress` |
| POST `/quizzes/:id/stop` | → `Quiz`: stops the writer (its omp is killed) and the quiz fails as stopped, keeping its progress log; a quiz Writing with no writer (the server restarted under it) fails the same way; one no longer Writing comes back unchanged. Deleting a quiz being written stops its writer too |
| POST `/quizzes/:id/start` | → `Quiz` (InProgress, started_at) |
| POST `/quizzes/:id/answer` | `AnswerInput` → `Answer` (`sure` 1–10 set before the reveal, required when the quiz asks how sure, except with `pass` "Not sure" / "I don't know", which store an empty response, score 0 and the marker; auto-graded now, or Pending and graded by an agent in the background; with feedback after each question the first answer stands, with feedback at the end it can change until Finish) |
| POST `/quizzes/:id/reflect` | `AnswerReflection` → `Answer` (the optional comment on an answer's feedback) |
| POST `/quizzes/:id/finish` | → `Quiz` (Grading until every answer is graded, then Done; a passed Checkpoint sets the unit's `mastered_at`, a passed Placement sets `tested_out`; sure misses become tutor-made cards with their choices) |
| DELETE `/quizzes/:id` | → 204 |
| GET `/courses/:id/plan` | → `Plan` |
| PUT `/courses/:id/overrides` | `DayOverride[]` → `Plan` |
| GET `/courses/:id/insights` | → `Insights` |
| PUT `/units/:id/flag` | `UnitFlagPatch` → `Unit` (Must cover / Not on my exam) |
| PUT `/units/:id/struggling` | `UnitStruggling` → `Unit` ("I'm struggling with this" on the unit panel; see [priming.md](priming.md) "Struggling") |
| `/courses/:id/priming`, `/priming/:id/…`, PATCH `/units/:id/prior` | Find what you know: see [priming.md](priming.md) |
| `/courses/:id/cram`, `/cram/:id/…`, `/courses/:id/sheet` | Crunch mode and the cram sheet: see [crunch.md](crunch.md) |
| GET `/courses/:id/chats` | → `Chat[]` |
| POST `/chats` | `NewChat` → `Chat` (a Tutor with no `unitIds` teaches any topic: titled "Learning <first message>", or "Tutor" until it attaches a unit) |
| PATCH `/chats/:id` | `{ title?: string, unitIds?: Id[] }` → `Chat` |
| DELETE `/chats/:id` | → 204 (every branch under it goes too: agents stopped, session files and their messages' pictures removed; open cram blocks forget it) |
| GET `/chats/:id/messages` | → `ChatMessage[]` (a learner message lists its `images`) |
| POST `/chats/:id/messages` | multipart: `message` (`SendMessage` JSON) + up to six `image` files → 202 (stream follows as events; while Working it is queued as a follow-up). Pictures are known by their bytes (PNG, JPEG, WebP, GIF; 10 MB each, 24 MB together), kept without metadata in `courses/<id>/chat-images/<message id>-<n>.<ext>` and sent to omp as the prompt's `images` (`ImageContent`: base64 `data` + `mimeType`); a model whose `input` lacks `image` gets a quiet line saying so. Text may be empty when there is a picture. The browser scales pictures to 2000 px and re-encodes them first (`web/src/lib/pictures.ts`) |
| GET `/chats/:id/images/:name` | → the picture (only a name one of this chat's messages lists) |
| POST `/chats/:id/stop` | → 204 |
| POST `/chats/:id/branch` | `BranchChat` → `Chat` (new chat, parent = this; omp session forked at that message, or seeded with the transcript while the parent waits on the learner; with an empty message it waits for the learner's question) |
| POST `/chats/:id/quiz/:quiz` | → 204 ("Learn with the tutor" after a quiz: CRAM tells the unit's open Tutor chat in its own voice, never as the learner) |
| POST `/widgets/:id/reply` | `WidgetReply` → 204 (answers an agent's `ask_learner`; a choice question is graded on the card at once with the key stored with the question, so it still grades after a restart; `stuck` instead of an answer climbs the stuck ladder) |
| POST `/lessons/:id/reply` | `LessonResponse` → 204 (a control under a `teach_step` lesson card; 409 once answered) |
| GET `/events` | SSE stream of `Event` (one JSON per `data:` line; `event: message`) |
| GET `/version` | → `BuildInfo` (`build`: a hash over every file of the embedded web build; `Cache-Control: no-store`). A tab remembers the build it booted with and asks again on focus, every minute while the event stream is up and when the stream reconnects; another build shows "CRAM was updated · Reload" at the top (`build.svelte.ts`). Never in the dev server or the demo |

Sharing routes (`/courses/:id/export`, `/courses/:id/publish`, `/courses/:id/update`, `/import/preview`,
`/import/:token` with an optional `ImportChoice { acceptLinks }`), the `.cram` bundle format (version 2 when it carries
links, in a separate `links.json`; readers accept 1 and 2 and an older CRAM says "made with a newer CRAM"), the
`cram-core::share` merge rules and the share service at `cram.songseeker.cc` (`share/`) are specified in
[sharing.md](sharing.md). So are the optional account routes (`/account…`, `/auth/start|status|signout`,
`/profile/…`, `/users/:id`, `/friends…` with invites and blocks, `/inbox…`, `/courses/:id/send`).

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

## The web app's shell

- **Sidebar** (`routes/c/[id]/(shell)/+layout.svelte`): the CRAM mark with search, share and the profile; the course
  as a block that switches courses; **Begin**; the sections; Collapse (`[`). Under 1140 px (or folded by hand) it
  floats as a slim rail of icons. On phones a top row holds the course and Begin and the sections move to a tab bar.
- **Begin** is the one entry point: it continues the last unfinished thing (a tutor lesson, a review, a quiz, Find
  what you know, a cram session), else starts today's first open plan item. Its arrow opens **What's next**: the
  units open now, by the server's unit status (so Auto unlocking is respected), in the planner's order, then the ones
  a step away; it never repeats what Begin already offers and shows no counts.
- **The agent dock** (`components/dock/`, state in `lib/dock.svelte.ts`) on the right: the course's chats and views
  (Find what you know) as tabs; sizes closed, beside the screen (drag its edge), half and half, and full screen;
  remembered per course on this computer. `/` opens it with the cursor in its box. Screens open things there with
  `ui.dock.open(…)`; on phones every open size is a full-screen layer. Quick cram lands in it.
- **Unit panel** (`components/map/UnitDrawer.svelte`): a head with status, marks, mastery and recall that never
  scrolls away, and three tabs: **About** (summary, objectives, **Needs first** / **Unlocks** with add and remove, why a
  locked unit is locked), **Your level** (what you knew, how it's holding, the struggling switch) and **Study** (every
  way to learn, check or prove it). The foot offers the one step that makes sense now.
- **Question types** (`CourseSettings.questionTypes`): Multiple choice (the default) or Mixed (typed, numeric, cloze,
  explain and problem questions too). Quizzes, the tutor and Find what you know follow it; the quiz sheet's type
  picker offers what Mixed allows.
- **Cat tutor** (an easter egg, `lib/cat/`): nine clicks on the CRAM mark within four seconds, or typing `meow`
  outside a text field, turns it on (confetti, a toast) or off; once found it has a switch in Look and the palette.
  While on, the accent turns round the hue wheel (`spinRainbow` in `dx/theme.svelte.ts`: a step 15 times a second,
  held while a pointer is down or the wheel turns, still under reduced motion; the map's baked glows keep the chosen
  accent) and every tutor chat the learner opens (`ui.dock.open`, a dock tab) shows on the cat's stage
  (`CatStage.svelte`) over the course: the same chat (`ChatSession`, shared with ChatView), the tutor's words written
  on a whiteboard as the cat says them with the Web Speech API (`teacher.svelte.ts`, `speakable.ts`), hopping per
  word; silent and paced by a clock where there is no speech. Esc goes back to the dock on that chat.

## Agents (omp RPC)

Each chat is one omp session, driven by an `omp --mode rpc --no-ui` child process:

```
omp --mode rpc --no-ui --no-title --no-skills --no-rules --no-context-files --no-extensions --no-lsp
    --cwd <data>/courses/<courseId>  --session-dir <data>/courses/<courseId>/chats
    --tools read,web_search  --system-prompt <prompt file for the role, rendered>
    [--model <course.settings.model>]  --thinking <effort level>  [--resume <chat.session_file>]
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
  is kept for `/review/check` latency (new_session between checks). The **hearer** (`hear.rs`, prompt `hearer.md`) reads
  what the learner said on New course's first step and answers with `submit_heard`; it runs before any course exists,
  so it has no sources, no course model and no built-in tools (`--no-tools`, `--thinking low`), and its arguments are
  checked (a real `examAt` today or later, minutes 0–600, lists cleaned) with one chance to fix them.
- **How long a worker may take** (`workers::Patience`): writers (quiz questions, priming questions, cram sheet, the
  multiple-choice rewrite) take as long as they need (`Unlimited`): a quiet agent is thinking, not stuck, so they end
  early only when omp's process exits (the error quotes its last stderr lines), the model reports an error, or the
  learner stops the quiz writer. Grading (90 s), checking (30 s) and the hearer (90 s), which someone waits on, keep
  one fixed deadline (`Within`).
- **Quiz writing progress** (`agent/progress.rs`): the quiz writer's frames become `ProgressLine`s, a thinking
  paragraph each, each built-in tool call in the words of its intent (`Reading Stewart §2.3 p. 95`), a running count
  while `submit_questions` streams (`Writing question 4 of 12`, counted on the streamed `unitId` keys; a count replaces
  the one before), and CRAM's own notes (started, sent back to be fixed, delivered). A quiz over 20 questions is
  written in batches of about 15 by one writer with no time limit (each batch told what is already written, a repeat
  sent back); each batch opens with a note (`Writing questions 16–30 of 100`), its count goes on from there, and the
  questions so far are stored on the Writing quiz so the page says how many are written (a stopped or failed quiz
  keeps none). Lines are kept in memory per quiz (last 50, dropped once the quiz is Ready) and streamed as
  `Event::QuizProgress`; the quiz page shows them under See progress, and on the failure page.
- Unavailable omp (not on PATH, no model): `AgentInfo.available = false` with the reason; every non-agent feature works.
- **Effort** (`Effort`: Low / Medium / Normal / Extra high / Max; the course default in `CourseSettings.effort`, per
  chat in `Chat.effort`, per run on builds and quizzes): always passed as `--thinking`, with Normal at omp's own
  default `high` so the steps really are ordered: Low → `low`, Medium → `medium`, Normal → `high`, Extra high →
  `xhigh`, Max → `max`. The old stored "more" (already `xhigh`) reads as Extra high. `AgentInfo.noThinking` lists
  models that ignore it, so the UI can say so. Migration 015 renamed the old Thinking setting (its "high" read as
  Normal).

### Host tools (JSON Schema params; results are JSON text)

| Tool | Roles | Does |
|---|---|---|
| `course_overview` | all | Course, exam date, days left, units with status/mastery/recall, prereqs, sources (id, name, kind, path). |
| `unit_detail` `{unitId}` | all | Unit, its cards, checkpoint history, its latest finished quiz in full (`latestQuiz`: `quiz::results` plus `comesBack` for sure misses already carded, counts per focus), weak objectives, recent mistakes and confident errors, its prior, Find what you know answers with notes, and the questions the learner said they're `struggling` with. |
| `learner_profile` | all | Calibration, recent mistakes, leeches, what is due, plan for today. |
| `create_units` `{units:[{key,title,summary,objectives,estMinutes,weight,module,sourceRefs:[{sourceId,locator}]}], prereqs:[{from,to}]}` | builder, guide | Creates units; `from`/`to` accept new keys or existing ids/titles. Cycles rejected per edge with a message. |
| `update_unit` `{unitId, ...UnitPatch, replaceSourceRefs?}` | builder, guide, tutor | Edits a unit; `sourceRefs` are added to the unit's own unless `replaceSourceRefs` is set. |
| `add_link` `{url, title, unitId?, locator?}` | builder, guide | Adds a public web page or video as a source (the one link check), and with `unitId` cites it on that unit. |
| `delete_unit` `{unitId}` | builder, guide | Removes it. |
| `link_prereqs` / `unlink_prereqs` `{edges:[{from,to}]}` | builder, guide | Edits edges. |
| `add_cards` `{unitId, cards:[{kind,front,back,explanation,hint,sourceLocator}]}` | all | Creates cards (Origin Agent). |
| `update_card` `{cardId, ...CardPatch}` | all | Rewrites a card (leech repair). |
| `set_outline` `{steps:[{title,objective,minutes?}], current?}` | tutor, guide | The lesson plan, pinned over the chat (one per chat, replaced in place; `current` is 1-based). |
| `teach_step` `{title, explanation, picture?, workedExample?:[{step,why}], objective, outlineStep?, checkIn?}` | tutor, guide | A lesson card (stored as `ChatMessage.lesson`; always visible because it is the tool's arguments). With `checkIn` (default) it blocks until the learner presses Got it / Show me another example / Explain it differently / Let me try one, or types; returns `{choice, text, next}`. "Why does that work?" opens a branch instead. `outlineStep` moves the plan's marker. |
| `ask_learner` `{kind, prompt, choices?, answer?, askConfidence?, askThinking?}` | tutor, guide | Shows an inline widget; blocks until the learner replies; returns `{answer, confidence, thinking, stuck?, correct?, next?}` (`correct` when `answer` was given and matching can judge; `next` says how to teach). Refused with "Teach first: …" when the learner just said they don't know, was stuck or answered wrong and no `teach_step` or teaching text came since (see "Teach first" below). |
| `start_unit` `{unitId}` | tutor | Marks the unit started. |
| `attach_unit` `{unitId}` | tutor | Links this chat to the unit it teaches (a Tutor started without one), so its cards, mastery and checkpoint land there; a chat still called "Tutor" takes the unit's name. Only units of the chat's course. |
| `make_quiz` `{kind, unitIds, count?, kinds?, difficulty?, instructions?}` | tutor, guide | Creates a quiz (the learner takes it in the Quiz view; the chat gets a link line). |
| `submit_questions` `{questions:[{unitId,kind,prompt,choices,answer,tolerance,explanation,objective,difficulty}]}` | quiz_writer | Delivers quiz questions. |
| `submit_grade` `{score, verdict, feedback}` | grader | Delivers a grade. |
| `submit_heard` `{course, subject, examAt, examLabel, minutesPerDay, topics, worries, materialHints}` | hearer | Delivers what the learner said about a new course. |

Prompts live in `crates/cram-server/prompts/*.md` (`common`, `builder`, `tutor`, `guide`, `quiz_writer`, `grader`, and
`hearer`, which stands alone with today's date)
and are rendered with the course title, exam date and days left, and the chat's units. A Tutor chat without a unit
also gets `tutor_open.md`: ask what to learn (or take the first message as the topic), find its unit and `attach_unit`.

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
