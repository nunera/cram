//! Priming against a real database, without agents: self-sort, a question session over a stored bank, Prove it
//! grading per unit, abandon/skip, and the migration of a pre-priming database.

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

fn app(tag: &str) -> Arc<App> {
    let data = std::env::temp_dir().join(format!("cram-priming-{tag}-{}", new_id()));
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

/// Three chained units (Limits → Derivatives → Integrals), two objectives and two cards each.
async fn course(app: &Arc<App>) -> (Course, Vec<Unit>) {
    let course = app
        .create_course(NewCourse {
            title: "Calculus".into(),
            subject: "MATH 151".into(),
            exam_at: Some(now_ms() + 30 * 86_400_000),
            exam_label: "Final exam".into(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course");
    let mut units = Vec::new();
    for title in ["Limits", "Derivatives", "Integrals"] {
        let input = UnitInput {
            title: title.into(),
            summary: format!("{title} summary"),
            objectives: vec![format!("Compute {title}"), format!("Explain {title}")],
            est_minutes: 60,
            weight: 2,
            module: "Calculus".into(),
            source_refs: vec![],
        };
        units.push(app.create_unit(course.id.clone(), input).await.expect("unit"));
    }
    app.link(Prereq { from: units[0].id.clone(), to: units[1].id.clone() }).await.expect("edge");
    app.link(Prereq { from: units[1].id.clone(), to: units[2].id.clone() }).await.expect("edge");
    for u in &units {
        let cards = (1..=2)
            .map(|i| CardInput {
                unit_id: u.id.clone(),
                kind: CardKind::Basic,
                front: format!("{} card {i}", u.title),
                back: "answer".into(),
                explanation: String::new(),
                hint: String::new(),
                source_locator: String::new(),
                provenance: None,
            })
            .collect();
        app.create_cards(u.id.clone(), cards, Origin::User).await.expect("cards");
    }
    (course, units)
}

/// A stored bank: per unit one mcq per tier, the right answer always choice 0.
async fn bank_for(app: &Arc<App>, course_id: &str, units: &[Unit]) {
    let (id, units) = (course_id.to_owned(), units.to_vec());
    app.db
        .call(move |c| {
            for u in &units {
                for tier in [PrimingTier::Recall, PrimingTier::Core, PrimingTier::Stretch] {
                    let q = BankQuestion {
                        id: new_id(),
                        unit_id: u.id.clone(),
                        tier,
                        kind: QuestionKind::Mcq,
                        prompt: format!("{} {}?", u.title, db::enc(&tier)),
                        choices: vec!["right".into(), "wrong".into(), "also wrong".into(), "no".into()],
                        answer: "0".into(),
                        tolerance: 0.0,
                        explanation: "Because.".into(),
                        objective: u.objectives[0].clone(),
                    };
                    db::insert_bank_question(c, &id, &q, &content_hash(u), now_ms())?;
                }
            }
            Ok(())
        })
        .await
        .expect("bank");
}

async fn units_of(app: &Arc<App>, course_id: &str) -> Vec<Unit> {
    let id = course_id.to_owned();
    app.db.call(move |c| db::units(c, &id)).await.expect("units")
}

async fn course_of(app: &Arc<App>, course_id: &str) -> Course {
    let id = course_id.to_owned();
    app.db.call(move |c| db::course(c, &id)).await.expect("course")
}

async fn unit_cards(app: &Arc<App>, unit_id: &str) -> Vec<Card> {
    let id = unit_id.to_owned();
    app.db.call(move |c| db::unit_cards(c, &id)).await.expect("cards")
}

fn level(units: &[Unit], id: &str) -> Option<Familiarity> {
    units.iter().find(|u| u.id == id).and_then(|u| u.prior.as_ref()).map(|p| p.level)
}

fn reply(question_id: &str, response: &str) -> PrimingAnswer {
    PrimingAnswer {
        question_id: question_id.into(),
        response: response.into(),
        sure: None,
        dont_know: false,
        not_sure: false,
        elapsed_ms: 1000,
    }
}

/// An answer with how sure the learner is, set before the reveal.
fn sure_reply(question_id: &str, response: &str, n: u8) -> PrimingAnswer {
    PrimingAnswer { sure: Some(n), ..reply(question_id, response) }
}

fn go_on(question_id: &str) -> PrimingNext {
    PrimingNext { question_id: question_id.into(), note: String::new() }
}

/// Answers with how sure, then goes on from the feedback: the two steps that make an answer count.
async fn answer_sure(app: &Arc<App>, session_id: &str, question_id: &str, response: &str, n: u8) -> PrimingSession {
    let s = answer(app, session_id.to_owned(), sure_reply(question_id, response, n)).await.expect("answer");
    assert_eq!(s.feedback.as_ref().map(|f| f.question.id.as_str()), Some(question_id), "feedback first");
    next(app, session_id.to_owned(), go_on(question_id)).await.expect("next")
}

async fn answers_of(app: &Arc<App>, session_id: &str) -> Vec<PrimingAnswerRow> {
    let id = session_id.to_owned();
    app.db.call(move |c| db::session_answers(c, &id)).await.expect("answers")
}

#[tokio::test]
async fn pre_priming_database_migrates_additively() {
    let dir = std::env::temp_dir().join(format!("cram-priming-migrate-{}", new_id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("cram.db");
    {
        let c = Connection::open(&path).expect("open");
        c.execute_batch(include_str!("../../migrations/001_init.sql")).expect("001");
        c.execute_batch(include_str!("../../migrations/002_sharing.sql")).expect("002");
        c.pragma_update(None, "user_version", 2).expect("version");
        c.execute(
            "INSERT INTO courses (id, title, subject, exam_at, exam_label, settings, created_at) \
             VALUES ('c1', 'Old', 'MATH 151', NULL, 'Final exam', ?1, 1)",
            [db::to_json(&crate::ops::default_settings())],
        )
        .expect("course");
        c.execute(
            "INSERT INTO units (id, course_id, title, summary, objectives, est_minutes, weight, source_refs, module, \
             created_at) VALUES ('u1', 'c1', 'Limits', '', '[]', 45, 2, '[]', '', 1)",
            [],
        )
        .expect("unit");
        c.execute(
            "INSERT INTO sources (id, course_id, name, kind, path, bytes, added_at) \
             VALUES ('s1', 'c1', 'Stewart.pdf', 'textbook', '/books/stewart.pdf', 10, 1)",
            [],
        )
        .expect("source");
    }
    let db = Db::open(&path).expect("migrate");
    let (course, units, sources, version) = db
        .call(|c| {
            let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
            Ok((db::course(c, "c1")?, db::units(c, "c1")?, db::sources(c, "c1")?, v))
        })
        .await
        .expect("read");
    assert_eq!(version, db::MIGRATIONS.len() as i64, "every migration ran");
    assert!(
        !sources[0].priority && sources[0].note.is_empty(),
        "sources from before marks are plain: {:?}",
        sources[0]
    );
    assert_eq!(course.priming, PrimingStatus::NotStarted);
    assert_eq!(course.visibility, Visibility::Private, "courses from before accounts are private");
    assert!(!course.quick, "courses from before quick crams are ordinary courses");
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].prior, None);
}

#[tokio::test]
async fn self_sort_sets_priors_seeds_known_cards_and_plans_prove_it() {
    let app = app("selfsort");
    let (course, units) = course(&app).await;
    let plan = app.plan(course.id.clone()).await.expect("plan");
    assert_eq!(plan.days[0].items[0].kind, PlanItemKind::Prime, "an unprimed course is offered priming first");

    // No agents: the session sorts by hand.
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    assert_eq!(s.mode, PrimingMode::SelfSort);
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    assert!(s.current.is_none());
    assert_eq!(course_of(&app, &course.id).await.priming, PrimingStatus::InProgress);
    let resumed = current(&app, course.id.clone()).await.expect("current").expect("open session");
    assert_eq!(resumed.id, s.id);

    let s = rate(&app, s.id.clone(), SelfRating { unit_id: units[0].id.clone(), level: Familiarity::Known })
        .await
        .expect("rate");
    let s = rate(&app, s.id.clone(), SelfRating { unit_id: units[1].id.clone(), level: Familiarity::Partial })
        .await
        .expect("rate");
    assert!(s.plan_minutes_now < s.plan_minutes_before, "{} < {}", s.plan_minutes_now, s.plan_minutes_before);

    let r = finish(&app, s.id.clone()).await.expect("finish");
    assert_eq!((r.known, r.partial, r.new), (1, 1, 1));
    assert_eq!(r.session.status, PrimingSessionStatus::Done);
    assert_eq!(r.prove_it_quiz_id, None, "no agent to write the Prove it quiz");
    assert_eq!(course_of(&app, &course.id).await.priming, PrimingStatus::Done);
    assert!(current(&app, course.id.clone()).await.expect("current").is_none());

    let after = units_of(&app, &course.id).await;
    assert_eq!(level(&after, &units[0].id), Some(Familiarity::Known));
    assert_eq!(level(&after, &units[1].id), Some(Familiarity::Partial));
    assert_eq!(level(&after, &units[2].id), Some(Familiarity::New));
    assert!(unit_cards(&app, &units[0].id).await.iter().all(|c| c.memory.reps == 1 && c.memory.phase == Phase::Review));
    assert!(unit_cards(&app, &units[1].id).await.iter().all(|c| c.memory.reps == 0));

    let plan = app.plan(course.id.clone()).await.expect("plan");
    let items: Vec<&PlanItem> = plan.days.iter().flat_map(|d| &d.items).collect();
    assert!(items.iter().all(|i| i.kind != PlanItemKind::Prime));
    assert!(items.iter().any(|i| i.kind == PlanItemKind::ProveIt));
    assert!(!items.iter().any(|i| i.kind == PlanItemKind::Learn && i.unit_id.as_deref() == Some(&units[0].id)));

    // A finished session can't be finished again.
    assert!(finish(&app, s.id).await.is_err());
}

#[tokio::test]
async fn a_second_session_stopped_early_keeps_what_the_first_found() {
    let app = app("again");
    let (course, units) = course(&app).await;
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    for (u, level) in [(&units[0], Familiarity::Known), (&units[1], Familiarity::Partial)] {
        rate(&app, s.id.clone(), SelfRating { unit_id: u.id.clone(), level }).await.expect("rate");
    }
    finish(&app, s.id).await.expect("finish");

    // Opened again over the whole course, one unit answered, then Good enough: the units it never reached keep
    // their levels (and Known's seeded cards stay seeded).
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start again");
    rate(&app, s.id.clone(), SelfRating { unit_id: units[1].id.clone(), level: Familiarity::Known })
        .await
        .expect("rate");
    let r = finish(&app, s.id).await.expect("finish again");
    assert_eq!((r.known, r.partial, r.new), (2, 0, 1));
    let after = units_of(&app, &course.id).await;
    assert_eq!(level(&after, &units[0].id), Some(Familiarity::Known));
    let first = after.iter().find(|u| u.id == units[0].id).and_then(|u| u.prior.as_ref());
    assert_eq!(first.map(|p| p.source), Some(PriorSource::SelfRated), "the earlier level itself, not a copy");
    assert_eq!(level(&after, &units[1].id), Some(Familiarity::Known));
    assert_eq!(level(&after, &units[2].id), Some(Familiarity::New));
    assert!(unit_cards(&app, &units[0].id).await.iter().all(|c| c.memory.reps == 1));
}

/// A quiz of `kind` over the units of `scores`, handed in at `at` with one graded question per score.
fn handed_in(course: &Course, kind: QuizKind, scores: &[(&Unit, &[f64])], at: Ms) -> Quiz {
    let mut questions = Vec::new();
    let mut answers = Vec::new();
    for (u, unit_scores) in scores {
        for (i, score) in unit_scores.iter().enumerate() {
            let id = new_id();
            questions.push(Question {
                id: id.clone(),
                unit_id: u.id.clone(),
                kind: QuestionKind::Mcq,
                prompt: "?".into(),
                choices: vec!["a".into(), "b".into()],
                answer: "0".into(),
                tolerance: 0.0,
                explanation: String::new(),
                objective: u.objectives[i % u.objectives.len()].clone(),
                difficulty: 2,
            });
            answers.push(Answer {
                question_id: id,
                response: if *score > 0.5 { "0" } else { "1" }.into(),
                confidence: None,
                sure: None,
                score: Some(*score),
                feedback: String::new(),
                graded_by: GradedBy::Auto,
                elapsed_ms: 0,
                note: String::new(),
                pass: None,
                card_id: None,
            });
        }
    }
    let ids = scores.iter().map(|(u, _)| u.id.clone()).collect();
    Quiz {
        id: new_id(),
        course_id: course.id.clone(),
        title: "Quiz".into(),
        config: QuizConfig { pass_mark: 0.8, ..cram_core::quiz::default_config(kind, ids, course) },
        status: QuizStatus::Grading,
        plan: Vec::new(),
        flagged: Vec::new(),
        questions,
        answers,
        score: None,
        passed: None,
        created_at: at,
        started_at: Some(at),
        finished_at: Some(at),
        error: String::new(),
    }
}

/// Settles a handed-in quiz the way the app does.
async fn settle(app: &Arc<App>, quiz: Quiz) -> Quiz {
    let id = quiz.id.clone();
    app.db.call(move |c| db::insert_quiz(c, &quiz)).await.expect("quiz");
    workers::finish(app, id).await.expect("settle")
}

const YESTERDAY: Ms = 86_400_000;

/// `unit` passed its checkpoint yesterday.
async fn master(app: &Arc<App>, course: &Course, unit: &Unit) {
    settle(app, handed_in(course, QuizKind::Checkpoint, &[(unit, &[1.0, 1.0])], now_ms() - YESTERDAY)).await;
}

async fn status_on_map(app: &Arc<App>, course_id: &str, unit_id: &str) -> UnitStatus {
    let g = app.graph(course_id.to_owned()).await.expect("graph");
    g.states.iter().find(|s| s.unit_id == unit_id).expect("state").status
}

/// Whether the plan still teaches the unit.
async fn planned(app: &Arc<App>, course_id: &str, unit_id: &str) -> bool {
    let plan = app.plan(course_id.to_owned()).await.expect("plan");
    plan.days
        .iter()
        .flat_map(|d| &d.items)
        .any(|i| i.kind == PlanItemKind::Learn && !i.done && i.unit_id.as_deref() == Some(unit_id))
}

/// "Check what I still know" on one unit.
async fn check_unit(app: &Arc<App>, course_id: &str, unit: &Unit) -> PrimingSession {
    let input = StartPriming { unit_ids: vec![unit.id.clone()], mode: None };
    start(app, course_id.to_owned(), input).await.expect("start")
}

/// "I haven't learned this yet" on the question being asked, then on from its feedback.
async fn not_learned(app: &Arc<App>, s: &PrimingSession) -> PrimingSession {
    let q = s.current.clone().expect("a question");
    let dont_know = PrimingAnswer { dont_know: true, ..reply(&q.id, "") };
    answer(app, s.id.clone(), dont_know).await.expect("answer");
    next(app, s.id.clone(), go_on(&q.id)).await.expect("next")
}

#[tokio::test]
async fn a_unit_the_placement_finds_known_is_known_on_the_map_not_ready_to_learn() {
    let app = app("known-map");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    let mut s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    while let Some(q) = s.current.clone() {
        s = answer_sure(&app, &s.id, &q.id, "0", 9).await;
    }
    finish(&app, s.id).await.expect("finish");
    for u in &units {
        assert_eq!(status_on_map(&app, &course.id, &u.id).await, UnitStatus::Known, "{}", u.title);
        assert!(!planned(&app, &course.id, &u.id).await, "{}", u.title);
    }
}

#[tokio::test]
async fn checking_again_puts_a_mastered_unit_you_forgot_back_on_the_map() {
    let app = app("again-forgot");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    master(&app, &course, &units[0]).await;
    assert_eq!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered);
    assert!(!planned(&app, &course.id, &units[0].id).await);

    let s = check_unit(&app, &course.id, &units[0]).await;
    assert_eq!(s.current.as_ref().map(|q| q.unit_id.as_str()), Some(units[0].id.as_str()), "it asks about the unit");
    let before = s.plan_minutes_now;
    let s = not_learned(&app, &s).await;
    assert!(s.plan_minutes_now > before, "the plan line says so while the session runs");
    let r = finish(&app, s.id).await.expect("finish");
    assert_eq!(r.back, [units[0].id.clone()]);
    assert_eq!((r.known, r.partial, r.new), (0, 0, 1));

    let after = units_of(&app, &course.id).await;
    let unit = after.iter().find(|u| u.id == units[0].id).expect("unit");
    assert_eq!((unit.mastered_at, unit.tested_out), (None, false));
    assert_eq!(level(&after, &units[0].id), Some(Familiarity::New));
    assert_ne!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered);
    assert!(planned(&app, &course.id, &units[0].id).await, "the plan teaches it again");
}

#[tokio::test]
async fn checking_again_over_the_whole_course_asks_mastered_units_too_and_keeps_the_ones_you_know() {
    let app = app("again-whole");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    master(&app, &course, &units[0]).await;

    // The first session is about the rest: what is mastered stays as it is.
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    let belief = |s: &PrimingSession| s.beliefs.iter().find(|b| b.unit_id == units[0].id).cloned().expect("belief");
    assert!(belief(&s).settled, "not asked the first time");
    let r = finish(&app, s.id).await.expect("finish");
    assert!(r.back.is_empty());

    // Later ones check the whole course again.
    let mut s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start again");
    assert!(!belief(&s).settled);
    let mut asked = Vec::new();
    while let Some(q) = s.current.clone() {
        asked.push(q.unit_id.clone());
        // Right about the mastered unit, though only guessing; the others aren't learned yet.
        s = if q.unit_id == units[0].id {
            answer_sure(&app, &s.id, &q.id, "0", 2).await
        } else {
            not_learned(&app, &s).await
        };
    }
    assert!(asked.contains(&units[0].id), "{asked:?}");
    let r = finish(&app, s.id).await.expect("finish again");
    assert!(r.back.is_empty(), "{:?}", r.back);
    let after = units_of(&app, &course.id).await;
    assert!(after.iter().find(|u| u.id == units[0].id).is_some_and(|u| u.mastered_at.is_some() && u.prior.is_none()));
    assert_eq!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered);
}

#[tokio::test]
async fn a_unit_passed_while_the_session_was_open_stays_mastered() {
    let app = app("again-passed-since");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    master(&app, &course, &units[0]).await;
    let s = check_unit(&app, &course.id, &units[0]).await;
    let s = not_learned(&app, &s).await;
    // Relearned and passed before pressing "Plan with this": the quiz is the newer word on it.
    settle(&app, handed_in(&course, QuizKind::Checkpoint, &[(&units[0], &[1.0, 1.0])], now_ms())).await;
    let r = finish(&app, s.id).await.expect("finish");
    assert!(r.back.is_empty());
    assert_eq!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered);
}

#[tokio::test]
async fn a_miss_counts_against_a_unit_mastered_after_the_session_was_opened() {
    let app = app("again-old-session");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    // Left open, as sessions are for days; the unit was mastered meanwhile.
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    let asked = s.current.as_ref().expect("a question").unit_id.clone();
    let unit = units.iter().find(|u| u.id == asked).expect("unit");
    master(&app, &course, unit).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    let s = not_learned(&app, &s).await;
    let r = finish(&app, s.id).await.expect("finish");
    assert_eq!(r.back, std::slice::from_ref(&asked));
    assert_ne!(status_on_map(&app, &course.id, &asked).await, UnitStatus::Mastered);
}

#[tokio::test]
async fn a_level_set_by_hand_counts_on_a_mastered_unit_too() {
    let app = app("hand-mastered");
    let (course, units) = course(&app).await;
    for u in &units[..2] {
        master(&app, &course, u).await;
    }
    // On the sort list of a session.
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    rate(&app, s.id.clone(), SelfRating { unit_id: units[0].id.clone(), level: Familiarity::Partial })
        .await
        .expect("rate");
    rate(&app, s.id.clone(), SelfRating { unit_id: units[1].id.clone(), level: Familiarity::Known })
        .await
        .expect("rate");
    let r = finish(&app, s.id).await.expect("finish");
    assert_eq!(r.back, [units[0].id.clone()], "saying it is known changes nothing");
    assert_ne!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered);
    assert_eq!(status_on_map(&app, &course.id, &units[1].id).await, UnitStatus::Mastered);

    // And afterwards, from the result or the map.
    let u = patch_prior(&app, units[1].id.clone(), PriorPatch { level: Some(Familiarity::New) }).await.expect("prior");
    assert_eq!((u.mastered_at, u.tested_out), (None, false));
    assert_ne!(status_on_map(&app, &course.id, &units[1].id).await, UnitStatus::Mastered);
}

#[tokio::test]
async fn a_placement_quiz_decides_every_unit_it_asked_about() {
    let app = app("placement-units");
    let (course, units) = course(&app).await;
    let two = |u, scores| handed_in(&course, QuizKind::Placement, &[(u, scores)], now_ms() - YESTERDAY);
    settle(&app, two(&units[2], &[1.0, 1.0])).await;
    assert_eq!(status_on_map(&app, &course.id, &units[2].id).await, UnitStatus::Mastered, "tested out");

    // A new one over the course fails as a whole; what it showed about each unit still counts.
    let scores: [(&Unit, &[f64]); 3] = [(&units[0], &[1.0, 1.0]), (&units[1], &[1.0, 0.0]), (&units[2], &[0.0, 0.0])];
    let q = settle(&app, handed_in(&course, QuizKind::Placement, &scores, now_ms())).await;
    assert_eq!(q.passed, Some(false));
    let after = units_of(&app, &course.id).await;
    assert_eq!(status_on_map(&app, &course.id, &units[0].id).await, UnitStatus::Mastered, "its questions were right");
    assert!(!planned(&app, &course.id, &units[0].id).await);
    for (u, missed) in
        [(&units[1], vec!["Explain Derivatives"]), (&units[2], vec!["Compute Integrals", "Explain Integrals"])]
    {
        let unit = after.iter().find(|x| x.id == u.id).expect("unit");
        assert_eq!((unit.tested_out, unit.mastered_at), (false, None), "{}", u.title);
        let prior = unit.prior.as_ref().expect("prior");
        assert_eq!(prior.level, Familiarity::Partial, "{}", u.title);
        assert_eq!(prior.missed_objectives, missed, "{}", u.title);
        assert!(planned(&app, &course.id, &u.id).await, "{} is to learn", u.title);
    }

    // Passing as a whole doesn't carry a unit that failed its own questions (one right, one left blank), or one that
    // got none.
    let scores: [(&Unit, &[f64]); 2] = [(&units[0], &[1.0; 8]), (&units[1], &[1.0, 0.0])];
    let mut mostly = handed_in(&course, QuizKind::Placement, &scores, now_ms());
    mostly.config.unit_ids.push(units[2].id.clone());
    mostly.answers.pop();
    let q = settle(&app, mostly).await;
    assert_eq!(q.passed, Some(true));
    for u in &units[1..] {
        assert_ne!(status_on_map(&app, &course.id, &u.id).await, UnitStatus::Mastered, "{}", u.title);
    }
    let g = app.graph(course.id.clone()).await.expect("graph");
    let best = |id: &str| g.states.iter().find(|s| s.unit_id == id).and_then(|s| s.best_checkpoint);
    assert_eq!(best(&units[1].id), Some(0.5), "its own questions, not the quiz's score");
    assert_eq!(best(&units[2].id), Some(1.0), "from the quiz it once passed; this one never asked about it");
}

#[tokio::test]
async fn question_session_over_a_stored_bank() {
    let app = app("questions");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;

    // The bank is complete, so no agent is needed.
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    assert_eq!(s.mode, PrimingMode::Questions);
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    let q = s.current.clone().expect("a question");
    assert!(s.remaining_estimate > 0);

    // A confident miss first. How sure comes with the answer, before the reveal; the answer is graded and shown
    // back, and counts once the learner goes on.
    assert!(answer(&app, s.id.clone(), reply(&q.id, "1")).await.is_err(), "how sure is needed with an answer");
    assert!(answer(&app, s.id.clone(), sure_reply(&q.id, "1", 11)).await.is_err());
    assert!(answer(&app, s.id.clone(), sure_reply(&q.id, "1", 0)).await.is_err());
    let s = answer(&app, s.id.clone(), sure_reply(&q.id, "1", 9)).await.expect("answer");
    let fb = s.feedback.clone().expect("feedback");
    assert_eq!(fb.question.id, q.id);
    assert_eq!((fb.correct, fb.dont_know, fb.sure), (false, false, Some(9)));
    assert_eq!((fb.response.as_str(), fb.answer.as_str(), fb.explanation.as_str()), ("1", "0", "Because."));
    assert_eq!(s.answered, 0, "not counted yet");
    assert!(s.beliefs.iter().all(|b| b.asked == 0));
    // Sent twice: still the first answer waiting, how sure included.
    let again = answer(&app, s.id.clone(), sure_reply(&q.id, "0", 2)).await.expect("repeat");
    assert_eq!(again.feedback.map(|f| (f.response, f.sure)), Some(("1".to_owned(), Some(9))));
    // A reload shows the same feedback.
    assert_eq!(get(&app, s.id.clone()).await.expect("get").feedback, Some(fb));
    // Going on is only for the answer on screen.
    assert!(next(&app, s.id.clone(), go_on("not-this-one")).await.is_err());
    let mut s = next(&app, s.id.clone(), go_on(&q.id)).await.expect("next");
    assert_eq!(s.answered, 1);
    assert!(s.feedback.is_none());
    assert_ne!(s.current.as_ref().map(|c| c.id.clone()), Some(q.id.clone()));
    // Sent twice: counted once.
    let again = next(&app, s.id.clone(), go_on(&q.id)).await.expect("repeat");
    assert_eq!(again.answered, 1);
    let stored = answers_of(&app, &s.id).await;
    assert_eq!((stored[0].sure, stored[0].confidence), (Some(9), Some(Confidence::Sure)), "9 / 10 reads as sure");

    // Then right and sure until nothing is left to ask.
    let mut guard = 0;
    while let Some(q) = s.current.clone() {
        guard += 1;
        assert!(guard < 20, "the session must end");
        s = answer_sure(&app, &s.id, &q.id, "0", 10).await;
    }
    assert!(s.beliefs.iter().all(|b| b.settled));

    let r = finish(&app, s.id.clone()).await.expect("finish");
    assert_eq!(r.known + r.partial + r.new, 3);
    assert_eq!(r.confident_misses.len(), 1);
    assert_eq!(r.confident_misses[0].response, "wrong");
    assert_eq!(r.confident_misses[0].answer, "right");
}

#[tokio::test]
async fn a_note_on_what_they_knew_is_kept_and_reaches_the_tutor() {
    let app = app("note");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    let q = s.current.clone().expect("a question");
    let s = answer(&app, s.id.clone(), sure_reply(&q.id, "1", 9)).await.expect("answer");
    let with_note = |note: String| PrimingNext { question_id: q.id.clone(), note };

    // Too long is refused, and the answer still waits.
    let err = next(&app, s.id.clone(), with_note("x".repeat(NOTE_MAX + 1))).await.expect_err("too long");
    assert!(err.message.contains("note"), "{}", err.message);
    assert_eq!(get(&app, s.id.clone()).await.expect("get").answered, 0);

    // Stored trimmed.
    let mut s = next(&app, s.id.clone(), with_note("  I knew the rule\nbut mixed up the order 2 vs 3  \n".into()))
        .await
        .expect("next");
    let stored = answers_of(&app, &s.id).await;
    assert_eq!(stored[0].note, "I knew the rule\nbut mixed up the order 2 vs 3");
    // A blank note is no note.
    let then = s.current.clone().expect("next question");
    s = answer(&app, s.id.clone(), sure_reply(&then.id, "0", 10)).await.expect("answer");
    s = next(&app, s.id.clone(), PrimingNext { question_id: then.id.clone(), note: " \n ".into() })
        .await
        .expect("next");
    assert_eq!(answers_of(&app, &s.id).await[1].note, "");

    while let Some(q) = s.current.clone() {
        s = answer_sure(&app, &s.id, &q.id, "0", 10).await;
    }
    let r = finish(&app, s.id.clone()).await.expect("finish");
    assert_eq!(r.confident_misses[0].note, "I knew the rule\nbut mixed up the order 2 vs 3");

    // The tutor sees it on the unit, with the answer and among the confident misses.
    let ctx = crate::agent::tools::Ctx { app: Arc::clone(&app), course_id: course.id.clone() };
    let out = crate::agent::tools::run(&ctx, "unit_detail", json!({ "unitId": q.unit_id })).await;
    assert!(out.ok, "{}", out.text);
    let detail: serde_json::Value = serde_json::from_str(&out.text).expect("json");
    let noted = |list: &str| {
        detail[list]
            .as_array()
            .expect(list)
            .iter()
            .any(|a| a["note"] == "I knew the rule\nbut mixed up the order 2 vs 3")
    };
    assert!(noted("primingAnswers"), "{}", detail["primingAnswers"]);
    assert!(noted("primingConfidentMisses"), "{}", detail["primingConfidentMisses"]);
}

#[tokio::test]
async fn prove_it_grades_each_unit_on_its_own() {
    let app = app("proveit");
    let (course, units) = course(&app).await;
    for u in &units[..2] {
        patch_prior(&app, u.id.clone(), PriorPatch { level: Some(Familiarity::Known) }).await.expect("prior");
    }
    assert!(unit_cards(&app, &units[1].id).await.iter().all(|c| c.memory.reps == 1), "known cards are seeded");

    let question = |unit: &Unit, objective: &str| Question {
        id: new_id(),
        unit_id: unit.id.clone(),
        kind: QuestionKind::Mcq,
        prompt: "?".into(),
        choices: vec!["a".into(), "b".into()],
        answer: "0".into(),
        tolerance: 0.0,
        explanation: String::new(),
        objective: objective.into(),
        difficulty: 2,
    };
    let questions = vec![
        question(&units[0], "Compute Limits"),
        question(&units[0], "Explain Limits"),
        question(&units[1], "Compute Derivatives"),
        question(&units[1], "Explain Derivatives"),
    ];
    let scores = [1.0, 1.0, 1.0, 0.0];
    let answers = questions
        .iter()
        .zip(scores)
        .map(|(q, s)| Answer {
            question_id: q.id.clone(),
            response: if s > 0.5 { "0" } else { "1" }.into(),
            confidence: None,
            sure: None,
            score: Some(s),
            feedback: String::new(),
            graded_by: GradedBy::Auto,
            elapsed_ms: 0,
            note: String::new(),
            pass: None,
            card_id: None,
        })
        .collect();
    let mut config =
        cram_core::quiz::default_config(QuizKind::Placement, vec![units[0].id.clone(), units[1].id.clone()], &course);
    config.pass_mark = 0.8;
    let quiz = Quiz {
        id: new_id(),
        course_id: course.id.clone(),
        title: "Prove it".into(),
        config,
        status: QuizStatus::Grading,
        plan: Vec::new(),
        flagged: Vec::new(),
        questions,
        answers,
        score: None,
        passed: None,
        created_at: now_ms(),
        started_at: Some(now_ms()),
        finished_at: Some(now_ms()),
        error: String::new(),
    };
    // A stale Prove it quiz from an earlier write that failed.
    let mut stale = quiz.clone();
    stale.id = new_id();
    stale.status = QuizStatus::Failed;
    let (q, s) = (quiz.clone(), stale.clone());
    app.db
        .call(move |c| {
            db::insert_quiz(c, &q)?;
            db::set_prove_it(c, &q.id)?;
            db::insert_quiz(c, &s)?;
            db::set_prove_it(c, &s.id)
        })
        .await
        .expect("quiz");
    let exists = |id: String| {
        let app = Arc::clone(&app);
        async move { app.db.call(move |c| db::quiz(c, &id)).await.is_ok() }
    };
    // The map edits' refresh leaves everything alone while a Prove it quiz is being taken.
    tokio::time::sleep(PROVE_IT_DEBOUNCE + Duration::from_millis(300)).await;
    assert!(exists(stale.id.clone()).await);

    let done = workers::finish(&app, quiz.id.clone()).await.expect("settle");
    assert_eq!(done.status, QuizStatus::Done);
    assert_eq!(done.passed, Some(false), "0.75 overall is below the pass mark");
    // Settling refreshes the Prove it quiz: nothing is left to prove, so the stale one goes.
    tokio::time::sleep(PROVE_IT_DEBOUNCE + Duration::from_millis(300)).await;
    assert!(!exists(stale.id.clone()).await, "settling a Prove it quiz refreshes the next one");

    let after = units_of(&app, &course.id).await;
    let proven = after.iter().find(|u| u.id == units[0].id).expect("unit");
    assert!(proven.tested_out);
    assert_eq!(proven.prior.as_ref().map(|p| p.source), Some(PriorSource::Proven));
    let failed = after.iter().find(|u| u.id == units[1].id).expect("unit");
    assert!(!failed.tested_out);
    let prior = failed.prior.as_ref().expect("prior");
    assert_eq!(prior.level, Familiarity::Partial);
    assert_eq!(prior.missed_objectives, ["Explain Derivatives"]);
    assert!(unit_cards(&app, &units[1].id).await.iter().all(|c| c.memory.reps == 0), "seeded cards back to New");
    assert!(unit_cards(&app, &units[0].id).await.iter().all(|c| c.memory.reps == 1));

    // Prove it quizzes are progress: never shared.
    let id = course.id.clone();
    let shared = app.db.call(move |c| db::shareable_quizzes(c, &id)).await.expect("quizzes");
    assert!(shared.is_empty());
}

#[tokio::test]
async fn abandon_restores_and_skip_sticks() {
    let app = app("abandon");
    let (course, _) = course(&app).await;
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    abandon(&app, s.id.clone()).await.expect("abandon");
    assert_eq!(course_of(&app, &course.id).await.priming, PrimingStatus::NotStarted);
    assert_eq!(get(&app, s.id.clone()).await.expect("get").status, PrimingSessionStatus::Abandoned);

    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    let c = skip(&app, course.id.clone()).await.expect("skip");
    assert_eq!(c.priming, PrimingStatus::Skipped);
    assert_eq!(get(&app, s.id).await.expect("get").status, PrimingSessionStatus::Abandoned);
    let plan = app.plan(course.id).await.expect("plan");
    assert!(plan.days.iter().flat_map(|d| &d.items).all(|i| i.kind != PlanItemKind::Prime));
}

#[test]
fn bank_validation_needs_every_tier_and_verbatim_objectives() {
    let unit = Unit {
        id: "u".into(),
        course_id: "c".into(),
        title: "Limits".into(),
        summary: String::new(),
        objectives: vec!["Compute a limit".into()],
        est_minutes: 30,
        weight: 2,
        source_refs: vec![],
        module: String::new(),
        pos: None,
        tested_out: false,
        mastered_at: None,
        started_at: None,
        prior: None,
        struggling: false,
        created_at: 0,
    };
    let q = |tier: &str, objective: &str| {
        json!({ "unitId": "u", "tier": tier, "kind": "mcq", "prompt": "?", "choices": ["a", "b", "c", "d"],
                "answer": "2", "explanation": "why", "objective": objective })
    };
    let all = json!({ "questions": [q("recall", "compute a limit"), q("core", "Compute a limit"), q("stretch", "Compute a limit")] });
    let mc = QuestionTypes::MultipleChoice;
    let bank = validate_bank(all, std::slice::from_ref(&unit), mc).expect("valid");
    assert_eq!(bank.len(), 3);
    assert!(bank.iter().all(|b| b.objective == "Compute a limit" && b.answer == "2"));

    let missing = json!({ "questions": [q("recall", "Compute a limit"), q("core", "Compute a limit")] });
    assert!(validate_bank(missing, std::slice::from_ref(&unit), mc).expect_err("stretch missing").contains("stretch"));
    let invented = json!({ "questions": [q("recall", "Something else"), q("core", "Compute a limit"), q("stretch", "Compute a limit")] });
    assert!(validate_bank(invented, std::slice::from_ref(&unit), mc).is_err());
    let short = json!({ "questions": [
        { "unitId": "u", "tier": "recall", "kind": "short", "prompt": "?", "answer": "x", "explanation": "", "objective": "Compute a limit" }
    ] });
    assert!(validate_bank(short, std::slice::from_ref(&unit), QuestionTypes::Mixed).is_err(), "never typed text");
    let numeric = json!({ "questions": [
        { "unitId": "u", "tier": "recall", "kind": "numeric", "prompt": "?", "answer": "1", "explanation": "", "objective": "Compute a limit" },
        q("core", "Compute a limit"), q("stretch", "Compute a limit")
    ] });
    assert!(validate_bank(numeric.clone(), std::slice::from_ref(&unit), mc).is_err(), "multiple choice: no numbers");
    assert!(validate_bank(numeric, std::slice::from_ref(&unit), QuestionTypes::Mixed).is_ok(), "mixed: numbers too");
}

fn prove_it_quiz(id: &str, status: QuizStatus, units: &[&str]) -> Quiz {
    let course = Course {
        id: "c".into(),
        title: String::new(),
        subject: String::new(),
        exam_at: None,
        exam_label: String::new(),
        settings: crate::ops::default_settings(),
        created_at: 0,
        origin: None,
        share: None,
        priming: PrimingStatus::Done,
        visibility: Visibility::Private,
        quick: false,
    };
    Quiz {
        id: id.into(),
        course_id: "c".into(),
        title: "Prove it".into(),
        config: cram_core::quiz::default_config(
            QuizKind::Placement,
            units.iter().map(|u| (*u).to_owned()).collect(),
            &course,
        ),
        status,
        plan: vec![],
        flagged: Vec::new(),
        questions: vec![],
        answers: vec![],
        score: None,
        passed: None,
        created_at: 0,
        started_at: None,
        finished_at: None,
        error: String::new(),
    }
}

#[test]
fn the_prove_it_item_always_gets_a_quiz() {
    let ids = |xs: &[&str]| xs.iter().map(|x| (*x).to_owned()).collect::<Vec<Id>>();
    // Marked Known on the map with no quiz yet: write one.
    assert_eq!(prove_it_plan(ids(&["a"]), &[]), ProveItPlan::Renew { delete: vec![], create: ids(&["a"]) });
    // Already right: keep it.
    let ready = prove_it_quiz("q", QuizStatus::Ready, &["a", "b"]);
    assert_eq!(prove_it_plan(ids(&["b", "a"]), std::slice::from_ref(&ready)), ProveItPlan::Keep("q".into()));
    // Another unit became Known: replace the unstarted one.
    assert_eq!(
        prove_it_plan(ids(&["a", "b", "c"]), std::slice::from_ref(&ready)),
        ProveItPlan::Renew { delete: ids(&["q"]), create: ids(&["a", "b", "c"]) }
    );
    // Nothing Known any more: remove it.
    assert_eq!(
        prove_it_plan(vec![], std::slice::from_ref(&ready)),
        ProveItPlan::Renew { delete: ids(&["q"]), create: vec![] }
    );
    // A failed write is retried.
    let failed = prove_it_quiz("f", QuizStatus::Failed, &["a"]);
    assert_eq!(prove_it_plan(ids(&["a"]), &[failed]), ProveItPlan::Renew { delete: ids(&["f"]), create: ids(&["a"]) });
    // One being taken stays until it's finished.
    let taking = prove_it_quiz("t", QuizStatus::InProgress, &["a"]);
    assert_eq!(prove_it_plan(ids(&["a", "b"]), &[taking]), ProveItPlan::Keep("t".into()));
}

#[tokio::test]
async fn a_burst_of_map_clicks_runs_one_refresh() {
    let runs = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let key = format!("burst-{}", new_id());
    for _ in 0..5 {
        let runs = Arc::clone(&runs);
        debounce(&key, Duration::from_millis(100), async move {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
}

fn fake_question(unit_id: &str, tier: PrimingTier, objective: &str) -> BankQuestion {
    BankQuestion {
        id: new_id(),
        unit_id: unit_id.into(),
        tier,
        kind: QuestionKind::Mcq,
        prompt: format!("{unit_id} {}?", db::enc(&tier)),
        choices: vec!["right".into(), "wrong".into(), "also wrong".into(), "no".into()],
        answer: "0".into(),
        tolerance: 0.0,
        explanation: "Because.".into(),
        objective: objective.into(),
    }
}

/// Writer calls (units per call), and how many times each batch was tried.
static CALLS: LazyLock<Mutex<Vec<Vec<Id>>>> = LazyLock::new(Mutex::default);

/// Takes 15 ms per unit; the first try of any batch holding a unit titled "Flaky" fails.
fn fake_writer(app: AppRef, course_id: Id, units: Vec<Id>) -> BoxFuture<'static, Result<Vec<BankQuestion>, String>> {
    Box::pin(async move {
        let first_try = {
            let mut calls = lock(&CALLS);
            let first = !calls.contains(&units);
            calls.push(units.clone());
            first
        };
        tokio::time::sleep(Duration::from_millis(15 * units.len() as u64)).await;
        let id = course_id.clone();
        let all = app.db.call(move |c| db::units(c, &id)).await.map_err(|e| e.message)?;
        let ours: Vec<&Unit> = all.iter().filter(|u| units.contains(&u.id)).collect();
        if first_try && ours.iter().any(|u| u.title == "Flaky") {
            return Err("the agent stopped without calling submit_priming_questions".into());
        }
        Ok(ours
            .iter()
            .flat_map(|u| {
                [PrimingTier::Recall, PrimingTier::Core, PrimingTier::Stretch]
                    .map(|t| fake_question(&u.id, t, &u.objectives[0]))
            })
            .collect())
    })
}

#[test]
fn batches_are_even() {
    let ids = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<Id>>();
    let sizes = |n: usize| batches(&ids(n)).iter().map(Vec::len).collect::<Vec<_>>();
    assert_eq!(sizes(26), [7, 7, 6, 6]);
    assert_eq!(sizes(8), [8]);
    assert_eq!(sizes(9), [5, 4]);
    assert_eq!(sizes(17), [6, 6, 5]);
    assert!(sizes(0).is_empty());
}

#[tokio::test]
async fn the_first_batch_to_land_is_a_full_one_and_failed_batches_retry() {
    let app = app("batches");
    let course = app
        .create_course(NewCourse {
            title: "Big".into(),
            subject: String::new(),
            exam_at: None,
            exam_label: String::new(),
            settings: None,
            visibility: None,
        })
        .await
        .expect("course");
    let mut ids = Vec::new();
    for i in 0..20 {
        let input = UnitInput {
            title: if i == 3 { "Flaky".into() } else { format!("Unit {i}") },
            summary: String::new(),
            objectives: vec![format!("Do {i}")],
            est_minutes: 30,
            weight: 2,
            module: String::new(),
            source_refs: vec![],
        };
        ids.push(app.create_unit(course.id.clone(), input).await.expect("unit").id);
    }
    // 20 units → 7, 7, 6. Before the fix the tail batch could take a slot first and land first with 2 units.
    write_bank_with(&app, &course.id, ids.clone(), fake_writer);
    let landings = |app: Arc<App>, id: Id| async move {
        app.db
            .call(move |c| {
                let mut s = c.prepare(
                    "SELECT count(DISTINCT unit_id) FROM priming_questions WHERE course_id = ?1 \
                     GROUP BY created_at ORDER BY created_at",
                )?;
                let v = s.query_map([id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(v)
            })
            .await
            .expect("landings")
    };
    for _ in 0..100 {
        if !writing(&course.id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!writing(&course.id));
    let landed = landings(Arc::clone(&app), course.id.clone()).await;
    assert_eq!(landed.iter().sum::<i64>(), 20, "every unit banked, the failed batch on its retry: {landed:?}");
    assert!(landed[0] >= 6, "the first landing is a full batch: {landed:?}");
    let calls: Vec<Vec<Id>> = lock(&CALLS).iter().filter(|c| ids.contains(&c[0])).cloned().collect();
    assert_eq!(calls[0], ids[..7], "batches start in learning order");
    assert_eq!(calls.iter().filter(|c| c.contains(&ids[3])).count(), 2, "the failed batch was tried again");
}

#[tokio::test]
async fn a_session_waits_for_pending_questions_instead_of_ending() {
    let app = app("waiting");
    let (course, units) = course(&app).await;
    // Only Limits is banked; the other two are still being written.
    bank_for(&app, &course.id, &units[..1]).await;
    lock(&FLIGHTS).entry(course.id.clone()).or_default().units.extend([units[1].id.clone(), units[2].id.clone()]);

    let s = start(&app, course.id.clone(), StartPriming { unit_ids: vec![], mode: Some(PrimingMode::Questions) })
        .await
        .expect("start");
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    let q = s.current.clone().expect("a Limits question");
    assert_eq!(q.unit_id, units[0].id);
    let s = answer_sure(&app, &s.id, &q.id, "0", 8).await;
    // Limits is settled; the rest have no questions yet but are coming: wait, don't end.
    assert!(s.current.is_none());
    assert_eq!(s.status, PrimingSessionStatus::Preparing, "never Ready with nothing to ask while writers work");
    assert!(s.remaining_estimate > 0);

    // The next batch lands.
    bank_for(&app, &course.id, &units[1..]).await;
    lock(&FLIGHTS).remove(&course.id);
    refresh(&app, &course.id, true).await;
    let s = get(&app, s.id).await.expect("get");
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    assert!(s.current.is_some(), "asking again once questions land");
}

async fn bank_rows_of(app: &Arc<App>, course_id: &str) -> Vec<db::BankRow> {
    let id = course_id.to_owned();
    app.db.call(move |c| db::bank_rows(c, &id)).await.expect("bank")
}

#[tokio::test]
async fn an_edited_unit_never_gets_a_stale_question_and_is_rewritten() {
    let app = app("stale");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    let s = start(&app, course.id.clone(), StartPriming::default()).await.expect("start");
    let q = s.current.clone().expect("question");
    let unit_id = q.unit_id.clone();
    // Core wrong: the unit stays unsettled and its Recall question is asked next.
    let s = answer_sure(&app, &s.id, &q.id, "1", 5).await;
    let asking = s.current.clone().expect("next question");
    assert_eq!(asking.unit_id, unit_id);

    // The unit is rewritten (3D → 2D, say) while its question is on screen.
    app.patch_unit(unit_id.clone(), UnitPatch { summary: Some("Now in the plane.".into()), ..UnitPatch::default() })
        .await
        .expect("edit");
    // Seen at once by any read, before anything is swept.
    let seen = get_without_refresh(&app, &s.id).await;
    assert_ne!(
        seen.current.as_ref().map(|c| c.id.clone()),
        Some(asking.id.clone()),
        "a stale question is never current"
    );

    refresh_with(&app, &course.id, false, Some(fake_writer)).await;
    let rows = bank_rows_of(&app, &course.id).await;
    let old: Vec<&db::BankRow> = rows.iter().filter(|r| r.question.unit_id == unit_id).collect();
    assert!(old.iter().any(|r| r.question.id == q.id), "the answered question is kept");
    assert!(!old.iter().any(|r| r.question.id == asking.id), "unasked stale questions are dropped");
    let s = get(&app, s.id.clone()).await.expect("get");
    assert_eq!(s.answered, 1, "the answer on the stale question still counts");
    assert_ne!(s.current.as_ref().map(|c| c.id.clone()), Some(asking.id.clone()));

    // The rewrite lands with the unit's new hash, and the unit can be asked again.
    for _ in 0..100 {
        if !writing(&course.id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let edited = units_of(&app, &course.id).await.into_iter().find(|u| u.id == unit_id).expect("unit");
    let rows = bank_rows_of(&app, &course.id).await;
    let fresh: Vec<&db::BankRow> =
        rows.iter().filter(|r| r.question.unit_id == unit_id && r.unit_hash == content_hash(&edited)).collect();
    assert_eq!(fresh.len(), 3, "one rewrite: recall, core and stretch");
    let s = get(&app, s.id).await.expect("get");
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    let next = s.current.expect("asking again");
    assert!(rows.iter().any(|r| r.question.id == next.id && !r.unit_hash.is_empty() && !r.answered));
}

/// The session as stored, shown against the fresh bank, without the refresh `get` runs first.
async fn get_without_refresh(app: &Arc<App>, id: &str) -> PrimingSession {
    let id = id.to_owned();
    app.db
        .call(move |c| {
            let (mut row, s, bank) = load(c, &id)?;
            advance(&mut row, &s, &bank, false);
            session_out(c, &s, &row, &bank)
        })
        .await
        .expect("session")
}

#[tokio::test]
async fn questions_from_before_hashes_heal_on_load() {
    let app = app("legacy");
    let (course, units) = course(&app).await;
    let (id, us) = (course.id.clone(), units.clone());
    let before = now_ms();
    // Written before hashes: one still fits, one's objective is gone, one's unit an agent edited later.
    app.db
        .call(move |c| {
            for (u, objective) in [(&us[0], us[0].objectives[0].clone()), (&us[1], "Compute in 3D".to_owned())] {
                let q = BankQuestion { objective, ..fake_question(&u.id, PrimingTier::Core, "") };
                db::insert_bank_question(c, &id, &q, "", before)?;
            }
            let q = fake_question(&us[2].id, PrimingTier::Core, &us[2].objectives[0]);
            db::insert_bank_question(c, &id, &q, "", before)?;
            let row = db::ChatRow {
                chat: Chat {
                    id: new_id(),
                    course_id: id.clone(),
                    title: "Building the map".into(),
                    role: ChatRole::Builder,
                    unit_ids: vec![],
                    parent_id: None,
                    excerpt: String::new(),
                    branch_message_id: None,
                    effort: contract::Effort::Normal,
                    style: None,
                    strictness: None,
                    status: ChatStatus::Idle,
                    error: String::new(),
                    created_at: before,
                    updated_at: before,
                },
                session_file: String::new(),
                origin_key: None,
            };
            db::insert_chat(c, &row)?;
            db::insert_message(
                c,
                &ChatMessage {
                    id: new_id(),
                    chat_id: row.chat.id.clone(),
                    author: Author::System,
                    text: String::new(),
                    tool: Some(ToolNote {
                        name: "update_unit".into(),
                        summary: format!("Updated {}", us[2].title),
                        ok: true,
                    }),
                    widget: None,
                    at: before + 1000,
                    entry_id: String::new(),
                    lesson: None,
                    outline: None,
                    images: vec![],
                },
            )
        })
        .await
        .expect("legacy bank");
    // What a GET does first after the server restarts on such a bank.
    refresh(&app, &course.id, false).await;
    let rows = bank_rows_of(&app, &course.id).await;
    assert_eq!(rows.len(), 1, "both stale questions dropped");
    assert_eq!(rows[0].question.unit_id, units[0].id);
    assert_eq!(rows[0].unit_hash, content_hash(&units[0]), "the fresh one is stamped");
}

/// A session over just Limits, the bank complete: no agent needed.
async fn limits_session(tag: &str) -> (Arc<App>, Vec<Unit>, PrimingSession) {
    let app = app(tag);
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    let s = start(&app, course.id.clone(), StartPriming { unit_ids: vec![units[0].id.clone()], mode: None })
        .await
        .expect("start");
    (app, units, s)
}

#[tokio::test]
async fn how_sure_decides_between_known_and_a_stretch_question() {
    let (app, units, s) = limits_session("sure").await;
    let core = s.current.clone().expect("core");
    assert_eq!(core.tier, PrimingTier::Core);
    // Right at 7 / 10 (unsure): a Stretch question decides.
    let s = answer_sure(&app, &s.id, &core.id, "0", 7).await;
    let b = s.beliefs.iter().find(|b| b.unit_id == units[0].id).expect("belief");
    assert_eq!((b.level, b.settled), (Some(Familiarity::Partial), false));
    assert_eq!(s.current.as_ref().map(|q| q.tier), Some(PrimingTier::Stretch));

    // Right at 8 / 10 (sure) on another session's Core: Known at once.
    let (app, units, s) = limits_session("sure8").await;
    let core = s.current.clone().expect("core");
    let s = answer_sure(&app, &s.id, &core.id, "0", 8).await;
    let b = s.beliefs.iter().find(|b| b.unit_id == units[0].id).expect("belief");
    assert_eq!((b.level, b.settled), (Some(Familiarity::Known), true));
    assert!(s.current.is_none());
}

#[tokio::test]
async fn not_learned_yet_shows_the_answer_and_takes_no_confidence() {
    let (app, units, s) = limits_session("notyet").await;
    let core = s.current.clone().expect("core");
    // A how-sure sent with it anyway is dropped.
    let not_yet = PrimingAnswer { dont_know: true, ..sure_reply(&core.id, "", 9) };
    let s = answer(&app, s.id.clone(), not_yet).await.expect("not yet");
    let fb = s.feedback.clone().expect("feedback");
    assert_eq!((fb.dont_know, fb.correct, fb.answer.as_str(), fb.sure), (true, false, "0", None));
    let s = next(&app, s.id.clone(), go_on(&core.id)).await.expect("next");
    assert_eq!(s.answered, 1);
    let b = s.beliefs.iter().find(|b| b.unit_id == units[0].id).expect("belief");
    assert_eq!((b.level, b.settled), (Some(Familiarity::New), true));
    let stored = answers_of(&app, &s.id).await;
    assert_eq!((stored[0].sure, stored[0].confidence), (None, None), "no confidence after not learned yet");
}

#[tokio::test]
async fn not_sure_shows_the_answer_takes_no_confidence_and_leans_partial() {
    let (app, units, s) = limits_session("notsure").await;
    let core = s.current.clone().expect("core");
    let both = PrimingAnswer { dont_know: true, not_sure: true, ..reply(&core.id, "") };
    assert!(answer(&app, s.id.clone(), both).await.is_err(), "one or the other");
    let s =
        answer(&app, s.id.clone(), PrimingAnswer { not_sure: true, ..reply(&core.id, "1") }).await.expect("not sure");
    let fb = s.feedback.clone().expect("feedback");
    assert_eq!((fb.not_sure, fb.dont_know, fb.correct), (true, false, false));
    assert_eq!((fb.response.as_str(), fb.answer.as_str()), ("", "0"), "no response kept, the answer shown");

    let s = next(
        &app,
        s.id.clone(),
        PrimingNext { question_id: core.id.clone(), note: "Which side the limit is from".into() },
    )
    .await
    .expect("next");
    let b = s.beliefs.iter().find(|b| b.unit_id == units[0].id).expect("belief");
    assert_eq!((b.level, b.settled), (Some(Familiarity::Partial), true), "some of it, not new");
    assert_eq!(b.missed_objectives, [units[0].objectives[0].clone()]);
    let stored = answers_of(&app, &s.id).await;
    assert_eq!((stored[0].sure, stored[0].confidence, stored[0].not_sure), (None, None, true));
    assert_eq!(stored[0].note, "Which side the limit is from");

    finish(&app, s.id.clone()).await.expect("finish");
    let ctx = crate::agent::tools::Ctx { app: Arc::clone(&app), course_id: units[0].course_id.clone() };
    let out = crate::agent::tools::run(&ctx, "unit_detail", json!({ "unitId": units[0].id })).await;
    let detail: serde_json::Value = serde_json::from_str(&out.text).expect("json");
    let a = &detail["primingAnswers"][0];
    assert_eq!(a["notSure"], true, "{a}");
    assert_eq!(a["note"], "Which side the limit is from");
    assert!(a["response"].as_str().is_some_and(|r| r.contains("not sure")), "{a}");
}

#[tokio::test]
async fn good_enough_while_the_feedback_shows_counts_that_answer_with_its_how_sure() {
    let (app, units, s) = limits_session("enough").await;
    let core = s.current.clone().expect("core");
    let s = answer(&app, s.id.clone(), sure_reply(&core.id, "0", 9)).await.expect("answer");
    assert!(s.feedback.is_some());
    let r = finish(&app, s.id.clone()).await.expect("finish");
    // Right and sure on Core: Known, as if they had gone on.
    assert_eq!((r.known, r.partial, r.new), (1, 0, 0));
    assert!(r.session.feedback.is_none());
    assert_eq!(level(&units_of(&app, &units[0].course_id).await, &units[0].id), Some(Familiarity::Known));
    assert_eq!(answers_of(&app, &s.id).await.len(), 1);
}

#[tokio::test]
async fn struggling_raises_the_unit_keeps_the_question_and_reaches_the_tutor() {
    let (app, units, s) = limits_session("struggling").await;
    let course_id = units[0].course_id.clone();
    let core = s.current.clone().expect("core");
    assert!(!core.struggling);
    let mark = |q: &str, on| StrugglingWith { question_id: q.into(), struggling: on };
    // On the question slide: the session goes on as before.
    let s = struggling(&app, s.id.clone(), mark(&core.id, true)).await.expect("struggling");
    assert_eq!(s.current.as_ref().map(|q| (q.id.as_str(), q.struggling)), Some((core.id.as_str(), true)));
    // Answering and the feedback carry it.
    let s = answer(&app, s.id.clone(), sure_reply(&core.id, "1", 3)).await.expect("answer");
    assert!(s.feedback.as_ref().is_some_and(|f| f.question.struggling));
    assert!(struggling(&app, s.id.clone(), mark("nope", true)).await.is_err(), "only this session's questions");

    // The question isn't bad: it stays askable. The unit is marked, and the plan teaches it first.
    let rows = bank_rows_of(&app, &course_id).await;
    assert!(rows.iter().any(|r| r.question.id == core.id && r.struggling));
    let cid = course_id.clone();
    let bank = app.db.call(move |c| fresh_bank(c, &Snapshot::load(c, &cid)?)).await.expect("bank");
    assert!(bank.iter().any(|q| q.id == core.id), "still in the bank");
    let all = units_of(&app, &course_id).await;
    assert_eq!(all.iter().filter(|u| u.struggling).map(|u| u.id.as_str()).collect::<Vec<_>>(), [units[0].id.as_str()]);

    let ctx = crate::agent::tools::Ctx { app: Arc::clone(&app), course_id: course_id.clone() };
    let out = crate::agent::tools::run(&ctx, "unit_detail", json!({ "unitId": units[0].id })).await;
    let detail: serde_json::Value = serde_json::from_str(&out.text).expect("json");
    assert_eq!(
        detail["struggling"][0]["prompt"],
        json!(core.prompt),
        "the tutor starts there: {}",
        detail["struggling"]
    );

    // Taking it back.
    struggling(&app, s.id.clone(), mark(&core.id, false)).await.expect("back");
    assert!(!units_of(&app, &course_id).await.iter().any(|u| u.struggling));
}

#[tokio::test]
async fn struggling_is_the_units_mark_on_every_question_of_it_and_comes_off_whole() {
    let (app, units, s) = limits_session("strugglingunit").await;
    let course_id = units[0].course_id.clone();
    let core = s.current.clone().expect("core");
    let mark = |q: &str, on| StrugglingWith { question_id: q.into(), struggling: on };
    struggling(&app, s.id.clone(), mark(&core.id, true)).await.expect("struggling");
    // Right at 7 / 10: a Stretch question on the same unit comes next, already marked.
    let s = answer_sure(&app, &s.id, &core.id, "0", 7).await;
    let stretch = s.current.clone().expect("stretch");
    assert_eq!((stretch.unit_id.as_str(), stretch.tier), (units[0].id.as_str(), PrimingTier::Stretch));
    assert!(stretch.struggling, "the unit is marked, so its next question shows it");
    // Only the question it was said on holds it.
    let rows = bank_rows_of(&app, &course_id).await;
    assert!(rows.iter().any(|r| r.question.id == core.id && r.struggling));
    assert!(rows.iter().all(|r| r.question.id == core.id || !r.struggling));

    // Taken back on the other question: the whole unit's mark comes off.
    let s = struggling(&app, s.id.clone(), mark(&stretch.id, false)).await.expect("back");
    assert!(!s.current.expect("still asking").struggling);
    assert!(bank_rows_of(&app, &course_id).await.iter().all(|r| !r.struggling));
    assert!(!units_of(&app, &course_id).await.iter().any(|u| u.struggling));
}

#[tokio::test]
async fn struggling_on_the_units_panel_marks_a_unit_never_asked_and_taking_it_back_clears_its_questions() {
    let (app, units, s) = limits_session("strugglingpanel").await;
    let course_id = units[0].course_id.clone();
    let other = units.last().expect("units").clone();
    // A unit never asked about, marked from its panel: the unit (and with it the plan and the tutor) sees it.
    let u = app.set_unit_struggling(other.id.clone(), UnitStruggling { struggling: true }).await.expect("mark");
    assert!(u.struggling);
    let cid = course_id.clone();
    let marked = app.db.call(move |c| db::struggling_units(c, &cid)).await.expect("marked");
    assert!(marked.contains(&other.id));
    // Marked on a question, taken back from the panel: the question's mark comes off too.
    let core = s.current.clone().expect("core");
    struggling(&app, s.id.clone(), StrugglingWith { question_id: core.id.clone(), struggling: true }).await.expect("q");
    let u = app.set_unit_struggling(core.unit_id.clone(), UnitStruggling { struggling: false }).await.expect("back");
    assert!(!u.struggling);
    assert!(bank_rows_of(&app, &course_id).await.iter().all(|r| r.question.unit_id != core.unit_id || !r.struggling));
    // Taken back from the panel, the unit's own mark comes off.
    let u = app.set_unit_struggling(other.id.clone(), UnitStruggling { struggling: false }).await.expect("off");
    assert!(!u.struggling);
    assert!(!units_of(&app, &course_id).await.iter().any(|u| u.struggling));
}

#[tokio::test]
async fn a_struggling_unit_comes_first_in_the_plan_when_its_prerequisites_allow() {
    let app = app("struggleplan");
    let (course, units) = course(&app).await;
    bank_for(&app, &course.id, &units).await;
    let plan_order = |app: Arc<App>, id: Id| async move {
        let p = app.db.call(move |c| crate::ops::plan_in(c, &id)).await.expect("plan");
        p.days.iter().flat_map(|d| d.items.iter()).filter_map(|i| i.unit_id.clone()).collect::<Vec<_>>()
    };
    let before = plan_order(Arc::clone(&app), course.id.clone()).await;
    let last = units.last().expect("units").clone();
    let q = bank_rows_of(&app, &course.id).await.into_iter().find(|r| r.question.unit_id == last.id).expect("question");
    let qid = q.question.id.clone();
    app.db.call(move |c| db::set_struggling(c, &qid, true)).await.expect("struggling");
    let after = plan_order(Arc::clone(&app), course.id.clone()).await;
    let at = |order: &[Id]| order.iter().position(|u| u == &last.id).expect("planned");
    assert!(at(&after) <= at(&before), "{before:?} → {after:?}");
}

#[tokio::test]
async fn the_writer_is_told_the_kinds_the_course_asks() {
    let app = app("kindswriter");
    let (_, units) = course(&app).await;
    let mc = writer_message(&units[..1], &[], &[], QuestionTypes::MultipleChoice);
    assert!(mc.contains("Allowed question kinds: mcq") && !mc.contains("numeric"), "{mc}");
    let mixed = writer_message(&units[..1], &[], &[], QuestionTypes::Mixed);
    assert!(mixed.contains("numeric"), "{mixed}");
}

#[tokio::test]
async fn the_writer_is_shown_what_was_flagged_as_what_not_to_write() {
    let app = app("flagwriter");
    let (_, units) = course(&app).await;
    let flagged =
        BankQuestion { prompt: "What is lim 1/x\nat 0?".into(), ..fake_question(&units[0].id, PrimingTier::Core, "") };
    let elsewhere =
        BankQuestion { prompt: "Not this unit".into(), ..fake_question(&units[1].id, PrimingTier::Core, "") };
    let message = writer_message(&units[..1], &[], &[flagged, elsewhere], QuestionTypes::MultipleChoice);
    assert!(message.contains("What is lim 1/x at 0?") && !message.contains("Not this unit"), "{message}");
    let plain = writer_message(&units[..1], &[], &[], QuestionTypes::MultipleChoice);
    assert!(!plain.contains("flagged"), "{plain}");
}

async fn writers_done(course_id: &str) {
    for _ in 0..200 {
        if !writing(course_id) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the writers never finished");
}

#[tokio::test]
async fn a_flagged_question_never_counts_is_never_asked_again_and_its_unit_is_rewritten() {
    let (app, units, s) = limits_session("flag").await;
    let course_id = units[0].course_id.clone();
    let core = s.current.clone().expect("core");
    // Answered, then flagged from its feedback: the answer is dropped and the question withdrawn.
    let s = answer(&app, s.id.clone(), sure_reply(&core.id, "1", 9)).await.expect("answer");
    assert!(s.feedback.is_some());
    let s = flag_with(&app, s.id.clone(), core.id.clone(), true, Some(fake_writer)).await.expect("flag");
    assert!(s.feedback.is_none());
    assert_ne!(s.current.as_ref().map(|q| q.id.as_str()), Some(core.id.as_str()));
    assert_eq!((s.answered, s.flagged.as_slice()), (0, [core.id.clone()].as_slice()));
    assert!(answers_of(&app, &s.id).await.is_empty(), "a flagged question's answer never counts");
    assert_eq!(s.status, PrimingSessionStatus::Preparing, "the unit's questions are being written again");

    // The rewrite lands: three new questions, the flagged one kept (flagged), its unasked siblings gone.
    writers_done(&course_id).await;
    let rows = bank_rows_of(&app, &course_id).await;
    let unit: Vec<&db::BankRow> = rows.iter().filter(|r| r.question.unit_id == units[0].id).collect();
    assert!(unit.iter().any(|r| r.question.id == core.id && r.flagged), "kept, flagged");
    assert_eq!(unit.len(), 4, "the flagged one and one rewrite: recall, core and stretch");
    let s = get(&app, s.id).await.expect("get");
    let asked = s.current.clone().expect("asking again");
    assert!(unit.iter().any(|r| r.question.id == asked.id && !r.flagged));
    // Never asked again, in this session or a later one.
    let cid = course_id.clone();
    let fresh = move |app: Arc<App>| {
        let cid = cid.clone();
        async move { app.db.call(move |c| fresh_bank(c, &Snapshot::load(c, &cid)?)).await.expect("bank") }
    };
    assert!(!fresh(Arc::clone(&app)).await.iter().any(|q| q.id == core.id));
    // Only a question of this session can be flagged from it.
    assert!(flag_with(&app, s.id.clone(), "nope".into(), true, None).await.is_err());

    // Taken back while the session is open: it may be asked again.
    let s = flag_with(&app, s.id.clone(), core.id.clone(), false, None).await.expect("unflag");
    assert!(s.flagged.is_empty());
    assert!(fresh(Arc::clone(&app)).await.iter().any(|q| q.id == core.id));

    // Flagged while asked, with nobody to write: nothing is rewritten, the unit's other questions go on.
    let asked = s.current.clone().expect("asking");
    let s = flag_with(&app, s.id.clone(), asked.id.clone(), true, None).await.expect("flag");
    assert_eq!(s.status, PrimingSessionStatus::Ready);
    assert!(s.current.as_ref().is_some_and(|q| q.id != asked.id && q.unit_id == units[0].id));
    // Once the session is over the flag stays.
    let r = finish(&app, s.id.clone()).await.expect("finish");
    assert_eq!(r.session.flagged, std::slice::from_ref(&asked.id));
    assert!(flag_with(&app, s.id, asked.id, false, None).await.is_err(), "fixed once the session is over");
}

#[tokio::test]
async fn number_questions_are_kept_and_asked_only_when_the_course_asks_mixed_types() {
    let app = app("typein");
    let (course, units) = course(&app).await;
    let u = units[0].clone();
    let numeric = BankQuestion {
        kind: QuestionKind::Numeric,
        choices: Vec::new(),
        answer: "2".into(),
        tolerance: 0.01,
        ..fake_question(&u.id, PrimingTier::Core, &u.objectives[0])
    };
    let (q, hash) = (numeric.clone(), content_hash(&u));
    let cid = course.id.clone();
    app.db.call(move |c| db::insert_bank_question(c, &cid, &q, &hash, now_ms())).await.expect("insert");
    let fresh = |app: Arc<App>, id: Id| async move {
        app.db.call(move |c| fresh_bank(c, &Snapshot::load(c, &id)?)).await.expect("bank")
    };
    assert!(!fresh(Arc::clone(&app), course.id.clone()).await.iter().any(|q| q.id == numeric.id), "not asked");
    assert!(bank_rows_of(&app, &course.id).await.iter().any(|r| r.question.id == numeric.id), "but kept");
    let mut settings = course.settings.clone();
    settings.question_types = QuestionTypes::Mixed;
    app.patch_course(course.id.clone(), CoursePatch { settings: Some(settings), ..Default::default() })
        .await
        .expect("mixed");
    assert!(fresh(Arc::clone(&app), course.id.clone()).await.iter().any(|q| q.id == numeric.id), "asked again");
}
