//! Host tools: what the agents can see and change. Each has a JSON Schema, a serde argument type (bad arguments
//! become a helpful error for the agent, never a failure), and a one-line human summary for the chat.

use std::collections::HashMap;

use contract::*;
use cram_core::{graph, insights, plan, quiz};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::prompts::{days_left, exam_line};
use super::workers;
use crate::app::{AppRef, Snapshot, clock, new_id, now_ms};
use crate::db::{self, enc};
use crate::error::ApiErr;
use crate::ops::{LOOP_MESSAGE, apply_unit_patch};
use crate::priming;

pub const BUILDER_TOOLS: &[&str] = &[
    "course_overview",
    "unit_detail",
    "learner_profile",
    "create_units",
    "update_unit",
    "delete_unit",
    "link_prereqs",
    "unlink_prereqs",
    "add_cards",
    "update_card",
    "add_link",
];
pub const TUTOR_TOOLS: &[&str] = &[
    "course_overview",
    "unit_detail",
    "learner_profile",
    "set_outline",
    "teach_step",
    "ask_learner",
    "add_cards",
    "update_card",
    "update_unit",
    "start_unit",
    "attach_unit",
    "make_quiz",
];
pub const GUIDE_TOOLS: &[&str] = &[
    "course_overview",
    "unit_detail",
    "learner_profile",
    "create_units",
    "update_unit",
    "delete_unit",
    "link_prereqs",
    "unlink_prereqs",
    "add_cards",
    "update_card",
    "add_link",
    "set_outline",
    "teach_step",
    "ask_learner",
    "start_unit",
    "make_quiz",
];

pub fn role_tools(role: ChatRole) -> &'static [&'static str] {
    match role {
        ChatRole::Builder => BUILDER_TOOLS,
        ChatRole::Tutor => TUTOR_TOOLS,
        ChatRole::Guide => GUIDE_TOOLS,
    }
}

fn edges_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "from": { "type": "string", "description": "The prerequisite: unit id, title, or a new unit's key." },
                "to": { "type": "string", "description": "The unit that depends on it." }
            },
            "required": ["from", "to"]
        }
    })
}

fn unit_fields() -> serde_json::Map<String, Value> {
    let v = json!({
        "title": { "type": "string" },
        "summary": { "type": "string", "description": "Two or three sentences, markdown." },
        "objectives": { "type": "array", "items": { "type": "string" }, "description": "Observable abilities a checkpoint can test." },
        "estMinutes": { "type": "integer", "minimum": 5, "description": "Honest first-pass learning time." },
        "weight": { "type": "integer", "minimum": 1, "maximum": 3, "description": "Exam weight: 3 = central." },
        "module": { "type": "string", "description": "Syllabus section or chapter, groups the map." },
        "sourceRefs": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": { "sourceId": { "type": "string" }, "locator": { "type": "string" } },
                "required": ["sourceId", "locator"]
            }
        }
    });
    match v {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    }
}

/// Where a card came from, in `add_cards` and `update_card`: the reader highlights the quote on that page.
fn provenance_schema() -> Value {
    json!({
        "type": "object",
        "description": "The passage this card was written from, so the learner can find it in the source: give it whenever the card comes from a source.",
        "properties": {
            "sourceId": { "type": "string", "description": "One of this course's sources." },
            "page": { "type": "integer", "minimum": 1, "description": "1-based page of a PDF, as the reader counts them (not the printed page number). Omit for sources without pages." },
            "quote": { "type": "string", "description": "A short verbatim excerpt (one sentence, at most 300 characters) copied exactly from that page, so it can be found and highlighted. No paraphrase, no LaTeX you added." }
        },
        "required": ["sourceId", "quote"]
    })
}

fn card_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": ["basic", "cloze", "explain", "problem"] },
            "front": { "type": "string", "description": "Markdown + KaTeX (a ```figure block when the fact is a picture). Cloze: blanks written {{answer}}." },
            "back": { "type": "string" },
            "explanation": { "type": "string", "description": "Why the answer is right." },
            "hint": { "type": "string", "description": "A concrete example or mnemonic." },
            "sourceLocator": { "type": "string" },
            "provenance": provenance_schema()
        },
        "required": ["kind", "front", "back"]
    })
}

/// Every kind a quiz writer may be allowed; the quiz's own `kinds` decide.
const QUESTION_KINDS: [&str; 8] =
    ["mcq", "multiSelect", "trueFalse", "numeric", "short", "cloze", "explain", "problem"];

/// What `ask_learner` returns, in both of its descriptions.
macro_rules! ask_returns {
    () => {
        "Returns {answer, confidence, sure, thinking, stuck?, correct?, next?}: they set how sure they are (1 to 10) \
         before answering; `stuck` is the I'm stuck rung they pressed (hint, step, solution); `correct` says whether \
         they got your answer (CRAM has already shown them right or wrong, the answer and your `explanation`, so \
         don't just repeat it); follow `next`."
    };
}

/// `ask_learner`, by the course's question types: multiple choice only, or typed and explain-back too.
fn ask_spec(types: QuestionTypes) -> (&'static str, Value) {
    let mut p = json!({
        "prompt": { "type": "string", "description": "Markdown + KaTeX; a ```figure block when the question is about a graph or a picture." },
        "choices": { "type": "array", "items": { "type": "string" }, "minItems": 3, "maxItems": 6, "description": "4 distinct options: the right one and distractors from common mistakes, in shuffled order." },
        "correct": { "type": "integer", "minimum": 1, "description": "1-based number of the right choice, shown only after they answer." },
        "explanation": { "type": "string", "description": "One or two sentences on why the right answer is right (and the tempting wrong one wrong), shown right after they answer. Markdown + KaTeX." },
        "askConfidence": { "type": "boolean", "description": "Ask how sure they are (1 to 10) before they answer." },
        "askThinking": { "type": "boolean", "description": "Show an optional think-out-loud field." }
    });
    match types {
        QuestionTypes::MultipleChoice => {
            p["kind"] = json!({ "type": "string", "enum": ["choice", "predict"], "description": "predict: they guess the outcome before you explain. Default choice." });
            (
                concat!(
                    "Show the learner an inline multiple-choice question and wait for their pick. The course asks ",
                    "multiple choice only: never ask for a typed answer. Use it only after teaching. ",
                    ask_returns!(),
                    " Refused while you owe them teaching, or without choices."
                ),
                json!({ "type": "object", "properties": p, "required": ["prompt", "choices", "correct"] }),
            )
        }
        QuestionTypes::Mixed => {
            p["kind"] = json!({ "type": "string", "enum": ["choice", "predict", "text", "explainBack"], "description": "choice / predict: pick one of `choices` (give `correct`). text: they type the result (give `answer`). explainBack: they explain it in their own words (no key; you judge it). Default choice." });
            p["answer"] = json!({ "type": "string", "description": "text: the expected answer (a number or exact expression), never shown before they answer." });
            (
                concat!(
                    "Show the learner an inline question and wait for their answer: multiple choice, a typed answer, ",
                    "or an explanation in their own words. Use it only after teaching. ",
                    ask_returns!(),
                    " Refused while you owe them teaching; a choice question needs choices and `correct`."
                ),
                json!({ "type": "object", "properties": p, "required": ["prompt"] }),
            )
        }
    }
}

/// (description, parameters) for a tool.
fn spec(name: &str, types: QuestionTypes) -> Option<(&'static str, Value)> {
    let empty = json!({ "type": "object", "properties": {} });
    let unit_id = json!({ "type": "object", "properties": { "unitId": { "type": "string", "description": "Unit id (or exact title)." } }, "required": ["unitId"] });
    Some(match name {
        "course_overview" => (
            "The course: exam date and days left, every unit with status, mastery and recall, prerequisites, and the sources (id, name, kind, path, whether the learner made it a priority, and their note on it).",
            empty,
        ),
        "unit_detail" => (
            "One unit: summary, objectives, sources, its cards, checkpoint history, its latest finished quiz in full (`latestQuiz`: every question with their answer, the answer, right or not, how sure, their comment and what to do with it), weak objectives, recent mistakes and confident errors, and what priming found (prior level, missed objectives, priming answers, confident misses).",
            unit_id,
        ),
        "learner_profile" => {
            ("The learner: calibration, recent mistakes, leech cards, what is due now, and today's plan.", empty)
        }
        "create_units" => {
            let mut item = unit_fields();
            item.insert(
                "key".to_owned(),
                json!({ "type": "string", "description": "Your short name for this new unit, used in prereqs." }),
            );
            (
                "Create units on the map, and prerequisite edges between new (by key) or existing units (by id or title). Edges that would make a loop are refused one by one.",
                json!({
                    "type": "object",
                    "properties": {
                        "units": { "type": "array", "items": { "type": "object", "properties": item, "required": ["key", "title", "objectives"] } },
                        "prereqs": edges_schema()
                    },
                    "required": ["units"]
                }),
            )
        }
        "update_unit" => {
            let mut props = unit_fields();
            props.insert("unitId".to_owned(), json!({ "type": "string" }));
            props.insert(
                "replaceSourceRefs".to_owned(),
                json!({ "type": "boolean", "description": "Replace the unit's sourceRefs with the ones given instead of adding them (default false: added, existing refs kept)." }),
            );
            (
                "Edit a unit; omitted fields stay unchanged. sourceRefs are added to the unit's refs unless replaceSourceRefs is true.",
                json!({ "type": "object", "properties": props, "required": ["unitId"] }),
            )
        }
        "delete_unit" => ("Remove a unit with its cards and edges.", unit_id),
        "link_prereqs" => (
            "Add prerequisite edges (from must be mastered before to).",
            json!({ "type": "object", "properties": { "edges": edges_schema() }, "required": ["edges"] }),
        ),
        "unlink_prereqs" => (
            "Remove prerequisite edges.",
            json!({ "type": "object", "properties": { "edges": edges_schema() }, "required": ["edges"] }),
        ),
        "add_cards" => (
            "Add flashcards to a unit. One fact per card, minimal wording.",
            json!({
                "type": "object",
                "properties": { "unitId": { "type": "string" }, "cards": { "type": "array", "items": card_schema() } },
                "required": ["unitId", "cards"]
            }),
        ),
        "update_card" => (
            "Rewrite a card (e.g. repair a leech); omitted fields stay unchanged.",
            json!({
                "type": "object",
                "properties": {
                    "cardId": { "type": "string" },
                    "kind": { "type": "string", "enum": ["basic", "cloze", "explain", "problem"] },
                    "front": { "type": "string" }, "back": { "type": "string" },
                    "explanation": { "type": "string" }, "hint": { "type": "string" },
                    "suspended": { "type": "boolean" },
                    "provenance": provenance_schema()
                },
                "required": ["cardId"]
            }),
        ),
        "add_link" => (
            "Add a public web page or video as a source of this course. With unitId it is also cited on that unit (added to its sourceRefs, the others kept). Returns its sourceId.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "The public http(s) address (never a file path, localhost or a private network)." },
                    "title": { "type": "string", "description": "What the learner sees: the page or video title (a video's with its length)." },
                    "unitId": { "type": "string", "description": "The unit it teaches; it is added to that unit's sourceRefs." },
                    "locator": { "type": "string", "description": "With unitId: where in it, e.g. \"video, 8 min\" or \"section 2\"." }
                },
                "required": ["url", "title"]
            }),
        ),
        "set_outline" => (
            "Show the lesson plan pinned at the top of the chat: the steps you will teach, each with its objective and an honest time estimate. Call it once at the start; call it again to change the plan or to set `current` (1-based) as steps complete.",
            json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string" },
                                "objective": { "type": "string", "description": "What they can do after this step." },
                                "minutes": { "type": "integer", "minimum": 1 }
                            },
                            "required": ["title", "objective"]
                        }
                    },
                    "current": { "type": "integer", "minimum": 1, "description": "The step being taught, 1-based; steps + 1 once all are done. Default 1." }
                },
                "required": ["steps"]
            }),
        ),
        "teach_step" => (
            "Teach one idea as a lesson card the learner always sees: explanation, an optional picture, a worked example revealed step by step, and controls (Got it, Show me another example, Explain it differently, Why does that work?, Let me try one). With checkIn (default true) it waits and returns their choice as {choice, text, next}; follow `next`. With checkIn false it returns at once.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "explanation": { "type": "string", "description": "Markdown + KaTeX. A concrete picture first, then the rule; why it works and when to use it. Cite source locators." },
                    "picture": { "type": "string", "description": "Optional: a ```figure block (a graph, tangent, area, vectors, geometry, a number line; sliders when the idea is a change), or a ```mermaid block for a flow. Never ASCII art or a described sketch. Labels short (a name like $|x|$); explanations in the caption." },
                    "workedExample": {
                        "type": "array",
                        "description": "A fully worked example, one entry per step.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "step": { "type": "string", "description": "The working, markdown + KaTeX." },
                                "why": { "type": "string", "description": "One line: why this step." }
                            },
                            "required": ["step", "why"]
                        }
                    },
                    "objective": { "type": "string", "description": "What they can do after this step." },
                    "outlineStep": { "type": "integer", "minimum": 1, "description": "The outline step this teaches (1-based); moves the plan's marker." },
                    "checkIn": { "type": "boolean", "description": "Wait for their response (default true)." }
                },
                "required": ["title", "explanation", "objective"]
            }),
        ),
        "ask_learner" => ask_spec(types),
        "start_unit" => ("Mark a unit as started (learning has begun).", unit_id),
        "attach_unit" => (
            "Link this chat to the unit it teaches, so its cards, mastery and checkpoint land there and the map shows the chat on it. For a chat started without a unit, once the topic clearly belongs to one.",
            unit_id,
        ),
        "make_quiz" => (
            "Create a quiz the learner takes in the Quiz view. Questions are written in the background.",
            json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["checkpoint", "pretest", "placement", "practice", "mock"] },
                    "unitIds": { "type": "array", "items": { "type": "string" }, "description": "Units in scope (ids or titles); empty for a whole-course mock." },
                    "count": {
                        "type": "integer", "minimum": 1, "maximum": quiz::max_count(QuizKind::Mock),
                        "description": format!(
                            "How many questions. At most {} for a checkpoint or pretest, {} for placement, {} for practice or a mock exam. Leave out for practice or a mock exam to let the quiz writer plan as many as the units need, each point once.",
                            quiz::max_count(QuizKind::Checkpoint),
                            quiz::max_count(QuizKind::Placement),
                            quiz::max_count(QuizKind::Mock)
                        )
                    },
                    "difficulty": { "type": "string", "enum": ["easier", "mixed", "harder", "adaptive"] },
                    "kinds": { "type": "array", "items": { "type": "string", "enum": QUESTION_KINDS }, "description": "Question kinds; leave out for the course's question types (multiple choice, or a mix)." },
                    "instructions": { "type": "string" }
                },
                "required": ["kind", "unitIds"]
            }),
        ),
        "submit_questions" => (
            "Deliver the quiz questions you were asked for, all in one call.",
            json!({
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "unitId": { "type": "string" },
                                "kind": { "type": "string", "enum": QUESTION_KINDS },
                                "prompt": { "type": "string" },
                                "choices": { "type": "array", "items": { "type": "string" } },
                                "answer": { "type": "string" },
                                "tolerance": { "type": "number" },
                                "explanation": { "type": "string" },
                                "objective": { "type": "string" },
                                "difficulty": { "type": "integer", "minimum": 1, "maximum": 3 }
                            },
                            "required": ["unitId", "kind", "prompt", "answer", "explanation", "objective"]
                        }
                    }
                },
                "required": ["questions"]
            }),
        ),
        "plan_questions" => (
            "Deliver the plan of an Auto quiz before any question is written: one point per distinct thing to test, all in one call.",
            json!({
                "type": "object",
                "properties": {
                    "points": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "unitId": { "type": "string" },
                                "objective": { "type": "string", "description": "The unit objective it tests, verbatim." },
                                "tests": { "type": "string", "description": "What exactly this question tests, in one line: the one skill, fact or facet no other point covers." },
                                "kind": { "type": "string", "enum": QUESTION_KINDS },
                                "difficulty": { "type": "integer", "minimum": 1, "maximum": 3 }
                            },
                            "required": ["unitId", "objective", "tests", "kind", "difficulty"]
                        }
                    }
                },
                "required": ["points"]
            }),
        ),
        "submit_priming_questions" => (
            "Deliver the priming questions for every unit (recall, core and stretch each), all in one call.",
            json!({
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "unitId": { "type": "string" },
                                "tier": { "type": "string", "enum": ["recall", "core", "stretch"] },
                                "kind": { "type": "string", "enum": ["mcq", "trueFalse", "numeric"] },
                                "prompt": { "type": "string" },
                                "choices": { "type": "array", "items": { "type": "string" } },
                                "answer": { "type": "string" },
                                "tolerance": { "type": "number" },
                                "explanation": { "type": "string" },
                                "objective": { "type": "string" }
                            },
                            "required": ["unitId", "tier", "kind", "prompt", "answer", "explanation", "objective"]
                        }
                    }
                },
                "required": ["questions"]
            }),
        ),
        "submit_sheet_sections" => (
            "Deliver the cram sheet sections, one per unit, all in one call.",
            json!({
                "type": "object",
                "properties": {
                    "sections": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "unitId": { "type": "string" },
                                "body": { "type": "string", "description": "Markdown with KaTeX: formulas, method, traps." }
                            },
                            "required": ["unitId", "body"]
                        }
                    }
                },
                "required": ["sections"]
            }),
        ),
        "submit_grade" => (
            "Deliver the grade for the learner's answer.",
            json!({
                "type": "object",
                "properties": {
                    "score": { "type": "number", "minimum": 0, "maximum": 1 },
                    "verdict": { "type": "string", "enum": ["correct", "partial", "incorrect"] },
                    "feedback": { "type": "string" }
                },
                "required": ["score", "verdict", "feedback"]
            }),
        ),
        "submit_card" => (
            "Deliver the rewritten card, whole: every field as it should read.",
            json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["basic", "cloze", "explain", "problem"] },
                    "front": { "type": "string", "description": "Markdown + KaTeX (a ```figure block when the fact is a picture). Cloze: blanks written {{answer}}." },
                    "back": { "type": "string" },
                    "explanation": { "type": "string", "description": "Why the answer is right." },
                    "hint": { "type": "string", "description": "A concrete example or mnemonic, or empty." }
                },
                "required": ["kind", "front", "back", "explanation", "hint"]
            }),
        ),
        "submit_heard" => {
            let list = |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
            (
                "Deliver what the learner said about their new course. Leave out anything they did not say.",
                json!({
                    "type": "object",
                    "properties": {
                        "course": { "type": "string", "description": "The course code or short name as they'd title it, code normalised like \"MATH 251\". Empty if not said." },
                        "subject": { "type": "string", "description": "What the course is about in words (\"Calculus III\"). Empty if not said." },
                        "examAt": { "type": "string", "description": "Local date of the exam, \"YYYY-MM-DD\", or with the time \"YYYY-MM-DDTHH:MM\" (24-hour). Today or later. Empty if no date was said." },
                        "examLabel": { "type": "string", "description": "What the exam is called: \"Final exam\", \"Midterm 2\", \"Exam 3\". Empty if not said." },
                        "minutesPerDay": { "type": "integer", "minimum": 0, "maximum": 600, "description": "Minutes a day they can study; 0 if not said." },
                        "topics": list("Topics the course or exam covers, each a short noun phrase in their words."),
                        "worries": list("What they are worried about or struggle with, each a short noun phrase."),
                        "materialHints": list("Material they mentioned (a textbook and its chapters, slides, notes, a website), each a short phrase.")
                    },
                    "required": ["course", "subject", "examAt", "examLabel", "minutesPerDay", "topics", "worries", "materialHints"]
                }),
            )
        }
        _ => return None,
    })
}

/// `set_host_tools` definitions (essential: never hidden behind discovery), for a course asking `types`.
pub fn definitions(names: &[&str], types: QuestionTypes) -> Value {
    let tools: Vec<Value> = names
        .iter()
        .filter_map(|name| {
            let (description, parameters) = spec(name, types)?;
            Some(json!({
                "name": name,
                "label": name.replace('_', " "),
                "description": description,
                "parameters": parameters,
                "loadMode": "essential",
            }))
        })
        .collect();
    json!({ "tools": tools })
}

pub fn args<T: DeserializeOwned>(tool: &str, v: Value) -> Result<T, String> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v)
        .map_err(|e| format!("The arguments to {tool} don't match its schema: {e}. Fix them and call it again."))
}

/// What an agent is told when a ```figure block in its tool call would not draw.
pub fn figure_error(tool: &str, e: &str) -> String {
    format!("{e}. Nothing was shown or saved. Fix the figure and call {tool} again.")
}

// ───────────────────────────── execution ─────────────────────────────

pub struct Ctx {
    pub app: AppRef,
    pub course_id: String,
}

/// What a tool did: the text returned to the agent, and the chat line.
pub struct Outcome {
    pub text: String,
    pub ok: bool,
    pub summary: String,
    /// Markdown for the chat line's message text (a link), when there is one.
    pub link: String,
}

impl Outcome {
    fn ok(text: Value, summary: impl Into<String>) -> Self {
        Outcome { text: text.to_string(), ok: true, summary: summary.into(), link: String::new() }
    }
    fn fail(error: String, summary: impl Into<String>) -> Self {
        Outcome { text: error, ok: false, summary: summary.into(), link: String::new() }
    }
}

fn api(e: ApiErr) -> String {
    e.message
}

/// Runs a chat tool (all but `ask_learner`, `teach_step` and `set_outline`, which the chat driver handles).
pub async fn run(ctx: &Ctx, tool: &str, v: Value) -> Outcome {
    let result = match tool {
        "course_overview" => course_overview(ctx).await,
        "unit_detail" => unit_detail(ctx, v).await,
        "learner_profile" => learner_profile(ctx).await,
        "create_units" => create_units(ctx, v).await,
        "update_unit" => update_unit(ctx, v).await,
        "delete_unit" => delete_unit(ctx, v).await,
        "link_prereqs" => link(ctx, v, true).await,
        "unlink_prereqs" => link(ctx, v, false).await,
        "add_cards" => add_cards(ctx, v).await,
        "update_card" => update_card(ctx, v).await,
        "start_unit" => start_unit(ctx, v).await,
        "make_quiz" => make_quiz(ctx, v).await,
        "add_link" => add_link(ctx, v).await,
        other => Err(format!("There is no tool called {other} here.")),
    };
    result.unwrap_or_else(|e| Outcome::fail(e, failure_line(tool)))
}

fn failure_line(tool: &str) -> String {
    let what = match tool {
        "create_units" => "add units",
        "update_unit" => "update a unit",
        "delete_unit" => "remove a unit",
        "link_prereqs" => "link prerequisites",
        "unlink_prereqs" => "unlink prerequisites",
        "add_cards" => "add cards",
        "update_card" => "update a card",
        "start_unit" => "start a unit",
        "make_quiz" => "make a quiz",
        "unit_detail" => "open a unit",
        "add_link" => "add a link",
        _ => "use a tool",
    };
    format!("Tried to {what}, but it didn't work")
}

async fn snapshot(ctx: &Ctx) -> Result<Snapshot, String> {
    let id = ctx.course_id.clone();
    ctx.app.db.call(move |c| Snapshot::load(c, &id)).await.map_err(api)
}

fn resolve<'a>(s: &'a Snapshot, key: &str) -> Result<&'a Unit, String> {
    s.find_unit(key).ok_or_else(|| format!("No unit “{key}” in this course. Call course_overview for the unit ids."))
}

fn day_text(ms: Ms) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map(|d| d.format("%a %b %-d %H:%M").to_string()).unwrap_or_default()
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

async fn course_overview(ctx: &Ctx) -> Result<Outcome, String> {
    let s = snapshot(ctx).await?;
    let id = ctx.course_id.clone();
    let sources = ctx.app.db.call(move |c| db::agent_sources(c, &id)).await.map_err(api)?;
    let clk = clock();
    let states: HashMap<String, UnitState> =
        graph::unit_states(&s.view(), clk).into_iter().map(|x| (x.unit_id.clone(), x)).collect();
    let titles: HashMap<&str, &str> = s.units.iter().map(|u| (u.id.as_str(), u.title.as_str())).collect();
    let units: Vec<Value> = graph::topo_order(&s.units, &s.prereqs)
        .iter()
        .filter_map(|id| s.unit(id))
        .map(|u| {
            let st = states.get(&u.id);
            json!({
                "id": u.id, "title": u.title, "module": u.module, "weight": u.weight, "estMinutes": u.est_minutes,
                "objectives": u.objectives,
                "status": st.map(|x| enc(&x.status)),
                "mastery": st.map(|x| round2(x.mastery)),
                "recall": st.and_then(|x| x.recall).map(round2),
                "cards": st.map(|x| x.cards_total), "cardsDue": st.map(|x| x.cards_due),
                "testedOut": u.tested_out, "mastered": u.mastered_at.is_some(), "started": u.started_at.is_some(),
                "prior": u.prior.as_ref().map(|p| enc(&p.level)),
                "struggling": u.struggling,
            })
        })
        .collect();
    let prereqs: Vec<Value> = s
        .prereqs
        .iter()
        .map(|p| {
            json!({ "from": p.from, "to": p.to,
                    "fromTitle": titles.get(p.from.as_str()), "toTitle": titles.get(p.to.as_str()) })
        })
        .collect();
    let c = &s.course;
    let out = json!({
        "course": {
            "title": c.title, "subject": c.subject, "exam": exam_line(c, clk),
            "examAt": c.exam_at.map(day_text), "daysLeft": days_left(c, clk),
            "targetRetention": c.settings.target_retention, "masteryThreshold": c.settings.mastery_threshold,
            "gating": enc(&c.settings.gating), "priming": enc(&c.priming),
        },
        "today": clk.today(),
        "units": units,
        "prereqs": prereqs,
        "sources": sources.iter().map(|x| json!({ "id": x.id, "name": x.name, "kind": enc(&x.kind), "path": x.path, "priority": x.priority, "note": x.note })).collect::<Vec<_>>(),
    });
    Ok(Outcome::ok(out, "Looked over the course"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnitArg {
    unit_id: String,
}

async fn unit_detail(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: UnitArg = args("unit_detail", v)?;
    let s = snapshot(ctx).await?;
    let unit = resolve(&s, &a.unit_id)?.clone();
    let (id, uid) = (ctx.course_id.clone(), unit.id.clone());
    let (logs, overrides, primed, struggling) = ctx
        .app
        .db
        .call(move |c| {
            let answers = db::unit_priming_answers(c, &uid)?;
            let mut primed = Vec::with_capacity(answers.len());
            for a in answers {
                // A question rewritten since (its unit edited) is gone with its answers' meaning.
                if let Ok(q) = db::bank_question(c, &a.question_id) {
                    primed.push((a, q));
                }
            }
            let struggling: Vec<cram_core::priming::BankQuestion> = db::bank_rows(c, &id)?
                .into_iter()
                .filter(|r| r.struggling && r.question.unit_id == uid)
                .map(|r| r.question)
                .collect();
            Ok((db::logs(c, &id)?, db::overrides(c, &id)?, primed, struggling))
        })
        .await
        .map_err(api)?;
    let struggling: Vec<Value> = struggling
        .iter()
        .map(|q| {
            json!({ "prompt": q.prompt, "objective": q.objective, "answer": priming::shown(q, &q.answer), "explanation": q.explanation })
        })
        .collect();
    let clk = clock();
    let ins = insights::build(&s.view(), &logs, &s.quizzes, clk);
    let state = graph::unit_states(&s.view(), clk).into_iter().find(|x| x.unit_id == unit.id);
    let params = s.view().params();
    let cards: Vec<Value> = s
        .cards
        .iter()
        .filter(|c| c.unit_id == unit.id)
        .map(|c| {
            json!({
                "id": c.id, "kind": enc(&c.kind), "front": c.front, "back": c.back,
                "reps": c.memory.reps, "lapses": c.memory.lapses, "leech": c.leech, "suspended": c.suspended,
                "recall": (c.memory.phase != Phase::New).then(|| round2(params.recall(&c.memory, clk.now))),
            })
        })
        .collect();
    let checkpoints: Vec<Value> = s
        .quizzes
        .iter()
        .filter(|q| q.status == QuizStatus::Done && q.config.unit_ids.contains(&unit.id))
        .map(|q| json!({ "quizId": q.id, "kind": enc(&q.config.kind), "score": q.score.map(round2), "passed": q.passed, "at": q.finished_at.map(day_text) }))
        .collect();
    let mistakes: Vec<&Mistake> = ins.mistakes.iter().filter(|m| m.unit_id == unit.id).take(10).collect();
    let latest = quiz::latest(&s.quizzes, &unit.id).map(|q| latest_quiz(q, &unit.id));
    let priming_answers: Vec<Value> = primed
        .iter()
        .map(|(a, q)| {
            json!({
                "tier": enc(&q.tier), "objective": q.objective, "prompt": q.prompt,
                "response": if a.dont_know {
                    "(hasn't learned this yet)".to_owned()
                } else if a.not_sure {
                    "(not sure: has seen it but couldn't answer)".to_owned()
                } else {
                    priming::shown(q, &a.response)
                },
                "answer": priming::shown(q, &q.answer), "correct": a.correct, "notSure": a.not_sure,
                "confidence": a.confidence.as_ref().map(enc), "sure": a.sure, "note": a.note, "at": day_text(a.at),
            })
        })
        .collect();
    let confident_misses: Vec<Value> = primed
        .iter()
        .filter(|(a, _)| priming::confident_miss(a))
        .map(|(a, q)| {
            json!({ "prompt": q.prompt, "response": priming::shown(q, &a.response), "answer": priming::shown(q, &q.answer), "explanation": q.explanation, "objective": q.objective, "note": a.note })
        })
        .collect();
    // The depth, minute budget and refreshers the plan gives this unit, when it is in the plan.
    let crunch = plan::build(&s.view(), &overrides, &logs, clk)
        .units
        .into_iter()
        .find(|x| x.unit_id == unit.id && x.depth.is_some())
        .map(|x| {
            let refreshers: Vec<Value> = x
                .refreshers
                .iter()
                .filter_map(|r| s.unit(r))
                .map(|r| json!({ "id": r.id, "title": r.title, "objectives": r.objectives }))
                .collect();
            json!({ "depth": x.depth.as_ref().map(enc), "minutes": x.minutes, "refreshers": refreshers, "pinned": x.pinned })
        });
    let out = json!({
        "unit": {
            "id": unit.id, "title": unit.title, "summary": unit.summary, "objectives": unit.objectives,
            "estMinutes": unit.est_minutes, "weight": unit.weight, "module": unit.module, "sourceRefs": unit.source_refs,
            "started": unit.started_at.is_some(), "mastered": unit.mastered_at.is_some(), "testedOut": unit.tested_out,
        },
        "state": state.map(|x| json!({ "status": enc(&x.status), "mastery": round2(x.mastery), "recall": x.recall.map(round2), "blockedBy": x.blocked_by })),
        "struggling": struggling,
        "cards": cards,
        "checkpoints": checkpoints,
        "latestQuiz": latest,
        "weakObjectives": ins.weak_objectives.iter().filter(|w| w.unit_id == unit.id).map(|w| json!({ "objective": w.objective, "score": round2(w.score), "attempts": w.attempts })).collect::<Vec<_>>(),
        "recentMistakes": mistakes.iter().map(|m| json!({ "prompt": m.prompt, "response": m.response, "correct": m.correct, "confident": m.confident, "note": m.note, "at": day_text(m.at) })).collect::<Vec<_>>(),
        "confidentErrors": mistakes.iter().filter(|m| m.confident).count(),
        "prior": unit.prior.as_ref().map(|p| json!({ "level": enc(&p.level), "source": enc(&p.source), "missedObjectives": p.missed_objectives, "at": day_text(p.at) })),
        "primingAnswers": priming_answers,
        "primingConfidentMisses": confident_misses,
        "crunch": crunch,
    });
    Ok(Outcome::ok(out, format!("Looked at {}", unit.title)))
}

/// The unit's part of its latest finished quiz, every question in teaching order (`quiz::results`): what they
/// answered and the answer, right or not, how sure (level and 1–10), their comment and whether it asks something,
/// the grader's feedback, the focus, and `comesBack` when a sure miss is already a card due within a day.
fn latest_quiz(q: &Quiz, unit_id: &str) -> Value {
    let results = quiz::results(q, unit_id);
    let carded: Vec<&str> = q.answers.iter().filter(|a| a.card_id.is_some()).map(|a| a.question_id.as_str()).collect();
    let count = |f: quiz::Focus| results.iter().filter(|r| r.focus == f).count();
    let unit_score = (!results.is_empty())
        .then(|| results.iter().map(|r| r.score.unwrap_or(0.0)).sum::<f64>() / results.len() as f64);
    let questions: Vec<Value> = results
        .iter()
        .map(|r| {
            let mut v = json!(r);
            v["score"] = json!(r.score.map(round2));
            v["comesBack"] = json!(carded.contains(&r.question_id.as_str()));
            v
        })
        .collect();
    json!({
        "quizId": q.id, "kind": enc(&q.config.kind), "title": q.title, "at": q.finished_at.map(day_text),
        "score": q.score.map(round2), "unitScore": unit_score.map(round2), "passed": q.passed,
        "passMark": q.config.pass_mark,
        "fixFirst": count(quiz::Focus::FixFirst), "teach": count(quiz::Focus::Teach),
        "reinforce": count(quiz::Focus::Reinforce), "skip": count(quiz::Focus::Skip),
        "asks": results.iter().filter(|r| r.asks).count(),
        "questions": questions,
    })
}

async fn learner_profile(ctx: &Ctx) -> Result<Outcome, String> {
    let s = snapshot(ctx).await?;
    let id = ctx.course_id.clone();
    let (logs, overrides) =
        ctx.app.db.call(move |c| Ok((db::logs(c, &id)?, db::overrides(c, &id)?))).await.map_err(api)?;
    let clk = clock();
    let view = s.view();
    let ins = insights::build(&view, &logs, &s.quizzes, clk);
    let p = plan::build(&view, &overrides, &logs, clk);
    let titles: HashMap<&str, &str> = s.units.iter().map(|u| (u.id.as_str(), u.title.as_str())).collect();
    let states = graph::unit_states(&view, clk);
    let due: Vec<Value> = states
        .iter()
        .filter(|x| x.cards_due > 0)
        .map(|x| json!({ "unit": titles.get(x.unit_id.as_str()), "unitId": x.unit_id, "due": x.cards_due }))
        .collect();
    let leeches: Vec<Value> = s
        .cards
        .iter()
        .filter(|c| c.leech && !c.suspended)
        .map(|c| json!({ "cardId": c.id, "unit": titles.get(c.unit_id.as_str()), "front": c.front, "lapses": c.memory.lapses }))
        .collect();
    let out = json!({
        "calibration": ins.calibration,
        "recentMistakes": ins.mistakes.iter().take(10).map(|m| json!({ "unit": titles.get(m.unit_id.as_str()), "prompt": m.prompt, "response": m.response, "correct": m.correct, "confident": m.confident, "note": m.note })).collect::<Vec<_>>(),
        "weakObjectives": ins.weak_objectives.iter().take(8).map(|w| json!({ "unit": titles.get(w.unit_id.as_str()), "objective": w.objective, "score": round2(w.score) })).collect::<Vec<_>>(),
        "leeches": leeches,
        "dueNow": due,
        "today": p.days.first(),
        "planFit": p.fit,
        "planNotes": p.notes,
    });
    Ok(Outcome::ok(out, "Checked your progress"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewUnitArg {
    #[serde(default)]
    key: String,
    title: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    objectives: Vec<String>,
    #[serde(default)]
    est_minutes: Option<u16>,
    #[serde(default)]
    weight: Option<u8>,
    #[serde(default)]
    module: String,
    #[serde(default)]
    source_refs: Vec<SourceRef>,
}

#[derive(Deserialize)]
struct EdgeArg {
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct CreateUnitsArg {
    #[serde(default)]
    units: Vec<NewUnitArg>,
    #[serde(default)]
    prereqs: Vec<EdgeArg>,
}

/// An edge endpoint: a new unit's key, then an existing id or title.
fn endpoint(s: &Snapshot, keys: &HashMap<String, String>, name: &str) -> Option<String> {
    keys.get(name.trim()).cloned().or_else(|| s.find_unit(name).map(|u| u.id.clone()))
}

async fn create_units(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: CreateUnitsArg = args("create_units", v)?;
    if a.units.is_empty() && a.prereqs.is_empty() {
        return Err("Give at least one unit or edge.".to_owned());
    }
    let course_id = ctx.course_id.clone();
    let (created, linked, refused) = ctx
        .app
        .db
        .call(move |c| {
            let mut s = Snapshot::load(c, &course_id)?;
            let tx = c.transaction()?;
            let now = now_ms();
            let mut keys = HashMap::new();
            let mut created = Vec::new();
            for (i, n) in a.units.into_iter().enumerate() {
                if n.title.trim().is_empty() {
                    continue;
                }
                let unit = Unit {
                    id: new_id(),
                    course_id: course_id.clone(),
                    title: n.title.trim().to_owned(),
                    summary: n.summary,
                    objectives: n.objectives,
                    est_minutes: n.est_minutes.filter(|m| *m > 0).unwrap_or(45),
                    weight: n.weight.unwrap_or(2).clamp(1, 3),
                    source_refs: n.source_refs,
                    module: n.module,
                    pos: None,
                    tested_out: false,
                    mastered_at: None,
                    started_at: None,
                    prior: None,
                    flag: None,
                    struggling: false,
                    level: 1,
                    created_at: now + i64::try_from(i).unwrap_or(0),
                };
                db::insert_unit(&tx, &unit)?;
                if !n.key.trim().is_empty() {
                    keys.insert(n.key.trim().to_owned(), unit.id.clone());
                }
                keys.insert(unit.title.clone(), unit.id.clone());
                created.push(json!({ "key": n.key, "id": unit.id, "title": unit.title }));
                s.units.push(unit);
            }
            let mut linked = 0;
            let mut refused = Vec::new();
            for e in a.prereqs {
                let (Some(from), Some(to)) = (endpoint(&s, &keys, &e.from), endpoint(&s, &keys, &e.to)) else {
                    refused.push(format!("{} → {}: unknown unit", e.from, e.to));
                    continue;
                };
                let p = Prereq { from, to };
                if s.prereqs.contains(&p) {
                    continue;
                }
                if p.from == p.to || graph::would_cycle(&s.prereqs, &p.from, &p.to) {
                    refused.push(format!("{} → {}: {}", e.from, e.to, LOOP_MESSAGE.to_lowercase()));
                    continue;
                }
                db::insert_prereq(&tx, &course_id, &p)?;
                s.prereqs.push(p);
                linked += 1;
            }
            tx.commit()?;
            Ok((created, linked, refused))
        })
        .await
        .map_err(api)?;
    ctx.app.graph_changed(&ctx.course_id);
    priming::content_changed(&ctx.app, &ctx.course_id);
    let mut summary = format!("Added {} to the map", plural(created.len(), "unit"));
    if linked > 0 {
        summary = format!("Added {} and {} to the map", plural(created.len(), "unit"), plural(linked, "link"));
    }
    if !refused.is_empty() {
        summary.push_str(&format!(" ({} refused)", plural(refused.len(), "link")));
    }
    Ok(Outcome::ok(json!({ "created": created, "linked": linked, "refused": refused }), summary))
}

pub fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateUnitArg {
    unit_id: String,
    #[serde(default)]
    replace_source_refs: bool,
    #[serde(flatten)]
    patch: UnitPatch,
}

/// Adds the refs `unit` doesn't already have (same source and locator), in order.
fn add_refs(unit: &Unit, new: Vec<SourceRef>) -> Vec<SourceRef> {
    let mut refs = unit.source_refs.clone();
    for r in new {
        if !refs.iter().any(|x| x.source_id == r.source_id && x.locator == r.locator) {
            refs.push(r);
        }
    }
    refs
}

async fn update_unit(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: UpdateUnitArg = args("update_unit", v)?;
    let s = snapshot(ctx).await?;
    let mut unit = resolve(&s, &a.unit_id)?.clone();
    let mut patch = a.patch;
    patch.weight = patch.weight.map(|w| w.clamp(1, 3));
    // Agents add sources to a unit; dropping the pages it already cites takes saying so.
    if !a.replace_source_refs {
        patch.source_refs = patch.source_refs.map(|new| add_refs(&unit, new));
    }
    apply_unit_patch(&mut unit, patch).map_err(api)?;
    let u = unit.clone();
    ctx.app.db.call(move |c| db::update_unit(c, &u)).await.map_err(api)?;
    ctx.app.graph_changed(&ctx.course_id);
    priming::content_changed(&ctx.app, &ctx.course_id);
    Ok(Outcome::ok(json!({ "updated": unit.id }), format!("Updated {}", unit.title)))
}

async fn delete_unit(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: UnitArg = args("delete_unit", v)?;
    let s = snapshot(ctx).await?;
    let unit = resolve(&s, &a.unit_id)?.clone();
    ctx.app.delete_unit(unit.id.clone()).await.map_err(api)?;
    priming::content_changed(&ctx.app, &ctx.course_id);
    Ok(Outcome::ok(json!({ "deleted": unit.id }), format!("Removed {}", unit.title)))
}

#[derive(Deserialize)]
struct EdgesArg {
    edges: Vec<EdgeArg>,
}

async fn link(ctx: &Ctx, v: Value, add: bool) -> Result<Outcome, String> {
    let a: EdgesArg = args(if add { "link_prereqs" } else { "unlink_prereqs" }, v)?;
    let s = snapshot(ctx).await?;
    let none = HashMap::new();
    let mut done = 0;
    let mut refused = Vec::new();
    for e in a.edges {
        let (Some(from), Some(to)) = (endpoint(&s, &none, &e.from), endpoint(&s, &none, &e.to)) else {
            refused.push(format!("{} → {}: unknown unit", e.from, e.to));
            continue;
        };
        let p = Prereq { from, to };
        let r = if add { ctx.app.link(p).await } else { ctx.app.unlink(p).await };
        match r {
            Ok(()) => done += 1,
            Err(err) => refused.push(format!("{} → {}: {}", e.from, e.to, err.message)),
        }
    }
    let summary = if add {
        format!("Linked {}", plural(done, "prerequisite"))
    } else {
        format!("Removed {}", plural(done, "prerequisite link"))
    };
    Ok(Outcome {
        ok: refused.is_empty() || done > 0,
        ..Outcome::ok(json!({ "done": done, "refused": refused }), summary)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardArg {
    #[serde(default = "basic")]
    kind: CardKind,
    front: String,
    #[serde(default)]
    back: String,
    #[serde(default)]
    explanation: String,
    #[serde(default)]
    hint: String,
    #[serde(default)]
    source_locator: String,
    #[serde(default)]
    provenance: Option<Provenance>,
}

fn basic() -> CardKind {
    CardKind::Basic
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddCardsArg {
    unit_id: String,
    cards: Vec<CardArg>,
}

async fn add_cards(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: AddCardsArg = args("add_cards", v)?;
    let s = snapshot(ctx).await?;
    let unit = resolve(&s, &a.unit_id)?.clone();
    let inputs: Vec<CardInput> = a
        .cards
        .into_iter()
        .filter(|c| !c.front.trim().is_empty())
        .map(|c| CardInput {
            unit_id: unit.id.clone(),
            kind: c.kind,
            front: c.front,
            back: c.back,
            explanation: c.explanation,
            hint: c.hint,
            source_locator: c.source_locator,
            provenance: c.provenance,
        })
        .collect();
    if inputs.is_empty() {
        return Err("Every card needs a front.".to_owned());
    }
    let cards = ctx.app.create_cards(unit.id.clone(), inputs, Origin::Agent).await.map_err(api)?;
    let ids: Vec<&str> = cards.iter().map(|c| c.id.as_str()).collect();
    Ok(Outcome::ok(json!({ "added": ids }), format!("Added {} to {}", plural(cards.len(), "card"), unit.title)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCardArg {
    card_id: String,
    #[serde(flatten)]
    patch: CardPatch,
}

async fn update_card(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: UpdateCardArg = args("update_card", v)?;
    let s = snapshot(ctx).await?;
    if !s.cards.iter().any(|c| c.id == a.card_id) {
        return Err(format!("No card {} in this course. unit_detail lists card ids.", a.card_id));
    }
    let card = ctx.app.patch_card(a.card_id, a.patch).await.map_err(api)?;
    let title = s.unit(&card.unit_id).map(|u| u.title.clone()).unwrap_or_default();
    Ok(Outcome::ok(json!({ "updated": card.id }), format!("Rewrote a card in {title}")))
}

async fn start_unit(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: UnitArg = args("start_unit", v)?;
    let s = snapshot(ctx).await?;
    let unit = resolve(&s, &a.unit_id)?.clone();
    ctx.app.start_unit(unit.id.clone()).await.map_err(api)?;
    Ok(Outcome::ok(json!({ "started": unit.id }), format!("Started {}", unit.title)))
}

/// Links the chat to the unit it teaches (a Tutor chat started without one). A chat still called "Tutor" takes the
/// unit's name; one named after the learner's topic keeps it.
pub async fn attach_unit(ctx: &Ctx, chat_id: &str, v: Value) -> Outcome {
    let attached = async {
        let a: UnitArg = args("attach_unit", v)?;
        let s = snapshot(ctx).await?;
        let unit = resolve(&s, &a.unit_id)?.clone();
        let id = chat_id.to_owned();
        let row = ctx.app.db.call(move |c| db::chat(c, &id)).await.map_err(api)?;
        if row.chat.course_id != ctx.course_id {
            return Err("This chat belongs to another course.".to_owned());
        }
        let title = (row.chat.title == super::chat::OPEN_TUTOR_TITLE).then(|| format!("Learning {}", unit.title));
        let patch = ChatPatch { title, unit_ids: Some(vec![unit.id.clone()]), ..ChatPatch::default() };
        super::chat::patch(&ctx.app, chat_id.to_owned(), patch).await.map_err(api)?;
        Ok(Outcome::ok(
            json!({ "attached": unit.id, "title": unit.title }),
            format!("Linked this chat to {}", unit.title),
        ))
    }
    .await;
    attached.unwrap_or_else(|e| Outcome::fail(e, "Tried to link this chat to a unit, but it didn't work"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddLinkArg {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    unit_id: String,
    #[serde(default)]
    locator: String,
}

/// Checks the address like every link ([`crate::links::check`]); with a unit, cites it there too, keeping its refs.
async fn add_link(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: AddLinkArg = args("add_link", v)?;
    let unit =
        if a.unit_id.trim().is_empty() { None } else { Some(resolve(&snapshot(ctx).await?, &a.unit_id)?.clone()) };
    let s = ctx.app.add_link(ctx.course_id.clone(), NewLink { url: a.url, title: a.title }).await.map_err(api)?;
    let Some(mut unit) = unit else {
        return Ok(Outcome::ok(json!({ "sourceId": s.id, "name": s.name }), format!("Added a link: {}", s.name)));
    };
    unit.source_refs =
        add_refs(&unit, vec![SourceRef { source_id: s.id.clone(), locator: a.locator.trim().to_owned() }]);
    let u = unit.clone();
    ctx.app.db.call(move |c| db::update_unit(c, &u)).await.map_err(api)?;
    ctx.app.graph_changed(&ctx.course_id);
    priming::content_changed(&ctx.app, &ctx.course_id);
    Ok(Outcome::ok(
        json!({ "sourceId": s.id, "name": s.name, "unitId": unit.id }),
        format!("Added a link to {}: {}", unit.title, s.name),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MakeQuizArg {
    kind: QuizKind,
    #[serde(default)]
    unit_ids: Vec<String>,
    count: Option<u8>,
    difficulty: Option<Difficulty>,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    kinds: Vec<QuestionKind>,
}

async fn make_quiz(ctx: &Ctx, v: Value) -> Result<Outcome, String> {
    let a: MakeQuizArg = args("make_quiz", v)?;
    let s = snapshot(ctx).await?;
    let unit_ids = a.unit_ids.iter().map(|k| resolve(&s, k).map(|u| u.id.clone())).collect::<Result<Vec<_>, _>>()?;
    let mut config = quiz::default_config(a.kind, unit_ids, &s.course);
    if let Some(n) = a.count {
        config.count = n;
        config.auto_count = false;
    }
    if let Some(d) = a.difficulty {
        config.difficulty = d;
    }
    if !a.kinds.is_empty() {
        config.kinds = a.kinds;
    }
    config.instructions = a.instructions;
    let q = workers::create_quiz(&ctx.app, ctx.course_id.clone(), config).await.map_err(api)?;
    let mut out = Outcome::ok(
        json!({ "quizId": q.id, "title": q.title, "status": "writing", "note": "The learner opens it from the chat line once its questions are written." }),
        format!("Made a quiz: {}", q.title),
    );
    out.link = format!("[{}](/c/{}/quiz/{})", q.title, q.course_id, q.id);
    Ok(out)
}

#[cfg(test)]
mod tests;
