# Priming: "Find what you know"

A short adaptive session that finds what the learner already knows so teaching and the plan are sized to them. It
runs in the agent dock beside the map, which colours itself as the answers come in; dragging the dock to full screen
gives the focused layout. Contract types: `Familiarity`, `Prior`, `PriorSource`, `PrimingStatus`, `PrimingSession`,
`PrimingAnswer`, `PrimingNext`, `StrugglingWith`, … in `crates/contract/src/lib.rs` (§ priming); `Unit.prior`,
`Unit.struggling`, `Course.priming`, `CourseSettings.questionTypes`, `PlanItemKind::{Prime, ProveIt}`,
`Event::PrimingChanged`.

A course's **Pretest** option (`CourseSettings.pretest`, on by default) turns all of this off for that course: the
plan ignores priors and never suggests Find what you know or Prove it, the map, palette, F key and unit page don't
offer them, and agents can't make pretest or placement quizzes. Answers already given are kept and count again once it
is back on.

## Backwards compatibility (hard requirement)

Existing data must keep working and gain priming:

- Migration `003_priming.sql` only **adds**: `units.prior_json TEXT NULL`, `courses.priming TEXT NOT NULL DEFAULT
  'notStarted'`, and new tables (`priming_sessions`, `priming_questions`, `priming_answers`). No column changes or
  drops; old rows read as `prior = None`, `priming = NotStarted`.
- `prior = None` behaves exactly as before (a New unit, full plan time, normal checkpoint). A course that is never
  primed or is Skipped plans identically to today, plus at most one `Prime` suggestion.
- An existing course with units and `priming = NotStarted` is offered priming (map card, the map's own button,
  Begin, palette), even with progress: the session then only has the unproven rest to ask (mastered and tested-out
  units start settled). For existing courses the question bank is written when the learner presses Start (no silent
  agent spend).
- A first session never changes a unit that is mastered or tested out. Checking again asks about those too, and one it
  finds forgotten is back on the map to learn (§ "Checking again"). Cards with `reps > 0` keep their memory: priming
  only seeds cards that were never reviewed.
- Sharing: `prior` and priming sessions are progress, so they're never exported. The question bank can be
  ("Works without AI", `probes.json`, docs/sharing.md). An imported course arrives `NotStarted` (Skipped when taken
  as it is without ready-made questions; started at once with Edit it for me).
- Verified on a copy of the real library (`~/.local/share/cram/cram.db`, course MATH 151, 26 units, 148 cards): the
  migration applies, the course loads, its plan is unchanged before priming, and a full priming run works on it.
  Never run tests against the real data dir; copy it to a temp `--data`.

## Core (`cram-core::priming`, pure, deterministic)

```rust
pub struct BankQuestion { pub id: Id, pub unit_id: Id, pub tier: PrimingTier, pub kind: QuestionKind,
    pub prompt: String, pub choices: Vec<String>, pub answer: String, pub tolerance: f64,
    pub explanation: String, pub objective: String }
pub struct Outcome { pub question_id: Id, pub correct: bool, pub confidence: Option<Confidence>, pub dont_know: bool, pub not_sure: bool }

/// Initial beliefs of a first session: mastered/tested-out units start settled Known (source Proven); everything else
/// unknown.
pub fn start(view: &CourseView, scope: &[Id]) -> Vec<UnitBelief>;
/// Initial beliefs for checking again: as `start`, but the Proven units are unsettled, so they are asked about too.
pub fn check_again(view: &CourseView, scope: &[Id]) -> Vec<UnitBelief>;
/// Grades a bank question instantly (reuse quiz::auto_grade; Mcq/TrueFalse/Numeric only).
pub fn grade(q: &BankQuestion, response: &str) -> bool;
/// Applies one answer and propagates through the prerequisite graph (rules below).
pub fn update(beliefs: &mut [UnitBelief], view: &CourseView, q: &BankQuestion, o: &Outcome);
/// The next question, or None when every unit in scope is settled or the cap is hit.
pub fn next(beliefs: &[UnitBelief], view: &CourseView, bank: &[BankQuestion], asked: &[Id]) -> Option<Id>;
pub fn remaining_estimate(beliefs: &[UnitBelief], view: &CourseView) -> u32;
/// Final priors: unsettled/unreached units become New with source Unreached; Proven units no answer spoke against are
/// left out.
pub fn finish(beliefs: &[UnitBelief], now: Ms) -> Vec<(Id, Prior)>;
/// Plan learning minutes for a set of priors (used for plan_minutes_before/now).
pub fn learning_minutes(view: &CourseView, priors: &[(Id, Option<Familiarity>)]) -> u32;
/// "How sure are you?" (1–10, set before the reveal) read as the three levels the rules use: 1–4 Guess, 5–7 Unsure,
/// 8–10 Sure. `sure_level` checks the range and maps an optional rating.
pub fn confidence(sure: u8) -> Confidence;
```

Rules (per unit, tiers asked in the order Core → Recall or Stretch):
- **Core correct + Sure** → Known, settled (source Asked). Every unsettled ancestor → Known, settled, source Inferred.
- **Core correct + Guess/Unsure** → ask Stretch next; Stretch correct → Known; Stretch wrong → Partial (missed = the
  stretch question's objective). If no Stretch exists → Partial.
- **Core wrong** → ask Recall; Recall correct → Partial (missed = core objective); Recall wrong → New.
- **"I haven't learned this" or Recall wrong** → New, settled; every unsettled descendant → New, settled, Inferred.
- **"Not sure"** (seen it, can't answer it; weaker than a wrong answer, stronger than not learned) → Partial, settled,
  missing that question's objective (plus the Core one when it answers the Recall after a Core miss); spreads nowhere.
- **Sure + wrong** anywhere → recorded as a confident miss; the unit can't be Known from inference.
- **Mastered or tested out** (as of the answer, however long the session has been open): a right first answer holds it,
  however sure and whatever the tier; a miss counts as on any unit. Other units' answers never make it New.
- Inferred units can still be asked if the session has budget, but `next` prefers unasked, unsettled units.
- `next` picks the unsettled unit maximizing `weight × (1 + unsettled ancestors + unsettled descendants)` (it settles the
  most), ties broken by topo position nearest the middle of its chain, then id; asks that unit's next tier.
- Cap: `max(8, ceil(1.6 × sqrt(units in scope)) × 3)`, never more than 2 × units. 26 units → ≤ 27 questions; typical 12–20.
- Missing bank questions for a unit: skip that tier; a unit with no questions at all stays unsettled (→ Unreached/New).

## Effects of priors (core, used by server)

- `graph::unit_states`: a unit whose prior is `Known` counts as satisfied for gating (its dependents unlock), status
  `Known` until the Prove it quiz passes (→ `tested_out = true`, Mastered), so nothing lists it as left to learn.
  `Partial`/`New`: unchanged rules.
- `plan::build`:
  - Course `priming = NotStarted` with ≥ 1 unit that is neither mastered nor tested out: a `Prime` item (10 min,
    not counted toward the fit) first on today, whether or not some units are started or cards reviewed.
  - Known units (prior Known, not yet tested out): no Learn; one `ProveIt` item (5 min × units, min 10) on today or
    tomorrow, whichever has room; if the quiz already exists and is unfinished it is that quiz.
  - Partial: Learn time `max(10, round(0.4 × est))`, title "Refresh: <unit>"; checkpoint as normal.
  - New / None: unchanged.
- `fsrs::seed_known(mem: &Memory, now: Ms, p: &Params, exam: Option<Ms>, fuzz_seed: u64) -> Memory`: for a card with
  `reps == 0` in a Known unit, the memory after one Good review at `now` (phase Review), so it comes back spaced, not
  daily. Partial/New cards are untouched.

## Server

Migration 003 as above; 007 adds `priming_answers.sure` (1–10, NULL when not given) and
`priming_questions.flagged`; 010 adds `priming_answers.note` ('' when none); 015 renames `flagged` to `struggling`
(the data is kept: a flag was the same learner signal); 017 adds `units.marked_struggling` for the mark made on the
unit's page; 040 adds `priming_questions.flagged_in` and `flagged_at` for a question flagged as wrong or unclear.
Endpoints (`/api`):

| Method & path | Body → Response |
|---|---|
| POST `/courses/:id/priming` | `StartPriming` → `PrimingSession` (Preparing while the bank is written, then Ready with `current`) |
| GET `/courses/:id/priming` | → `PrimingSession \| null` (the open session, for resuming after reload) |
| GET `/priming/:id` | → `PrimingSession` |
| POST `/priming/:id/answer` | `PrimingAnswer` (the pick and `sure` 1–10, required unless `dontKnow` or `notSure`) → `PrimingSession` with `feedback` (right or wrong, the answer key, the explanation, the `sure` given); not counted yet, and a second answer to the same question returns the first |
| POST `/priming/:id/next` | `PrimingNext` (`questionId` of the answer on screen, optional `note` up to 2000 characters, trimmed) → `PrimingSession` (the answer counts; next `current`); sent twice it counts once |
| POST `/priming/:id/struggling` | `StrugglingWith` (`questionId`, `struggling`) → `PrimingSession` |
| POST `/priming/:id/questions/:qid/flag` | `QuestionFlag` (`flagged`) → `PrimingSession` (flags the question on screen, or takes a flag of this session off while it is open; `flagged` lists the session's flags) |
| POST `/priming/:id/rate` | `SelfRating` → `PrimingSession` (self-sort, or correcting a unit before finishing) |
| POST `/priming/:id/finish` | → `PrimingResult` (applies priors, seeds Known cards, creates the Prove it quiz, sets course priming Done); an answer still on screen counts first |
| POST `/priming/:id/abandon` | → 204 (course priming back to its previous state) |
| POST `/courses/:id/priming/skip` | → `Course` (priming Skipped) |
| PATCH `/units/:id/prior` | `PriorPatch` → `Unit` (map override; Known by hand → source SelfRated, still needs Prove it) |
| PUT `/units/:id/struggling` | `UnitStruggling` (`struggling`) → `Unit` (the unit page's switch, in its More menu; off clears the unit's mark and every question's) |

- **Question bank**: a `priming_writer` worker (prompt `prompts/priming_writer.md`, host tool
  `submit_priming_questions`) writes, per unit, one Recall, one Core and one Stretch question with distractors that are
  real misconceptions, the objective verbatim and an explanation. The kinds follow the course's **Question types**
  setting: Multiple choice (the default) asks Mcq only; Mixed allows Mcq, TrueFalse and Numeric. Changing the
  setting marks the bank stale so the next session asks the allowed kinds. Units are batched ~8 per worker, at most 2
  workers at once (respect the 3-process pool). The session becomes Ready as soon as the first batch lands; `next`
  only considers units whose bank exists; later batches arrive while the learner answers (`PrimingChanged`).
  Validation + one retry, like the quiz writer.
- **New courses**: when a Builder chat finishes its turn and the course is NotStarted, prefetch the bank in the
  background (the "your map's ready" card then starts instantly). Existing courses: written on Start.
- **How sure, before the reveal**: confidence after seeing the result is distorted and erases sure-but-wrong answers,
  which are the most valuable signal. So `answer` carries `sure` with the pick; the answer is graded and stored at
  once and shown back as `feedback` (a reload shows it again), and it moves beliefs only on `next`. **Good enough**
  while feedback shows counts that answer. Stored `confidence` is `cram_core::priming::confidence(sure)`, so the
  rules above read Sure as 8–10 and a sure miss is a confident miss. "Not sure" and "I haven't learned this yet"
  have no `sure`.
- **Struggling**: "I'm struggling with this" is the learner's signal, not a judgement on the question: the question
  stays in the bank and can be asked again. Marking stores `struggling = 1` on the question it was said on (the
  tutor sees where it got hard); the mark belongs to the unit, so every question of a marked unit comes back with
  `struggling: true`, and taking it back on any of them clears the whole unit. A unit never asked about can be marked
  from its panel (`PUT /units/:id/struggling`, `units.marked_struggling`); taking that back clears the unit's mark and
  its questions' marks too. `Unit.struggling` is true while the unit or any of its questions is marked: the plan
  moves the unit as early as its prerequisites allow, and `unit_detail` lists the marked
  questions under `struggling` so the tutor starts there. It is progress, so it is never shared.
- **Flag: wrong or unclear** (the ⋯ beside "I'm struggling with this"): the question is bad, unlike struggling. The
  question on screen is flagged from this session (`flagged_in`): an answer to it still on its feedback is dropped, so
  it never counts, and it is never asked again in any session (`fresh_bank` leaves it out; the tutor's priming answers
  too). When the session still needs its unit and an agent can write, the unit's unasked questions are deleted and
  written again, the writer shown the unit's flagged questions as what not to write; meanwhile the session asks other
  units, or waits Preparing. With no agent the unit's other questions go on. `PrimingSession.flagged` lists the
  session's flags in order; one comes off (Undo) while the session is open.
- **Self-sort**: mode SelfSort (or no agents and no question for any unit in scope): no bank; the session lists
  units; `rate` sets them (source SelfRated). Without agents, questions that exist (a shared course's ready-made ones)
  are still asked; units without any are sorted by hand once nothing is left to ask.
- **Checking again** (a whole-course session once priming is Done, or any session on chosen units): mastered and
  tested-out units are asked about like the rest. One whose question is missed after the quiz that proved it, or that
  the learner sets below Known by hand (in the session, on its result or with PATCH `/units/:id/prior`), loses
  `mastered_at` and `tested_out` and counts as not started, so the map and the plan have it to learn again;
  `PrimingResult.back` lists those a session took back. Never by inference, and never for a unit it didn't reach.
- **Finish**: write priors for units in scope (mastered and tested-out ones as above; a unit this session never reached
  keeps the level an earlier session or the learner gave it, so stopping a second session early never wipes the
  first), seed Known units' never-reviewed cards, create a `Placement`-kind quiz titled "Prove it" over the Known
  units (2 questions per unit, Immediate feedback off, pass mark = course mastery threshold) via the existing quiz
  writer, and return the result.
- **A placement quiz decides each unit it asked about** (`grade_placement`: Prove it, and any quiz of kind Placement):
  a unit whose own questions score ≥ the pass mark → `tested_out = true`, prior source Proven; below → prior Partial
  with the missed objectives, even if it was mastered, its seeded cards that are still unreviewed since seeding reset
  to New. The whole quiz's score decides no unit, and a unit it asked nothing about stays as it was.
- **Tutor**: `unit_detail` includes `prior` (level, missed objectives), the unit's confident misses, the priming
  answers with their notes, and the struggling questions; tutor prompt: Partial → teach only the missed objectives,
  then the checkpoint; New with a priming answer → skip the opening probe (it's done); struggling or confident misses
  → start there.
- **Builder**: after `create_units` on a NotStarted course, its final message ends with the offer (the UI shows the card).
- Events: `PrimingChanged` on every session change; `GraphChanged`/`PlanChanged`/`CardsChanged` on finish, prior
  patches and struggling.

## UI

- **Offer**: on the map of a NotStarted course with units: a card "The map's ready. Before I plan, let's find what
  you already know. About 10 minutes." with **Start** and **Skip, teach me everything**. On a course with progress
  it reads "You've started some of this. Find what you know for the rest, about N minutes." (N from the units left).
  Its cross hides it for the tab; an import ("Add to my CRAM" lands on the map with the card; the notice carries a
  **Find what you know** action) or an applied share update brings it back. Begin's first step is the `Prime` plan
  item.
- **Always there**: the map's top-right actions hold **Find what you know** (resumes an open session) or, once
  priming is Done, **Check what I still know**. Key `F` on any course screen; the palette lists it with the key.
- **Where it runs**: a `priming` view in the agent dock (`components/priming/PrimingDock.svelte`), opened at half
  width so the map shows on the left. While it is on screen the map colours its units by the open session (known, some
  of it, new, being asked now) and fades the units outside it (`mapCells`). The dock's sizes all work: side (compact
  layout), half, and full screen, which gives the focused one-column layout. There is no separate `/c/[id]/prime` page
  any more. Closing the dock keeps the session, and the map goes back to where each unit stands; Find what you know or
  Continue resumes it.
- **Question slide** (`PrimingQuestion.svelte`): the unit's name and **I'm struggling with this** (a toggle, on for
  every question of a marked unit, "Struggling with this unit"; pressed again it takes the unit's mark off) with the
  ⋯ beside it (**Flag: wrong or unclear**, on both slides; the dock's top line then reads "1 flagged · Undo"), the
  question large, then the choices as rows (`ChoiceList`: click or keys 1–9 pick, and the pick can change until the
  reveal; the button at a row's end or Shift 1–9 crosses a choice out, as in quizzes; a number answer is one big
  field), then **How sure are you?** on the dithered 1–10 rail (`SureRail`: ← → or a click; 1–4 reads as a guess,
  5–7 unsure, 8–10 sure), then **Check** (Enter). Side by side, the same size: **Not sure** (key N) and **I haven't
  learned this yet** (key 0), which answer at once with no how-sure.
- **Feedback slide**: right or not quite (or Not sure / Not learned yet) with "you said 9 / 10", the choices again
  with the right one purple with a check and a wrong pick orange, dashed, with a cross, why, "You were sure about this
  one: the tutor starts here" after a sure miss, and an optional note: "What did you know, and what didn't you?"
  (after "I haven't learned this yet": "What have you seen of this?"; after Not sure: "What part were you unsure
  about?"), which the tutor reads
  in `unit_detail`. While typing in it digits and Enter are text, Ctrl/Cmd Enter is Next, Esc leaves it. Then
  **Next** (Enter).
- **Foot**: "About N more", the live line "Plan: 14 h → 8 h 40 min so far", **Good enough, plan with this** at any
  time, and **Stop** (drops the session). Preparing: a Loader and "Writing questions for 26 units…", first question
  as soon as ready. Once nothing is left to ask and every unit has its level, the session finishes by itself, so a
  test taken to the end is always on the map; units left without a level (no questions for them) are listed first, to
  set by hand before planning.
- **Self-sort**: the same dock view; each unit with its objectives and Know it / Some / New buttons, in topo order,
  with the same foot.
- **Result**: in the dock, big numbers in Geist Pixel: how the units sorted, the plan change in one line (+ ready-by
  dates when there's an exam), the mastered units it put back to learn, "You were sure about these and they were off"
  with answer + explanation, **Change a unit's level**, **Go to my plan** and **Done**, and, if any Known, "Prove it is
  on your plan for today/tomorrow". On the map the units found known read Known, their whole card filled; the rest are
  left to learn, marked refresher when only some of it was missed.
- **Unit page**: its head carries a "known" or "struggling" mark; Edit has an **I'm struggling with this** switch
  for the whole unit; a unit you knew
  offers **Prove it** as its main step beside Learn; "Check what I still know" (Study) on the unit or its branch
  starts a scoped session beside the map. Quick cram units have no Prove it, Check what I still know or prior.
- **Question types** (Settings › Questions, and the quiz sheet's type picker): Multiple choice (default) or Mixed.
  Find what you know, quizzes and the tutor's questions follow it.
- Fixture: every screen works on `?fixture=1`.
