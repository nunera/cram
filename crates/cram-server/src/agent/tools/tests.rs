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
        together: Default::default(),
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
        plan: Vec::new(),
        flagged: Vec::new(),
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

/// Sets how sure, answers, then adds a comment on the feedback, as the quiz page does.
async fn take(app: &Arc<App>, quiz_id: &str, question: &str, pick: &str, sure: Option<u8>, note: &str) {
    let input = AnswerInput {
        question_id: question.into(),
        response: pick.into(),
        elapsed_ms: 20_000,
        sure,
        pass: None,
        typed: false,
    };
    workers::answer(app, quiz_id.to_owned(), input).await.expect("answer");
    let r = AnswerReflection { question_id: question.into(), note: note.into() };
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
    take(&app, &q.id, "q5", "0", Some(8), "").await;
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
    // the card carries the choices, so it reads like the question did
    assert_eq!(
        (card.front.as_str(), card.back.as_str()),
        ("Question 1: d/dx sin(x^1)?\n\n- A. 1x^0 cos(x^1)\n- B. cos(x^1)\n- C. -1x^0 cos(x^1)", "A. 1x^0 cos(x^1)")
    );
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

#[tokio::test]
async fn a_tutor_without_a_unit_attaches_one_of_its_course_only() {
    let app = app("attach");
    let (course, unit, _) = checkpoint(&app).await;
    let (other, elsewhere, _) = checkpoint(&app).await;
    let new = |course_id: &str| NewChat {
        course_id: course_id.to_owned(),
        role: ChatRole::Tutor,
        unit_ids: vec![],
        message: String::new(),
        excerpt: String::new(),
        effort: None,
    };
    let chat = super::super::chat::create(&app, new(&course.id), vec![]).await.expect("chat");
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let read = |id: String| {
        let app = Arc::clone(&app);
        async move { app.db.call(move |c| db::chat(c, &id)).await.expect("chat").chat }
    };

    // a unit of another course, by id or by its title, is refused and nothing changes
    let out = attach_unit(&ctx, &chat.id, json!({ "unitId": elsewhere.id })).await;
    assert!(!out.ok, "{}", out.text);
    assert!(read(chat.id.clone()).await.unit_ids.is_empty());
    // and a chat of another course can't be linked through this one
    let theirs = super::super::chat::create(&app, new(&other.id), vec![]).await.expect("their chat");
    let out = attach_unit(&ctx, &theirs.id, json!({ "unitId": unit.id })).await;
    assert!(!out.ok, "{}", out.text);
    assert!(read(theirs.id.clone()).await.unit_ids.is_empty());

    let mut events = app.events.subscribe();
    let out = attach_unit(&ctx, &chat.id, json!({ "unitId": "The chain rule" })).await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(out.summary, "Linked this chat to The chain rule");
    let after = read(chat.id.clone()).await;
    assert_eq!(after.unit_ids, std::slice::from_ref(&unit.id));
    assert_eq!(after.title, "Learning The chain rule", "“Tutor” takes the unit's name");
    let mut told = false;
    while let Ok(e) = events.try_recv() {
        told |= matches!(e, Event::GraphChanged { ref course_id } if *course_id == course.id);
    }
    assert!(told, "the map hears of it");
}

/// The course with `settings` saved over its own.
async fn set(app: &Arc<App>, course: &Course, settings: CourseSettings) -> Course {
    let patch = CoursePatch {
        title: None,
        subject: None,
        exam_at: None,
        clear_exam: None,
        exam_label: None,
        visibility: None,
        settings: Some(settings),
    };
    app.patch_course(course.id.clone(), patch).await.expect("settings")
}

fn tool_names(tools: &Value) -> Vec<&str> {
    tools["tools"].as_array().expect("tools").iter().filter_map(|t| t["name"].as_str()).collect()
}

fn quiz_kinds(tools: &Value) -> Vec<&str> {
    let quiz = tools["tools"].as_array().expect("tools").iter().find(|t| t["name"] == "make_quiz").expect("make_quiz");
    quiz["parameters"]["properties"]["kind"]["enum"]
        .as_array()
        .expect("kinds")
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

fn tutor_prompt(course: &Course, unit: &Unit) -> String {
    crate::agent::prompts::render(
        crate::agent::prompts::Prompt::Chat(ChatRole::Tutor),
        course,
        &[unit],
        &[],
        None,
        clock(),
    )
}

#[tokio::test]
async fn with_flashcards_off_agents_make_no_cards_and_turning_them_on_restores_it() {
    let app = app("flashcards");
    let (course, unit, q) = checkpoint(&app).await;
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let card = || json!({ "unitId": unit.id, "cards": [{ "front": "d/dx sin x?", "back": "cos x" }] });
    let out = run(&ctx, "add_cards", card()).await;
    assert!(out.ok, "{}", out.text);
    let on_prompt = tutor_prompt(&course, &unit);
    for role in [ChatRole::Builder, ChatRole::Tutor, ChatRole::Guide] {
        let tools = chat_tools(role, &course.settings);
        let names = tool_names(&tools);
        assert!(names.contains(&"add_cards") && names.contains(&"update_card"), "{role:?}");
    }

    let off = set(&app, &course, CourseSettings { flashcards: false, ..course.settings.clone() }).await;
    for role in [ChatRole::Builder, ChatRole::Tutor, ChatRole::Guide] {
        let tools = chat_tools(role, &off.settings);
        let names = tool_names(&tools);
        assert!(!names.contains(&"add_cards") && !names.contains(&"update_card"), "{role:?}: {names:?}");
    }
    assert_ne!(tutor_prompt(&off, &unit), on_prompt, "the tutor is told");
    // An agent started before the switch still can't add one, and a sure miss on a quiz makes none.
    let out = run(&ctx, "add_cards", card()).await;
    assert!(!out.ok, "{}", out.text);
    take(&app, &q.id, "q1", "2", Some(9), "").await;
    for (id, pick) in [("q2", "0"), ("q3", "0"), ("q4", "0"), ("q5", "0")] {
        take(&app, &q.id, id, pick, Some(5), "").await;
    }
    workers::finish(&app, q.id.clone()).await.expect("finish");
    let id = unit.id.clone();
    let cards = app.db.call(move |c| db::unit_cards(c, &id)).await.expect("cards");
    assert_eq!(cards.len(), 1, "only the card made while they were on, kept: {cards:?}");

    let on = set(&app, &off, CourseSettings { flashcards: true, ..off.settings.clone() }).await;
    assert_eq!(tutor_prompt(&on, &unit), on_prompt);
    let out = run(&ctx, "add_cards", card()).await;
    assert!(out.ok, "{}", out.text);
}

#[tokio::test]
async fn with_the_pretest_off_agents_never_place_or_pretest_and_turning_it_on_restores_it() {
    let app = app("pretest");
    let (course, unit, _) = checkpoint(&app).await;
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let overview = |ctx: &Ctx| {
        let app = Arc::clone(&ctx.app);
        let course_id = ctx.course_id.clone();
        async move {
            let out = run(&Ctx { app, course_id }, "course_overview", json!({})).await;
            serde_json::from_str::<Value>(&out.text).expect("json")
        }
    };
    let on_prompt = tutor_prompt(&course, &unit);
    for role in [ChatRole::Tutor, ChatRole::Guide] {
        let tools = chat_tools(role, &course.settings);
        let kinds = quiz_kinds(&tools);
        assert!(kinds.contains(&"pretest") && kinds.contains(&"placement"), "{role:?}");
    }
    assert_eq!(overview(&ctx).await["course"]["priming"], "notStarted");

    let off = set(&app, &course, CourseSettings { pretest: false, ..course.settings.clone() }).await;
    for role in [ChatRole::Tutor, ChatRole::Guide] {
        let tools = chat_tools(role, &off.settings);
        let kinds = quiz_kinds(&tools);
        assert!(!kinds.contains(&"pretest") && !kinds.contains(&"placement"), "{role:?}: {kinds:?}");
        assert!(kinds.contains(&"checkpoint"));
    }
    assert_ne!(tutor_prompt(&off, &unit), on_prompt, "the tutor is told");
    // The builder is not to offer Find what you know.
    assert_ne!(overview(&ctx).await["course"]["priming"], "notStarted");
    let placement = json!({ "kind": "placement", "unitIds": [unit.id] });
    let out = run(&ctx, "make_quiz", placement).await;
    assert!(!out.ok, "{}", out.text);

    let on = set(&app, &off, CourseSettings { pretest: true, ..off.settings.clone() }).await;
    assert_eq!(tutor_prompt(&on, &unit), on_prompt);
    assert_eq!(overview(&ctx).await["course"]["priming"], "notStarted");
}

#[tokio::test]
async fn agents_name_units_and_modules_in_a_few_words_without_sections() {
    let app = app("titles");
    let (course, unit, _) = checkpoint(&app).await;
    let ctx = Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let units = |app: &Arc<App>| {
        let (app, id) = (Arc::clone(app), course.id.clone());
        async move { app.db.call(move |c| db::units(c, &id)).await.expect("units") }
    };
    let new = |title: &str, module: &str| {
        json!({ "units": [
            { "key": "a", "title": "Implicit differentiation", "objectives": ["Find dy/dx"], "module": "3. Derivatives" },
            { "key": "b", "title": title, "objectives": ["Find extrema"], "module": module }
        ] })
    };

    // One title too long, or a module citing sections: nothing is made, and the agent is told the limit.
    let out = run(&ctx, "create_units", new("Critical numbers and absolute extrema", "4. Applications")).await;
    assert!(!out.ok && out.text.contains("at most 4 words"), "{}", out.text);
    let out = run(&ctx, "create_units", new("Extrema", "4. Applications (§4.1, 4.3)")).await;
    assert!(!out.ok && out.text.contains("sections"), "{}", out.text);
    assert_eq!(units(&app).await.len(), 1, "nothing was created");

    let out = run(&ctx, "create_units", new("Critical points", "4. Applications of derivatives")).await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(units(&app).await.len(), 3);

    // Renaming: the same rule; a refused rename changes nothing.
    let out = run(
        &ctx,
        "update_unit",
        json!({ "unitId": unit.id, "title": "Chain rule for nested compositions of functions" }),
    )
    .await;
    assert!(!out.ok && out.text.contains("at most 4 words"), "{}", out.text);
    let out = run(&ctx, "update_unit", json!({ "unitId": unit.id, "module": "Derivatives (Ch. 3)" })).await;
    assert!(!out.ok && out.text.contains("sections"), "{}", out.text);
    let kept = units(&app).await.into_iter().find(|u| u.id == unit.id).expect("unit");
    assert_eq!((kept.title.as_str(), kept.module.as_str()), ("The chain rule", "Derivatives"));
    let out =
        run(&ctx, "update_unit", json!({ "unitId": unit.id, "title": "Chain rule", "module": "3. Derivatives" })).await;
    assert!(out.ok, "{}", out.text);

    // The learner's own renames stay free.
    let mine = "My long name for the chain rule, as I like it (§3.4)".to_owned();
    let patch = UnitPatch { title: Some(mine.clone()), ..Default::default() };
    assert_eq!(app.patch_unit(unit.id.clone(), patch).await.expect("learner renames").title, mine);
}
