//! Studying the notes against a real database, through the handlers and the wire: part marks and the plan step they
//! make, highlights, and the quizzes the four-step path stands on.

use std::sync::Arc;

use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::agent::Agents;
use crate::app::{App, new_id};
use crate::db::Db;
use crate::share::Imports;
use crate::share_client::ShareClient;

const NOTES: &str = "## The idea {goals 1}\n\nTreat $y$ as a function of $x$.\n\n## Tangent lines {goal 1}\n\nPlug the point in last.\n";

fn app() -> Arc<App> {
    let data = std::env::temp_dir().join(format!("cram-notes-study-{}", new_id()));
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

/// A course with an exam in three weeks and one unit with notes.
async fn calculus(app: &Arc<App>) -> (Course, Unit) {
    let course = app
        .create_course(NewCourse {
            title: "MATH 151".into(),
            subject: "Calculus".into(),
            exam_at: Some(now_ms() + 21 * 24 * 60 * 60 * 1000),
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
                summary: String::new(),
                objectives: vec!["Find y′ implicitly".into()],
                est_minutes: 30,
                weight: 2,
                module: "Derivatives".into(),
                source_refs: vec![],
            },
        )
        .await
        .expect("unit");
    write_notes(app, &unit, NOTES).await;
    (course, unit)
}

async fn write_notes(app: &Arc<App>, unit: &Unit, detailed: &'static str) {
    let id = unit.id.clone();
    app.db
        .call(move |c| {
            db::set_notes_writing(c, &id, now_ms())?;
            db::set_notes_written(c, &id, detailed, "", &NotesCheck::default(), now_ms())
        })
        .await
        .expect("notes");
}

/// Through the wire, as the page reads it.
fn wire<T: serde::Serialize + serde::de::DeserializeOwned>(v: T) -> T {
    serde_json::from_str(&serde_json::to_string(&v).expect("json")).expect("parse")
}

async fn mark(app: &Arc<App>, unit: &Unit, body: &str) -> ApiResult<NotesStudy> {
    let m: MarkPart = serde_json::from_str(body).expect("MarkPart");
    Ok(wire(mark_part(State(Arc::clone(app)), Path(unit.id.clone()), Json(m)).await?.0))
}

async fn shaky_steps(app: &Arc<App>, course: &Course) -> Vec<PlanItem> {
    let id = course.id.clone();
    let p = app.db.call(move |c| crate::ops::plan_in(c, &id)).await.expect("plan");
    p.days.into_iter().flat_map(|d| d.items).filter(|it| it.kind == PlanItemKind::Shaky).collect()
}

#[tokio::test]
async fn shaky_brings_the_unit_back_in_the_plan_and_got_it_clears_it() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    assert!(shaky_steps(&app, &course).await.is_empty());

    let s = mark(&app, &unit, r#"{"part":"Tangent lines","mark":"shaky"}"#).await.expect("shaky");
    assert_eq!(s.marks.len(), 1);
    assert_eq!((s.marks[0].part.as_str(), s.marks[0].mark), ("Tangent lines", PartMark::Shaky));
    let steps = shaky_steps(&app, &course).await;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].unit_id.as_deref(), Some(unit.id.as_str()));
    assert!(!steps[0].done);

    // Got it on the other part changes nothing; on the shaky one the step is done for today
    mark(&app, &unit, r#"{"part":"The idea","mark":"got"}"#).await.expect("got");
    assert!(!shaky_steps(&app, &course).await[0].done);
    let s = mark(&app, &unit, r#"{"part":"Tangent lines","mark":"got"}"#).await.expect("got");
    assert!(s.marks.iter().all(|m| m.mark == PartMark::Got));
    let steps = shaky_steps(&app, &course).await;
    assert_eq!(steps.len(), 1);
    assert!(steps[0].done);

    // a mark can be taken off
    let s = mark(&app, &unit, r#"{"part":"The idea","mark":null}"#).await.expect("clear");
    assert_eq!(s.marks.iter().map(|m| m.part.as_str()).collect::<Vec<_>>(), ["Tangent lines"]);
    let Json(read) = study(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("study");
    assert_eq!(wire(read), s);
}

#[tokio::test]
async fn only_parts_the_notes_have_now_are_marked() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    assert!(mark(&app, &unit, r#"{"part":"Not a part","mark":"shaky"}"#).await.is_err());
    mark(&app, &unit, r#"{"part":"Tangent lines","mark":"shaky"}"#).await.expect("shaky");

    // rewritten without that part: the mark is not listed and plans nothing
    write_notes(&app, &unit, "## The idea {goals 1}\n\nAgain.\n").await;
    let Json(s) = study(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("study");
    assert!(s.marks.is_empty());
    assert!(shaky_steps(&app, &course).await.is_empty());
    // and back with it, the mark is too
    write_notes(&app, &unit, NOTES).await;
    assert_eq!(shaky_steps(&app, &course).await.len(), 1);
}

#[tokio::test]
async fn highlights_are_kept_listed_and_removed() {
    let app = app();
    let (_, unit) = calculus(&app).await;
    let add = |quote: &str| {
        let h =
            NewHighlight { quote: quote.into(), before: "Treat ".into(), after: " as a".into(), crossed_out: false };
        add_highlight(State(Arc::clone(&app)), Path(unit.id.clone()), Json(h))
    };
    let Json(h) = add("y").await.expect("add");
    let Json(h2) = add("function of x").await.expect("add");
    assert!(add("   ").await.is_err(), "nothing highlighted");
    let Json(s) = study(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("study");
    let s = wire(s);
    assert_eq!(s.highlights.iter().map(|x| x.quote.as_str()).collect::<Vec<_>>(), ["y", "function of x"]);
    assert_eq!((s.highlights[0].before.as_str(), s.highlights[0].after.as_str()), ("Treat ", " as a"));

    let Json(s) =
        remove_highlight(State(Arc::clone(&app)), Path((unit.id.clone(), h.id.clone()))).await.expect("remove");
    assert_eq!(s.highlights, vec![h2]);
    assert!(remove_highlight(State(Arc::clone(&app)), Path((unit.id.clone(), h.id))).await.is_err(), "gone");
    assert!(study(State(Arc::clone(&app)), Path("nope".into())).await.is_err(), "no such unit");
}

#[tokio::test]
async fn words_crossed_out_are_kept_beside_highlights_and_taken_off_alike() {
    let app = app();
    let (_, unit) = calculus(&app).await;
    let add = |body: serde_json::Value| {
        let h: NewHighlight = serde_json::from_value(body).expect("a page's request");
        add_highlight(State(Arc::clone(&app)), Path(unit.id.clone()), Json(h))
    };
    // A page from before crossing out sends no `crossedOut`: a highlight.
    let Json(lit) = add(json!({ "quote": "limits", "before": "", "after": "" })).await.expect("highlight");
    let Json(out) = add(json!({ "quote": "a proof you can skip", "before": "", "after": "", "crossedOut": true }))
        .await
        .expect("cross out");
    assert_eq!((lit.crossed_out, out.crossed_out), (false, true));

    let Json(s) = study(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("study");
    assert_eq!(wire(s).highlights, vec![lit.clone(), out.clone()]);
    let Json(s) = remove_highlight(State(Arc::clone(&app)), Path((unit.id.clone(), out.id))).await.expect("remove");
    assert_eq!(s.highlights, vec![lit]);
}

/// A quiz on `unit` created at `at`, of `kind`, with these questions.
async fn quiz(
    app: &Arc<App>,
    course: &Course,
    unit_ids: Vec<Id>,
    kind: QuizKind,
    questions: Vec<Question>,
    at: Ms,
) -> Quiz {
    let q = Quiz {
        id: new_id(),
        course_id: course.id.clone(),
        title: "Quiz".into(),
        config: cram_core::quiz::default_config(kind, unit_ids, course),
        status: QuizStatus::Ready,
        questions,
        plan: vec![],
        flagged: Vec::new(),
        answers: vec![],
        score: None,
        passed: None,
        created_at: at,
        started_at: None,
        finished_at: None,
        error: String::new(),
    };
    let row = q.clone();
    app.db.call(move |c| db::insert_quiz(c, &row)).await.expect("quiz");
    q
}

fn question(unit: &Unit) -> Question {
    Question {
        id: new_id(),
        unit_id: unit.id.clone(),
        kind: QuestionKind::Mcq,
        prompt: "y′ at (3, 4)?".into(),
        choices: vec!["-3/4".into(), "3/4".into()],
        answer: "0".into(),
        tolerance: 0.01,
        explanation: String::new(),
        objective: "Find y′ implicitly".into(),
        difficulty: 1,
    }
}

#[tokio::test]
async fn the_path_stands_on_the_latest_quiz_on_the_unit_and_the_fix_after_it() {
    let app = app();
    let (course, unit) = calculus(&app).await;
    let path = || async { wire(unit_path(State(Arc::clone(&app)), Path(unit.id.clone())).await.expect("path").0) };
    assert_eq!(path().await, UnitPath { unit_id: unit.id.clone(), quiz_id: None, fix_quiz_id: None });

    let t = now_ms();
    let first = quiz(&app, &course, vec![unit.id.clone()], QuizKind::Checkpoint, vec![question(&unit)], t).await;
    let practice = quiz(&app, &course, vec![unit.id.clone()], QuizKind::Practice, vec![question(&unit)], t + 1).await;
    // not the path's: a mock, a quiz over more units, a pretest
    quiz(&app, &course, vec![], QuizKind::Mock, vec![question(&unit)], t + 2).await;
    quiz(&app, &course, vec![unit.id.clone(), "other".into()], QuizKind::Practice, vec![question(&unit)], t + 3).await;
    quiz(&app, &course, vec![unit.id.clone()], QuizKind::Pretest, vec![question(&unit)], t + 4).await;
    let p = path().await;
    assert_eq!(p.quiz_id.as_deref(), Some(practice.id.as_str()));
    assert_eq!(p.fix_quiz_id, None);
    assert_ne!(p.quiz_id.as_deref(), Some(first.id.as_str()));

    // a Fix quiz: every question a twin of a miss
    let twin = question(&unit);
    let (tid, uid) = (twin.id.clone(), unit.id.clone());
    app.db
        .call(move |c| {
            Ok(c.execute(
                "INSERT INTO level_twins (id, unit_id, level, root, base_json, status, created_at) \
                 VALUES (?1, ?2, 1, 'miss', '{}', 'placed', 0)",
                params![tid, uid],
            )?)
        })
        .await
        .expect("twin");
    let fix = quiz(&app, &course, vec![unit.id.clone()], QuizKind::Practice, vec![twin], t + 5).await;
    let p = path().await;
    assert_eq!(p.quiz_id.as_deref(), Some(practice.id.as_str()), "a Fix quiz is not the path's quiz");
    assert_eq!(p.fix_quiz_id.as_deref(), Some(fix.id.as_str()));

    // a new quiz after it starts the round again: the old fix is not this round's
    let again = quiz(&app, &course, vec![unit.id.clone()], QuizKind::Practice, vec![question(&unit)], t + 6).await;
    let p = path().await;
    assert_eq!((p.quiz_id.as_deref(), p.fix_quiz_id.as_deref()), (Some(again.id.as_str()), None));
}
