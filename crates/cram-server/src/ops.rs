//! Domain operations shared by the HTTP API and the agents' host tools. Each persists, then emits its events.

use contract::*;
use cram_core::{fsrs, graph, insights, plan, quiz, readiness, session};
use rusqlite::Connection;

use crate::app::{App, Snapshot, clock, new_id, now_ms};
use crate::db;
use crate::error::{ApiErr, ApiResult};
use crate::links;
use crate::priming;
use crate::share;

pub const LOOP_MESSAGE: &str = "That would make a loop";
/// The longest quote a card's provenance keeps; a longer one is cut (its start still finds the passage).
pub const QUOTE_MAX: usize = 300;

pub fn default_settings() -> CourseSettings {
    CourseSettings {
        target_retention: 0.9,
        mastery_threshold: 0.8,
        gating: Gating::Strict,
        new_cards_per_day: 20,
        session_minutes: 20,
        mock_exam_days_before: 2,
        ask_confidence: true,
        typed_answers: false,
        model: String::new(),
        effort: contract::Effort::Normal,
        question_types: contract::QuestionTypes::MultipleChoice,
        look: None,
        flashcards: true,
        pretest: true,
    }
}

fn check_settings(s: &CourseSettings) -> ApiResult<()> {
    if !(0.70..=0.97).contains(&s.target_retention) {
        return Err(ApiErr::bad("Target retention must be between 0.70 and 0.97."));
    }
    if !(0.0..=1.0).contains(&s.mastery_threshold) {
        return Err(ApiErr::bad("The mastery threshold must be between 0 and 1."));
    }
    if s.session_minutes == 0 {
        return Err(ApiErr::bad("A session needs at least one minute."));
    }
    Ok(())
}

fn check_title(title: &str, what: &str) -> ApiResult<()> {
    if title.trim().is_empty() {
        return Err(ApiErr::bad(format!("{what} needs a title.")));
    }
    Ok(())
}

fn check_weight(weight: u8) -> ApiResult<()> {
    if !(1..=3).contains(&weight) {
        return Err(ApiErr::bad("Weight is 1 (minor) to 3 (central)."));
    }
    Ok(())
}

impl App {
    pub(crate) fn graph_changed(&self, course_id: &str) {
        self.emit(Event::GraphChanged { course_id: course_id.to_owned() });
        self.emit(Event::PlanChanged { course_id: course_id.to_owned() });
    }

    pub(crate) fn cards_changed(&self, course_id: &str, unit_id: Option<&str>) {
        self.emit(Event::CardsChanged { course_id: course_id.to_owned(), unit_id: unit_id.map(str::to_owned) });
    }

    // ───────────────────────────── courses ─────────────────────────────

    pub async fn create_course(&self, input: NewCourse) -> ApiResult<Course> {
        check_title(&input.title, "A course")?;
        let settings = input.settings.unwrap_or_else(default_settings);
        check_settings(&settings)?;
        let course = Course {
            id: new_id(),
            title: input.title.trim().to_owned(),
            subject: input.subject,
            exam_at: input.exam_at,
            exam_label: if input.exam_label.trim().is_empty() { "Final exam".to_owned() } else { input.exam_label },
            settings,
            created_at: now_ms(),
            origin: None,
            share: None,
            priming: PrimingStatus::NotStarted,
            visibility: input.visibility.unwrap_or_default(),
            quick: false,
        };
        for dir in [self.sources_dir(&course.id), self.chats_dir(&course.id), self.prompts_dir(&course.id)] {
            tokio::fs::create_dir_all(dir).await?;
        }
        let c = course.clone();
        self.db.call(move |db| db::insert_course(db, &c)).await?;
        self.emit(Event::CourseChanged { course_id: course.id.clone() });
        Ok(course)
    }

    /// Changes a course. Going to Only me takes a published course off the profile first and changes nothing if that
    /// fails; any other change to what the listing shows is queued for the background.
    pub async fn patch_course(&self, id: String, p: CoursePatch) -> ApiResult<Course> {
        let cid = id.clone();
        let before = self.db.call(move |c| db::course(c, &cid)).await?;
        if p.visibility == Some(Visibility::Private) && before.visibility != Visibility::Private {
            self.unlist_first(&before).await?;
        }
        let (course, relist) = self
            .db
            .call(move |c| {
                let mut x = db::course(c, &id)?;
                let listed_before = (x.visibility, x.title.clone(), x.subject.clone());
                if let Some(t) = p.title {
                    check_title(&t, "A course")?;
                    x.title = t.trim().to_owned();
                }
                if let Some(s) = p.subject {
                    x.subject = s;
                }
                if let Some(at) = p.exam_at {
                    x.exam_at = Some(at);
                }
                if p.clear_exam == Some(true) {
                    x.exam_at = None;
                }
                if let Some(l) = p.exam_label {
                    x.exam_label = l;
                }
                if let Some(s) = p.settings {
                    check_settings(&s)?;
                    x.settings = s;
                }
                if let Some(v) = p.visibility {
                    x.visibility = v;
                }
                db::update_course(c, &x)?;
                // What the profile listing shows changed (going private was done above).
                let relist = x.share.is_some()
                    && listed_before != (x.visibility, x.title.clone(), x.subject.clone())
                    && x.visibility != Visibility::Private;
                Ok((share::course_out(c, x)?, relist))
            })
            .await?;
        if relist {
            self.queue_listing(&course.id, db::ListingAction::Put).await?;
        }
        self.emit(Event::CourseChanged { course_id: course.id.clone() });
        self.emit(Event::PlanChanged { course_id: course.id.clone() });
        Ok(course)
    }

    pub async fn graph(&self, course_id: String) -> ApiResult<CourseGraph> {
        self.db
            .call(move |c| {
                let s = Snapshot::load(c, &course_id)?;
                let clk = clock();
                let states = graph::unit_states(&s.view(), clk);
                let readiness = readiness::build(&s.view(), &s.quizzes, &db::tutor_checks(c, &course_id)?, clk);
                Ok(CourseGraph {
                    sources: db::sources(c, &course_id)?,
                    states,
                    readiness,
                    chats: db::chats(c, &course_id)?.into_iter().map(|r| r.chat).collect(),
                    course: share::course_out(c, s.course)?,
                    units: s.units,
                    prereqs: s.prereqs,
                    map_built_at: db::map_built_at(c, &course_id)?,
                })
            })
            .await
    }

    // ───────────────────────────── sources ─────────────────────────────

    /// Adds a web page or video as a Link source: no file, its public `http(s)` address (normalised by
    /// [`links::check`]) in `path`; agents read it with `read`.
    pub async fn add_link(&self, course_id: String, input: NewLink) -> ApiResult<Source> {
        let source = link_source(&course_id, &input)?;
        let s = source.clone();
        self.db
            .call(move |c| {
                db::course(c, &s.course_id)?;
                db::insert_source(c, &s)
            })
            .await?;
        self.emit(Event::GraphChanged { course_id: source.course_id.clone() });
        Ok(source)
    }

    /// The learner allows agents to open a link that came in an imported course.
    pub async fn accept_source(&self, id: String) -> ApiResult<Source> {
        let s = self.db.call(move |c| db::accept_source(c, &id)).await?;
        self.emit(Event::GraphChanged { course_id: s.course_id.clone() });
        Ok(s)
    }

    /// The learner flags a source as a priority or comments on it, for the agents (`db::set_source_marks`).
    pub async fn patch_source(&self, id: String, p: SourcePatch) -> ApiResult<Source> {
        let note = p.note.map(|n| n.trim().to_owned());
        if note.as_ref().is_some_and(|n| n.chars().count() > crate::priming::NOTE_MAX) {
            return Err(ApiErr::bad(format!("Keep the comment under {} characters.", crate::priming::NOTE_MAX)));
        }
        let s = self
            .db
            .call(move |c| {
                let s = db::source(c, &id)?;
                // a link is read by its address and a file from disk: neither can become the other
                if p.kind.is_some_and(|k| (k == SourceKind::Link) != (s.kind == SourceKind::Link)) {
                    return Err(ApiErr::bad(if s.kind == SourceKind::Link {
                        "A link stays a link."
                    } else {
                        "A file can't become a link. Add web addresses as links."
                    }));
                }
                db::set_source_marks(c, &id, p.priority, note.as_deref(), p.kind)
            })
            .await?;
        self.emit(Event::GraphChanged { course_id: s.course_id.clone() });
        Ok(s)
    }

    // ───────────────────────────── units ─────────────────────────────

    pub async fn create_unit(&self, course_id: String, input: UnitInput) -> ApiResult<Unit> {
        check_title(&input.title, "A unit")?;
        check_weight(input.weight)?;
        let unit = Unit {
            id: new_id(),
            course_id,
            title: input.title.trim().to_owned(),
            summary: input.summary,
            objectives: input.objectives,
            est_minutes: if input.est_minutes == 0 { 45 } else { input.est_minutes },
            weight: input.weight,
            source_refs: input.source_refs,
            module: input.module,
            pos: None,
            tested_out: false,
            mastered_at: None,
            started_at: None,
            prior: None,
            struggling: false,
            created_at: now_ms(),
        };
        let u = unit.clone();
        self.db
            .call(move |c| {
                db::course(c, &u.course_id)?;
                db::insert_unit(c, &u)
            })
            .await?;
        self.graph_changed(&unit.course_id);
        Ok(unit)
    }

    pub async fn patch_unit(&self, id: String, p: UnitPatch) -> ApiResult<Unit> {
        let unit = self
            .db
            .call(move |c| {
                let mut u = db::unit(c, &id)?;
                apply_unit_patch(&mut u, p)?;
                db::update_unit(c, &u)?;
                Ok(u)
            })
            .await?;
        self.graph_changed(&unit.course_id);
        Ok(unit)
    }

    pub async fn delete_unit(&self, id: String) -> ApiResult<Unit> {
        let unit = self
            .db
            .call(move |c| {
                let u = db::unit(c, &id)?;
                let tx = c.transaction()?;
                db::delete_unit(&tx, &u)?;
                tx.commit()?;
                Ok(u)
            })
            .await?;
        self.graph_changed(&unit.course_id);
        self.cards_changed(&unit.course_id, Some(&unit.id));
        Ok(unit)
    }

    pub async fn start_unit(&self, id: String) -> ApiResult<Unit> {
        let (unit, changed) = self
            .db
            .call(move |c| {
                let mut u = db::unit(c, &id)?;
                if u.started_at.is_some() {
                    return Ok((u, false));
                }
                u.started_at = Some(now_ms());
                db::update_unit(c, &u)?;
                Ok((u, true))
            })
            .await?;
        if changed {
            self.graph_changed(&unit.course_id);
        }
        Ok(unit)
    }

    /// "I'm struggling with this" on a whole unit, or taking it back (`db::set_unit_struggling`).
    pub async fn set_unit_struggling(&self, id: String, p: UnitStruggling) -> ApiResult<Unit> {
        let unit = self
            .db
            .call(move |c| {
                db::unit(c, &id)?;
                db::set_unit_struggling(c, &id, p.struggling)?;
                db::unit(c, &id)
            })
            .await?;
        self.graph_changed(&unit.course_id);
        Ok(unit)
    }

    // ───────────────────────────── prereqs ─────────────────────────────

    pub async fn link(&self, p: Prereq) -> ApiResult<()> {
        let course_id = self.db.call(move |c| link_in(c, &p)).await?;
        self.graph_changed(&course_id);
        Ok(())
    }

    pub async fn unlink(&self, p: Prereq) -> ApiResult<()> {
        let course_id = self
            .db
            .call(move |c| {
                let u = db::unit(c, &p.to)?;
                db::delete_prereq(c, &p)?;
                Ok(u.course_id)
            })
            .await?;
        self.graph_changed(&course_id);
        Ok(())
    }

    // ───────────────────────────── cards ─────────────────────────────

    pub async fn list_cards(&self, course_id: String, unit: Option<String>) -> ApiResult<Vec<Card>> {
        self.db
            .call(move |c| match unit {
                Some(u) => db::unit_cards(c, &u),
                None => {
                    db::course(c, &course_id)?;
                    db::cards(c, &course_id)
                }
            })
            .await
    }

    pub async fn create_cards(&self, unit_id: String, inputs: Vec<CardInput>, origin: Origin) -> ApiResult<Vec<Card>> {
        for i in &inputs {
            if i.front.trim().is_empty() {
                return Err(ApiErr::bad("A card needs a front."));
            }
        }
        let now = now_ms();
        let (course_id, cards) = self
            .db
            .call(move |c| {
                let unit = db::unit(c, &unit_id)?;
                if !db::course(c, &unit.course_id)?.settings.flashcards {
                    return Err(ApiErr::conflict("Flashcards are off for this course. Turn them on in its settings."));
                }
                let tx = c.transaction()?;
                let mut out = Vec::with_capacity(inputs.len());
                for i in inputs {
                    let card = Card {
                        id: new_id(),
                        unit_id: unit.id.clone(),
                        kind: i.kind,
                        front: i.front,
                        back: i.back,
                        explanation: i.explanation,
                        hint: i.hint,
                        source_locator: i.source_locator,
                        provenance: i.provenance.map(|p| checked_provenance(&tx, &unit.course_id, p)).transpose()?,
                        memory: fsrs::new_memory(now),
                        suspended: false,
                        leech: false,
                        origin,
                        created_at: now,
                    };
                    db::insert_card(&tx, &unit.course_id, &card)?;
                    out.push(card);
                }
                tx.commit()?;
                Ok((unit.course_id, out))
            })
            .await?;
        let unit_id = cards.first().map(|c| c.unit_id.clone());
        self.cards_changed(&course_id, unit_id.as_deref());
        self.graph_changed(&course_id);
        Ok(cards)
    }

    pub async fn patch_card(&self, id: String, p: CardPatch) -> ApiResult<Card> {
        let (course_id, card) = self
            .db
            .call(move |c| {
                let course_id = db::card_course(c, &id)?;
                let mut x = db::card(c, &id)?;
                if let Some(v) = p.front {
                    x.front = v;
                }
                if let Some(v) = p.back {
                    x.back = v;
                }
                if let Some(v) = p.explanation {
                    x.explanation = v;
                }
                if let Some(v) = p.hint {
                    x.hint = v;
                }
                if let Some(v) = p.kind {
                    x.kind = v;
                }
                if let Some(v) = p.suspended {
                    x.suspended = v;
                }
                if let Some(v) = p.provenance {
                    x.provenance = Some(checked_provenance(c, &course_id, v)?);
                }
                db::update_card(c, &x)?;
                Ok((course_id, x))
            })
            .await?;
        self.cards_changed(&course_id, Some(&card.unit_id));
        Ok(card)
    }

    pub async fn delete_card(&self, id: String) -> ApiResult<()> {
        let (course_id, unit_id) = self
            .db
            .call(move |c| {
                let course_id = db::card_course(c, &id)?;
                let card = db::card(c, &id)?;
                db::delete_card(c, &id)?;
                Ok((course_id, card.unit_id))
            })
            .await?;
        self.cards_changed(&course_id, Some(&unit_id));
        self.graph_changed(&course_id);
        Ok(())
    }

    // ───────────────────────────── review ─────────────────────────────

    pub async fn queue(&self, q: ReviewQuery) -> ApiResult<ReviewQueue> {
        self.db
            .call(move |c| {
                let s = Snapshot::load(c, &q.course_id)?;
                let logs = db::logs(c, &q.course_id)?;
                let clk = clock();
                let seen = session::new_seen_on(&logs, &s.cards, &clk.today(), clk);
                Ok(session::queue(&s.view(), &q, seen, clk))
            })
            .await
    }

    pub async fn grade(&self, input: GradeInput) -> ApiResult<GradeResult> {
        let (course_id, result, started) = self
            .db
            .call(move |c| {
                let course_id = db::card_course(c, &input.card_id)?;
                let course = db::course(c, &course_id)?;
                let card = db::card(c, &input.card_id)?;
                let mut unit = db::unit(c, &card.unit_id)?;
                let clk = clock();
                let weights = db::weights(c)?;
                let (card, log, result) = session::grade(&card, unit.weight, &input, &course, &weights, clk, new_id());
                let tx = c.transaction()?;
                db::update_card(&tx, &card)?;
                db::insert_log(&tx, &course_id, &log)?;
                crate::levels::record_review(&tx, &card, &log)?;
                let started = unit.started_at.is_none();
                if started {
                    unit.started_at = Some(clk.now);
                    db::update_unit(&tx, &unit)?;
                }
                tx.commit()?;
                Ok((course_id, result, started))
            })
            .await?;
        self.cards_changed(&course_id, Some(&result.card.unit_id));
        if started {
            self.emit(Event::GraphChanged { course_id: course_id.clone() });
        }
        self.emit(Event::PlanChanged { course_id });
        Ok(result)
    }

    // ───────────────────────────── plan and insights ─────────────────────────────

    pub async fn plan(&self, course_id: String) -> ApiResult<Plan> {
        self.db.call(move |c| plan_in(c, &course_id)).await
    }

    pub async fn insights(&self, course_id: String) -> ApiResult<Insights> {
        self.db
            .call(move |c| {
                let s = Snapshot::load(c, &course_id)?;
                let logs = db::logs(c, &course_id)?;
                Ok(insights::build(&s.view(), &logs, &s.quizzes, clock()))
            })
            .await
    }

    // ───────────────────────────── quizzes (non-agent parts) ─────────────────────────────

    pub async fn start_quiz(&self, id: String) -> ApiResult<Quiz> {
        let quiz = self
            .db
            .call(move |c| {
                let mut q = db::quiz(c, &id)?;
                match q.status {
                    QuizStatus::Ready => {
                        q.status = QuizStatus::InProgress;
                        q.started_at = Some(now_ms());
                        db::update_quiz(c, &q)?;
                    }
                    QuizStatus::InProgress => {}
                    QuizStatus::Writing => return Err(ApiErr::conflict("The questions are still being written.")),
                    QuizStatus::Failed => return Err(ApiErr::conflict("This quiz could not be written.")),
                    QuizStatus::Grading | QuizStatus::Done => {
                        return Err(ApiErr::conflict("This quiz is already finished."));
                    }
                }
                Ok(q)
            })
            .await?;
        self.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id.clone() });
        Ok(quiz)
    }

    /// Finishes a quiz whose answers are all graded: score, pass, and the unit effects of a passed checkpoint or of a
    /// placement, which decides each unit it asked about. Returns the quiz; emits its events.
    pub async fn settle_quiz(&self, id: String) -> ApiResult<Quiz> {
        let quiz = self.db.call(move |c| settle_in(c, &id)).await?;
        self.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id.clone() });
        if quiz.status == QuizStatus::Done {
            // Checkpoint scores feed mastery, passed or not.
            self.graph_changed(&quiz.course_id);
            // A placement can put seeded cards back to New; sure misses became cards.
            if quiz.config.kind == QuizKind::Placement || !quiz::sure_misses(&quiz).is_empty() {
                self.cards_changed(&quiz.course_id, None);
            }
        }
        Ok(quiz)
    }

    pub async fn delete_quiz(&self, id: String) -> ApiResult<()> {
        let quiz = self
            .db
            .call(move |c| {
                let q = db::quiz(c, &id)?;
                db::delete_quiz(c, &id)?;
                Ok(q)
            })
            .await?;
        self.emit(Event::QuizChanged { course_id: quiz.course_id.clone(), quiz_id: quiz.id });
        self.emit(Event::GraphChanged { course_id: quiz.course_id });
        Ok(())
    }
}

pub fn apply_unit_patch(u: &mut Unit, p: UnitPatch) -> ApiResult<()> {
    if let Some(v) = p.title {
        check_title(&v, "A unit")?;
        u.title = v.trim().to_owned();
    }
    if let Some(v) = p.summary {
        u.summary = v;
    }
    if let Some(v) = p.objectives {
        u.objectives = v;
    }
    if let Some(v) = p.est_minutes {
        u.est_minutes = v;
    }
    if let Some(v) = p.weight {
        check_weight(v)?;
        u.weight = v;
    }
    if let Some(v) = p.module {
        u.module = v;
    }
    if let Some(v) = p.source_refs {
        u.source_refs = v;
    }
    if let Some(v) = p.pos {
        u.pos = Some(v);
    }
    if p.clear_pos == Some(true) {
        u.pos = None;
    }
    Ok(())
}

/// Adds one edge after checking both units and cycles; answers the course id.
pub fn link_in(c: &Connection, p: &Prereq) -> ApiResult<String> {
    if p.from == p.to {
        return Err(ApiErr::conflict(LOOP_MESSAGE));
    }
    let from = db::unit(c, &p.from)?;
    let to = db::unit(c, &p.to)?;
    if from.course_id != to.course_id {
        return Err(ApiErr::bad("Both units must be in the same course."));
    }
    let existing = db::prereqs(c, &from.course_id)?;
    if existing.contains(p) {
        return Ok(from.course_id);
    }
    if graph::would_cycle(&existing, &p.from, &p.to) {
        return Err(ApiErr::conflict(LOOP_MESSAGE));
    }
    db::insert_prereq(c, &from.course_id, p)?;
    Ok(from.course_id)
}

/// The course's plan as the learner's recipe has it (`learning::follow`), with the shaky parts brought back.
pub(crate) fn plan_in(c: &Connection, course_id: &str) -> ApiResult<Plan> {
    let s = Snapshot::load(c, course_id)?;
    let logs = db::logs(c, course_id)?;
    let clk = clock();
    let mut p = plan::build(&s.view(), &logs, clk);
    crate::learning::follow(c, &s, &mut p, clk)?;
    crate::notes_study::bring_back(c, &s, &mut p, clk)?;
    Ok(p)
}

/// Grading → Done when every answer is graded; applies the pass effects (a deleted scope unit is skipped), and makes
/// a card, due within a day, for every answer the learner was sure about and didn't get fully right.
pub fn settle_in(c: &mut Connection, id: &str) -> ApiResult<Quiz> {
    let mut q = db::quiz(c, id)?;
    if q.status != QuizStatus::Grading || q.answers.iter().any(|a| a.graded_by == GradedBy::Pending) {
        return Ok(q);
    }
    let (score, passed) = quiz::finalize(&q);
    q.score = score;
    q.passed = passed;
    q.status = QuizStatus::Done;
    q.error.clear();
    let now = now_ms();
    q.finished_at = Some(q.finished_at.unwrap_or(now));
    let tx = c.transaction()?;
    if q.config.kind == QuizKind::Placement {
        priming::grade_placement(&tx, &q, now)?;
    } else if q.config.kind == QuizKind::Checkpoint && passed == Some(true) {
        for unit_id in &q.config.unit_ids {
            let mut u = match db::unit(&tx, unit_id) {
                Ok(u) => u,
                Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => continue,
                Err(e) => return Err(e),
            };
            if u.mastered_at.is_some() {
                continue;
            }
            u.mastered_at = Some(now);
            u.started_at.get_or_insert(now);
            db::update_unit(&tx, &u)?;
        }
    }
    seed_sure_misses(&tx, &mut q, now)?;
    crate::levels::record_quiz(&tx, &q)?;
    db::update_quiz(&tx, &q)?;
    tx.commit()?;
    Ok(q)
}

/// "You were sure about this one; it comes back soon": each sure miss becomes a card of its unit, made by the tutor
/// (`Origin::Agent`) with the question's choices on it, scheduled like a confident error in review (due within a
/// day), so it comes back even in a mastered unit. The card's id goes on the answer, which is how the results and the
/// tutor know which misses already are cards. Deleted units are skipped, and nothing is made while the course's
/// flashcards are off or the learner's recipe has none (their misses come back in the review quizzes instead).
fn seed_sure_misses(c: &Connection, q: &mut Quiz, now: Ms) -> ApiResult<()> {
    let misses: Vec<Question> = quiz::sure_misses(q).into_iter().cloned().collect();
    if misses.is_empty() {
        return Ok(());
    }
    let course = db::course(c, &q.course_id)?;
    if !course.settings.flashcards || db::learning(c)?.is_some_and(|l| !l.tweaks.cards) {
        return Ok(());
    }
    let params = fsrs::Params::with_weights(db::weights(c)?, course.settings.target_retention);
    for question in &misses {
        match db::unit(c, &question.unit_id) {
            Ok(_) => {}
            Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => continue,
            Err(e) => return Err(e),
        }
        let input = quiz::card_input(question);
        let id = new_id();
        let card = Card {
            memory: session::seed_missed(now, &params, course.exam_at, &id),
            id,
            unit_id: input.unit_id,
            kind: input.kind,
            front: input.front,
            back: input.back,
            explanation: input.explanation,
            hint: input.hint,
            source_locator: input.source_locator,
            provenance: input.provenance,
            suspended: false,
            leech: false,
            origin: Origin::Agent,
            created_at: now,
        };
        db::insert_card(c, &q.course_id, &card)?;
        if let Some(a) = q.answers.iter_mut().find(|a| a.question_id == question.id) {
            a.card_id = Some(card.id);
        }
    }
    Ok(())
}

/// A new Link source for `course_id` from what was typed (or an agent sent): the address checked and normalised, the
/// title or else the address without its scheme as the name. Added here, so agents may open it.
pub fn link_source(course_id: &str, input: &NewLink) -> ApiResult<Source> {
    let url = links::check(&input.url).map_err(ApiErr::bad)?;
    let title = input.title.trim();
    let bare = url.as_str().split_once("://").map_or(url.as_str(), |(_, rest)| rest).trim_end_matches('/');
    let name = if title.is_empty() { bare } else { title };
    Ok(Source {
        id: new_id(),
        course_id: course_id.to_owned(),
        name: name.chars().take(200).collect(),
        kind: SourceKind::Link,
        path: url.to_string(),
        bytes: 0,
        added_at: now_ms(),
        accepted: true,
        priority: false,
        note: String::new(),
    })
}

/// A card's provenance as stored: on one of the course's sources and a real page, the quote on one line with its
/// spaces collapsed and cut to [`QUOTE_MAX`]. The error tells an agent what to fix.
fn checked_provenance(c: &Connection, course_id: &str, p: Provenance) -> ApiResult<Provenance> {
    let ours = match db::source(c, &p.source_id) {
        Ok(s) => s.course_id == course_id,
        Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => false,
        Err(e) => return Err(e),
    };
    if !ours {
        return Err(ApiErr::bad(format!(
            "No source {} in this course: a card's provenance names one of the course's sources by its id.",
            p.source_id
        )));
    }
    if p.page == Some(0) {
        return Err(ApiErr::bad("Pages count from 1: the first page of a PDF is page 1."));
    }
    let quote: String = p.quote.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(QUOTE_MAX).collect();
    Ok(Provenance { quote: quote.trim_end().to_owned(), ..p })
}

#[cfg(test)]
mod tests;
