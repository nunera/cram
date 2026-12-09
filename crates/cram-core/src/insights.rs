//! Learning analytics: forecast, calibration, mistakes, weak objectives, activity.

use std::collections::{HashMap, HashSet};

use crate::quiz::shown;
use crate::{
    ActivityPoint, CalibrationBin, Card, Clock, Confidence, CourseView, ForecastPoint, HOUR, Insights, Mistake, Phase,
    Question, Quiz, Rating, ReviewLog, WeakObjective, day_string, mean,
};

const FORECAST_DAYS_WITHOUT_EXAM: i64 = 30;
const ACTIVITY_DAYS: i64 = 30;
const MAX_MISTAKES: usize = 50;
const MAX_WEAK_OBJECTIVES: usize = 10;
/// Quiz answers scoring below this are mistakes.
const MISTAKE_SCORE: f64 = 0.5;

pub fn build(view: &CourseView, logs: &[ReviewLog], quizzes: &[Quiz], clock: Clock) -> Insights {
    let units: HashSet<&str> = view.units.iter().map(|u| u.id.as_str()).collect();
    let logs: Vec<&ReviewLog> = logs.iter().filter(|l| units.contains(l.unit_id.as_str())).collect();
    let quizzes: Vec<&Quiz> = quizzes.iter().filter(|q| q.course_id == view.course.id).collect();
    Insights {
        forecast: forecast(view, clock),
        calibration: calibration(&logs),
        mistakes: mistakes(view.cards, &logs, &quizzes),
        weak_objectives: weak_objectives(&quizzes),
        activity: activity(&logs, clock),
    }
}

/// Mean predicted recall over reviewed cards for each day from today to the exam (or 30 days), with no further
/// study. Today uses now, the exam day uses the exam time, other days use local noon. Empty before any review.
fn forecast(view: &CourseView, clock: Clock) -> Vec<ForecastPoint> {
    let reviewed: Vec<&Card> = view.cards.iter().filter(|c| !c.suspended && c.memory.phase != Phase::New).collect();
    if reviewed.is_empty() {
        return Vec::new();
    }
    let today = clock.day_number(clock.now);
    let exam = view.course.exam_at.filter(|&at| clock.day_number(at) >= today);
    let last = exam.map_or(today + FORECAST_DAYS_WITHOUT_EXAM - 1, |at| clock.day_number(at));
    let p = view.params();
    (today..=last)
        .map(|n| {
            let at = match exam {
                _ if n == today => clock.now,
                Some(at) if n == last => at,
                _ => clock.start_of_day_number(n) + 12 * HOUR,
            };
            let recall = mean(reviewed.iter().map(|c| p.recall(&c.memory, at))).unwrap_or(0.0);
            ForecastPoint { day: day_string(n), recall }
        })
        .collect()
}

/// Per confidence level: reviews made at that confidence and how many were right (rating other than Again).
fn calibration(logs: &[&ReviewLog]) -> Vec<CalibrationBin> {
    [Confidence::Guess, Confidence::Unsure, Confidence::Sure]
        .into_iter()
        .map(|confidence| {
            let at_level = logs.iter().filter(|l| l.confidence == Some(confidence));
            let (total, correct) =
                at_level.fold((0u32, 0u32), |(t, c), l| (t + 1, c + u32::from(l.rating != Rating::Again)));
            CalibrationBin { confidence, total, correct }
        })
        .collect()
}

/// Every failed review (Again, typed response or not) and quiz answers scoring below 0.5: confident errors first,
/// then latest first; at most 50.
fn mistakes(cards: &[Card], logs: &[&ReviewLog], quizzes: &[&Quiz]) -> Vec<Mistake> {
    let cards: HashMap<&str, &Card> = cards.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut all: Vec<Mistake> = logs
        .iter()
        .filter(|l| l.rating == Rating::Again)
        .filter_map(|l| {
            let card = cards.get(l.card_id.as_str())?;
            Some(Mistake {
                unit_id: l.unit_id.clone(),
                prompt: card.front.clone(),
                response: l.response.clone(),
                correct: card.back.clone(),
                confident: l.confident_error || l.confidence == Some(Confidence::Sure),
                at: l.at,
                card_id: Some(card.id.clone()),
                question_id: None,
                note: String::new(),
            })
        })
        .collect();
    for quiz in quizzes {
        let questions: HashMap<&str, &Question> = quiz.questions.iter().map(|q| (q.id.as_str(), q)).collect();
        let at = quiz.finished_at.or(quiz.started_at).unwrap_or(quiz.created_at);
        for answer in &quiz.answers {
            let (Some(score), Some(q)) = (answer.score, questions.get(answer.question_id.as_str())) else {
                continue;
            };
            if score >= MISTAKE_SCORE {
                continue;
            }
            all.push(Mistake {
                unit_id: q.unit_id.clone(),
                prompt: q.prompt.clone(),
                response: shown(q, &answer.response),
                correct: shown(q, &q.answer),
                confident: answer.confidence == Some(Confidence::Sure),
                at,
                card_id: None,
                question_id: Some(q.id.clone()),
                note: answer.note.clone(),
            });
        }
    }
    all.sort_by(|a, b| b.confident.cmp(&a.confident).then(b.at.cmp(&a.at)).then_with(|| a.prompt.cmp(&b.prompt)));
    all.truncate(MAX_MISTAKES);
    all
}

/// Mean score per (unit, objective) over graded quiz answers; the lowest 10.
fn weak_objectives(quizzes: &[&Quiz]) -> Vec<WeakObjective> {
    let mut sums: HashMap<(&str, &str), (f64, u32)> = HashMap::new();
    for quiz in quizzes {
        let questions: HashMap<&str, &Question> = quiz.questions.iter().map(|q| (q.id.as_str(), q)).collect();
        for answer in &quiz.answers {
            let (Some(score), Some(q)) = (answer.score, questions.get(answer.question_id.as_str())) else {
                continue;
            };
            if q.objective.trim().is_empty() {
                continue;
            }
            let entry = sums.entry((q.unit_id.as_str(), q.objective.as_str())).or_insert((0.0, 0));
            entry.0 += score;
            entry.1 += 1;
        }
    }
    let mut weak: Vec<WeakObjective> = sums
        .into_iter()
        .map(|((unit_id, objective), (sum, attempts))| WeakObjective {
            unit_id: unit_id.to_owned(),
            objective: objective.to_owned(),
            score: sum / f64::from(attempts),
            attempts,
        })
        .collect();
    weak.sort_by(|a, b| {
        a.score
            .total_cmp(&b.score)
            .then(b.attempts.cmp(&a.attempts))
            .then_with(|| (&a.unit_id, &a.objective).cmp(&(&b.unit_id, &b.objective)))
    });
    weak.truncate(MAX_WEAK_OBJECTIVES);
    weak
}

/// Reviews and minutes per day over the last 30 days, oldest first, today included.
fn activity(logs: &[&ReviewLog], clock: Clock) -> Vec<ActivityPoint> {
    let today = clock.day_number(clock.now);
    let first = today - ACTIVITY_DAYS + 1;
    let mut per_day = vec![(0u32, 0u64); ACTIVITY_DAYS as usize];
    for l in logs {
        let n = clock.day_number(l.at);
        if (first..=today).contains(&n) {
            let slot = &mut per_day[(n - first) as usize];
            slot.0 += 1;
            slot.1 += u64::from(l.elapsed_ms);
        }
    }
    per_day
        .into_iter()
        .enumerate()
        .map(|(i, (reviews, ms))| ActivityPoint {
            day: day_string(first + i as i64),
            reviews,
            minutes: u16::try_from((ms + 30_000) / 60_000).unwrap_or(u16::MAX),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::{Answer, DAY, GradedBy, QuestionKind, QuizKind, QuizStatus, quiz::default_config};

    fn log(card: &str, at: i64, rating: Rating, confidence: Option<Confidence>, response: &str) -> ReviewLog {
        ReviewLog {
            id: format!("{card}-{at}"),
            card_id: card.into(),
            unit_id: "a".into(),
            at,
            rating,
            confidence,
            response: response.into(),
            predicted: 0.9,
            elapsed_ms: 20_000,
            confident_error: confidence == Some(Confidence::Sure) && rating == Rating::Again,
        }
    }

    fn question(id: &str, kind: QuestionKind, objective: &str) -> Question {
        Question {
            id: id.into(),
            unit_id: "a".into(),
            kind,
            prompt: format!("prompt {id}"),
            choices: vec!["alpha".into(), "beta".into(), "gamma".into()],
            answer: "2".into(),
            tolerance: 0.0,
            explanation: String::new(),
            objective: objective.into(),
            difficulty: 2,
        }
    }

    fn answer(q: &str, response: &str, score: Option<f64>, confidence: Option<Confidence>) -> Answer {
        Answer {
            question_id: q.into(),
            response: response.into(),
            confidence,
            sure: None,
            score,
            feedback: String::new(),
            graded_by: if score.is_some() { GradedBy::Auto } else { GradedBy::Pending },
            elapsed_ms: 1000,
            note: String::new(),
            pass: None,
        }
    }

    #[test]
    fn insights_from_logs_and_quizzes() {
        let course = course(Some(NOW + 5 * DAY));
        let units = vec![unit("a", "M", 2, NOW)];
        let cards = vec![reviewed_card("c1", "a", 3.0, 1.0), reviewed_card("c2", "a", 10.0, 2.0), new_card("c3", "a")];
        let view = CourseView {
            course: &course,
            units: &units,
            prereqs: &[],
            cards: &cards,
            checkpoints: &[],
            weights: &crate::fsrs::DEFAULT_WEIGHTS,
        };
        let logs = vec![
            log("c1", NOW - 2 * HOUR, Rating::Again, Some(Confidence::Sure), "wrong but sure"),
            log("c1", NOW - HOUR, Rating::Good, Some(Confidence::Sure), ""),
            log("c2", NOW - 3 * HOUR, Rating::Again, Some(Confidence::Guess), "a guess"),
            log("c2", NOW - 10 * DAY, Rating::Again, None, ""),
            log("c2", NOW - 40 * DAY, Rating::Hard, Some(Confidence::Unsure), ""),
            ReviewLog { unit_id: "other".into(), ..log("x", NOW, Rating::Again, Some(Confidence::Sure), "x") },
        ];
        let mut quiz = Quiz {
            id: "z".into(),
            course_id: "c".into(),
            title: "Checkpoint".into(),
            config: default_config(QuizKind::Checkpoint, vec!["a".into()], &course),
            status: QuizStatus::Done,
            questions: vec![
                question("q1", QuestionKind::Mcq, "chain rule"),
                question("q2", QuestionKind::Short, "chain rule"),
                question("q3", QuestionKind::Short, "gradients"),
                question("q4", QuestionKind::Short, "limits"),
            ],
            answers: vec![
                Answer { note: "I picked the first one too fast".into(), ..answer("q1", "0", Some(0.0), Some(Confidence::Sure)) },
                answer("q2", "ok", Some(0.6), None),
                answer("q3", "fine", Some(1.0), None),
                answer("q4", "?", None, None),
            ],
            score: None,
            passed: None,
            created_at: NOW - DAY,
            started_at: Some(NOW - DAY),
            finished_at: Some(NOW - DAY + HOUR),
            error: String::new(),
        };
        quiz.questions[1].answer = "the chain rule".into();
        let other_course = Quiz { course_id: "other".into(), ..quiz.clone() };
        let ins = build(&view, &logs, &[quiz, other_course], clock());

        // Forecast: today … exam day, falling without study.
        assert_eq!(ins.forecast.len(), 6);
        assert_eq!(ins.forecast[0].day, "2026-12-07");
        assert!(ins.forecast.windows(2).all(|w| w[1].recall < w[0].recall));
        let now_mean = (crate::fsrs::recall(&cards[0].memory, NOW) + crate::fsrs::recall(&cards[1].memory, NOW)) / 2.0;
        assert!((ins.forecast[0].recall - now_mean).abs() < 1e-12, "new cards excluded");

        // Calibration: Sure 2 (1 right), Guess 1 (0 right), Unsure 1 (1 right); other units ignored.
        let bin = |c| ins.calibration.iter().find(|b| b.confidence == c).unwrap();
        assert_eq!((bin(Confidence::Sure).total, bin(Confidence::Sure).correct), (2, 1));
        assert_eq!((bin(Confidence::Guess).total, bin(Confidence::Guess).correct), (1, 0));
        assert_eq!((bin(Confidence::Unsure).total, bin(Confidence::Unsure).correct), (1, 1));

        // Mistakes: confident first (the Sure review, then the Sure quiz answer), then the rest by recency.
        let m: Vec<(&str, bool)> = ins.mistakes.iter().map(|m| (m.prompt.as_str(), m.confident)).collect();
        assert_eq!(m, [("front c1", true), ("prompt q1", true), ("front c2", false), ("front c2", false)]);
        assert_eq!(ins.mistakes[3].response, "", "untyped Again reviews are mistakes too");
        assert!(ins.mistakes[2].at > ins.mistakes[3].at);
        assert_eq!(ins.mistakes[0].correct, "back c1");
        assert_eq!((ins.mistakes[1].response.as_str(), ins.mistakes[1].correct.as_str()), ("alpha", "gamma"));
        assert_eq!(ins.mistakes[1].question_id.as_deref(), Some("q1"));
        assert_eq!(ins.mistakes[1].note, "I picked the first one too fast", "the tutor reads what they added");
        assert_eq!(ins.mistakes[0].note, "");

        // Weak objectives: chain rule (0 + 0.6)/2, then gradients 1.0; pending and other-course answers ignored.
        let w: Vec<(&str, u32)> = ins.weak_objectives.iter().map(|w| (w.objective.as_str(), w.attempts)).collect();
        assert_eq!(w, [("chain rule", 2), ("gradients", 1)]);
        assert!((ins.weak_objectives[0].score - 0.3).abs() < 1e-12);

        // Activity: 30 days ending today; 40-day-old log excluded.
        assert_eq!(ins.activity.len(), 30);
        assert_eq!(ins.activity.last().unwrap().day, "2026-12-07");
        assert_eq!(ins.activity[29].reviews, 3);
        assert_eq!(ins.activity[29].minutes, 1, "60 s");
        assert_eq!(ins.activity[19].reviews, 1);
        assert_eq!(ins.activity.iter().map(|a| a.reviews).sum::<u32>(), 4);
    }

    #[test]
    fn forecast_without_reviews_or_exam() {
        let course = course(None);
        let cards = vec![new_card("n", "a")];
        let view = CourseView {
            course: &course,
            units: &[],
            prereqs: &[],
            cards: &cards,
            checkpoints: &[],
            weights: &crate::fsrs::DEFAULT_WEIGHTS,
        };
        assert!(build(&view, &[], &[], clock()).forecast.is_empty());
        let cards = vec![reviewed_card("r", "a", 5.0, 0.0)];
        let view = CourseView { cards: &cards, ..view };
        let ins = build(&view, &[], &[], clock());
        assert_eq!(ins.forecast.len(), 30);
        // Just reviewed: FSRS-7 keeps every prediction inside [1e-5, 1 − 1e-5].
        assert!((ins.forecast[0].recall - 1.0).abs() < 1e-4);
    }
}
