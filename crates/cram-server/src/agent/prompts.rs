//! System prompts: `common.md` + the role's file, rendered by plain placeholder replacement. The hearer, which runs
//! before any course exists, has a prompt of its own.

use chrono::{Local, TimeZone};
use contract::{ChatRole, Course, QuestionTypes, Source, SourceKind, Unit};
use cram_core::Clock;

use crate::db::enc;

const COMMON: &str = include_str!("../../prompts/common.md");
const BUILDER: &str = include_str!("../../prompts/builder.md");
const TUTOR: &str = include_str!("../../prompts/tutor.md");
const GUIDE: &str = include_str!("../../prompts/guide.md");
const QUIZ_WRITER: &str = include_str!("../../prompts/quiz_writer.md");
const GRADER: &str = include_str!("../../prompts/grader.md");
const PRIMING_WRITER: &str = include_str!("../../prompts/priming_writer.md");
const SHEET_WRITER: &str = include_str!("../../prompts/sheet_writer.md");
/// Added to a quick cram's Tutor prompt.
const QUICK: &str = include_str!("../../prompts/quick.md");
/// Added to the prompt of a Tutor chat without a unit: the learner picks the topic.
const TUTOR_OPEN: &str = include_str!("../../prompts/tutor_open.md");
const HEARER: &str = include_str!("../../prompts/hearer.md");

/// The hearer's system prompt: today's date and weekday, so it can resolve "next Friday".
pub fn hearer(clock: Clock) -> String {
    let today = clock.today();
    let weekday = chrono::NaiveDate::parse_from_str(&today, "%Y-%m-%d").map(|d| d.format("%A").to_string());
    HEARER.replace("{{today}}", &today).replace("{{weekday}}", &weekday.unwrap_or_default())
}

#[derive(Clone, Copy)]
pub enum Prompt {
    Chat(ChatRole),
    QuizWriter,
    Grader,
    PrimingWriter,
    SheetWriter,
}

impl Prompt {
    fn body(self) -> &'static str {
        match self {
            Prompt::Chat(ChatRole::Builder) => BUILDER,
            Prompt::Chat(ChatRole::Tutor) => TUTOR,
            Prompt::Chat(ChatRole::Guide) => GUIDE,
            Prompt::QuizWriter => QUIZ_WRITER,
            Prompt::Grader => GRADER,
            Prompt::PrimingWriter => PRIMING_WRITER,
            Prompt::SheetWriter => SHEET_WRITER,
        }
    }
}

/// "Final exam on Fri Dec 18, 9:00 (11 days)" or "no exam date".
pub fn exam_line(course: &Course, clock: Clock) -> String {
    let Some(at) = course.exam_at else { return "no exam date".to_owned() };
    let Some(when) = Local.timestamp_millis_opt(at).single() else { return "no exam date".to_owned() };
    let days = days_left(course, clock).unwrap_or(0);
    let left = match days {
        ..0 => "already past".to_owned(),
        0 => "today".to_owned(),
        1 => "tomorrow".to_owned(),
        n => format!("{n} days"),
    };
    let label = if course.exam_label.trim().is_empty() { "Exam" } else { course.exam_label.trim() };
    format!("{label} on {} ({left})", when.format("%a %b %-d, %-H:%M"))
}

/// Whole local days from today to the exam day.
pub fn days_left(course: &Course, clock: Clock) -> Option<i64> {
    let at = course.exam_at?;
    let day = |ms: i64| chrono::NaiveDate::parse_from_str(&clock.day_of(ms), "%Y-%m-%d").ok();
    Some((day(at)? - day(clock.now)?).num_days())
}

pub fn source_lines(sources: &[Source]) -> String {
    if sources.is_empty() {
        return "(no sources uploaded yet)".to_owned();
    }
    sources
        .iter()
        .map(|s| {
            // Shared without the file: only its name and page references exist here.
            let path = if s.path.is_empty() { "(file not on this machine)" } else { s.path.as_str() };
            let note = if s.kind == SourceKind::Link { " (a web page or video: `read` the address)" } else { "" };
            format!("- {} · {} · {} · {path}{note}", s.id, enc(&s.kind), s.name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The lines about asking the learner, by the course's question types: (common rule, how the tutor asks, how it
/// checks the why).
fn asking(types: QuestionTypes) -> (&'static str, &'static str, &'static str) {
    match types {
        QuestionTypes::MultipleChoice => (
            "- The learner chose multiple choice questions: every question you put to them (inline questions, \
             quizzes, priming) has 4 options, one right, the others plausible distractors built from common \
             mistakes. Don't ask them to type an answer unless a quiz explicitly allows other kinds.",
            "Every `ask_learner` question is multiple choice. Give 4 distinct `choices` (the right one plus \
             distractors built from the typical mistakes for this step, e.g. a sign slip, a forgotten factor, the \
             indeterminate form taken at face value), in varied order, and `correct`: the 1-based number of the right \
             one, so CRAM can tell you whether they got it right. Also give a short `explanation` (why the right \
             choice is right and the tempting wrong one wrong): the moment they answer, CRAM shows them right or \
             wrong, the right choice and that explanation, so your next message builds on it instead of repeating it. \
             A question without choices is refused. To check a computation, put candidate results in the choices; to \
             check understanding, put competing explanations in them.",
            "- Every few ideas, check the why with `ask_learner`: choices are competing explanations of the idea (one \
             right, the others common misreadings), then say precisely what the wrong ones miss.",
        ),
        QuestionTypes::Mixed => (
            "- The learner chose mixed question types: besides multiple choice (4 options built from common \
             mistakes), ask for typed answers, numbers, fill-in-the-blank, explanations in their own words and worked \
             problems wherever those test the idea better than picking.",
            "Pick the `ask_learner` kind that tests the step best. `choice`: 4 distinct `choices` (the right one plus \
             distractors from the typical mistakes for this step) and `correct`, the 1-based number of the right one. \
             `text`: they type the result (a number, an expression, a short phrase); give the expected `answer` so \
             CRAM can tell you whether a number or exact match is right. Mix them: a computation is usually better \
             typed, a concept check as choices. Always give a short `explanation` (why the right answer is right): \
             the moment they answer, CRAM shows right or wrong, the answer and that explanation, so your next \
             message builds on it instead of repeating it.",
            "- Every few ideas, ask them to explain it back in their own words (`ask_learner` kind `explainBack`), \
             then say precisely what was missing.",
        ),
    }
}

pub fn render(prompt: Prompt, course: &Course, units: &[&Unit], sources: &[Source], clock: Clock) -> String {
    let tutor = matches!(prompt, Prompt::Chat(ChatRole::Tutor));
    let open = tutor && units.is_empty();
    let unit_list = if open {
        "no unit yet (see “Without a unit” below)".to_owned()
    } else if units.is_empty() {
        "none".to_owned()
    } else {
        units.iter().map(|u| u.title.as_str()).collect::<Vec<_>>().join(", ")
    };
    let mut text = format!("{COMMON}\n\n{}", prompt.body());
    if course.quick && tutor {
        text.push_str(&format!("\n\n{QUICK}"));
    }
    if open {
        text.push_str(&format!("\n\n{TUTOR_OPEN}"));
    }
    let (questions, ask, check_why) = asking(course.settings.question_types);
    text.replace("{{course}}", &course.title)
        .replace("{{subject}}", &course.subject)
        .replace("{{exam}}", &exam_line(course, clock))
        .replace("{{units}}", &unit_list)
        .replace("{{sources}}", &source_lines(sources))
        .replace("{{questions}}", questions)
        .replace("{{ask}}", ask)
        .replace("{{check_why}}", check_why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_figures_the_prompts_show_all_draw() {
        for prompt in
            [COMMON, BUILDER, TUTOR, GUIDE, QUIZ_WRITER, GRADER, PRIMING_WRITER, SHEET_WRITER, QUICK, TUTOR_OPEN]
        {
            cram_core::figure::check_markdown(prompt).unwrap();
        }
        assert_eq!(cram_core::figure::blocks(COMMON).len(), 6);
    }
}
