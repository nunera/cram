use super::*;
use crate::testutil::{course, unit};
use crate::{Answer, GradedBy};

fn question(id: &str, kind: QuestionKind) -> Question {
    Question {
        id: id.into(),
        unit_id: "u".into(),
        kind,
        prompt: format!("Find the derivative in case {id}."),
        choices: if kind == QuestionKind::Mcq { vec!["1".into(), "2".into(), "3".into(), "4".into()] } else { vec![] },
        answer: if kind == QuestionKind::Mcq { "1".into() } else { "6".into() },
        tolerance: 0.01,
        explanation: format!("why {id}"),
        objective: format!("objective {id}"),
        difficulty: 2,
    }
}

fn answer(id: &str, score: Option<f64>) -> Answer {
    Answer {
        question_id: id.into(),
        response: "1".into(),
        confidence: None,
        sure: None,
        score,
        feedback: String::new(),
        graded_by: if score.is_some() { GradedBy::Auto } else { GradedBy::Pending },
        elapsed_ms: 1000,
        note: String::new(),
        pass: None,
        card_id: None,
    }
}

/// A finished "Quiz me" quiz at `level` on unit u: questions a, b, c, d with these scores (`None`: left unanswered).
fn ladder_quiz(id: &str, level: u8, scores: &[Option<f64>]) -> Quiz {
    let c = course(None);
    let mut u = unit("u", "m", 2, 0);
    u.level = level;
    let questions: Vec<Question> = ["a", "b", "c", "d"]
        .iter()
        .zip(scores)
        .enumerate()
        .map(|(i, (q, _))| question(q, if i % 2 == 0 { QuestionKind::Mcq } else { QuestionKind::Numeric }))
        .collect();
    let answers = questions.iter().zip(scores).filter_map(|(q, s)| s.map(|s| answer(&q.id, Some(s)))).collect();
    Quiz {
        id: id.into(),
        course_id: "c".into(),
        title: "Level".into(),
        config: config(&u, &c),
        status: QuizStatus::Done,
        plan: vec![],
        questions,
        answers,
        score: None,
        passed: None,
        created_at: 0,
        started_at: Some(0),
        finished_at: Some(1),
        error: String::new(),
    }
}

/// The fix round `fix_config` asks for, written by echoing the misses with new wording, then answered with `scores`.
fn fix_round(of: &Quiz, scores: &[Option<f64>]) -> Quiz {
    let cfg = fix_config(of, &course(None)).expect("a fix round");
    let questions: Vec<Question> = misses(of)
        .into_iter()
        .map(|q| Question { id: format!("{}-fix", q.id), prompt: format!("{} Now with new numbers.", q.prompt), ..q.clone() })
        .collect();
    let answers = questions.iter().zip(scores).filter_map(|(q, s)| s.map(|s| answer(&q.id, Some(s)))).collect();
    Quiz { id: format!("{}-fix", of.id), config: cfg, questions, answers, ..of.clone() }
}

#[test]
fn a_quiz_with_every_answer_right_moves_the_unit_up_one_level() {
    let quiz = ladder_quiz("q", 1, &[Some(1.0), Some(1.0), Some(1.0), Some(1.0)]);
    assert_eq!(step(&quiz), Some(Step::Up(2)));
    assert_eq!(settle(1, &quiz), 2);
}

#[test]
fn misses_bring_a_fix_round_and_the_level_stays() {
    // Wrong, partly right and unanswered all count as misses.
    let quiz = ladder_quiz("q", 2, &[Some(1.0), Some(0.0), Some(0.5), None]);
    assert_eq!(step(&quiz), Some(Step::Fix(3)));
    assert_eq!(settle(2, &quiz), 2);
    let missed: Vec<&str> = misses(&quiz).iter().map(|q| q.id.as_str()).collect();
    assert_eq!(missed, ["b", "c", "d"]);
}

#[test]
fn fixing_every_miss_moves_the_unit_up() {
    let quiz = ladder_quiz("q", 2, &[Some(1.0), Some(0.0), Some(1.0), Some(0.0)]);
    let fix = fix_round(&quiz, &[Some(1.0), Some(1.0)]);
    assert_eq!(fix.config.level, Some(2), "a fix round is at the level of the quiz it fixes");
    assert_eq!(step(&fix), Some(Step::Up(3)));
    assert_eq!(settle(2, &fix), 3);
}

#[test]
fn a_miss_in_the_fix_round_stays_and_comes_back_alone() {
    let quiz = ladder_quiz("q", 1, &[Some(0.0), Some(0.0), Some(1.0), Some(0.0)]);
    let fix = fix_round(&quiz, &[Some(1.0), Some(0.0), Some(1.0)]);
    assert_eq!(step(&fix), Some(Step::Fix(1)));
    assert_eq!(settle(1, &fix), 1, "still a miss: the level stays");
    let again = fix_round(&fix, &[Some(1.0)]);
    assert_eq!(again.questions.len(), 1, "only the idea still missed comes back");
    assert_eq!(again.questions[0].objective, "objective b");
    assert_eq!(settle(1, &again), 2);
}

#[test]
fn the_top_level_stays_the_top() {
    let quiz = ladder_quiz("q", TOP, &[Some(1.0), Some(1.0), Some(1.0), Some(1.0)]);
    assert_eq!(step(&quiz), Some(Step::Top));
    assert_eq!(settle(TOP, &quiz), TOP);
    let missed = ladder_quiz("q", TOP, &[Some(1.0), Some(0.0), Some(1.0), Some(1.0)]);
    assert_eq!(step(&missed), Some(Step::Fix(1)), "a miss at the top still has a fix round");
}

#[test]
fn only_a_finished_quiz_at_the_units_level_moves_it() {
    let perfect = ladder_quiz("q", 2, &[Some(1.0), Some(1.0), Some(1.0), Some(1.0)]);
    assert_eq!(settle(3, &perfect), 3, "the unit already went past this quiz's level");
    let unfinished = Quiz { status: QuizStatus::Grading, ..perfect.clone() };
    assert_eq!(step(&unfinished), None);
    assert_eq!(settle(2, &unfinished), 2);
    let elsewhere = Quiz { config: crate::quiz::default_config(QuizKind::Practice, vec!["u".into()], &course(None)), ..perfect };
    assert_eq!(step(&elsewhere), None, "a quiz off the ladder never moves the level");
    assert_eq!(settle(2, &elsewhere), 2);
}

#[test]
fn each_level_asks_harder_questions_of_a_later_kind() {
    use QuestionKind::*;
    assert!(level(1).kinds.iter().all(|k| matches!(k, Mcq | TrueFalse)), "recognition: picking");
    assert!(level(2).kinds.iter().all(|k| matches!(k, Short | Cloze)), "recall: typing it from memory");
    assert!(level(3).kinds.contains(&Numeric) && level(3).kinds.contains(&Problem), "application: numbers, problems");
    assert!(level(4).kinds.contains(&Problem) && level(4).kinds.contains(&Explain), "transfer: problems, why");
    for n in 1..TOP {
        let (lo, hi) = (level(n), level(n + 1));
        assert!(lo.difficulty.0 <= hi.difficulty.0 && lo.difficulty.1 <= hi.difficulty.1, "level {n} to {}", n + 1);
        assert!(hi.count <= lo.count, "harder questions, fewer of them");
    }
    assert_eq!(level(1).difficulty, (1, 1));
    assert_eq!(level(TOP).difficulty, (3, 3));
    assert_eq!(level(0).n, 1, "out of range reads as the nearest level");
    assert_eq!(level(9).n, TOP);
}

#[test]
fn quiz_me_is_written_at_the_units_level() {
    let c = course(None);
    let mut u = unit("u", "m", 2, 0);
    for n in 1..=TOP {
        u.level = n;
        let cfg = config(&u, &c);
        assert_eq!(cfg.level, Some(n));
        assert_eq!(cfg.kinds, level(n).kinds);
        assert_eq!(cfg.count, level(n).count);
        assert_eq!(cfg.unit_ids, ["u"]);
        assert!(!cfg.auto_count && !cfg.include_prereqs && cfg.fixes.is_none());
    }
    u.level = 1;
    assert_eq!(config(&u, &c).difficulty, Difficulty::Easier);
    u.level = TOP;
    assert_eq!(config(&u, &c).difficulty, Difficulty::Harder);
}

#[test]
fn a_fix_round_holds_only_the_missed_ideas() {
    let quiz = ladder_quiz("q", 3, &[Some(1.0), Some(0.0), Some(1.0), None]);
    let cfg = fix_config(&quiz, &course(None)).expect("fix round");
    assert_eq!(cfg.fixes.as_deref(), Some("q"));
    assert_eq!(cfg.count, 2);
    assert_eq!(cfg.kinds, [QuestionKind::Numeric], "the kinds of the misses, once each");
    assert_eq!(cfg.unit_ids, ["u"]);
    let ask = fix_request(&quiz);
    assert!(ask.contains("case b") && ask.contains("case d"), "{ask}");
    assert!(!ask.contains("case a") && !ask.contains("case c"), "right answers stay out: {ask}");
    assert!(ask.contains("objective b") && ask.contains("exactly 2"), "{ask}");

    let perfect = ladder_quiz("p", 3, &[Some(1.0), Some(1.0), Some(1.0), Some(1.0)]);
    assert!(fix_config(&perfect, &course(None)).is_err(), "nothing to fix");
    let unfinished = Quiz { status: QuizStatus::InProgress, ..quiz.clone() };
    assert!(fix_config(&unfinished, &course(None)).is_err());
    let off = Quiz { config: crate::quiz::default_config(QuizKind::Practice, vec!["u".into()], &course(None)), ..quiz };
    assert!(fix_config(&off, &course(None)).is_err(), "only a Quiz me quiz has a fix round");
}

#[test]
fn a_fix_question_is_the_same_idea_asked_anew() {
    let quiz = ladder_quiz("q", 2, &[Some(0.0), Some(0.0), Some(1.0), Some(1.0)]);
    let targets = misses(&quiz);
    let anew = |q: &Question| Question {
        id: "new".into(),
        prompt: format!("{} With $x = 3$.", q.prompt),
        objective: "something else".into(),
        difficulty: 3,
        ..q.clone()
    };
    let written: Vec<Question> = targets.iter().map(|q| anew(q)).collect();
    let adopted = adopt_fix(&targets, written.clone()).expect("adopted");
    assert_eq!(adopted[0].objective, "objective a", "the objective is the missed one's, verbatim");
    assert_eq!(adopted[1].difficulty, 2, "at the missed one's difficulty");

    let mut same = written.clone();
    same[1].prompt = format!("  {}", targets[1].prompt.to_uppercase());
    assert!(adopt_fix(&targets, same).expect_err("identical").contains("Question 2"));
    let mut kind = written.clone();
    kind[0].kind = QuestionKind::TrueFalse;
    assert!(adopt_fix(&targets, kind).is_err(), "the kind stays");
    let mut other = written.clone();
    other[0].unit_id = "elsewhere".into();
    assert!(adopt_fix(&targets, other).is_err(), "the unit stays");
    assert!(adopt_fix(&targets, written[..1].to_vec()).is_err(), "one per miss");
}

#[test]
fn the_writer_and_the_tutor_are_told_the_level() {
    let brief = writer_brief(2, &[]);
    assert!(brief.contains("Level 2 of 4") && brief.contains(level(2).name), "{brief}");
    assert!(brief.contains("1–2"), "the difficulty range: {brief}");
    let mut base = unit("b", "m", 2, 0);
    base.title = "Limits".into();
    let top = writer_brief(TOP, &[&base]);
    assert!(top.contains("Limits"), "transfer combines with what it builds on: {top}");
    assert!(!writer_brief(1, &[&base]).contains("Limits"), "earlier levels stay on the unit");

    let mut u = unit("u", "m", 2, 0);
    u.title = "Chain rule".into();
    u.level = 3;
    let t = tutor_brief(&[&u]);
    assert!(t.contains("Chain rule") && t.contains("Level 3 of 4"), "{t}");
    for n in 1..=TOP {
        assert!(t.contains(level(n).name), "the whole ladder: {t}");
    }
}
