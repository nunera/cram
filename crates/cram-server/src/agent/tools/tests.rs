//! What the tutor's tools show after a finished checkpoint, against a real database without agents.

use std::sync::Arc;

use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::agent::Agents;
use crate::app::App;
use crate::db::Db;
use crate::share::Imports;
use crate::share_client::ShareClient;

const DAY: Ms = 86_400_000;

fn app(tag: &str) -> Arc<App> {
    let data = std::env::temp_dir().join(format!("cram-tools-{tag}-{}", new_id()));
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
    })
}

/// A course with one unit (The chain rule) and a ready checkpoint on it: five multiple-choice questions, the right
/// answer always the first choice, pass mark 60%, how sure asked after each answer.
async fn checkpoint(app: &Arc<App>) -> (Course, Unit, Quiz) {
    let course = app
        .create_course(NewCourse {
            title: "Calculus".into(),
            subject: "MATH 151".into(),
            exam_at: Some(now_ms() + 30 * DAY),
            exam_label: "Final exam".into(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course");
    let unit = app
        .create_unit(
            course.id.clone(),
            UnitInput {
                title: "The chain rule".into(),
                summary: "Derivatives of compositions.".into(),
                objectives: vec!["Differentiate a composition".into(), "Spot the inner function".into()],
                est_minutes: 45,
                weight: 2,
                module: "Derivatives".into(),
                source_refs: vec![],
            },
        )
        .await
        .expect("unit");
    let question = |i: usize, objective: &str| Question {
        id: format!("q{i}"),
        unit_id: unit.id.clone(),
        kind: QuestionKind::Mcq,
        prompt: format!("Question {i}: d/dx sin(x^{i})?"),
        choices: vec![
            format!("{i}x^{} cos(x^{i})", i - 1),
            format!("cos(x^{i})"),
            format!("-{i}x^{} cos(x^{i})", i - 1),
        ],
        answer: "0".into(),
        tolerance: 0.0,
        explanation: format!("Outer derivative times the inner one, {i}x^{}.", i - 1),
        objective: objective.into(),
        difficulty: 2,
    };
    let mut config = quiz::default_config(QuizKind::Checkpoint, vec![unit.id.clone()], &course);
    config.pass_mark = 0.6;
    config.ask_confidence = true;
    config.feedback = FeedbackTiming::Immediate;
    let q = Quiz {
        id: new_id(),
        course_id: course.id.clone(),
        title: "The chain rule".into(),
        config,
        status: QuizStatus::Ready,
        questions: vec![
            question(1, "Differentiate a composition"),
            question(2, "Differentiate a composition"),
            question(3, "Spot the inner function"),
            question(4, "Spot the inner function"),
            question(5, "Differentiate a composition"),
        ],
        answers: Vec::new(),
        score: None,
        passed: None,
        created_at: now_ms(),
        started_at: None,
        finished_at: None,
        error: String::new(),
    };
    let stored = q.clone();
    app.db.call(move |c| db::insert_quiz(c, &stored)).await.expect("quiz");
    (course, unit, q)
}

/// Answers, then says how sure and adds a comment on the feedback, as the quiz page does.
async fn take(app: &Arc<App>, quiz_id: &str, question: &str, pick: &str, sure: Option<u8>, note: &str) {
    let input = AnswerInput { question_id: question.into(), response: pick.into(), elapsed_ms: 20_000, pass: None };
    workers::answer(app, quiz_id.to_owned(), input).await.expect("answer");
    let r = AnswerReflection { question_id: question.into(), sure, note: note.into() };
    workers::reflect(app, quiz_id.to_owned(), r).await.expect("reflect");
}

#[tokio::test]
async fn after_a_checkpoint_the_tutor_sees_every_answer_and_sure_misses_come_back() {
    let app = app("checkpoint");
    let (course, unit, q) = checkpoint(&app).await;
    take(&app, &q.id, "q1", "2", Some(9), "I always forget which one gets the minus").await;
    take(&app, &q.id, "q2", "0", Some(2), "Why is the inner derivative outside the cosine?").await;
    take(&app, &q.id, "q3", "0", Some(10), "").await;
    take(&app, &q.id, "q4", "1", Some(5), "").await;
    take(&app, &q.id, "q5", "0", None, "").await;
    let done = workers::finish(&app, q.id.clone()).await.expect("finish");
    assert_eq!((done.status, done.score, done.passed), (QuizStatus::Done, Some(0.6), Some(true)));
    assert_eq!(done.answers.iter().find(|a| a.question_id == "q1").and_then(|a| a.sure), Some(9), "1–10 kept");

    // "You were sure about this one; it comes back soon": a card for q1, due within a day, in the next review even
    // though passing mastered the unit (a mastered unit shows no new cards).
    let id = unit.id.clone();
    let (unit, cards) = app.db.call(move |c| Ok((db::unit(c, &id)?, db::unit_cards(c, &id)?))).await.expect("cards");
    assert!(unit.mastered_at.is_some());
    assert_eq!(cards.len(), 1, "only the one they were sure about and got wrong: {cards:?}");
    let card = &cards[0];
    assert_eq!((card.front.as_str(), card.back.as_str()), ("Question 1: d/dx sin(x^1)?", "1x^0 cos(x^1)"));
    assert!(card.memory.phase != Phase::New && card.memory.due <= now_ms() + DAY);
    assert_eq!(card.memory.reps, 1, "in learning steps, like a lapse in review (session tests show it is queued)");

    // The tutor reads the whole checkpoint, in the order to teach it.
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let out = run(&ctx, "unit_detail", json!({ "unitId": unit.id })).await;
    assert!(out.ok, "{}", out.text);
    let detail: Value = serde_json::from_str(&out.text).expect("json");
    let latest = &detail["latestQuiz"];
    assert_eq!(latest["quizId"], q.id.as_str());
    assert_eq!(
        (latest["kind"].as_str(), latest["score"].as_f64(), latest["passed"].as_bool()),
        (Some("checkpoint"), Some(0.6), Some(true))
    );
    let questions = latest["questions"].as_array().expect("questions");
    let plan: Vec<(&str, &str)> =
        questions.iter().map(|x| (x["questionId"].as_str().unwrap(), x["focus"].as_str().unwrap())).collect();
    assert_eq!(plan, [("q1", "fixFirst"), ("q4", "teach"), ("q2", "reinforce"), ("q3", "skip"), ("q5", "skip")]);
    let q1 = &questions[0];
    assert_eq!(q1["response"], "-1x^0 cos(x^1)", "the choice, not its index");
    assert_eq!(q1["correct"], "1x^0 cos(x^1)");
    assert_eq!(
        (q1["outcome"].as_str(), q1["confidence"].as_str(), q1["sure"].as_u64()),
        (Some("wrong"), Some("sure"), Some(9))
    );
    assert_eq!(q1["note"], "I always forget which one gets the minus");
    assert_eq!(q1["objective"], "Differentiate a composition");
    assert_eq!(q1["comesBack"], true, "already a card: no need to add one");
    let q2 = &questions[2];
    assert_eq!(
        (q2["outcome"].as_str(), q2["confidence"].as_str(), q2["asks"].as_bool()),
        (Some("right"), Some("guess"), Some(true))
    );
    assert_eq!(q2["comesBack"], false);
    assert_eq!(
        (
            latest["fixFirst"].as_u64(),
            latest["teach"].as_u64(),
            latest["reinforce"].as_u64(),
            latest["skip"].as_u64(),
            latest["asks"].as_u64()
        ),
        (Some(1), Some(1), Some(1), Some(2), Some(1))
    );
}

#[tokio::test]
async fn no_finished_quiz_no_latest_quiz() {
    let app = app("noquiz");
    let (course, unit, _) = checkpoint(&app).await;
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let out = run(&ctx, "unit_detail", json!({ "unitId": unit.id })).await;
    let detail: Value = serde_json::from_str(&out.text).expect("json");
    assert!(detail["latestQuiz"].is_null(), "{}", detail["latestQuiz"]);
}
