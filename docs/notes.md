# Unit notes

Each unit can have notes, written on demand from every page the unit cites and checked against those pages. The unit
page shows them under a bar of their parts, in three forms: **Detailed**, **Summary** and **Interactive**.

Code: `crates/cram-core/src/notes.rs` (grammar and checker), `crates/cram-core/src/pagemap.rs` (page maps),
`crates/cram-server/src/notes.rs` (the writer job), `crates/cram-server/src/pagemap.rs` (extracting and caching
pages), `crates/cram-server/prompts/notes_writer.md`, `web/src/lib/components/unit/notes.ts` (the same grammar on the
web) and the unit page's `UnitNotes`, `UnitParts`, `UnitGoals` (with `goals.ts`), `NotesBody`, `NotesExample`. Studying them:
`crates/cram-server/src/notes_study.rs`, `crates/cram-core/src/plan/shaky.rs`, `web/src/lib/components/unit/study.ts`
(highlights, the print sheet, the path's state), `StudyNotes`, `NotesPrint`, `PathPage`. Storage: migration 031
(`unit_notes`, `source_pages`), 034 (`notes_marks`, `notes_highlights`) and 044 (`notes_highlights.crossed_out`).

## Page map

Agents cite PDF pages (the reader counts those), while units and books name printed pages ("Stewart §3.5, pp.
208–215" is PDF pages 240–247). Once per PDF source CRAM makes a page map:

1. The text of every page, with poppler's `pdftotext` (`PDFTOTEXT_BIN`, else on `PATH`), cached in
   `<data>/courses/<courseId>/pages/<sourceId>.txt` (pages split by form feeds).
2. The printed label of every page: the PDF's own page labels when it has them (read with qpdf, `QPDF_BIN` or on
   `PATH`; optional), else the printed page numbers in each page's running head or foot. A number counts when pages
   nearby agree on the same offset (PDF page − printed page), so an exercise number never wins; pages between two
   numbered pages with one offset take it.
3. Where sections start: the first page with a heading or running head "3.5 Implicit Differentiation" (a page listing
   four sections or more is a contents page and doesn't count).

The map is made at startup for every PDF without one and after an upload, one book at a time, and again when the
file's size changes. The cram package and the dev shell put poppler and qpdf on CRAM's `PATH` (`flake.nix`).

Every agent's source list carries the map's summary ("page map (cite the PDF page): PDF 33–1214 = pp. 1–1182"), so the
tutor's and the writers' page citations land on the right PDF page. A scan (no text) or a book without readable page
numbers gets no map summary; its notes are written without page checks, and the unit page says so.

## Writing

"Generate notes" (and "Rewrite", which keeps the old notes until the new ones land) starts one writer per unit:

1. The unit's locators become PDF pages through the map (printed pages and ranges, else the sections named, start to
   next section), at most 30. Those pages' text goes into the writer's message, each headed "PDF page 241 = printed
   p. 209". Sources without page text (photos, links, scans) are listed for the writer to read itself.
2. The writer (`notes_writer.md`, the course's effort; its prompt includes how this learner learns, `{{learner}}`)
   answers with `submit_notes`: the Detailed notes in the grammar below.
3. The checker (code, not an AI) holds them to the book: every goal has a part, every part cites a page (when there are
   pages to cite), every quote is on the page its citation names, every printed-page label is that PDF page's label,
   no citation points past the book's end or to a source outside the course. Its list goes back to the writer once;
   after that the notes are kept with what is still wrong, and the page shows it.
4. A second, cheap call (`--thinking low`) shortens the Detailed notes into the Summary: the same parts and goals, one
   to three lines each. It reads the Detailed text, not the book.

Status (`writing` / `ready` / `failed` with the reason) is stored, so it survives reloads; notes left Writing when CRAM
closed fail with a reason at the next start. The writer's progress lines are kept in memory and streamed
(`NotesProgress`); `NotesChanged` says when to refetch.

The message has one seam for a textbook voice card (`notes::message`'s `voice`): the course keeps none yet.

## The block grammar

Markdown + KaTeX, with these on top. The Rust and web parsers read it the same way and give the same errors (with the
line), which go back to the writer as tool errors. Lines inside a code fence are never markers.

**Parts.** A part starts with `## <title> {goals 1, 3}` (or `{goal 2}`): the numbers are the unit's goals (its
objectives, 1-based) the part teaches. A part without `{goals …}` teaches no one goal (common mistakes). Nothing but
prose comes before the first part; notes without parts are refused.

**Citations.** `[p. 209](source:<sourceId>?page=241)`: the link text is the printed page, `page=` the 1-based PDF page.
With a quote, checked against that page's text: `[p. 209](source:<sourceId>?page=241 "the method of implicit
differentiation")`. A source without pages: `[Quiz 4 key](source:<sourceId>)`. Quotes are compared folded (no
whitespace, hyphens or dashes, lower case, ligatures expanded, curly quotes straight), as the reader finds card quotes.
On the page a citation peeks at its page (page peek, under Forms), its quote as the link’s tip.

**Worked example.** Steps one per numbered line, work then ` — ` and why (optional); an indented line continues the
step above it.

```
:::example Find $y'$ if $x^3 + y^3 = 6xy$.
1. $3x^2 + 3y^2 y' = 6y + 6xy'$ — chain rule on $y^3$, product rule on $6xy$
2. $y' = \dfrac{2y - x^2}{y^2 - 2x}$ — collect, factor, divide
:::
```

**Figure.** A ```figure block (the figure spec of `crates/cram-core/src/figure.rs`); one that won't draw is refused.

**Predict the output.** A fenced code block, then `:::output` and exactly what it prints, optionally `:::why`.

````
:::predict cpp
```cpp
int main() { int a = 4; std::cout << a; }
```
:::output
4
:::why
Nothing changed `a`.
:::
````

**Steps in order.** A method's steps, numbered in the right order (two or more).

```
:::order Implicit differentiation
1. Differentiate both sides
2. Collect the $y'$ terms
3. Factor and divide
:::
```

**Explain it back.** A prompt and the key points a good answer has, as a `-` list.

```
:::explain Why does every $y$-term pick up a $y'$?
- $y$ is a function of $x$
- the chain rule
:::
```

## Forms

- **Detailed**: every block, read in full (a figure drawn at its sliders' starting values, without the sliders).
- **Summary**: the shortened notes, same parts.
- **Interactive**: the Detailed notes, each block something to do (`web/src/lib/components/unit/notes/`):
  - **Worked example**: one step at a time (Next step, Show all, Start over).
  - **Figure**: its sliders show and redraw it as they are dragged.
  - **Predict the output**: the code and a box for what it prints; Reveal shows the output and the why, and says Right
    or Not quite. The guess is compared with the output line by line, spaces and tabs collapsed and blank lines at the
    ends dropped (`blocks.ts`, no AI).
  - **Steps in order**: the steps shuffled, the same way on every visit (seeded by their text) and never in the right
    order; tapping the next right one places it, a wrong tap is marked and places nothing; Show order places them all.
  - **Explain it back**: the question and a box; Check sends the answer and the key points to a grader
    (`explain_grader.md`, low effort, `POST /units/:id/notes/explain`, its tool `submit_points`), which says which
    points it covered; each point is then shown ticked or missed, with one line on what is missing. The key points stay
    hidden until then, or until Show key points.

In every form a citation with a page opens **page peek**: a small layer with that page's text from the page map's
cache (`GET /sources/:id/pages/:n`), the cited quote marked and scrolled into view (folded as the checker folds), and a
link that opens the PDF at the page. A modified click (new tab) opens the reader directly.

The chosen form is kept for every unit (`localStorage` `cram.notes.form`).

## On the unit page

A short head: the level chip (it opens the staircase under the head), the title, one line about the unit, the one step
to take now and **More** (the other steps, every way to study it, and Edit). Then the summary cut to two lines (More
shows the rest), **Goals · N** folded (open: each goal strong, shaky or new from your graded answers, as on the Exam
prep road; a goal the notes have a part for goes to it; open or folded is kept on this device, `cram.unit.goals`), and
a bar that stays on top: each part as a numbered pill (just Notes without notes), then Cards · N. A pill goes to its
place and flashes it; the pill of the place in view is marked; on a narrow screen the pills scroll sideways. Then the
notes (`#notes`, with the form switch, "Covers 3/3 goals · 5/5 quotes on their pages", Print, Rewrite, and what the
checker still flags) and the cards (`#cards`), folded under Cards · N until opened (its pill opens them; open or folded
is kept on this device, `cram.unit.cards`). The switch at the bar's end (and Settings › This device →
Narrow unit pages) puts the page in a centred column of readable line length, per device. More → "Notes → Quiz → Fix
→ Level" opens the four-step path.

## Studying the notes

**Got it / Shaky.** Every part ends with two small marks, in any form. A part is named by its title as written, so a
mark follows a part that keeps its title through a Rewrite; marks on titles the notes no longer have are not listed and
plan nothing. Clicking a lit mark takes it off. A unit with a part marked Shaky gets a **Shaky parts** step in the plan
(5 minutes a part, at most 15) just before the unit's next quiz in the plan (its checkpoint or a practice quiz on it),
else first thing today. The step opens the unit page at `#shaky`: the first shaky part in reading order. Got it on the
last shaky part clears it; that day the step stays on today, done.

**Your highlights, and crossing out.** Select words in the Detailed or Interactive notes and press Highlight, or Cross
out for what you don't need; click them (or select over them) and press Remove highlight or Take the line off. Either
is stored as its words and up to 32 characters either side, as read on the page (math as it shows), never as offsets.
It is found again by its words, white space aside; of several copies, the one whose surroundings match best. So a
Rewrite keeps every one whose words are still there, wherever they moved; a highlight whose words are gone is listed
under the Detailed notes, "Highlights no longer in the notes", with Remove (crossed-out words that are gone just go).
Both are drawn with the CSS Custom Highlight API, so the notes' own markup never changes.

**Ask tutor.** The bar over a selection has a third button, in the Summary too: it opens a new tutor chat on the unit in
the dock, with the passage on top and the cursor in its box. Nothing runs until a question is sent; the tutor then gets
the passage with it, and answers that before anything else. The passage is read off the page as Markdown
(`web/src/lib/passage.ts`), a formula or a figure whole and as it was written: `markdown.ts` leaves the TeX on a
formula (`data-tex`), a figure carries its source (`data-figure`). A selection in a chat is read the same way.

**Print with blanks.** Print (or the browser's own print on the unit page) puts the Detailed notes on paper, whatever
form is on screen: prose and figures as they are; a worked example keeps its first step and each step's why, its other
steps are blanks; a predict-the-output's output, an explain-it-back's key points (one blank each) and the order of
steps in order (shown mixed up and lettered, one blank for the order) are blanks too. Blanks are numbered in reading
order and answered on the last page. The print stylesheet shows only the sheet, black on white: no sky, sidebar or
dock.

**The four-step path** (`/c/:id/unit/:uid/path`): Notes → Quiz → Fix → Level N across the top, one screen each, for
working through a unit notes-then-quizzes. Notes is the unit's notes as on its page; Quiz starts Quiz me at the next
level or the checkpoint and opens it on the quiz page, whose result leads back to the path; Fix serves the ready twins
of the misses (docs/levels.md); Level is the staircase. Where the unit stands comes from its progress: at the notes
until a quiz on just the unit (checkpoint or practice, not a Fix) is started; at the quiz until it is done; at Fix
while misses wait for a twin answered right; then at the level. Every step shows done or current and opens with a
click; Back to the notes is on each. A plan's Notes step opens the path when the recipe starts with notes (Deep notes,
Solo, or the Notes first tweak).
