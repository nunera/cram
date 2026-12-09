<p align="center">
  <img src="docs/assets/hero.png" width="100%" alt="CRAM: learn it once, keep it until the exam. The pixel wordmark beside a small study map (Vectors and Dot & cross mastered, Partial derivatives being learned, Double integrals ready, Gradient, Lagrange and Divergence locked), above a dithered recall curve that drops toward a target line and jumps back up at each review, with the last review landing just before the exam.">
</p>

<p align="center">
  Drop in your syllabus and textbooks, set the exam date, and CRAM turns the course into a map of units you unlock one at a time.<br>
  Agents teach each unit, quizzes prove it, and spaced repetition keeps it in your head until the exam.
</p>

<p align="center">
  <img alt="Rust core" src="https://img.shields.io/badge/Rust-core%20%C2%B7%20axum%20%C2%B7%20SQLite-f3f4f0?style=flat-square&labelColor=141414&logo=rust&logoColor=f3f4f0">
  <img alt="Svelte 5" src="https://img.shields.io/badge/Svelte-5%20%C2%B7%20SvelteKit%203-f3f4f0?style=flat-square&labelColor=141414&logo=svelte&logoColor=f3f4f0">
  <img alt="Agents: oh-my-pi" src="https://img.shields.io/badge/agents-oh--my--pi%20RPC-e98066?style=flat-square&labelColor=141414">
  <img alt="Scheduler: FSRS-7" src="https://img.shields.io/badge/scheduler-FSRS--7%2C%20exam--aware-e98066?style=flat-square&labelColor=141414">
</p>

<p align="center">
  <a href="#how-it-works">How it works</a> ·
  <a href="#a-look-around">A look around</a> ·
  <a href="#why-it-studies-this-way">The learning science</a> ·
  <a href="#agents-wired-in">Agents</a> ·
  <a href="#run-it">Run it</a> ·
  <a href="#reference">Reference</a>
</p>

<br>

Finals week usually goes the same way. You reread the slides, it all feels familiar, and familiar feels like knowing it. Then the exam asks you to use the divergence theorem on a surface you've never seen, and it turns out you recognized it without being able to do it. The parts you studied first, three weeks ago, are already gone.

CRAM is built around what actually works instead. It reads your course material and breaks it into units with real prerequisites, so you learn things in an order that makes sense. A tutor agent teaches each unit by making you predict, answer and explain, not by handing you a summary. A checkpoint quiz has to pass before anything that depends on the unit opens up. After that, every card comes back right when your recall is about to drop below the target, and the scheduler knows when your exam is, so nothing lapses the week before.

<p align="center">
  <img src="docs/screenshots/map.jpg" width="100%" alt="The map for MATH 251: units grouped by module (Vectors and space, Vector functions, Partial derivatives, Multiple integrals, Vector calculus). Mastered units are filled with a coral dither, Lines and planes is fading in amber, Partial derivatives is being learned, Double integrals is ready with a coral outline, and the units after it are locked. Small circles next to Partial derivatives are its tutor chats. The top bar shows the final exam on Fri, Dec 18 in 11 days, 1 h 15 min planned today, and a Begin button for a 22-minute review.">
</p>
<p align="center"><sub>The map: what you know, what you're learning, and what it unlocks. Screenshots use a demo course.</sub></p>

<br>

## At a glance

<table>
  <tr>
    <td width="33%" valign="top">
      <b>Map</b><br>
      <sub>An agent reads the syllabus, textbook, slides and past exams and splits the course into units (one teachable idea each) linked by what you need to know first.</sub>
    </td>
    <td width="33%" valign="top">
      <b>Learn</b><br>
      <sub>A tutor agent finds where your understanding stops, then teaches one step at a time. It asks you to predict, checks each step, and writes cards for what you got wrong.</sub>
    </td>
    <td width="33%" valign="top">
      <b>Prove</b><br>
      <sub>Checkpoint quizzes you configure: how many questions, which kinds, difficulty, time limit, pass mark. Passing unlocks the next units.</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <b>Keep</b><br>
      <sub>FSRS-7 spaced repetition. A card shows up when you're about to forget it, never earlier, and every card gets one last review in the 36 hours before the exam.</sub>
    </td>
    <td width="33%" valign="top">
      <b>Plan</b><br>
      <sub>A day-by-day plan from today to the exam, fitted to the minutes you have. It saves room for a mock exam and a light last day, and tells you plainly when the time doesn't fit.</sub>
    </td>
    <td width="33%" valign="top">
      <b>Branch</b><br>
      <sub>Select any sentence an agent wrote and branch a new chat from it. The branch keeps the conversation up to that point and shows up on the map under its parent.</sub>
    </td>
  </tr>
</table>

<br>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/how-it-works-dark.png">
  <img src="docs/assets/how-it-works-light.png" width="100%" alt="Course material and the exam date go to a builder agent, which reads it all and makes the map of units and prerequisites. For each ready unit a tutor agent teaches it and writes cards, a checkpoint quiz proves it and unlocks the units that depend on it, and spaced review keeps the cards above the target recall, with one more review before the exam. Underneath, the plan lays out each day from today to the exam: learn, checkpoint, review, rest, a mock exam, a consolidation day, then the exam.">
</picture>

**You bring the course.** One screen: the course name, the exam date and time, how many minutes a day you have, and whatever material you've got. PDFs are fine; agents read them page range by page range.

**The builder reads it.** It starts with the syllabus (what's covered, what's weighted), then the textbook chapters, slides and past exams. Each unit gets three to six objectives written as things you can do ("compute the flux through a closed surface using the divergence theorem"), an honest time estimate, an exam weight from 1 to 3, and page references back into your files. Prerequisites are only added where B really can't be understood without A. You watch the map fill in while it works, and you can tell it to change anything.

**You learn a unit.** Open it and press *Learn with tutor*. The tutor asks a question or two first to see what you already know. If you clearly know it, it suggests the placement quiz instead of teaching you something twice. Otherwise it goes step by step: predict what happens, see the explanation, answer a check that needs reasoning, explain it back in your own words. Every question is multiple choice with a box to think out loud; once you pick, you see right away whether it was right, the right choice and why, and say how sure you were from 1 to 10, and the tutor reads all of it.

**You prove it.** When every objective has come up, the tutor offers the checkpoint. Pass it (80% by default) and the unit counts as mastered, so everything waiting on it unlocks.

**It stays.** The cards from that unit go into review. Each one comes back when its predicted recall falls to your target (90% by default), and the interval caps so you see it in the last 36 hours before the exam. Miss one and it returns later in the same session until you get it.

**Every day has a plan.** The planner lays units out in prerequisite order, forecasts how many reviews each day will bring, and fits it all into the minutes you said you have. Two days out there's a mock exam, and the last day is only review.

<br>

## A look around

### Agents that change your study state

<img src="docs/screenshots/agents.jpg" width="100%" alt="The map with the Double integrals unit open in a drawer: its summary, objectives, mastery and recall in words, buttons for Learn with tutor, Checkpoint quiz, Pretest, I already know this, Review this branch and Practice, and its prerequisite and source pages. On the right, the agent dock: a tree of chats (a Tutor chat for Partial derivatives with a branch called Why hold y fixed? under it, and the Builder chat), the tutor's line 'Added 3 cards to Partial derivatives', and an inline question asking for g sub y of e to the xy with four choices, a Guess-Unsure-Sure confidence rail and a your-thinking field.">

Every chat is a real [oh-my-pi](https://github.com/can1357/oh-my-pi) session. Agents don't just talk about your course: they call CRAM's tools to add units, link prerequisites, write and rewrite cards, create quizzes and ask you questions inline. Every tool call shows up in the chat as one quiet line, like "Added 3 cards to Partial derivatives", so you always know what changed. The chats sit on the map next to the units they're about, and branches hang off the chat they came from.

### Quick cram, for one thing

Not everything needs a course. **Quick cram** on Home asks one thing, what you want to go over, and takes anything you want to go from: pasted text, files, links. Then it opens a tutor chat on it straight away. It's the same tutor as everywhere else, with step-by-step lessons, inline questions, cards and quizzes, just aimed at that one topic for about twenty minutes. Behind it is a light course with no map, exam or plan to set up. It shows on Home marked *quick cram*, its cards come back for review like any others, and you delete it from its settings.

### Reviews at the forgetting point

<img src="docs/screenshots/review.jpg" width="100%" alt="A review card from Lines and planes, marked 'at the forgetting point': Equation of the plane through x0, y0, z0 with normal a, b, c, with the answer a(x − x0) + b(y − y0) + c(z − z0) = 0 revealed. Four grade buttons: Again (back soon), Good (back in 6 days), Hard (back in 3 days), Easy (back in 9 days), with their keys.">

Reviews take over the screen, one card at a time. Say how sure you are, recall the answer (or type it, and an agent grades explanations), then grade yourself. Each button tells you when the card will come back. Sessions mix units, so you have to work out which idea a card is asking about. There's no backlog counter. When a session is done it says so, lists anything you were sure about and still got wrong, and offers to have the tutor go over those.

### Quizzes you set up yourself

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/screenshots/quiz.jpg" alt="A checkpoint question for Partial derivatives, question 1 of 5 with a 15-minute timer: if f(x, y) = x³y², what is f sub xy, with four rendered choices, the second picked, and the confidence rail set to Unsure"></td>
    <td width="50%" valign="top"><img src="docs/screenshots/results.jpg" alt="Checkpoint results: 75% against an 80% pass mark, Not yet, with Make cards from my misses and Retake; a breakdown by objective; and each question with what you answered, the answer and why"></td>
  </tr>
</table>

There are five kinds: a **pretest** before you learn something (getting it wrong first makes the explanation stick), a **checkpoint** to master a unit, a **placement** quiz to test out of one, **practice** on anything you pick on the map, and a cumulative **mock exam** weighted the way the course is. You choose the count, difficulty (including *adaptive*, which goes after your weak objectives), time limit, pass mark, whether feedback comes after each question or only at the end, and anything else the question writer should know. Every question is multiple choice: with feedback after each one, clicking a choice is the answer and you see right away whether it was right, the right choice and why, then say how sure you were if you like and press Next. *Not sure* (N) and *I don't know* (0) under the choices count as wrong and show the right choice and why straight away. Older quizzes that asked for typed answers have their unanswered questions rewritten as multiple choice when they're opened. One button turns every miss into a card.

### A plan to exam day

<img src="docs/screenshots/plan.jpg" width="100%" alt="The Plan view: a note at the top saying the plan is 39 minutes short with a fix (add about 20 minutes on weekends or 5 a day), the mock exam date and why, and that lower-weight units are scheduled last. Below, day columns from Today through Thursday, each with its review count and minutes, Learn items for Partial derivatives and Chain rule, and checkpoints.">

The plan is recomputed every time something changes. A skipped day just moves the work forward, and nothing turns red. If the time you have isn't enough, it says how far short you are and what would fix it, and puts the lowest-weight units last so they're the ones that get dropped.

### What you actually know

<img src="docs/screenshots/insights.jpg" width="100%" alt="Insights: a dithered chart of predicted recall from today to the exam if you stopped reviewing, with the target line; calibration in words (when you guess you're right 49% of the time, when you're sure 93%); weakest objectives; and a mistakes list with confident errors first, each with Make a card and Ask the tutor.">

The forecast shows where your recall goes if you stop reviewing today, which is the reason the reviews are worth doing. Calibration tells you whether "sure" means anything when you say it. Mistakes are listed with the ones you were confident about first, because those are the ones worth fixing.

### Share a course with your class

<img src="docs/screenshots/share-page.jpg" width="100%" alt="The share page for MATH 251 at cram.songseeker.cc: the course name in pixel type, Engineering Mathematics III, shared by Michael, the final exam on Dec 14, a dithered recall curve, a note from Michael about which chapters it covers, Open in CRAM and Download .cram buttons, and the five modules listed on the right.">

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/screenshots/share-sheet.jpg" alt="The Share sheet after publishing ECEN 214: the share link with Copy, Open share page, revision 1 published just now, what it includes (whole course, quizzes, exam date, from Michael), Change what's included, Stop sharing this link, and Download .cram"></td>
    <td width="50%" valign="top"><img src="docs/screenshots/update-banner.jpg" alt="An imported ECEN 214 map with a banner at the top: Priya updated this course, 2 new units, 1 changed unit, 1 removed unit, 6 new cards, 14 changed cards, 1 removed card; revision 4; your progress and your own edits stay as they are; Apply and Later"></td>
  </tr>
</table>

Once one person has built a good map, the rest of the class shouldn't have to. Share a course as a `.cram` file, or publish it as a link on [cram.songseeker.cc](https://cram.songseeker.cc). You pick what goes in: the whole course or just a branch of the map, and whether to include quizzes, chats, the exam date and the source files. Files are off by default, since most textbooks aren't yours to hand out; page references always come along. Your own progress never leaves your machine.

Whoever opens the link presses **Open in CRAM**, sees what's in it, and gets the map and cards with fresh progress. When you fix a card or add a unit and publish an update, they get a banner and can apply it. Their reviews and checkpoint results stay, any card they edited keeps their version, and a unit you removed stays on their side if they'd already started it. The format and merge rules are in [`docs/sharing.md`](docs/sharing.md).

### On your phone

<table>
  <tr>
    <td width="25%" valign="top"><img src="docs/screenshots/review-phone.jpg" alt="A review card on a phone, asking how sure you are before showing the answer"></td>
    <td width="25%" valign="top"><img src="docs/screenshots/plan-phone.jpg" alt="The plan on a phone: the fit note and today's review and learning"></td>
    <td width="25%" valign="top"><img src="docs/screenshots/insights-phone.jpg" alt="Insights on a phone: the recall forecast and calibration"></td>
    <td width="25%" valign="top"><img src="docs/screenshots/results-phone.jpg" alt="Quiz results on a phone: score, pass mark and the breakdown by objective"></td>
  </tr>
</table>

Run CRAM on your laptop, bind it to your Tailscale address, and short reviews work from your phone.

<br>

## Why it studies this way

Most of these come from decades of memory research. Dunlosky et al. (2013) is a readable overview of which study techniques hold up.

| What the research says | What CRAM does |
| --- | --- |
| Testing yourself beats rereading (Roediger & Karpicke, 2006) | Reviews and quizzes are recall first; you can require typed answers. |
| Spacing beats massing, and the best gap depends on how long you need to remember (Cepeda et al., 2006) | FSRS-7 schedules each card at your target recall, with intervals capped by the exam date. |
| Relearning a missed item until you get it, across sessions, makes it last (Rawson, Dunlosky & Sciartelli, 2013) | A missed card comes back in the same session; a card you keep missing is flagged as a leech for the tutor to rewrite or split. |
| Mixing problem types beats blocking them (Rohrer & Taylor, 2007) | Sessions interleave units; quizzes pull from prerequisites; mock exams mix everything. |
| Don't move on until the basics are solid (Bloom, 1968) | Prerequisite gating, and a pass mark before a unit counts as mastered. |
| Trying before you're taught helps, even when you're wrong (Richland, Kornell & Kao, 2009) | Pretests, and the tutor's predict-first questions. |
| Producing an answer beats reading it (Slamecka & Graf, 1978) | Cloze cards, prediction prompts, explain-it-back questions. |
| Mistakes you were sure about get corrected best (Butterfield & Metcalfe, 2001) | Confidence before every reveal; sure-but-wrong answers are flagged and come back within a day. |
| Worked examples, then faded ones, then problems alone (Renkl & Atkinson, 2003) | How the tutor teaches procedures; problem cards carry full worked solutions. |
| Seeing a picture and the words together helps (dual coding) | Agents draw small diagrams; math renders properly everywhere. |

The scheduler is [FSRS-7](https://open-spaced-repetition.github.io/ts-fsrs/guide/model/fsrs-7), checked against the reference [fsrs-rs 7.0.0](https://github.com/open-spaced-repetition/fsrs-rs): on a fixed sequence of grades with fractional gaps, same-day reviews included, recall, stability, difficulty and intervals match to within 1e-4 at every step. It starts from the published default weights; once you have 1000 reviews across your courses it fits them to you, and keeps the fit only if it predicts your latest reviews better than the defaults.

<br>

## Agents, wired in

Each chat runs as an `omp --mode rpc` child process with a system prompt for its role and CRAM's tools registered as host tools.

| Role | Does | Tools |
| --- | --- | --- |
| Builder | Reads the sources, designs units and prerequisites, seeds cards | `course_overview` `create_units` `link_prereqs` `update_unit` `add_cards` … |
| Tutor | Teaches one unit: probe, predict, check, explain back, worked examples | `unit_detail` `learner_profile` `ask_learner` `add_cards` `update_card` `make_quiz` … |
| Guide | Answers anything about the course and can change anything; every branch is a Guide | all of the above |
| Quiz writer | Writes questions against the objectives and your sources | `submit_questions` |
| Grader | Scores explanations and problems against a model answer | `submit_grade` |

`ask_learner` puts a question card in the chat and waits for your answer, so a lesson feels like a conversation rather than a lecture. Branching uses omp's own session fork, so a branch really does start from the parent's exact history. At most three chat processes run at once (laptops have finite memory); idle ones close and resume from their session file when you come back.

Agents are optional. Without omp on your `PATH` CRAM says so in one calm line, and you can still build the map and write cards by hand, review and follow the plan. Quiz writing, tutoring and grading explanations are the parts that need an agent.

The prompts are plain Markdown in [`crates/cram-server/prompts/`](crates/cram-server/prompts/). Edit them and rebuild.

<br>

## Run it

CRAM runs on your own computer, either as a desktop app or as a small server you open in the browser. Both keep their library in the same place (`~/.local/share/cram`), so you can switch between them. The agents need [oh-my-pi](https://github.com/can1357/oh-my-pi) with a model set up.

### Desktop app (Linux)

- **Nix:** `nix run github:nunera/cram#cram-desktop`. Install omp yourself; the app uses the one on your `PATH`.
- **AppImage or .deb:** from [Releases](https://github.com/nunera/cram/releases), once one is published. They include omp (MIT licensed), and an `omp` on your `PATH` takes precedence. On NixOS, use the Nix line above instead.
- **From source:** with the Tauri CLI (`cargo install tauri-cli --version '^2' --locked`) and the [Tauri Linux dependencies](https://v2.tauri.app/start/prerequisites/#linux), or inside `nix develop`:

  ```bash
  cd apps/desktop
  cargo tauri build          # builds the UI first; AppImage and .deb land in target/release/bundle/
  ```

The app runs the server inside itself on `127.0.0.1:7357` (or a free port if that one is busy) and stops it, agents included, when you close the window. If `cram` is already running from a terminal, the app opens a window on that one instead. **Open in CRAM** on a share page opens the app through its `cram://` link. Set `CRAM_DATA` to use a different library folder and `CRAM_PORT` to use a different port.

### Command line

You need Rust 1.96 or newer and Node 22.17+ with pnpm. With Nix, `nix run github:nunera/cram` does all of this.

```bash
# from a checkout of this repo
(cd web && pnpm install && pnpm build)        # the UI gets embedded into the binary
cargo build --release -p cram-server
./target/release/cram --open                  # http://127.0.0.1:7357
```

| Flag | Default | |
| --- | --- | --- |
| `--port` | `7357` | |
| `--listen` | `127.0.0.1` | Use your Tailscale IP to reach it from your phone. There's no login, so anyone who can reach the address can use it. |
| `--data` | `$CRAM_DATA`, else `$XDG_DATA_HOME/cram`, else `~/.local/share/cram` | SQLite database, uploaded sources, agent sessions |
| `--open` | off | Opens the browser once it's listening |

`OMP_BIN` points at a different omp executable.

<br>

## Reference

<details>
<summary><b>Layout</b></summary>

| Path | What |
| --- | --- |
| [`crates/contract`](crates/contract/src/lib.rs) | Every type that crosses the wire. TypeScript bindings are generated from it into `web/src/lib/api/bindings.ts`. |
| [`crates/cram-core`](crates/cram-core/src) | Pure logic, no IO and no clock: FSRS-7, unit states and gating, review sessions, quiz grading and allocation, the planner, insights. |
| [`crates/cram-server`](crates/cram-server/src) | The `cram` binary: SQLite storage, the HTTP API and event stream, the omp driver, host tools, quiz and grading workers, the embedded UI. |
| [`web`](web/src) | SvelteKit static SPA. The dither look is ported from Puppy's lab into `src/lib/dx/`. |
| [`docs/architecture.md`](docs/architecture.md) | The design: core API, planner rules, every HTTP route, the agent protocol and host tools. |
| [`share`](share/src) | The share service: a Cloudflare Worker with R2 storage behind `cram.songseeker.cc`. See [`docs/sharing.md`](docs/sharing.md). |

</details>

<details>
<summary><b>Develop</b></summary>

```bash
cargo run -p cram-server -- --data /tmp/cram-dev    # API on :7357
cd web && pnpm dev                                  # UI on :5173, proxies /api
cargo run -p xtask -- bindings                      # after changing crates/contract
cargo test -p cram-core                             # scheduler, graph, sessions, quizzes, planner
cd web && pnpm check
```

`http://127.0.0.1:5173/?fixture=1` runs the UI on a built-in demo course without the server. It's marked *Demo data* on screen and isn't part of production builds.

The README art lives in [`docs/assets/src/`](docs/assets/src/) as HTML pages that use the app's fonts and Bayer dither. Render them with `playwright-cli run-code --filename=docs/assets/src/render.js`.

</details>

<details>
<summary><b>Defaults</b></summary>

| Setting | Default |
| --- | --- |
| Target recall | 90% |
| Minutes per day | 60 on weekdays, 90 on weekends |
| Checkpoint pass mark | 80% |
| Gating | Strict (locked until prerequisites are mastered) |
| New cards per day | 20 |
| Mock exam | 2 days before the exam, 30 questions, 90 minutes |
| Learning steps | 1 min, 10 min; relearning 10 min |
| Leech | 6 lapses, then the tutor rewrites the card |

All of these are per course, in Settings.

</details>
