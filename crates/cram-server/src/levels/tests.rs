//! Levels against a real database, without agents: first tries from quizzes and reviews, twins queued for misses and
//! served by Fix, the seen list, the API round trip, and the question maker with a scripted writer and solver.

use std::collections::VecDeque;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::maker::{self, Hands};
use super::*;
use crate::agent::Agents;
use crate::app::App;
use crate::db::Db;
use crate::share::Imports;
use crate::share_client::ShareClient;

const DAY: Ms = 24 * 60 * 60 * 1000;

fn app() -> Arc<App> {
    let data = std::env::temp_dir().join(format!("cram-levels-{}", new_id()));
    std::fs::create_dir_all(data.join("courses")).expect("data dir");
    let (events, _) = broadcast::channel(256);
    Arc::new(App {
        db: Db::open(&data.join("cram.db")).expect("db"),
        events,
        data,
        agents: Agents::new(None),
        shutdown: CancellationToken::new(),
        share: ShareClient::new("http://127.0.0.1:9"),
        imports: Imports::default(),
        fitting: Default::default(),
        auth: Default::default(),
        together: Default::default(),
    })
}

async fn calculus(app: &Arc<App>) -> (Course, Unit) {
    let course = app
        .create_course(NewCourse {
            title: "MATH 151".into(),
            subject: "Calculus".into(),
            exam_at: None,
            exam_label: String::new(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course");
    let unit = app
        .create_unit(
            course.id.clone(),
            UnitInput {
                title: "Implicit differentiation".into(),
                summary: "Differentiate both sides.".into(),
                objectives: vec!["Find y′ implicitly".into()],
                est_minutes: 30,
                weight: 2,
                module: "Derivatives".into(),
                source_refs: vec![],
            },
        )
        .await
        .expect("unit");
    (course, unit)
}

fn mcq(unit_id: &str, prompt: &str) -> Question {
    Question {
        id: new_id(),
        unit_id: unit_id.to_owned(),
        kind: QuestionKind::Mcq,
        prompt: prompt.to_owned(),
        choices: vec!["1".into(), "2".into(), "3".into(), "4".into()],
        answer: "1".into(),
        tolerance: 0.01,
        explanation: "Because.".into(),
        objective: "Find y′ implicitly".into(),
        difficulty: 1,
    }
}

/// A finished practice quiz on `unit` with these questions, each answered right or wrong (sure when asked).
async fn take(app: &Arc<App>, course: &Course, unit: &Unit, answers: &[(Question, bool, bool)]) -> Quiz {
    let mut config = cram_core::quiz::default_config(QuizKind::Practice, vec![unit.id.clone()], course);
    config.count = u8::try_from(answers.len()).expect("count");
    let quiz = Quiz {
        id: new_id(),
        course_id: course.id.clone(),
        title: "Practice".into(),
        config,
        status: QuizStatus::Grading,
        questions: answers.iter().map(|(q, ..)| q.clone()).collect(),
        plan: vec![],
        flagged: Vec::new(),
        answers: answers
            .iter()
            .map(|(q, right, sure)| Answer {
                question_id: q.id.clone(),
                response: if *right { "1".into() } else { "0".into() },
                confidence: sure.then_some(Confidence::Sure),
                sure: sure.then_some(9),
                score: Some(if *right { 1.0 } else { 0.0 }),
                feedback: String::new(),
                graded_by: GradedBy::Auto,
                elapsed_ms: 1000,
                note: String::new(),
                pass: None,
                card_id: None,
            })
            .collect(),
        score: None,
        passed: None,
        created_at: now_ms(),
        started_at: Some(now_ms()),
        finished_at: Some(now_ms()),
        error: String::new(),
    };
    let q = quiz.clone();
    app.db.call(move |c| db::insert_quiz(c, &q)).await.expect("quiz");
    app.settle_quiz(quiz.id).await.expect("settled")
}

async fn level_of(app: &Arc<App>, unit: &Unit) -> UnitLevel {
    // through the handler and the wire, as the UI reads it
    let Json(l) = level(State(Arc::clone(app)), Path(unit.id.clone())).await.expect("level");
    serde_json::from_str(&serde_json::to_string(&l).expect("json")).expect("UnitLevel")
}

/// Every queued twin made by a pretend maker: ready, with a fresh prompt.
async fn make_queued(app: &Arc<App>) -> usize {
    app.db
        .call(|c| {
            let mut n = 0;
            while let Some((m, _)) = next_queued(c)? {
                let q =
                    Question { id: m.id.clone(), prompt: format!("{} (twin {n})", m.base.prompt), ..m.base.clone() };
                c.execute(
                    "UPDATE level_twins SET status = 'ready', question_json = ?2 WHERE id = ?1",
                    params![m.id, serde_json::to_string(&q).expect("json")],
                )?;
                n += 1;
            }
            Ok(n)
        })
        .await
        .expect("made")
}

#[tokio::test]
async fn quiz_answers_move_a_unit_up_once_misses_are_fixed_by_twins() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let start = level_of(&app, &unit).await;
    assert_eq!((start.level, start.to_fix, start.window.len()), (0, 0, 0));

    // 3 right, 1 sure miss: the miss blocks the step and queues a twin
    let qs: Vec<Question> = (0..4).map(|i| mcq(&unit.id, &format!("Question {i}: find y′ when x = {i}"))).collect();
    take(
        &app,
        &course,
        &unit,
        &[
            (qs[0].clone(), true, false),
            (qs[1].clone(), true, false),
            (qs[2].clone(), false, true),
            (qs[3].clone(), true, false),
        ],
    )
    .await;
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 0);
    assert_eq!(l.window, vec![true, true, false, true]);
    assert!(l.from_memory, "never taught here: from memory");
    assert_eq!((l.to_fix, l.making, l.fixable), (1, 1, 0));

    // the twin is made; Fix serves it
    assert_eq!(make_queued(&app).await, 1);
    assert_eq!(level_of(&app, &unit).await.fixable, 1);
    let Json(fix_quiz) = fix(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("fix");
    assert_eq!(fix_quiz.status, QuizStatus::Ready);
    assert_eq!(fix_quiz.questions.len(), 1);
    let twin = fix_quiz.questions[0].clone();

    // the twin right first try: a sure miss still needs a second twin a day later
    take(&app, &course, &unit, &[(twin.clone(), true, false)]).await;
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 0);
    assert_eq!(l.to_fix, 1);
    assert_eq!(l.later, 1, "the second twin waits for tomorrow");
    assert!(fix(State(Arc::clone(&app)), Path(unit.id.clone())).await.is_err(), "nothing to fix today");

    // a day later (the try moved back so "later" is now) the second twin, right, moves the unit up
    make_queued(&app).await;
    let uid = unit.id.clone();
    app.db
        .call(move |c| {
            c.execute("UPDATE level_tries SET at = at - ?2 WHERE unit_id = ?1", params![uid, DAY + 1000])?;
            c.execute("UPDATE level_twins SET not_before = 0 WHERE unit_id = ?1", params![uid])?;
            Ok(())
        })
        .await
        .expect("a day passes");
    let Json(second) = fix(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("second fix");
    take(&app, &course, &unit, &[(second.questions[0].clone(), true, false)]).await;
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 1, "3 of the last 4, from memory, every miss fixed");
    assert!(l.window.is_empty(), "a fresh count for the next step");

    // the same question answered again (another quiz holding the twin) is not a second first try
    take(&app, &course, &unit, &[(twin, false, false)]).await;
    assert_eq!(level_of(&app, &unit).await.to_fix, 0);
}

#[tokio::test]
async fn deleting_a_quiz_takes_it_out_of_readiness_and_leaves_levels_and_mastery() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let answers: Vec<_> = (0..4).map(|i| (mcq(&unit.id, &format!("Find y′ when x = {i}")), true, false)).collect();
    let quiz = take(&app, &course, &unit, &answers).await;
    let uid = unit.id.clone();
    let mastered =
        move |c: &mut Connection| db::update_unit(c, &Unit { mastered_at: Some(now_ms()), ..db::unit(c, &uid)? });
    let level = level_of(&app, &unit).await.level;
    assert!(level > 0, "four right move it up");
    let ready = || async { app.graph(course.id.clone()).await.expect("graph").readiness.ready };
    assert!(ready().await > 0.0);

    app.delete_quiz(quiz.id.clone()).await.expect("deleted");
    assert!(ready().await < f64::EPSILON, "its answers were all there was");
    assert_eq!(level_of(&app, &unit).await.level, level);
    assert!(app.delete_quiz(quiz.id).await.is_err(), "only once");

    let quiz = take(&app, &course, &unit, &answers).await;
    app.db.call(mastered).await.expect("mastered");
    app.delete_quiz(quiz.id).await.expect("deleted");
    let states = app.graph(course.id.clone()).await.expect("graph").states;
    assert_eq!(states[0].status, UnitStatus::Mastered);
}

#[tokio::test]
async fn a_miss_late_in_a_quiz_still_holds_the_unit_back() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let qs: Vec<Question> = (0..4).map(|i| mcq(&unit.id, &format!("Limit {i}: x → ∞ of {i}x/(x+1)"))).collect();
    let answers: Vec<(Question, bool, bool)> = qs.iter().enumerate().map(|(i, q)| (q.clone(), i < 3, i == 3)).collect();
    take(&app, &course, &unit, &answers).await;
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 0, "the whole quiz counts together: its miss needs a twin first");
    assert_eq!(l.window, vec![true, true, true, false]);
    assert_eq!(l.to_fix, 1);
}

#[tokio::test]
async fn a_dropped_twin_is_tried_again_up_to_three_times() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    take(&app, &course, &unit, &[(mcq(&unit.id, "Limit of 3x/(x+1) as x → ∞"), false, false)]).await;
    for round in 1..=TWIN_TRIES {
        assert_eq!(level_of(&app, &unit).await.making, 1, "round {round}: a twin is on its way");
        app.db
            .call(|c| Ok(c.execute("UPDATE level_twins SET status = 'dropped' WHERE status = 'queued'", [])?))
            .await
            .expect("dropped");
        assert_eq!(level_of(&app, &unit).await.making, 0);
        app.db.call(|c| requeue_dropped(c)).await.expect("requeued");
    }
    assert_eq!(level_of(&app, &unit).await.making, 0, "no fourth try");
    assert_eq!(level_of(&app, &unit).await.to_fix, 1, "the miss still waits (Move up anyway always works)");
}

#[tokio::test]
async fn half_right_is_not_yet_and_pretests_do_not_count() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let q = mcq(&unit.id, "Find y′ for x² + y² = 25");
    let mut quiz = take(&app, &course, &unit, &[]).await;
    assert!(quiz.questions.is_empty());
    // a half-right graded answer
    quiz.id = new_id();
    quiz.status = QuizStatus::Grading;
    quiz.questions = vec![Question { kind: QuestionKind::Problem, ..q.clone() }];
    quiz.answers = vec![Answer {
        question_id: q.id.clone(),
        response: "dy/dx = -x/y, roughly".into(),
        confidence: None,
        sure: None,
        score: Some(0.5),
        feedback: String::new(),
        graded_by: GradedBy::Agent,
        elapsed_ms: 0,
        note: String::new(),
        pass: None,
        card_id: None,
    }];
    let half = quiz.clone();
    app.db.call(move |c| db::insert_quiz(c, &half)).await.expect("quiz");
    app.settle_quiz(quiz.id.clone()).await.expect("settled");
    let l = level_of(&app, &unit).await;
    assert_eq!(l.window, vec![false]);
    assert_eq!(l.to_fix, 1);

    let mut pre = quiz.clone();
    pre.id = new_id();
    pre.status = QuizStatus::Grading;
    pre.config.kind = QuizKind::Pretest;
    pre.questions = vec![Question { id: new_id(), ..q }];
    pre.answers[0].question_id = pre.questions[0].id.clone();
    let p = pre.clone();
    app.db.call(move |c| db::insert_quiz(c, &p)).await.expect("pretest");
    app.settle_quiz(pre.id).await.expect("settled");
    assert_eq!(level_of(&app, &unit).await.window, vec![false], "a pretest's answers don't count");
}

#[tokio::test]
async fn a_missed_review_after_days_away_drops_a_level_once_a_day() {
    let app = app();
    let (_course, unit) = calculus(&app).await;
    let card = app
        .create_cards(
            unit.id.clone(),
            vec![CardInput {
                unit_id: unit.id.clone(),
                kind: CardKind::Basic,
                front: "d/dx of y²?".into(),
                back: "2y·y′".into(),
                explanation: String::new(),
                hint: String::new(),
                source_locator: String::new(),
                provenance: None,
            }],
            Origin::User,
        )
        .await
        .expect("card")
        .remove(0);
    // at level 2, last practised five days ago
    let uid = unit.id.clone();
    app.db
        .call(move |c| {
            let clk = clock();
            save_standing(c, &uid, &Standing { level: 2, since: clk.now - 6 * DAY, held: false, dropped_on: None })?;
            let old = Answered {
                unit_id: &uid,
                source: QUIZ,
                reference: "old".into(),
                at: clk.now - 5 * DAY,
                demand: 3,
                right: true,
                sure: false,
                base: None,
                said: String::new(),
                feedback: String::new(),
            };
            record(c, old, clk).map(|_| ())
        })
        .await
        .expect("history");
    let grade = |rating| GradeInput {
        card_id: card.id.clone(),
        rating,
        confidence: None,
        response: String::new(),
        elapsed_ms: 900,
    };
    app.grade(grade(Rating::Again)).await.expect("graded");
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 1, "a missed surprise review drops one level");
    assert_eq!(l.to_fix, 0, "a review miss needs no twin");
    assert_eq!(l.making, 0);
    // the same card again today is not a first try, and nothing drops twice in a day
    app.grade(grade(Rating::Again)).await.expect("graded");
    assert_eq!(level_of(&app, &unit).await.level, 1);
}

#[tokio::test]
async fn move_up_anyway_and_stay_here_through_the_api() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let post = |body: &str| {
        let m: LevelMove = serde_json::from_str(body).expect("LevelMove");
        move_level(State(Arc::clone(&app)), Path(unit.id.clone()), Json(m))
    };
    let Json(up) = post(r#"{"action":"up"}"#).await.expect("up");
    assert_eq!((up.level, up.held), (1, false));
    let Json(stay) = post(r#"{"action":"stay"}"#).await.expect("stay");
    assert!(stay.held);
    // answers count after the level changed: not in the same millisecond as Move up
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // a held unit meeting the rule stays and says it is ready
    let qs: Vec<Question> = (0..3).map(|i| mcq(&unit.id, &format!("Twist {i}: y′ at x = {i}"))).collect();
    let qs: Vec<Question> = qs.into_iter().map(|q| Question { kind: QuestionKind::Mcq, difficulty: 2, ..q }).collect();
    take(&app, &course, &unit, &qs.iter().map(|q| (q.clone(), true, false)).collect::<Vec<_>>()).await;
    let l = level_of(&app, &unit).await;
    assert_eq!(l.level, 1);
    assert!(l.ready);
    let Json(free) = post(r#"{"action":"release"}"#).await.expect("release");
    assert!(!free.held);
    let Json(all) = levels(State(Arc::clone(&app)), Path(course.id.clone())).await.expect("levels");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].unit_id, unit.id);
    assert!(level(State(Arc::clone(&app)), Path("nope".into())).await.is_err(), "no such unit");
}

#[tokio::test]
async fn written_quizzes_fill_the_seen_list_and_get_ready_twins() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let q = mcq(&unit.id, "Find $y'$ for $x^2 + xy + y^2 = 7$.");
    take(&app, &course, &unit, &[(q.clone(), false, false)]).await;
    make_queued(&app).await;
    let mut written = take(&app, &course, &unit, &[]).await;
    written.questions = vec![mcq(&unit.id, "Which rule differentiates a product?")];
    let w = written.clone();
    let (quiz, seen) = app
        .db
        .call(move |c| {
            let mut w = w;
            on_written(c, &mut w)?;
            Ok((w, seen(c, &unit.id)?))
        })
        .await
        .expect("written");
    assert_eq!(quiz.questions.len(), 2, "the ready twin comes after the quiz's own questions");
    assert!(seen.contains(&cram_core::levels::seen_key("Which rule differentiates a product?")));
    assert!(cram_core::levels::repeats("which rule differentiates a product", &seen));
}

// ───────────────────────────── the maker, scripted ─────────────────────────────

/// A writer that hands in these calls in turn (each `write` uses as many as `accept` needs, at most two: the first
/// and its one fix), and a solver that answers these in turn.
#[derive(Default)]
struct Script {
    writes: VecDeque<Value>,
    solves: VecDeque<String>,
    agrees: VecDeque<bool>,
    wrote: usize,
    solved: usize,
    notes: Vec<String>,
    /// What the writer was told, each time.
    told: Vec<String>,
}

impl Hands for Script {
    async fn write(
        &mut self,
        message: &str,
        mut accept: impl FnMut(Value) -> Result<Question, String>,
    ) -> Result<Question, String> {
        self.wrote += 1;
        self.told.push(message.to_owned());
        let mut last = String::from("no call");
        for _ in 0..2 {
            let Some(v) = self.writes.pop_front() else { break };
            match accept(v) {
                Ok(q) => return Ok(q),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    async fn solve(&mut self, message: &str) -> Result<String, String> {
        assert!(!message.contains("Because"), "the solver never sees the explanation");
        self.solved += 1;
        self.solves.pop_front().ok_or_else(|| "no answer".to_owned())
    }

    async fn agrees(&mut self, _question: &Question, _answer: &str) -> Result<bool, String> {
        Ok(self.agrees.pop_front().unwrap_or(false))
    }

    fn note(&mut self, text: &str) {
        self.notes.push(text.to_owned());
    }
}

fn brief_for(unit: &Unit, seen: Vec<String>) -> Brief {
    Brief {
        base: Some(mcq(&unit.id, "Find y′ for x² + y² = 25 at (3, 4).")),
        level: 2,
        harder: false,
        unit: unit.clone(),
        builds_on: vec![],
        partner: None,
        exam: None,
        seen,
        kinds: vec![QuestionKind::Mcq],
    }
}

fn written(unit: &Unit, prompt: &str, answer: &str) -> Value {
    json!({
        "unitId": unit.id, "kind": "mcq", "prompt": prompt,
        "choices": ["-3/4", "3/4", "-4/3", "4/3"], "answer": answer,
        "explanation": "Because.", "objective": "Find y′ implicitly", "difficulty": 2
    })
}

async fn unit_only() -> Unit {
    let app = app();
    calculus(&app).await.1
}

#[tokio::test]
async fn the_maker_keeps_a_question_both_agents_agree_on() {
    let unit = unit_only().await;
    let mut s = Script::default();
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 100 at (6, 8).", "0"));
    s.solves.push_back("0".into());
    let q = maker::make(&mut s, &brief_for(&unit, vec![])).await.expect("kept");
    assert_eq!(q.prompt, "Find y′ for x² + y² = 100 at (6, 8).");
    assert_eq!((s.wrote, s.solved), (1, 1));
}

#[tokio::test]
async fn the_maker_throws_out_a_disagreement_and_tries_once_more() {
    let unit = unit_only().await;
    let mut s = Script::default();
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 100 at (6, 8).", "0"));
    s.solves.push_back("2".into());
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 169 at (5, 12).", "0"));
    s.solves.push_back("0".into());
    let q = maker::make(&mut s, &brief_for(&unit, vec![])).await.expect("kept the second");
    assert!(q.prompt.contains("169"));
    assert_eq!((s.wrote, s.solved), (2, 2));
    assert!(s.notes.iter().any(|n| n.starts_with("Thrown out")));
}

#[tokio::test]
async fn the_maker_drops_it_after_two_disagreements() {
    let unit = unit_only().await;
    let mut s = Script::default();
    for p in ["Find y′ for x² + y² = 100 at (6, 8).", "Find y′ for x² + y² = 169 at (5, 12)."] {
        s.writes.push_back(written(&unit, p, "0"));
        s.solves.push_back("1".into());
    }
    // a third would agree, but there is no third try
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 4 at (0, 2).", "0"));
    s.solves.push_back("0".into());
    let e = maker::make(&mut s, &brief_for(&unit, vec![])).await.expect_err("dropped");
    assert!(e.contains("solver"), "{e}");
    assert_eq!((s.wrote, s.solved), (maker::ATTEMPTS, maker::ATTEMPTS));
    // an unanswerable question counts as a disagreement too
    let mut s = Script::default();
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 100 at (6, 8).", "0"));
    s.solves.push_back(String::new());
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 169 at (5, 12).", "0"));
    s.solves.push_back(String::new());
    assert!(maker::make(&mut s, &brief_for(&unit, vec![])).await.is_err());
}

#[tokio::test]
async fn the_maker_turns_away_a_repeat_of_a_seen_question() {
    let unit = unit_only().await;
    let seen = vec![cram_core::levels::seen_key("Find y′ for x² + y² = 100 at (6, 8).")];
    let mut s = Script::default();
    // the seen one reworded only in case and spacing, then the base itself, both refused; the attempt fails
    s.writes.push_back(written(&unit, "find y′ for  x²+y² = 100 at (6, 8)", "0"));
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 25 at (3, 4).", "0"));
    // the second attempt hands in a new one
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 169 at (5, 12).", "0"));
    s.solves.push_back("0".into());
    let q = maker::make(&mut s, &brief_for(&unit, seen)).await.expect("new is new");
    assert!(q.prompt.contains("169"));
    assert_eq!((s.wrote, s.solved), (2, 1));
}

#[tokio::test]
async fn the_maker_asks_the_grader_when_answers_are_written_out() {
    let unit = unit_only().await;
    let mut b = brief_for(&unit, vec![]);
    if let Some(base) = b.base.as_mut() {
        base.kind = QuestionKind::Problem;
    }
    b.kinds = vec![QuestionKind::Problem];
    let problem = |p: &str| json!({ "unitId": unit.id, "kind": "problem", "prompt": p, "answer": "y′ = -x/y = -3/4", "explanation": "Because.", "objective": "Find y′ implicitly" });
    let mut s = Script::default();
    s.writes.push_back(problem("Find y′ for x² + y² = 100 at (6, 8)."));
    s.solves.push_back("-3/4".into());
    s.agrees.push_back(true);
    assert!(maker::make(&mut s, &b).await.is_ok());
}

// ───────────────────────────── the bank: combos, exam style, spares, the tutor ─────────────────────────────

/// A unit in `course` joined to `to` on the map (it builds on `to` when `builds_on`, else `to` builds on it).
async fn linked(app: &Arc<App>, course: &Course, title: &str, to: &Unit, builds_on: bool) -> Unit {
    let unit = app
        .create_unit(
            course.id.clone(),
            UnitInput {
                title: title.into(),
                summary: format!("{title}, in short."),
                objectives: vec![format!("Use {title}")],
                est_minutes: 30,
                weight: 2,
                module: "Derivatives".into(),
                source_refs: vec![],
            },
        )
        .await
        .expect("unit");
    let (from, until) = if builds_on { (unit.id.clone(), to.id.clone()) } else { (to.id.clone(), unit.id.clone()) };
    let cid = course.id.clone();
    app.db.call(move |c| db::insert_prereq(c, &cid, &Prereq { from, to: until })).await.expect("prereq");
    unit
}

async fn sql(app: &Arc<App>, statement: &'static str, unit_id: &str, at: Ms) {
    let uid = unit_id.to_owned();
    app.db.call(move |c| Ok(c.execute(statement, params![uid, at])?)).await.expect("sql");
}

/// Started `days` ago and touched (a right first try) now.
async fn studying(app: &Arc<App>, course: &Course, unit: &Unit) {
    sql(app, "UPDATE units SET started_at = ?2 WHERE id = ?1", &unit.id, now_ms() - 3 * DAY).await;
    take(app, course, unit, &[(mcq(&unit.id, &format!("Warm-up on {}: x = {}", unit.title, new_id())), true, false)])
        .await;
}

async fn next(app: &Arc<App>) -> Option<(Id, u8)> {
    app.db.call(|c| bank::next_spare(c, now_ms())).await.expect("next spare").map(|(u, l, _)| (u, l))
}

/// Fills every pool as the background maker would (each spare a fresh question); answers how many were made.
async fn fill(app: &Arc<App>) -> Vec<(Id, u8)> {
    let mut made = Vec::new();
    while let Some((unit_id, level)) = next(app).await {
        let q = mcq(&unit_id, &format!("Spare {} at step {level}: find y′ when x = {}", made.len(), made.len() + 7));
        let uid = unit_id.clone();
        app.db.call(move |c| bank::store_spare(c, &uid, level, Ok(q))).await.expect("stored");
        made.push((unit_id, level));
        assert!(made.len() < 50, "the pools are capped");
    }
    made
}

#[tokio::test]
async fn spares_fill_a_studied_unit_and_are_served_at_once_then_refilled() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    assert_eq!(next(&app).await, None, "not started: no spares");
    sql(&app, "UPDATE units SET started_at = ?2 WHERE id = ?1", &unit.id, now_ms()).await;
    assert_eq!(next(&app).await, None, "started but never touched");
    let base = mcq(&unit.id, "Find y′ for x² + y² = 25 at (3, 4).");
    let quiz = take(&app, &course, &unit, &[(base.clone(), true, false)]).await;

    // level 0: two at step 1, one at step 2, then the pool is full
    let made = fill(&app).await;
    let steps: Vec<u8> = made.iter().map(|(_, l)| *l).collect();
    assert_eq!(steps, vec![1, 1, 2]);
    assert_eq!(next(&app).await, None);

    // "New one like this" with no agent at all: a spare, at once, right after the question
    let mut open = quiz.clone();
    open.id = new_id();
    open.status = QuizStatus::InProgress;
    open.answers.clear();
    open.questions = vec![Question { id: new_id(), ..base.clone() }];
    let o = open.clone();
    app.db.call(move |c| db::insert_quiz(c, &o)).await.expect("open quiz");
    let like = |way| {
        let body: LikeThis = serde_json::from_value(json!({ "way": way })).expect("LikeThis");
        like_in_quiz(State(Arc::clone(&app)), Path((open.id.clone(), open.questions[0].id.clone())), Json(body))
    };
    let Json(same) = like("same").await.expect("served from the spares");
    assert!(same.prompt.starts_with("Spare 0 at step 1"), "the oldest spare: {}", same.prompt);
    let Json(harder) = like("harder").await.expect("the harder spare");
    assert!(harder.prompt.contains("at step 2"), "{}", harder.prompt);
    let quiz_now = app
        .db
        .call({
            let id = open.id.clone();
            move |c| db::quiz(c, &id)
        })
        .await
        .expect("quiz");
    let ids: Vec<&str> = quiz_now.questions.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, vec![open.questions[0].id.as_str(), harder.id.as_str(), same.id.as_str()]);
    let Json(made_in) = made_questions(State(Arc::clone(&app)), Path(open.id.clone())).await.expect("made");
    let ways: Vec<(u8, LikeWay)> = made_in.iter().map(|m| (m.level, m.way)).collect();
    assert_eq!(ways, vec![(2, LikeWay::Harder), (1, LikeWay::Same)]);
    let seen = app
        .db
        .call({
            let u = unit.id.clone();
            move |c| seen(c, &u)
        })
        .await
        .expect("seen");
    assert!(cram_core::levels::repeats(&same.prompt, &seen), "a served spare goes on the seen list");

    // the pool has room again: the next spare refills step 1, then step 2
    assert_eq!(next(&app).await, Some((unit.id.clone(), 1)));
    assert_eq!(fill(&app).await.iter().map(|(_, l)| *l).collect::<Vec<_>>(), vec![1, 2]);

    // a combo is never a spare: with no agent it has nowhere to come from
    assert!(like("combo").await.is_err(), "no unit joined to it");
    linked(&app, &course, "The chain rule", &unit, false).await;
    let e = like("combo").await.expect_err("made live, and there is no agent");
    assert_eq!(e.status, axum::http::StatusCode::SERVICE_UNAVAILABLE, "{}", e.message);
}

#[tokio::test]
async fn only_the_units_being_studied_keep_spares() {
    let app = app();
    let (course, first) = calculus(&app).await;
    let mut units = vec![first];
    for t in ["Related rates", "Linear approximation", "Logarithmic differentiation"] {
        let u = linked(&app, &course, t, &units[0], false).await;
        units.push(u);
    }
    for u in &units {
        studying(&app, &course, u).await;
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    }
    // four studied units, but only the three touched most recently keep spares
    let made = fill(&app).await;
    let mut kept: Vec<&str> = made.iter().map(|(u, _)| u.as_str()).collect();
    kept.dedup();
    let latest: Vec<&str> = units.iter().rev().take(bank::SPARE_UNITS).map(|u| u.id.as_str()).collect();
    assert_eq!(kept, latest, "most recently touched first, {} units at most", bank::SPARE_UNITS);
    assert_eq!(made.len(), 3 * bank::SPARE_UNITS);

    // using one on a unit left untouched for over two weeks is not refilled; mastered or tested out neither
    let stale = &units[3];
    sql(&app, "UPDATE level_tries SET at = ?2 WHERE unit_id = ?1", &stale.id, now_ms() - 15 * DAY).await;
    sql(&app, "UPDATE units SET mastered_at = ?2 WHERE id = ?1", &units[2].id, now_ms()).await;
    sql(&app, "UPDATE units SET tested_out = 1, started_at = ?2 WHERE id = ?1", &units[1].id, now_ms()).await;
    for u in &units[1..] {
        let uid = u.id.clone();
        let took = app.db.call(move |c| bank::take_spare(c, &uid, 1, &[QuestionKind::Mcq])).await.expect("take");
        assert!(took.is_some());
    }
    // the first unit, studied but crowded out before, now gets its pool
    let refill = fill(&app).await;
    assert!(refill.iter().all(|(u, _)| *u == units[0].id), "{refill:?}");
    assert_eq!(refill.len(), 3);
}

#[tokio::test]
async fn a_failed_spare_waits_a_day_and_a_spare_seen_since_is_thrown_away() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    studying(&app, &course, &unit).await;
    let uid = unit.id.clone();
    app.db.call(move |c| bank::store_spare(c, &uid, 1, Err("the solver disagreed".into()))).await.expect("dropped");
    assert_eq!(next(&app).await, Some((unit.id.clone(), 2)), "step 1 waits; step 2 is still filled");
    let made = fill(&app).await;
    assert_eq!(made, vec![(unit.id.clone(), 2)]);
    sql(
        &app,
        "UPDATE level_spares SET created_at = ?2 WHERE unit_id = ?1 AND status = 'dropped'",
        &unit.id,
        now_ms() - DAY - 1,
    )
    .await;
    assert_eq!(next(&app).await, Some((unit.id.clone(), 1)), "a day later it is tried again");

    // a spare that a quiz has asked since (now on the seen list) is never served
    let q = mcq(&unit.id, "Find y′ for x³ + y³ = 9 at (1, 2).");
    let (uid, spare) = (unit.id.clone(), q.clone());
    app.db.call(move |c| bank::store_spare(c, &uid, 1, Ok(spare))).await.expect("stored");
    let (uid, prompt) = (unit.id.clone(), q.prompt.clone());
    app.db.call(move |c| see(c, &uid, &prompt)).await.expect("seen");
    let uid = unit.id.clone();
    let took = app.db.call(move |c| bank::take_spare(c, &uid, 1, &[QuestionKind::Mcq])).await.expect("take");
    assert_eq!(took, None);
    // and a spare of another kind doesn't serve a typed question
    let (uid, spare) = (unit.id.clone(), mcq(&unit.id, "Find y′ for xy = 6 at (2, 3)."));
    app.db.call(move |c| bank::store_spare(c, &uid, 1, Ok(spare))).await.expect("stored");
    let uid = unit.id.clone();
    let typed = app.db.call(move |c| bank::take_spare(c, &uid, 1, &[QuestionKind::Short])).await.expect("take");
    assert_eq!(typed, None);
}

#[tokio::test]
async fn combos_and_exam_style_brief_the_writer_and_still_go_through_the_solver() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let later = linked(&app, &course, "Related rates", &unit, false).await;
    let chain = linked(&app, &course, "The chain rule", &unit, true).await;
    let base = mcq(&unit.id, "Find y′ for x² + y² = 25 at (3, 4).");
    let briefed = |way: LikeWay, level: u8| {
        let (uid, base) = (unit.id.clone(), base.clone());
        let app = Arc::clone(&app);
        async move {
            app.db.call(move |c| brief(c, &uid, Some(base), level, way, vec![QuestionKind::Mcq])).await.expect("brief")
        }
    };
    // nothing started: it pairs with the unit it builds on; once Related rates is started, with that one
    assert_eq!(briefed(LikeWay::Combo, 2).await.partner.map(|u| u.id), Some(chain.id.clone()));
    sql(&app, "UPDATE units SET started_at = ?2 WHERE id = ?1", &later.id, now_ms()).await;
    let combo = briefed(LikeWay::Combo, 2).await;
    assert_eq!(combo.partner.as_ref().map(|u| u.id.as_str()), Some(later.id.as_str()));

    // through the scripted writer and solver: told about the partner, thrown out on a disagreement, kept on agreement
    let mut s = Script::default();
    s.writes.push_back(written(&unit, "Find y′ for x² + y² = 100 at (6, 8).", "0"));
    s.solves.push_back("2".into());
    s.writes.push_back(written(&unit, "A ladder: x² + y² = 169, x = 5. Find y′.", "0"));
    s.solves.push_back("0".into());
    let q = maker::make(&mut s, &combo).await.expect("the second agreed");
    assert!(q.prompt.contains("169"));
    assert_eq!((s.wrote, s.solved), (2, 2));
    assert!(s.told[0].contains("Related rates") && s.told[0].contains("Use Related rates"), "{}", s.told[0]);

    // exam style: the past exam when there is one, else the section the unit cites
    let exam = briefed(LikeWay::Exam, 4).await;
    assert!(exam.exam.as_deref().is_some_and(|e| e.contains("typical final exam")), "no sources yet");
    let add = |kind: SourceKind, name: &'static str| {
        let cid = course.id.clone();
        let app = Arc::clone(&app);
        async move {
            let s = Source {
                id: new_id(),
                course_id: cid,
                name: name.into(),
                kind,
                path: format!("/data/{name}"),
                bytes: 10,
                added_at: now_ms(),
                accepted: true,
                priority: false,
                note: String::new(),
            };
            let stored = s.clone();
            app.db.call(move |c| db::insert_source(c, &stored)).await.expect("source");
            s
        }
    };
    let book = add(SourceKind::Other, "stewart.pdf").await;
    let mut cited = unit.clone();
    cited.source_refs = vec![SourceRef { source_id: book.id.clone(), locator: "§3.5".into() }];
    let patched = cited.clone();
    app.db.call(move |c| db::update_unit(c, &patched)).await.expect("cited");
    let exam = briefed(LikeWay::Exam, 4).await;
    assert!(exam.exam.as_deref().is_some_and(|e| e.contains("§3.5") && e.contains("stewart.pdf")), "{exam:?}");
    add(SourceKind::PastExam, "kang final.pdf").await;
    let exam = briefed(LikeWay::Exam, 4).await;
    let lines = exam.exam.clone().unwrap_or_default();
    assert!(lines.contains("kang final.pdf") && !lines.contains("§3.5"), "{lines}");
    let mut s = Script::default();
    s.writes.push_back(written(&unit, "Final, problem 4: x² + y² = 289 at (8, 15). Find y′.", "0"));
    s.solves.push_back(String::new());
    s.writes.push_back(written(&unit, "Final, problem 4: x² + y² = 625 at (7, 24). Find y′.", "0"));
    s.solves.push_back(String::new());
    assert!(maker::make(&mut s, &exam).await.is_err(), "unanswerable twice: dropped");
    assert!(s.told[0].contains("kang final.pdf"));
}

// ───────────────────────────── with a stand-in omp ─────────────────────────────

/// A stand-in omp for every agent at once. It learns its part from `set_host_tools`: the writer hands in the lines of
/// `writer.jsonl`, the solver those of `solver.jsonl`, and a chat (the tutor) calls the tools in `chat.jsonl`, one per
/// prompt or refused call. Each part logs what it was sent to `<part>.in`.
const STUB: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
part=start
call() {
  n=$(cat "$dir/$part.n" 2>/dev/null || echo 0)
  n=$((n+1))
  echo "$n" > "$dir/$part.n"
  line=$(sed -n "${n}p" "$dir/$part.jsonl")
  [ -z "$line" ] && { echo '{"type":"prompt_result","id":"p1","status":"completed"}'; return; }
  echo "{\"type\":\"host_tool_call\",\"id\":\"h$part$n\",\"toolCallId\":\"t$part$n\",$line}"
}
echo '{"type":"ready"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"set_host_tools"'*)
      case "$line" in
        *'"submit_question"'*) part=writer ;;
        *'"submit_solution"'*) part=solver ;;
        *'"submit_grade"'*) part=judge ;;
        *) part=chat ;;
      esac ;;
  esac
  printf '%s\n' "$line" >> "$dir/$part.in"
  case "$line" in
    *'"type":"host_tool_result"'*)
      case "$line" in
        *'"isError":true'*) call ;;
        *) echo '{"type":"prompt_result","id":"p1","status":"completed"}' ;;
      esac ;;
    *)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":"\(c[0-9]*\)".*/\1/p')
      case "$line" in
        *'"type":"get_available_models"'*) echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true,\"data\":{\"models\":[{\"provider\":\"stub\",\"id\":\"m\"}]}}" ;;
        *) echo "{\"type\":\"response\",\"id\":\"$id\",\"success\":true}" ;;
      esac
      case "$line" in *'"type":"prompt"'*) call ;; esac ;;
  esac
done
"#;

/// An app whose omp is the stand-in, and the stand-in's directory.
fn stubbed() -> (Arc<App>, std::path::PathBuf) {
    let data = std::env::temp_dir().join(format!("cram-bank-{}", new_id()));
    let bin = data.join("bin");
    std::fs::create_dir_all(data.join("courses")).expect("data dir");
    std::fs::create_dir_all(&bin).expect("bin");
    let omp = crate::platform::tests::stand_in(&bin, "omp", STUB);
    let (events, _) = broadcast::channel(256);
    let app = Arc::new(App {
        db: Db::open(&data.join("cram.db")).expect("db"),
        events,
        data,
        agents: Agents::new(Some(omp)),
        shutdown: CancellationToken::new(),
        share: ShareClient::new("http://127.0.0.1:9"),
        imports: Imports::default(),
        fitting: Default::default(),
        auth: Default::default(),
        together: Default::default(),
    });
    (app, bin)
}

/// The stand-in's tool calls for one part, each `{"toolName": …, "arguments": …}` without its braces.
fn script(bin: &std::path::Path, part: &str, calls: &[(&str, Value)]) {
    let lines: Vec<String> =
        calls.iter().map(|(tool, args)| format!("\"toolName\":\"{tool}\",\"arguments\":{args}")).collect();
    std::fs::write(bin.join(format!("{part}.jsonl")), lines.join("\n") + "\n").expect("calls");
}

fn sent(bin: &std::path::Path, part: &str) -> String {
    std::fs::read_to_string(bin.join(format!("{part}.in"))).unwrap_or_default()
}

#[tokio::test]
async fn a_combo_is_made_live_by_agents_and_checked_by_a_blind_solver() {
    let (app, bin) = stubbed();
    let (course, unit) = calculus(&app).await;
    linked(&app, &course, "The chain rule", &unit, true).await;
    let base = mcq(&unit.id, "Find y′ for x² + y² = 25 at (3, 4).");
    let mut quiz = take(&app, &course, &unit, &[]).await;
    quiz.id = new_id();
    quiz.status = QuizStatus::InProgress;
    quiz.questions = vec![base.clone()];
    let q = quiz.clone();
    app.db.call(move |c| db::insert_quiz(c, &q)).await.expect("quiz");
    // the first draft is refused by the solver, the second agrees
    let draft = |p: &str| written(&unit, p, "0");
    script(
        &bin,
        "writer",
        &[
            ("submit_question", draft("y = (x² + 1)³ and x² + y² = 100 at (6, 8): find y′.")),
            ("submit_question", draft("A circle x² + y² = 169 traced as x = 5cos t: find dy/dx at (5, 12).")),
        ],
    );
    script(
        &bin,
        "solver",
        &[("submit_solution", json!({ "answer": "3" })), ("submit_solution", json!({ "answer": "0" }))],
    );
    let body: LikeThis = serde_json::from_value(json!({ "way": "combo" })).expect("LikeThis");
    let Json(made) = like_in_quiz(State(Arc::clone(&app)), Path((quiz.id.clone(), base.id.clone())), Json(body))
        .await
        .expect("made and checked");
    assert!(made.prompt.contains("169"), "the agreed draft: {}", made.prompt);
    let writer = sent(&bin, "writer");
    assert!(writer.contains("The chain rule"), "the writer is told the partner unit");
    let solver = sent(&bin, "solver");
    assert!(solver.contains("x = 5cos t") && !solver.contains("Because."), "the solver sees no key or explanation");
    let Json(made_in) = made_questions(State(Arc::clone(&app)), Path(quiz.id.clone())).await.expect("made");
    assert_eq!(made_in.iter().map(|m| (m.level, m.way)).collect::<Vec<_>>(), vec![(2, LikeWay::Combo)]);
}

#[tokio::test]
async fn the_tutor_asks_a_checked_question_and_hears_the_answer() {
    let (app, bin) = stubbed();
    let (course, unit) = calculus(&app).await;
    // one spare ready at the unit's working step; the steps it would refill wait (as after a failure), so nothing
    // more is made in the background
    let spare = mcq(&unit.id, "Find y′ for x² + 4y² = 8 at (2, 1).");
    let (uid, s) = (unit.id.clone(), spare.clone());
    app.db
        .call(move |c| {
            bank::store_spare(c, &uid, 1, Ok(s))?;
            bank::store_spare(c, &uid, 1, Err("waits".into()))?;
            bank::store_spare(c, &uid, 2, Err("waits".into()))
        })
        .await
        .expect("spares");
    script(&bin, "chat", &[("new_question", json!({ "unitId": unit.title }))]);
    let chat = crate::agent::chat::create(
        &app,
        NewChat {
            course_id: course.id.clone(),
            role: ChatRole::Tutor,
            unit_ids: vec![unit.id.clone()],
            message: "Test me again on that.".into(),
            excerpt: String::new(),
            effort: None,
        },
        vec![],
    )
    .await
    .expect("chat");
    // the card shows; the tutor waits on it
    let card = wait_for(|| {
        let (app, id) = (Arc::clone(&app), chat.id.clone());
        async move {
            app.db.call(move |c| Ok(db::messages(c, &id)?.into_iter().find_map(|m| m.widget))).await.expect("messages")
        }
    })
    .await;
    assert_eq!(card.prompt, spare.prompt, "the spare, asked as a card");
    assert_eq!(card.choices, spare.choices);
    let reply = WidgetReply {
        answer: spare.choices[1].clone(),
        confidence: None,
        sure: Some(8),
        thinking: String::new(),
        stuck: None,
        correct: None,
    };
    crate::agent::chat::widget_reply(&app, card.id.clone(), reply).await.expect("answered");
    let result = wait_for(|| {
        let bin = bin.clone();
        async move { sent(&bin, "chat").lines().find(|l| l.contains("host_tool_result")).map(str::to_owned) }
    })
    .await;
    assert!(result.contains("hchat1") && result.contains(r#"\"correct\":true"#), "the tutor hears it: {result}");
    // it counts on the unit, at the step it was made for
    let l = level_of(&app, &unit).await;
    assert_eq!(l.window, vec![true]);
    let uid = unit.id.clone();
    let demand: u8 = app
        .db
        .call(move |c| {
            Ok(c.query_row("SELECT demand FROM level_tries WHERE unit_id = ?1 AND source = 'chat'", [uid], |r| {
                r.get(0)
            })?)
        })
        .await
        .expect("try");
    assert_eq!(demand, 1);
}

/// Polls `probe` until it answers (5 s at most).
async fn wait_for<T, F, Fut>(probe: F) -> T
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    for _ in 0..100 {
        if let Some(v) = probe().await {
            return v;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("timed out waiting");
}
