//! The unit ladder: four levels of questions, from recognising an idea to using it with what came before. "Quiz me"
//! asks at the unit's level; the misses come back as a short Fix your mistakes round, each the same idea asked anew,
//! and once every miss is fixed the unit moves up one. Nothing else moves it, and nothing else depends on it: the
//! tutor and cards work as they always have, the tutor only starting its questions at the unit's level.

use crate::quiz::shown;
use crate::{
    Course, Difficulty, FeedbackTiming, Id, Question, QuestionKind, Quiz, QuizConfig, QuizKind, QuizStatus, Unit,
};

/// The highest level.
pub const TOP: u8 = 4;

/// One level of the ladder.
#[derive(Debug)]
pub struct Level {
    /// 1 to [`TOP`].
    pub n: u8,
    /// "recall".
    pub name: &'static str,
    /// What its questions ask of the learner, as the quiz writer and the tutor are told.
    pub asks: &'static str,
    /// The question kinds a quiz at this level is written in.
    pub kinds: &'static [QuestionKind],
    /// The questions' difficulty (1–3), lowest and highest.
    pub difficulty: (u8, u8),
    /// How many questions "Quiz me" asks: fewer as they take longer.
    pub count: u8,
}

const LEVELS: [Level; TOP as usize] = [
    Level {
        n: 1,
        name: "recognition",
        asks: "recognise the right idea among others: which definition, rule or statement is right, true or false",
        kinds: &[QuestionKind::Mcq, QuestionKind::TrueFalse],
        difficulty: (1, 1),
        count: 6,
    },
    Level {
        n: 2,
        name: "recall",
        asks: "produce it from memory with nothing to pick from: the term, the formula, the next step, the missing word",
        kinds: &[QuestionKind::Short, QuestionKind::Cloze],
        difficulty: (1, 2),
        count: 6,
    },
    Level {
        n: 3,
        name: "application",
        asks: "use it: work a problem through to a number or a result",
        kinds: &[QuestionKind::Numeric, QuestionKind::Problem],
        difficulty: (2, 3),
        count: 5,
    },
    Level {
        n: 4,
        name: "analysis and transfer",
        asks: "multi-step problems that combine it with what it builds on, explaining why it works, finding the error in \
               a worked solution",
        kinds: &[QuestionKind::Problem, QuestionKind::Explain],
        difficulty: (3, 3),
        count: 4,
    },
];

/// Level `n`; out of range reads as the nearest level.
pub fn level(n: u8) -> &'static Level {
    &LEVELS[usize::from(n.clamp(1, TOP)) - 1]
}

/// "Quiz me" on `unit`: a short practice quiz on it alone, written at its level (that level's kinds, count and
/// difficulty), with feedback after each question.
pub fn config(unit: &Unit, course: &Course) -> QuizConfig {
    at(level(unit.level), vec![unit.id.clone()], course)
}

/// A quiz at level `l` on `unit_ids`.
fn at(l: &Level, unit_ids: Vec<Id>, course: &Course) -> QuizConfig {
    QuizConfig {
        kind: QuizKind::Practice,
        unit_ids,
        include_prereqs: false,
        count: l.count,
        auto_count: false,
        kinds: l.kinds.to_vec(),
        difficulty: match l.n {
            1 => Difficulty::Easier,
            TOP => Difficulty::Harder,
            _ => Difficulty::Mixed,
        },
        time_limit_min: None,
        pass_mark: course.settings.mastery_threshold,
        feedback: FeedbackTiming::Immediate,
        ask_confidence: course.settings.ask_confidence,
        shuffle: true,
        instructions: String::new(),
        effort: None,
        level: Some(l.n),
        fixes: None,
    }
}

/// The questions not fully right: wrong, partly right, passed on or left unanswered. One still being graded isn't.
pub fn misses(quiz: &Quiz) -> Vec<&Question> {
    quiz.questions
        .iter()
        .filter(|q| match quiz.answers.iter().find(|a| a.question_id == q.id) {
            None => true,
            Some(a) => a.score.is_some_and(|s| s < 1.0),
        })
        .collect()
}

/// What a finished quiz on the ladder means for its unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// This many misses to fix first; the level stays.
    Fix(usize),
    /// Every answer right: the unit moves up to this level.
    Up(u8),
    /// Every answer right at the top level.
    Top,
}

/// The step a quiz on the ladder ("Quiz me", or a fix round) takes once it is done; `None` for any other quiz.
pub fn step(quiz: &Quiz) -> Option<Step> {
    let n = quiz.config.level?;
    if quiz.status != QuizStatus::Done {
        return None;
    }
    let missed = misses(quiz).len();
    Some(if missed > 0 {
        Step::Fix(missed)
    } else if n >= TOP {
        Step::Top
    } else {
        Step::Up(n + 1)
    })
}

/// The unit's level once `quiz` is done: one up when the quiz moves it up from the level the unit is at, else the
/// same (the unit may already have gone past the quiz's level).
pub fn settle(unit_level: u8, quiz: &Quiz) -> u8 {
    match step(quiz) {
        Some(Step::Up(to)) if unit_level + 1 == to => to,
        _ => unit_level,
    }
}

/// The Fix your mistakes round of a finished quiz on the ladder: one question per miss, of the miss's kind, at the
/// quiz's level, in the order they were missed. The error says why there is none.
pub fn fix_config(quiz: &Quiz, course: &Course) -> Result<QuizConfig, &'static str> {
    let Some(n) = quiz.config.level else {
        return Err("Only a Quiz me quiz has a fix round.");
    };
    if quiz.status != QuizStatus::Done {
        return Err("Finish the quiz first.");
    }
    let missed = misses(quiz);
    if missed.is_empty() {
        return Err("Nothing to fix: every answer was right.");
    }
    let mut kinds: Vec<QuestionKind> = Vec::new();
    for q in &missed {
        if !kinds.contains(&q.kind) {
            kinds.push(q.kind);
        }
    }
    Ok(QuizConfig {
        count: u8::try_from(missed.len()).unwrap_or(u8::MAX).min(crate::quiz::max_count(QuizKind::Practice)),
        kinds,
        shuffle: false,
        effort: quiz.config.effort,
        fixes: Some(quiz.id.clone()),
        ..at(level(n), quiz.config.unit_ids.clone(), course)
    })
}

/// The quiz writer's job for a fix round of `quiz`: each miss with its objective, the right answer and what the
/// learner answered, to be asked again as a new question on the same idea.
pub fn fix_request(quiz: &Quiz) -> String {
    let missed = misses(quiz);
    let mut s = format!(
        "Write a Fix your mistakes round of exactly {} questions, one for each question the learner missed below, in \
         this order. Each tests the same idea as the one it replaces, on the same unitId, objective and kind, at its \
         difficulty, but with new numbers, a new example or new wording: never the same question again, and never the \
         same choices reshuffled. Aim it at the slip their answer shows.\n",
        missed.len()
    );
    for (i, q) in missed.iter().enumerate() {
        let theirs = quiz
            .answers
            .iter()
            .find(|a| a.question_id == q.id)
            .filter(|a| !a.response.trim().is_empty())
            .map_or_else(|| "nothing".to_owned(), |a| shown(q, &a.response));
        s.push_str(&format!(
            "\n{}. unitId {}; kind {}; difficulty {}; objective: {}\nQuestion: {}\nRight answer: {}\nThey answered: {}\n",
            i + 1,
            q.unit_id,
            kind_name(q.kind),
            q.difficulty,
            q.objective,
            q.prompt,
            shown(q, &q.answer),
            theirs
        ));
    }
    s.push_str(&format!("\nCall `submit_questions` once with these {} questions.", missed.len()));
    s
}

/// The writer's fix round for `targets` (the misses, in order): one question each, on the miss's unit and of its
/// kind, never the missed question word for word. Each keeps the miss's objective and difficulty. The error tells
/// the writer what to fix.
pub fn adopt_fix(targets: &[&Question], written: Vec<Question>) -> Result<Vec<Question>, String> {
    if written.len() != targets.len() {
        return Err(format!("Write exactly {} questions, one for each missed question, in order.", targets.len()));
    }
    let key = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    written
        .into_iter()
        .zip(targets)
        .enumerate()
        .map(|(i, (mut q, t))| {
            let n = i + 1;
            if q.unit_id != t.unit_id {
                return Err(format!("Question {n} is on unitId “{}”; the miss it replaces is on “{}”.", q.unit_id, t.unit_id));
            }
            if q.kind != t.kind {
                return Err(format!(
                    "Question {n} is {}; the miss it replaces is {}. Keep the kind.",
                    kind_name(q.kind),
                    kind_name(t.kind)
                ));
            }
            if key(&q.prompt) == key(&t.prompt) {
                return Err(format!(
                    "Question {n} is the missed question word for word. Change the numbers, the example or the wording."
                ));
            }
            q.objective.clone_from(&t.objective);
            q.difficulty = t.difficulty;
            Ok(q)
        })
        .collect()
}

/// What the quiz writer is told about a quiz at level `n`: the level, what it asks and the questions' difficulty;
/// at the top level, the units it builds on to combine it with.
pub fn writer_brief(n: u8, builds_on: &[&Unit]) -> String {
    let l = level(n);
    let (lo, hi) = l.difficulty;
    let range = if lo == hi { lo.to_string() } else { format!("{lo}–{hi}") };
    let mut s = format!(
        "Level {} of {TOP}, {}: every question asks the learner to {}. Question difficulty {range}.\n",
        l.n, l.name, l.asks
    );
    if l.n == TOP && !builds_on.is_empty() {
        let titles: Vec<String> = builds_on.iter().map(|u| format!("“{}”", u.title)).collect();
        s.push_str(&format!(
            "Combine the unit with what it builds on wherever a problem can use both: {}.\n",
            titles.join(", ")
        ));
    }
    s
}

/// What the tutor is told: where each of its units stands, and the ladder itself.
pub fn tutor_brief(units: &[&Unit]) -> String {
    let mut s = String::new();
    for u in units {
        let l = level(u.level);
        s.push_str(&format!("“{}” is at Level {} of {TOP} ({}).\n", u.title, l.n, l.name));
    }
    s.push_str("\nThe ladder:\n");
    for l in &LEVELS {
        s.push_str(&format!("{}. {}: {}.\n", l.n, capitalized(l.name), l.asks));
    }
    s
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A question kind's wire name ("trueFalse").
fn kind_name(k: QuestionKind) -> String {
    serde_json::to_value(k).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

#[cfg(test)]
mod tests;
