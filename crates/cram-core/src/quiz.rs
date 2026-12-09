//! Quizzes: auto-grading, scoring, question allocation and per-kind defaults.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::graph::{ancestors, topo_order, unit_states};
use crate::{
    Answer, CardKind, Clock, Confidence, Course, CourseView, Difficulty, FeedbackTiming, GradedBy, Id, Question,
    QuestionKind, Quiz, QuizConfig, QuizKind, QuizStatus,
};

/// What the learner says on the feedback after an answer: how sure they were (1–10; `None` keeps what was said)
/// and anything they want to add (trimmed, up to 2000 characters).
pub fn reflect<'a>(
    answers: &'a mut [Answer],
    question_id: &str,
    sure: Option<u8>,
    note: &str,
) -> Result<&'a Answer, &'static str> {
    let level = crate::priming::sure_level(sure)?;
    let note = note.trim();
    if note.chars().count() > 2000 {
        return Err("Keep the comment to 2000 characters.");
    }
    let a = answers.iter_mut().find(|a| a.question_id == question_id).ok_or("Answer the question first.")?;
    if level.is_some() {
        a.confidence = level;
        a.sure = sure;
    }
    a.note = note.to_owned();
    Ok(a)
}

/// What a quiz answer asks of the tutor, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Focus {
    /// Sure and not fully right: a misconception to fix before anything else.
    FixFirst,
    /// Wrong, partly right or skipped without being sure: teach it.
    Teach,
    /// Right on a guess or unsure: shaky knowledge to reinforce.
    Reinforce,
    /// Right and sure, or right without being asked how sure: don't reteach it.
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Right,
    Partly,
    Wrong,
    Skipped,
}

/// One question of a finished quiz as the tutor reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionResult {
    /// Its number in the quiz, from 1.
    pub n: usize,
    pub question_id: Id,
    pub kind: QuestionKind,
    pub prompt: String,
    pub objective: String,
    /// What they answered, choices as their text; empty when skipped.
    pub response: String,
    /// The right answer, choices as their text.
    pub correct: String,
    pub explanation: String,
    pub outcome: Outcome,
    /// 0–1; `None` when skipped.
    pub score: Option<f64>,
    pub confidence: Option<Confidence>,
    /// How sure, 1–10, when they said it.
    pub sure: Option<u8>,
    /// Their comment on the feedback.
    pub note: String,
    /// The comment asks something: answer it.
    pub asks: bool,
    /// The grader's feedback on a written answer.
    pub feedback: String,
    pub focus: Focus,
}

/// The unit's questions in a finished quiz, in teaching order: by focus, a comment that asks something first, then
/// quiz order. Answers still being graded are left out.
pub fn results(quiz: &Quiz, unit_id: &str) -> Vec<QuestionResult> {
    let answers: HashMap<&str, &Answer> = quiz.answers.iter().map(|a| (a.question_id.as_str(), a)).collect();
    let mut out: Vec<QuestionResult> = quiz
        .questions
        .iter()
        .enumerate()
        .filter(|(_, q)| q.unit_id == unit_id)
        .filter_map(|(i, q)| {
            let a = answers.get(q.id.as_str()).copied();
            let score = match a {
                Some(a) => Some(a.score?),
                None => None,
            };
            let outcome = match score {
                None => Outcome::Skipped,
                Some(s) if s >= 1.0 => Outcome::Right,
                Some(s) if s > 0.0 => Outcome::Partly,
                Some(_) => Outcome::Wrong,
            };
            let confidence = a.and_then(|a| a.confidence);
            let focus = match (outcome, confidence) {
                (Outcome::Right, Some(Confidence::Guess | Confidence::Unsure)) => Focus::Reinforce,
                (Outcome::Right, _) => Focus::Skip,
                (_, Some(Confidence::Sure)) => Focus::FixFirst,
                _ => Focus::Teach,
            };
            let note = a.map(|a| a.note.clone()).unwrap_or_default();
            Some(QuestionResult {
                n: i + 1,
                question_id: q.id.clone(),
                kind: q.kind,
                prompt: q.prompt.clone(),
                objective: q.objective.clone(),
                response: a.map(|a| shown(q, &a.response)).unwrap_or_default(),
                correct: shown(q, &q.answer),
                explanation: q.explanation.clone(),
                outcome,
                score,
                confidence,
                sure: a.and_then(|a| a.sure),
                asks: asks(&note),
                note,
                feedback: a.map(|a| a.feedback.clone()).unwrap_or_default(),
                focus,
            })
        })
        .collect();
    out.sort_by_key(|r| (r.focus, !r.asks, r.n));
    out
}

/// Whether a comment asks something: a question mark, or a question word first ("why", "how do I", "is it").
fn asks(note: &str) -> bool {
    const OPENERS: [&str; 18] = [
        "why", "how", "what", "when", "where", "which", "who", "is", "are", "does", "do", "did", "can", "could",
        "should", "would", "isn't", "doesn't",
    ];
    let note = note.trim();
    let first = note.split(|c: char| !c.is_alphanumeric() && c != '\'').next().unwrap_or("").to_lowercase();
    note.contains('?') || OPENERS.contains(&first.as_str())
}

/// The newest finished quiz, of any kind, with a question on the unit.
pub fn latest<'a>(quizzes: &'a [Quiz], unit_id: &str) -> Option<&'a Quiz> {
    quizzes
        .iter()
        .filter(|q| q.status == QuizStatus::Done && q.questions.iter().any(|x| x.unit_id == unit_id))
        .max_by_key(|q| (q.finished_at.unwrap_or(q.created_at), q.created_at))
}

/// Questions the learner was sure about and didn't get fully right, once graded: each comes back as a card
/// ("You were sure about this one; it comes back soon").
pub fn sure_misses(quiz: &Quiz) -> Vec<&Question> {
    quiz.questions
        .iter()
        .filter(|q| {
            quiz.answers.iter().any(|a| {
                a.question_id == q.id && a.confidence == Some(Confidence::Sure) && a.score.is_some_and(|s| s < 1.0)
            })
        })
        .collect()
}

/// A card from a quiz question: the prompt on the front, the answer (choices as text) on the back.
pub fn card_input(q: &Question) -> contract::CardInput {
    contract::CardInput {
        unit_id: q.unit_id.clone(),
        kind: match q.kind {
            QuestionKind::Explain => CardKind::Explain,
            QuestionKind::Problem => CardKind::Problem,
            _ => CardKind::Basic,
        },
        front: q.prompt.clone(),
        back: shown(q, &q.answer),
        explanation: q.explanation.clone(),
        hint: String::new(),
        source_locator: String::new(),
    }
}

/// Choice questions store indices; show the choice text instead ("0,2" → "alpha; gamma").
pub fn shown(q: &Question, value: &str) -> String {
    if !matches!(q.kind, QuestionKind::Mcq | QuestionKind::MultiSelect | QuestionKind::TrueFalse) {
        return value.to_owned();
    }
    let texts: Option<Vec<&str>> = value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<usize>().ok().and_then(|i| q.choices.get(i)).map(String::as_str))
        .collect();
    match texts {
        Some(texts) if !texts.is_empty() => texts.join("; "),
        _ => value.to_owned(),
    }
}

/// Auto-gradable kinds (Mcq, MultiSelect, TrueFalse, Numeric, Cloze, Short when normalized text matches)
/// → Some(score 0–1). Explain/Problem and non-matching Short → None (agent grades).
///
/// - Mcq/TrueFalse: the picked index (or the choice's text) must equal the answer index.
/// - MultiSelect: 1.0 for the exact set, else |correct ∩ picked| / |correct ∪ picked|.
/// - Numeric: units are stripped; within the relative `tolerance` (absolute 1e-9 when the answer is 0).
///   Responses that are not a plain number ("√2", "3×10^4") go to the agent.
/// - Cloze/Short: equal after normalizing case, whitespace, punctuation and simple LaTeX (`$`, braces);
///   otherwise None, since a different wording may still be right.
///
/// A malformed answer key also yields None.
pub fn auto_grade(q: &Question, response: &str) -> Option<f64> {
    match q.kind {
        QuestionKind::Mcq | QuestionKind::TrueFalse => {
            let answer: usize = q.answer.trim().parse().ok()?;
            let picked = choice_index(q, response.trim());
            Some(if picked == Some(answer) { 1.0 } else { 0.0 })
        }
        QuestionKind::MultiSelect => {
            let correct = q
                .answer
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<usize>().ok())
                .collect::<Option<BTreeSet<usize>>>()?;
            // Unrecognized picks count as wrong picks.
            let picked: BTreeSet<usize> = response
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .enumerate()
                .map(|(i, s)| choice_index(q, s).unwrap_or(usize::MAX - i))
                .collect();
            if correct == picked {
                return Some(1.0);
            }
            let both = correct.intersection(&picked).count();
            let either = correct.union(&picked).count();
            Some(both as f64 / either as f64)
        }
        QuestionKind::Numeric => {
            let answer = parse_number(&q.answer)?;
            let given = parse_number(response)?;
            let ok = if answer == 0.0 {
                given.abs() <= 1e-9
            } else {
                (given - answer).abs() <= (q.tolerance.max(0.0) + 1e-9) * answer.abs()
            };
            Some(if ok { 1.0 } else { 0.0 })
        }
        QuestionKind::Cloze | QuestionKind::Short => {
            let expected = normalize(&q.answer);
            (!expected.is_empty() && expected == normalize(response)).then_some(1.0)
        }
        QuestionKind::Explain | QuestionKind::Problem => None,
    }
}

/// Index of a choice given as an index ("2") or as its text.
fn choice_index(q: &Question, picked: &str) -> Option<usize> {
    if let Ok(i) = picked.parse::<usize>() {
        return Some(i);
    }
    let picked = normalize(picked);
    let default_tf = ["True", "False"];
    let texts: Vec<&str> = if q.choices.is_empty() && q.kind == QuestionKind::TrueFalse {
        default_tf.to_vec()
    } else {
        q.choices.iter().map(String::as_str).collect()
    };
    texts.iter().position(|c| normalize(c) == picked)
}

/// Lowercase; drop `$`, braces and sentence punctuation; collapse whitespace.
fn normalize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !matches!(c, '$' | '{' | '}' | '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '`'))
        .flat_map(char::to_lowercase)
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A plain number with optional trailing units: "-3.5", "1,250 m", "2.5e3 J", "3/4", "x = 12 kg", "45%".
fn parse_number(s: &str) -> Option<f64> {
    let s = s.rsplit('=').next().unwrap_or(s);
    let s = s.replace('−', "-").replace('$', "");
    let s = s.trim().trim_start_matches(['≈', '~']).trim();
    let s = strip_thousands(s);
    let (value, rest) = leading_float(&s)?;
    let rest = rest.trim_start();
    let (value, rest) = match rest.strip_prefix('/') {
        Some(den) if den.trim_start().starts_with(|c: char| c.is_ascii_digit()) => {
            let (d, rest) = leading_float(den.trim_start())?;
            if d == 0.0 {
                return None;
            }
            (value / d, rest.trim_start())
        }
        _ => (value, rest),
    };
    let compact: String = rest.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    let unit_like = rest.is_empty()
        || (rest.starts_with(|c: char| c.is_alphabetic() || matches!(c, '%' | '°' | 'µ' | 'Ω'))
            && !compact.starts_with("x10")
            && !compact.starts_with("×10"));
    (unit_like && value.is_finite()).then_some(value)
}

/// Removes commas that separate thousands ("1,250,000" → "1250000"); other commas stay.
fn strip_thousands(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        let thousands = c == ','
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.len() >= i + 4
            && chars[i + 1..i + 4].iter().all(char::is_ascii_digit)
            && chars.get(i + 4).is_none_or(|n| !n.is_ascii_digit());
        if !thousands {
            out.push(c);
        }
    }
    out
}

/// The longest prefix that parses as a float, and the rest.
fn leading_float(s: &str) -> Option<(f64, &str)> {
    let end = s
        .char_indices()
        .take_while(|&(_, c)| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'))
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    (1..=end).rev().filter(|&i| s.is_char_boundary(i)).find_map(|i| {
        let head = &s[..i];
        // Reject "inf"/"nan" spellings and bare signs; require a digit.
        if !head.bytes().any(|b| b.is_ascii_digit()) {
            return None;
        }
        head.parse::<f64>().ok().map(|v| (v, &s[i..]))
    })
}

/// Mean of scores (Pending answers excluded until graded); passed = score ≥ pass_mark when all graded.
///
/// Questions left unanswered count as 0. No questions, or every answer still pending → (None, None).
pub fn finalize(quiz: &Quiz) -> (Option<f64>, Option<bool>) {
    let answers: HashMap<&str, _> = quiz.answers.iter().map(|a| (a.question_id.as_str(), a)).collect();
    let mut pending = false;
    let mut scores = Vec::with_capacity(quiz.questions.len());
    for q in &quiz.questions {
        match answers.get(q.id.as_str()) {
            Some(a) => match a.score {
                Some(s) if a.graded_by != GradedBy::Pending => scores.push(s.clamp(0.0, 1.0)),
                _ => pending = true,
            },
            None => scores.push(0.0),
        }
    }
    let score = crate::mean(scores);
    let passed = match (score, pending) {
        (Some(s), false) => Some(s >= quiz.config.pass_mark),
        _ => None,
    };
    (score, passed)
}

/// How many questions per unit: proportional to unit weight, boosted for low mastery/weak objectives under
/// Adaptive, plus prerequisites when `include_prereqs` (≈25% of the count). Sums to `config.count`.
///
/// Every scoped unit gets at least one question when the count allows. An empty scope means the whole course.
/// Weak objectives show up through checkpoint scores, which are part of mastery. Returns an empty list only when
/// the course has no units in scope.
pub fn allocate(view: &CourseView, config: &QuizConfig, clock: Clock) -> Vec<(Id, u8)> {
    let known: HashMap<&str, u8> = view.units.iter().map(|u| (u.id.as_str(), u.weight.max(1))).collect();
    let mut seen = HashSet::new();
    let scope: Vec<Id> = if config.unit_ids.is_empty() {
        topo_order(view.units, view.prereqs)
    } else {
        config
            .unit_ids
            .iter()
            .filter(|id| known.contains_key(id.as_str()) && seen.insert(id.as_str()))
            .cloned()
            .collect()
    };
    if scope.is_empty() {
        return Vec::new();
    }
    let in_scope: HashSet<&str> = scope.iter().map(String::as_str).collect();
    let mut prereqs: Vec<Id> = Vec::new();
    if config.include_prereqs {
        for id in &scope {
            for a in ancestors(view.prereqs, id) {
                if known.contains_key(a.as_str()) && !in_scope.contains(a.as_str()) && !prereqs.contains(&a) {
                    prereqs.push(a);
                }
            }
        }
    }

    let mastery: HashMap<String, f64> = if config.difficulty == Difficulty::Adaptive {
        unit_states(view, clock).into_iter().map(|s| (s.unit_id, s.mastery)).collect()
    } else {
        HashMap::new()
    };
    let weight_of = |id: &Id| {
        let base = f64::from(known[id.as_str()]);
        // Adaptive: up to twice the share for a unit with no mastery yet.
        base * (2.0 - mastery.get(id).copied().unwrap_or(1.0).clamp(0.0, 1.0))
    };

    let count = u32::from(config.count);
    let scope_min = count.min(scope.len() as u32);
    let prereq_share =
        if prereqs.is_empty() { 0 } else { ((f64::from(count) * 0.25).round() as u32).min(count - scope_min) };
    let scope_counts = apportion(&scope.iter().map(weight_of).collect::<Vec<_>>(), count - prereq_share, true);
    let prereq_counts = apportion(&prereqs.iter().map(weight_of).collect::<Vec<_>>(), prereq_share, false);

    scope
        .into_iter()
        .zip(scope_counts)
        .chain(prereqs.into_iter().zip(prereq_counts))
        .filter(|&(_, n)| n > 0)
        .map(|(id, n)| (id, u8::try_from(n).unwrap_or(u8::MAX)))
        .collect()
}

/// Largest-remainder apportionment of `total` by `weights`. With `min_one`, every entry gets at least one when
/// `total` allows (taken from the largest shares), else the heaviest get one each. Sums to `total` whenever
/// `weights` is non-empty.
fn apportion(weights: &[f64], total: u32, min_one: bool) -> Vec<u32> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    let mut heaviest: Vec<usize> = (0..n).collect();
    heaviest.sort_by(|&a, &b| weights[b].total_cmp(&weights[a]).then(a.cmp(&b)));
    if min_one && (total as usize) < n {
        let mut counts = vec![0u32; n];
        for &i in heaviest.iter().take(total as usize) {
            counts[i] = 1;
        }
        return counts;
    }

    let sum: f64 = weights.iter().sum();
    let quotas: Vec<f64> = weights
        .iter()
        .map(|w| if sum > 0.0 { w / sum * f64::from(total) } else { f64::from(total) / n as f64 })
        .collect();
    let mut counts: Vec<u32> = quotas.iter().map(|q| q.floor() as u32).collect();
    let given: u32 = counts.iter().sum();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let frac = |i: usize| quotas[i] - quotas[i].floor();
        frac(b).total_cmp(&frac(a)).then(weights[b].total_cmp(&weights[a])).then(a.cmp(&b))
    });
    for &i in order.iter().cycle().take(total.saturating_sub(given) as usize) {
        counts[i] += 1;
    }

    if min_one {
        for &i in heaviest.iter() {
            if counts[i] == 0 {
                // Take one from the largest share (ties: the lighter, later entry gives).
                let donor = (0..n)
                    .filter(|&j| counts[j] > 1)
                    .max_by(|&a, &b| counts[a].cmp(&counts[b]).then(weights[b].total_cmp(&weights[a])).then(a.cmp(&b)));
                if let Some(j) = donor {
                    counts[j] -= 1;
                    counts[i] = 1;
                }
            }
        }
    }
    counts
}

/// Sensible defaults per quiz kind.
pub fn default_config(kind: QuizKind, unit_ids: Vec<Id>, course: &Course) -> QuizConfig {
    let settings = &course.settings;
    let base = QuizConfig {
        kind,
        unit_ids,
        include_prereqs: false,
        count: 8,
        // Every question the learner answers is multiple choice.
        kinds: vec![QuestionKind::Mcq],
        difficulty: Difficulty::Mixed,
        time_limit_min: None,
        pass_mark: settings.mastery_threshold,
        feedback: FeedbackTiming::Immediate,
        ask_confidence: settings.ask_confidence,
        shuffle: true,
        instructions: String::new(),
    };
    match kind {
        QuizKind::Checkpoint => QuizConfig { ask_confidence: true, ..base },
        QuizKind::Pretest => QuizConfig {
            count: 5,
            pass_mark: 0.0,
            feedback: FeedbackTiming::End,
            ..base
        },
        QuizKind::Placement => {
            QuizConfig { count: 10, difficulty: Difficulty::Harder, feedback: FeedbackTiming::End, ..base }
        }
        QuizKind::Practice => QuizConfig {
            count: 10,
            include_prereqs: true,
            difficulty: Difficulty::Adaptive,
            ..base
        },
        QuizKind::Mock => QuizConfig {
            count: 30,
            time_limit_min: Some(90),
            feedback: FeedbackTiming::End,
            ..base
        },
    }
}

// ───────────────────────── legacy questions → multiple choice ─────────────────────────

/// Unanswered questions of an unfinished quiz that aren't multiple choice. Quizzes written before every question
/// was mcq asked for typed answers (numeric, short, problem…); the learner never types, so these are rewritten
/// as mcq before they're shown. Answered questions stay as they were.
pub fn to_mcq(quiz: &Quiz) -> Vec<&Question> {
    if !matches!(quiz.status, QuizStatus::Ready | QuizStatus::InProgress | QuizStatus::Rewriting) {
        return Vec::new();
    }
    let answered: HashSet<&str> = quiz.answers.iter().map(|a| a.question_id.as_str()).collect();
    quiz.questions.iter().filter(|q| q.kind != QuestionKind::Mcq && !answered.contains(q.id.as_str())).collect()
}

/// The quiz writer's job for [`to_mcq`]'s questions: each rewritten as one mcq on the same objective, its model
/// answer the right choice and three distractors from typical mistakes, delivered with `submit_questions` in order.
pub fn rewrite_request(questions: &[&Question]) -> String {
    let n = questions.len();
    let mut m = format!(
        "Rewrite these {n} quiz question(s) as multiple choice: the learner never types an answer.\n\
         For each, write one mcq question that:\n\
         - keeps its unitId and objective (verbatim), its idea and its difficulty;\n\
         - asks the prompt so it can be answered by picking (drop \"show your steps\" and the like);\n\
         - has 4 choices: the model answer below as the correct one (as short as a choice can be) and 3 plausible \
         distractors from typical mistakes on this question;\n\
         - keeps the explanation as the why, naming the tempting wrong choices.\n"
    );
    for (i, q) in questions.iter().enumerate() {
        m.push_str(&format!(
            "\n## Question {} (unitId: {}, was {:?}, difficulty {})\nObjective: {}\nPrompt:\n{}\nModel answer:\n{}\n",
            i + 1,
            q.unit_id,
            q.kind,
            q.difficulty,
            q.objective,
            q.prompt,
            if q.choices.is_empty() { q.answer.clone() } else { shown_answer(q) },
        ));
        if !q.explanation.trim().is_empty() {
            m.push_str(&format!("Explanation:\n{}\n", q.explanation));
        }
    }
    m.push_str(&format!(
        "\nCall `submit_questions` once with exactly {n} mcq question(s), in this order (question 1 first)."
    ));
    m
}

/// A choice question's answer as the text of its right choice(s).
fn shown_answer(q: &Question) -> String {
    q.answer
        .split(',')
        .map(|i| i.trim().parse::<usize>().ok().and_then(|i| q.choices.get(i)).cloned().unwrap_or_else(|| i.to_owned()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The writer's mcq questions for `targets`, paired by order. Each keeps its original's id, unit, objective and
/// difficulty (and explanation when the new one has none); a missing one is None (skipped).
pub fn adopt_rewrite(targets: &[Question], written: Vec<Question>) -> Vec<(Id, Option<Question>)> {
    let mut written = written.into_iter();
    targets
        .iter()
        .map(|t| {
            let q = written.next().filter(|q| q.kind == QuestionKind::Mcq).map(|q| Question {
                id: t.id.clone(),
                unit_id: t.unit_id.clone(),
                objective: t.objective.clone(),
                difficulty: t.difficulty,
                explanation: if q.explanation.trim().is_empty() { t.explanation.clone() } else { q.explanation },
                tolerance: 0.0,
                ..q
            });
            (t.id.clone(), q)
        })
        .collect()
}

/// The mcq a legacy question becomes without an agent, when its data alone makes one: a number answer with three
/// results of typical slips (sign, inverted ratio, factor of 2, off by one, factor of 10); a true/false or a
/// one-answer pick as its own choices. None: it can't be made fair, so the question is skipped.
pub fn fallback_mcq(q: &Question) -> Option<Question> {
    let mcq = |choices: Vec<String>, answer: usize| Question {
        kind: QuestionKind::Mcq,
        choices,
        answer: answer.to_string(),
        tolerance: 0.0,
        ..q.clone()
    };
    match q.kind {
        QuestionKind::Mcq => Some(q.clone()),
        QuestionKind::TrueFalse => {
            let choices = if q.choices.len() == 2 { q.choices.clone() } else { vec!["True".into(), "False".into()] };
            let answer: usize = q.answer.trim().parse().ok().filter(|a| *a < 2)?;
            Some(mcq(choices, answer))
        }
        QuestionKind::MultiSelect => {
            let answer: usize = q.answer.trim().parse().ok().filter(|a| *a < q.choices.len())?;
            (q.choices.len() >= 2).then(|| mcq(q.choices.clone(), answer))
        }
        QuestionKind::Numeric => {
            let x = parse_number(&q.answer)?;
            let right = q.answer.trim().to_owned();
            let close = |v: f64| (v - x).abs() <= (q.tolerance.max(0.0) + 1e-9) * x.abs().max(1e-9);
            let mut wrong: Vec<String> = Vec::new();
            for v in [-x, 1.0 / x, 2.0 * x, x / 2.0, x + 1.0, x - 1.0, 10.0 * x, x + 2.0] {
                let text = number_text(v);
                if v.is_finite() && !close(v) && text != right && !wrong.contains(&text) {
                    wrong.push(text);
                }
                if wrong.len() == 3 {
                    break;
                }
            }
            let at = (crate::fsrs::seed(&q.id) % 4) as usize;
            wrong.insert(at, right);
            Some(mcq(wrong, at))
        }
        QuestionKind::Short | QuestionKind::Cloze | QuestionKind::Explain | QuestionKind::Problem => None,
    }
}

/// A distractor number as a learner would write it: whole numbers plain, others to 4 decimals, trailing zeros off.
fn number_text(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Puts rewritten questions in place of the ones with their ids; None drops one (skipped: it doesn't count).
/// Answered questions are never touched. Answers how many questions changed.
pub fn swap_in(quiz: &mut Quiz, rewritten: Vec<(Id, Option<Question>)>) -> usize {
    let answered: HashSet<String> = quiz.answers.iter().map(|a| a.question_id.clone()).collect();
    let mut changed = 0;
    for (id, new) in rewritten {
        if answered.contains(&id) {
            continue;
        }
        let Some(i) = quiz.questions.iter().position(|q| q.id == id) else { continue };
        changed += 1;
        match new {
            Some(q) => quiz.questions[i] = Question { id, ..q },
            None => {
                quiz.questions.remove(i);
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::{Answer, CheckpointResult, Confidence, QuizStatus, Unit};

    fn question(kind: QuestionKind, choices: &[&str], answer: &str, tolerance: f64) -> Question {
        Question {
            id: "q".into(),
            unit_id: "a".into(),
            kind,
            prompt: "?".into(),
            choices: choices.iter().map(|s| s.to_string()).collect(),
            answer: answer.into(),
            tolerance,
            explanation: String::new(),
            objective: String::new(),
            difficulty: 2,
        }
    }

    #[test]
    fn auto_grade_table() {
        use QuestionKind::*;
        let abc = ["alpha", "beta", "gamma", "delta"];
        let cases: Vec<(Question, &str, Option<f64>)> = vec![
            (question(Mcq, &abc, "2", 0.0), "2", Some(1.0)),
            (question(Mcq, &abc, "2", 0.0), " 2 ", Some(1.0)),
            (question(Mcq, &abc, "2", 0.0), "1", Some(0.0)),
            (question(Mcq, &abc, "2", 0.0), "Gamma", Some(1.0)),
            (question(Mcq, &abc, "2", 0.0), "", Some(0.0)),
            (question(Mcq, &abc, "two", 0.0), "2", None),
            (question(TrueFalse, &[], "1", 0.0), "false", Some(1.0)),
            (question(TrueFalse, &["True", "False"], "0", 0.0), "1", Some(0.0)),
            (question(MultiSelect, &abc, "0,2", 0.0), "2, 0", Some(1.0)),
            (question(MultiSelect, &abc, "0,2", 0.0), "0", Some(0.5)),
            (question(MultiSelect, &abc, "0,2", 0.0), "0,1", Some(1.0 / 3.0)),
            (question(MultiSelect, &abc, "0,2", 0.0), "0,1,2,3", Some(0.5)),
            (question(MultiSelect, &abc, "0,2", 0.0), "1,3", Some(0.0)),
            (question(MultiSelect, &abc, "0,2", 0.0), "", Some(0.0)),
            (question(Numeric, &[], "9.81", 0.01), "9.8", Some(1.0)),
            (question(Numeric, &[], "9.81", 0.01), "9.7 m/s^2", Some(0.0)),
            (question(Numeric, &[], "9.81", 0.01), "9.81 m/s²", Some(1.0)),
            (question(Numeric, &[], "1250", 0.0), "1,250 N", Some(1.0)),
            (question(Numeric, &[], "0.75", 0.0), "3/4", Some(1.0)),
            (question(Numeric, &[], "2500", 0.001), "2.5e3", Some(1.0)),
            (question(Numeric, &[], "-4", 0.0), "x = −4", Some(1.0)),
            (question(Numeric, &[], "0", 0.05), "0.001", Some(0.0)),
            (question(Numeric, &[], "0", 0.05), "0", Some(1.0)),
            (question(Numeric, &[], "0.1", 0.0), "0.1", Some(1.0)),
            (question(Numeric, &[], "30000", 0.0), "3 x 10^4", None),
            (question(Numeric, &[], "1.41", 0.01), "√2", None),
            (question(Numeric, &[], "1.41", 0.01), "1.41^2", None),
            (question(Numeric, &[], "pi", 0.01), "3.14", None),
            (question(Short, &[], "The Chain Rule.", 0.0), "  the chain   rule ", Some(1.0)),
            (question(Short, &[], "The Chain Rule", 0.0), "product rule", None),
            (question(Short, &[], "$\\frac{1}{2}$", 0.0), "\\frac12", Some(1.0)),
            (question(Cloze, &[], "gradient", 0.0), "Gradient", Some(1.0)),
            (question(Cloze, &[], "gradient", 0.0), "divergence", None),
            (question(Explain, &[], "because", 0.0), "because", None),
            (question(Problem, &[], "42", 0.0), "42", None),
        ];
        for (q, response, expected) in cases {
            let got = auto_grade(&q, response);
            let close = match (got, expected) {
                (Some(a), Some(b)) => (a - b).abs() < 1e-12,
                (a, b) => a == b,
            };
            assert!(close, "{:?} answer {:?} response {response:?}: got {got:?}, want {expected:?}", q.kind, q.answer);
        }
    }

    fn quiz(questions: usize, answers: Vec<(usize, Option<f64>, GradedBy)>) -> Quiz {
        let course = course(None);
        Quiz {
            id: "z".into(),
            course_id: "c".into(),
            title: "Checkpoint".into(),
            config: default_config(QuizKind::Checkpoint, vec!["a".into()], &course),
            status: QuizStatus::Grading,
            questions: (0..questions)
                .map(|i| Question { id: format!("q{i}"), ..question(QuestionKind::Short, &[], "x", 0.0) })
                .collect(),
            answers: answers
                .into_iter()
                .map(|(i, score, graded_by)| Answer {
                    question_id: format!("q{i}"),
                    response: "r".into(),
                    confidence: Some(Confidence::Unsure),
                    sure: None,
                    score,
                    feedback: String::new(),
                    graded_by,
                    elapsed_ms: 1000,
                    note: String::new(),
                    pass: None,
                })
                .collect(),
            score: None,
            passed: None,
            created_at: NOW,
            started_at: Some(NOW),
            finished_at: None,
            error: String::new(),
        }
    }

    #[test]
    fn finalize_scores() {
        let done = quiz(
            4,
            vec![
                (0, Some(1.0), GradedBy::Auto),
                (1, Some(1.0), GradedBy::Agent),
                (2, Some(0.5), GradedBy::Auto),
                (3, Some(0.7), GradedBy::Auto),
            ],
        );
        let (score, passed) = finalize(&done);
        assert!((score.unwrap() - 0.8).abs() < 1e-12);
        assert_eq!(passed, Some(true), "0.8 ≥ pass mark 0.8");

        let pending =
            quiz(3, vec![(0, Some(1.0), GradedBy::Auto), (1, None, GradedBy::Pending), (2, Some(0.0), GradedBy::Auto)]);
        assert_eq!(finalize(&pending), (Some(0.5), None));

        let unanswered = quiz(4, vec![(0, Some(1.0), GradedBy::Auto), (1, Some(1.0), GradedBy::Auto)]);
        assert_eq!(finalize(&unanswered), (Some(0.5), Some(false)));

        assert_eq!(finalize(&quiz(0, vec![])), (None, None));
        assert_eq!(finalize(&quiz(1, vec![(0, None, GradedBy::Pending)])), (None, None));
    }

    fn config(unit_ids: &[&str], count: u8, include_prereqs: bool, difficulty: Difficulty) -> QuizConfig {
        QuizConfig {
            unit_ids: unit_ids.iter().map(|s| s.to_string()).collect(),
            count,
            include_prereqs,
            difficulty,
            ..default_config(QuizKind::Practice, vec![], &course(None))
        }
    }

    #[test]
    fn allocate_sums_and_spreads() {
        let course = course(None);
        let units: Vec<Unit> = [("a", 1), ("b", 3), ("c", 2), ("d", 1), ("e", 2)]
            .iter()
            .enumerate()
            .map(|(i, &(id, w))| unit(id, "M", w, NOW + i as i64))
            .collect();
        let prereqs = [edge("a", "c"), edge("b", "c"), edge("c", "e"), edge("d", "e")];
        let checkpoints = [CheckpointResult { unit_id: "c".into(), score: 1.0, passed: true, at: NOW }];
        let view = CourseView {
            course: &course,
            units: &units,
            prereqs: &prereqs,
            cards: &[],
            checkpoints: &checkpoints,
            weights: &crate::fsrs::DEFAULT_WEIGHTS,
        };
        let total = |v: &[(Id, u8)]| v.iter().map(|(_, n)| u32::from(*n)).sum::<u32>();
        let get = |v: &[(Id, u8)], id: &str| v.iter().find(|(u, _)| u == id).map_or(0, |(_, n)| *n);

        for count in [0u8, 1, 2, 3, 5, 7, 8, 10, 13, 30, 255] {
            for scope in [&[][..], &["e"][..], &["c", "e"][..], &["a", "b", "c", "d", "e"][..]] {
                for include in [false, true] {
                    for difficulty in [Difficulty::Mixed, Difficulty::Adaptive] {
                        let a = allocate(&view, &config(scope, count, include, difficulty), clock());
                        assert_eq!(total(&a), u32::from(count), "count {count} scope {scope:?} prereqs {include}");
                        if usize::from(count) >= scope.len() {
                            for id in scope {
                                assert!(get(&a, id) >= 1, "{id} missing: {a:?}");
                            }
                        }
                        if !include && !scope.is_empty() {
                            assert!(a.iter().all(|(id, _)| scope.contains(&id.as_str())));
                        }
                    }
                }
            }
        }

        // Whole course, weights 1:3:2:1:2 over 9 → proportional.
        let a = allocate(&view, &config(&[], 18, false, Difficulty::Mixed), clock());
        assert_eq!((get(&a, "a"), get(&a, "b"), get(&a, "c"), get(&a, "d"), get(&a, "e")), (2, 6, 4, 2, 4));

        // Prerequisites take ≈25%: scope e (ancestors a, b, c, d) with 8 → 6 + 2.
        let a = allocate(&view, &config(&["e"], 8, true, Difficulty::Mixed), clock());
        assert_eq!(get(&a, "e"), 6);
        assert_eq!(get(&a, "b"), 1, "heaviest prerequisite first: {a:?}");

        // Adaptive boosts the unmastered unit: a (w1, mastery 0) vs c (w2, mastery 0.6).
        let mixed = allocate(&view, &config(&["a", "c"], 9, false, Difficulty::Mixed), clock());
        let adaptive = allocate(&view, &config(&["a", "c"], 9, false, Difficulty::Adaptive), clock());
        assert!(get(&adaptive, "a") > get(&mixed, "a"), "{mixed:?} vs {adaptive:?}");

        // Unknown ids are dropped; nothing in scope → nothing.
        assert!(allocate(&view, &config(&["ghost"], 5, true, Difficulty::Mixed), clock()).is_empty());
    }

    #[test]
    fn defaults() {
        let mut course = course(None);
        course.settings.mastery_threshold = 0.75;
        course.settings.ask_confidence = false;
        let c = default_config(QuizKind::Checkpoint, vec!["a".into()], &course);
        assert_eq!((c.count, c.pass_mark, c.feedback, c.ask_confidence), (8, 0.75, FeedbackTiming::Immediate, true));
        for k in [QuizKind::Checkpoint, QuizKind::Pretest, QuizKind::Placement, QuizKind::Practice, QuizKind::Mock] {
            assert_eq!(default_config(k, vec![], &course).kinds, [QuestionKind::Mcq], "{k:?}: multiple choice only");
        }
        assert_eq!(c.unit_ids, ["a"]);
        let p = default_config(QuizKind::Pretest, vec![], &course);
        assert_eq!((p.count, p.pass_mark, p.feedback), (5, 0.0, FeedbackTiming::End));
        let pl = default_config(QuizKind::Placement, vec![], &course);
        assert_eq!((pl.count, pl.difficulty, pl.pass_mark), (10, Difficulty::Harder, 0.75));
        let pr = default_config(QuizKind::Practice, vec![], &course);
        assert_eq!((pr.count, pr.difficulty), (10, Difficulty::Adaptive));
        let m = default_config(QuizKind::Mock, vec![], &course);
        assert_eq!((m.count, m.time_limit_min, m.feedback, m.kinds.len()), (30, Some(90), FeedbackTiming::End, 1));
    }

    /// The real legacy quiz's shape: mcq, numeric, short and problem questions; the short one already answered.
    fn legacy() -> Quiz {
        let mut z = quiz(0, vec![]);
        z.status = QuizStatus::InProgress;
        let q = |id: &str, kind, choices: &[&str], answer: &str, tolerance| Question {
            id: id.into(),
            prompt: format!("Prompt {id}"),
            objective: format!("Objective {id}"),
            explanation: format!("Why {id}"),
            unit_id: format!("unit-{id}"),
            ..question(kind, choices, answer, tolerance)
        };
        z.questions = vec![
            q("m", QuestionKind::Mcq, &["a", "b", "c", "d"], "2", 0.0),
            q("n", QuestionKind::Numeric, &[], "0.8333", 0.01),
            q("s", QuestionKind::Short, &[], "$-1$; the limit does not exist", 0.0),
            q("p", QuestionKind::Problem, &[], "Multiply by the conjugate: the limit is 1/4.", 0.0),
            q("s2", QuestionKind::Short, &[], "the chain rule", 0.0),
        ];
        z.answers = vec![Answer {
            question_id: "s".into(),
            response: "-1".into(),
            confidence: None,
            score: Some(1.0),
            feedback: String::new(),
            graded_by: GradedBy::Agent,
            elapsed_ms: 1000,
            note: String::new(),
            pass: None,
            sure: None,
        }];
        z
    }

    #[test]
    fn only_unanswered_non_mcq_questions_of_unfinished_quizzes_are_rewritten() {
        let z = legacy();
        let ids: Vec<&str> = to_mcq(&z).iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, ["n", "p", "s2"], "the mcq and the answered short one stay");
        for status in [QuizStatus::Ready, QuizStatus::Rewriting] {
            assert_eq!(to_mcq(&Quiz { status, ..legacy() }).len(), 3, "{status:?}");
        }
        for status in [QuizStatus::Writing, QuizStatus::Grading, QuizStatus::Done, QuizStatus::Failed] {
            assert!(to_mcq(&Quiz { status, ..legacy() }).is_empty(), "{status:?}: finished or not written");
        }
    }

    #[test]
    fn rewrite_request_lists_each_question_in_order() {
        let z = legacy();
        let targets = to_mcq(&z);
        let m = rewrite_request(&targets);
        assert!(m.contains("Rewrite these 3 quiz question(s) as multiple choice"));
        assert!(m.contains("exactly 3 mcq question(s), in this order"));
        assert!(m.contains("`submit_questions`"));
        let at = |s: &str| m.find(s).unwrap_or_else(|| panic!("{s:?} missing from:\n{m}"));
        for id in ["n", "p", "s2"] {
            at(&format!("unitId: unit-{id}"));
            at(&format!("Objective: Objective {id}"));
            at(&format!("Prompt {id}"));
            at(&format!("Why {id}"));
        }
        assert!(at("## Question 1 (unitId: unit-n, was Numeric") < at("## Question 2 (unitId: unit-p, was Problem"));
        assert!(at("## Question 2") < at("## Question 3 (unitId: unit-s2, was Short"));
        at("Model answer:\n0.8333\n");
        at("Model answer:\nMultiply by the conjugate: the limit is 1/4.\n");
        assert!(!m.contains("Prompt m") && !m.contains("Prompt s\n"), "mcq and answered ones aren't sent");
    }

    #[test]
    fn written_questions_keep_their_place_ids_and_objectives() {
        let z = legacy();
        let targets: Vec<Question> = to_mcq(&z).into_iter().cloned().collect();
        let written = vec![
            Question { explanation: String::new(), ..question(QuestionKind::Mcq, &["5/6", "1", "6/5", "0"], "0", 0.5) },
            Question {
                unit_id: "elsewhere".into(),
                objective: "renamed".into(),
                explanation: "New why".into(),
                ..question(QuestionKind::Mcq, &["1/4", "0", "1/2", "∞"], "0", 0.0)
            },
        ];
        let adopted = adopt_rewrite(&targets, written);
        assert_eq!(adopted.len(), 3);
        let (id, n) = &adopted[0];
        let n = n.as_ref().expect("numeric rewritten");
        assert_eq!(
            (id.as_str(), n.id.as_str(), n.unit_id.as_str(), n.objective.as_str()),
            ("n", "n", "unit-n", "Objective n")
        );
        assert_eq!((n.explanation.as_str(), n.tolerance), ("Why n", 0.0), "no new why: the old one stays");
        let p = adopted[1].1.as_ref().expect("problem rewritten");
        assert_eq!(
            (p.unit_id.as_str(), p.objective.as_str(), p.explanation.as_str()),
            ("unit-p", "Objective p", "New why")
        );
        assert_eq!(adopted[2], ("s2".into(), None), "the writer sent too few: skipped");

        let mut swapped = legacy();
        let mut extra = adopted.clone();
        extra.push(("s".into(), None));
        assert_eq!(swap_in(&mut swapped, extra), 3, "the answered one is never touched");
        let kinds: Vec<(&str, QuestionKind)> = swapped.questions.iter().map(|q| (q.id.as_str(), q.kind)).collect();
        assert_eq!(
            kinds,
            [("m", QuestionKind::Mcq), ("n", QuestionKind::Mcq), ("s", QuestionKind::Short), ("p", QuestionKind::Mcq)],
            "in place; the skipped one is gone"
        );
        assert_eq!(swapped.questions[1].choices, ["5/6", "1", "6/5", "0"]);
        assert_eq!(swapped.questions[2], legacy().questions[2], "answered: untouched");
        assert_eq!(swapped.answers, legacy().answers);
        assert!(to_mcq(&swapped).is_empty());
    }

    #[test]
    fn numeric_falls_back_to_slips_and_typed_ones_are_skipped() {
        let z = legacy();
        let n = fallback_mcq(&z.questions[1]).expect("a number answer makes choices");
        assert_eq!(n.kind, QuestionKind::Mcq);
        assert_eq!(n.choices.len(), 4);
        let at: usize = n.answer.parse().expect("index");
        assert_eq!(n.choices[at], "0.8333", "the stored answer is the right choice");
        assert_eq!(auto_grade(&n, &n.answer), Some(1.0));
        let mut wrong: Vec<&str> = n.choices.iter().filter(|c| *c != "0.8333").map(String::as_str).collect();
        wrong.sort_unstable();
        assert_eq!(wrong, ["-0.8333", "1.2", "1.6666"], "sign slip, inverted ratio, factor of 2");
        assert_eq!((n.prompt.as_str(), n.explanation.as_str(), n.id.as_str()), ("Prompt n", "Why n", "n"));
        for i in 0..n.choices.len() {
            let right = i == at;
            assert_eq!(auto_grade(&n, &i.to_string()), Some(if right { 1.0 } else { 0.0 }));
        }

        let zero = fallback_mcq(&question(QuestionKind::Numeric, &[], "0", 0.0)).expect("zero");
        let mut zs = zero.choices.clone();
        zs.sort_unstable();
        zs.dedup();
        assert_eq!(zs.len(), 4, "four distinct choices even for 0: {:?}", zero.choices);
        assert!(fallback_mcq(&question(QuestionKind::Numeric, &[], "pi", 0.0)).is_none(), "not a plain number");

        let tf = fallback_mcq(&question(QuestionKind::TrueFalse, &[], "1", 0.0)).expect("true/false");
        assert_eq!(
            (tf.kind, tf.choices.clone(), tf.answer.as_str()),
            (QuestionKind::Mcq, vec!["True".to_owned(), "False".to_owned()], "1")
        );
        for kind in [QuestionKind::Short, QuestionKind::Problem, QuestionKind::Explain, QuestionKind::Cloze] {
            assert!(fallback_mcq(&question(kind, &[], "x", 0.0)).is_none(), "{kind:?}: skipped without an agent");
        }

        // Without an agent: the numeric one converts, the typed ones are skipped, nothing is left to type.
        let mut z = legacy();
        let fallback: Vec<(Id, Option<Question>)> =
            to_mcq(&z).into_iter().map(|q| (q.id.clone(), fallback_mcq(q))).collect();
        swap_in(&mut z, fallback);
        let ids: Vec<&str> = z.questions.iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, ["m", "n", "s"]);
        assert!(to_mcq(&z).is_empty());
    }
}

#[cfg(test)]
mod reflect_tests {
    use super::*;
    use contract::*;

    #[test]
    fn how_sure_and_a_comment_are_said_after_the_answer_and_only_for_answered_questions() {
        let mut answers = vec![Answer {
            question_id: "q0".into(),
            response: "r".into(),
            confidence: None,
            sure: None,
            score: Some(0.0),
            feedback: String::new(),
            graded_by: GradedBy::Auto,
            elapsed_ms: 1,
            note: String::new(),
            pass: None,
        }];
        let a = reflect(&mut answers, "q0", Some(8), "  mixed up the sign  ").unwrap();
        assert_eq!((a.confidence, a.sure, a.note.as_str()), (Some(Confidence::Sure), Some(8), "mixed up the sign"));
        assert_eq!(answers[0].score, Some(0.0), "the grade stays");
        let a = reflect(&mut answers, "q0", None, "only a comment").unwrap();
        assert_eq!(
            (a.confidence, a.sure, a.note.as_str()),
            (Some(Confidence::Sure), Some(8), "only a comment"),
            "no rating keeps the old one"
        );
        assert!(reflect(&mut answers, "q1", Some(5), "").is_err(), "not answered yet");
        assert!(reflect(&mut answers, "q0", Some(11), "").is_err());
        assert!(reflect(&mut answers, "q0", None, &"x".repeat(2001)).is_err(), "comments are up to 2000 characters");
    }
}

#[cfg(test)]
mod results_tests {
    use super::*;
    use contract::*;

    const NOW: Ms = 1_800_000_000_000;

    fn question(id: &str, unit: &str, kind: QuestionKind) -> Question {
        Question {
            id: id.into(),
            unit_id: unit.into(),
            kind,
            prompt: format!("prompt {id}"),
            choices: vec!["alpha".into(), "beta".into(), "gamma".into()],
            answer: "2".into(),
            tolerance: 0.0,
            explanation: format!("why {id}"),
            objective: format!("objective {id}"),
            difficulty: 2,
        }
    }

    fn answer(q: &str, response: &str, score: Option<f64>, sure: Option<u8>, note: &str) -> Answer {
        Answer {
            question_id: q.into(),
            response: response.into(),
            confidence: sure.map(crate::priming::confidence),
            sure,
            score,
            feedback: format!("feedback {q}"),
            graded_by: if score.is_some() { GradedBy::Auto } else { GradedBy::Pending },
            elapsed_ms: 1000,
            note: note.into(),
            pass: None,
        }
    }

    fn quiz(id: &str, units: &[&str], finished_at: Option<Ms>, status: QuizStatus) -> Quiz {
        let course = Course { id: "c".into(), ..crate::testutil::course(None) };
        Quiz {
            id: id.into(),
            course_id: "c".into(),
            title: format!("Checkpoint {id}"),
            config: default_config(QuizKind::Checkpoint, units.iter().map(|u| (*u).to_owned()).collect(), &course),
            status,
            questions: Vec::new(),
            answers: Vec::new(),
            score: Some(0.5),
            passed: Some(false),
            created_at: NOW - 3_600_000,
            started_at: Some(NOW - 3_600_000),
            finished_at,
            error: String::new(),
        }
    }

    /// Seven questions on unit a (and one on b) covering every combination the tutor plans from.
    fn checkpoint() -> Quiz {
        let mut q = quiz("z", &["a"], Some(NOW), QuizStatus::Done);
        q.questions = vec![
            question("q1", "a", QuestionKind::Mcq),
            question("q2", "a", QuestionKind::Mcq),
            question("q3", "a", QuestionKind::Mcq),
            question("q4", "a", QuestionKind::Mcq),
            question("q5", "a", QuestionKind::Mcq),
            question("q6", "a", QuestionKind::Explain),
            question("q7", "a", QuestionKind::Short),
            question("q8", "b", QuestionKind::Mcq),
        ];
        q.questions[5].answer = "Because the inner rate multiplies.".into();
        q.questions[6].answer = "zero".into();
        q.answers = vec![
            answer("q1", "0", Some(0.0), Some(9), "I thought it was the other way round"),
            answer("q2", "2", Some(1.0), Some(2), "why is it not beta?"),
            answer("q3", "2", Some(1.0), Some(10), ""),
            answer("q4", "1", Some(0.0), Some(5), ""),
            answer("q5", "2", Some(1.0), None, "easy"),
            answer("q6", "the chain rule", Some(0.5), Some(8), ""),
            // q7 skipped
            answer("q8", "0", Some(0.0), Some(10), ""),
        ];
        q
    }

    #[test]
    fn every_question_of_the_unit_with_answer_sureness_comment_and_what_to_do_with_it() {
        let quiz = checkpoint();
        let r = results(&quiz, "a");
        let order: Vec<(&str, Focus)> = r.iter().map(|x| (x.question_id.as_str(), x.focus)).collect();
        assert_eq!(
            order,
            [
                ("q1", Focus::FixFirst),
                ("q6", Focus::FixFirst),
                ("q4", Focus::Teach),
                ("q7", Focus::Teach),
                ("q2", Focus::Reinforce),
                ("q3", Focus::Skip),
                ("q5", Focus::Skip),
            ],
            "sure and wrong first, then misses, then shaky rights, then what is known; unit b left out"
        );
        let q1 = &r[0];
        assert_eq!((q1.n, q1.prompt.as_str(), q1.objective.as_str()), (1, "prompt q1", "objective q1"));
        assert_eq!((q1.response.as_str(), q1.correct.as_str()), ("alpha", "gamma"), "choices as text");
        assert_eq!(
            (q1.outcome, q1.score, q1.confidence, q1.sure),
            (Outcome::Wrong, Some(0.0), Some(Confidence::Sure), Some(9))
        );
        assert_eq!((q1.note.as_str(), q1.asks), ("I thought it was the other way round", false));
        assert_eq!((q1.feedback.as_str(), q1.explanation.as_str()), ("feedback q1", "why q1"));
        let q6 = &r[1];
        assert_eq!((q6.outcome, q6.correct.as_str()), (Outcome::Partly, "Because the inner rate multiplies."));
        let q7 = &r[3];
        assert_eq!((q7.outcome, q7.response.as_str(), q7.score, q7.confidence), (Outcome::Skipped, "", None, None));
        let q2 = &r[4];
        assert_eq!((q2.outcome, q2.confidence, q2.asks), (Outcome::Right, Some(Confidence::Guess), true));
        assert_eq!(r[6].confidence, None, "right without being asked how sure: nothing to reinforce");
    }

    #[test]
    fn a_comment_that_asks_something_leads_its_group() {
        let mut quiz = checkpoint();
        quiz.answers[3].note = "How do I tell them apart".into();
        let r = results(&quiz, "a");
        let teach: Vec<&str> = r.iter().filter(|x| x.focus == Focus::Teach).map(|x| x.question_id.as_str()).collect();
        assert_eq!(teach, ["q4", "q7"]);
        quiz.answers[3].note = String::new();
        quiz.answers.push(answer("q7", "nil", Some(0.0), None, "Is zero the same as nothing?"));
        let r = results(&quiz, "a");
        let teach: Vec<&str> = r.iter().filter(|x| x.focus == Focus::Teach).map(|x| x.question_id.as_str()).collect();
        assert_eq!(teach, ["q7", "q4"], "the question is answered first");
        for (note, asks) in [
            ("why is it not beta?", true),
            ("How do I tell them apart", true),
            ("does the sign flip", true),
            ("I mixed up the sign", false),
            ("", false),
            ("whatever, easy", false),
        ] {
            assert_eq!(super::asks(note), asks, "{note:?}");
        }
    }

    #[test]
    fn the_latest_finished_quiz_with_questions_on_the_unit() {
        let mut older = checkpoint();
        older.id = "older".into();
        older.finished_at = Some(NOW - 86_400_000);
        let mut writing = quiz("writing", &["a"], None, QuizStatus::Writing);
        writing.questions = vec![question("w1", "a", QuestionKind::Mcq)];
        let mut on_b = quiz("on-b", &["b"], Some(NOW + 1), QuizStatus::Done);
        on_b.questions = vec![question("b1", "b", QuestionKind::Mcq)];
        let mut mock = quiz("mock", &[], Some(NOW), QuizStatus::Done);
        mock.questions = vec![question("m1", "a", QuestionKind::Mcq)];
        let quizzes = vec![older.clone(), writing, on_b, mock];
        assert_eq!(latest(&quizzes, "a").map(|q| q.id.as_str()), Some("mock"), "any kind, by its questions");
        assert_eq!(latest(&quizzes[..3], "a").map(|q| q.id.as_str()), Some("older"));
        assert_eq!(latest(&quizzes, "b").map(|q| q.id.as_str()), Some("on-b"));
        assert!(latest(&quizzes, "c").is_none());
    }

    #[test]
    fn sure_misses_become_cards_that_come_back_within_a_day() {
        let quiz = checkpoint();
        let misses: Vec<&str> = sure_misses(&quiz).iter().map(|q| q.id.as_str()).collect();
        assert_eq!(misses, ["q1", "q6", "q8"], "sure and not fully right, on every unit");
        let card = card_input(&quiz.questions[0]);
        assert_eq!(
            (card.unit_id.as_str(), card.kind, card.front.as_str(), card.back.as_str(), card.explanation.as_str()),
            ("a", CardKind::Basic, "prompt q1", "gamma", "why q1")
        );
        assert_eq!(card_input(&quiz.questions[5]).kind, CardKind::Explain);
        let mut grading = quiz.clone();
        grading.answers[0].score = None;
        assert!(!sure_misses(&grading).iter().any(|q| q.id == "q1"), "not until it is graded");
    }
}
