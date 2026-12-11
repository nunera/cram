//! What a writer agent is doing, as lines a person can follow while it works: its thinking a paragraph at a time, the
//! tools it uses (in the words of the intent omp has it give each call), and how far through its tool's list it is
//! while that call streams in.

use std::collections::VecDeque;

use contract::{ProgressKind, ProgressLine};
use serde_json::Value;

use crate::app::now_ms;

/// Lines kept per quiz.
pub const KEEP: usize = 50;
/// The longest line, in characters.
const LONGEST: usize = 240;
/// A paragraph still unbroken at this many bytes is said now, cut short, and the rest of it is skipped.
const PARAGRAPH: usize = 1200;

/// Adds `line` to a log, a count right after a count replacing it, keeping the last `KEEP`.
pub fn push(lines: &mut VecDeque<ProgressLine>, line: ProgressLine) {
    if line.kind == ProgressKind::Count && lines.back().is_some_and(|l| l.kind == ProgressKind::Count) {
        lines.pop_back();
    }
    lines.push_back(line);
    while lines.len() > KEEP {
        lines.pop_front();
    }
}

/// One human line from markdown: headings and bold unwrapped, whitespace collapsed, cut at `LONGEST` characters.
fn clip(text: &str) -> String {
    let plain = text.replace("**", "").replace("__", "");
    let words: Vec<&str> = plain.split_whitespace().collect();
    let mut line = words.join(" ");
    line = line.trim_start_matches('#').trim().to_owned();
    if line.chars().count() > LONGEST {
        line = line.chars().take(LONGEST - 1).collect::<String>().trim_end().to_owned();
        line.push('…');
    }
    line
}

fn str_at<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// A built-in tool call as a step: the intent the agent gave it, else what the tool is doing.
fn step(v: &Value) -> String {
    let args = v.get("args").unwrap_or(&Value::Null);
    let intent = [str_at(args, "/i"), str_at(args, "/__intent"), str_at(v, "/intent")]
        .into_iter()
        .map(str::trim)
        .find(|s| !s.is_empty());
    if let Some(i) = intent {
        let mut chars = i.chars();
        return chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    }
    match str_at(v, "/toolName") {
        "read" => {
            let path = str_at(args, "/path");
            let file = path.rsplit('/').next().unwrap_or(path);
            if file.is_empty() { "Reading a file".to_owned() } else { format!("Reading {file}") }
        }
        "web_search" => format!("Searching the web for “{}”", str_at(args, "/query")),
        "" => "Using a tool".to_owned(),
        other => format!("Using {other}"),
    }
}

/// Turns a worker's omp frames into progress lines for `sink`.
pub struct Narrator {
    /// The host tool whose streamed arguments are counted.
    tool: String,
    /// What it delivers ("question").
    noun: &'static str,
    /// The key each item has once (`"unitId"`), counted in the streamed arguments.
    key: &'static str,
    total: usize,
    /// The batch being written: items before it, and its size (the whole `total` unless batched).
    from: usize,
    size: usize,
    sink: Box<dyn FnMut(ProgressLine) + Send>,
    /// The paragraph being thought.
    thought: String,
    /// It was too long and was said already: the rest of it is skipped.
    said: bool,
    /// The call to `tool` is streaming.
    counting: bool,
    written: usize,
    /// The end of the streamed arguments so far, so a key split between two deltas is still counted once.
    tail: String,
}

impl Narrator {
    pub fn new(
        tool: &str,
        noun: &'static str,
        key: &'static str,
        total: usize,
        sink: impl FnMut(ProgressLine) + Send + 'static,
    ) -> Narrator {
        Narrator {
            tool: tool.to_owned(),
            noun,
            key,
            total,
            from: 0,
            size: total,
            sink: Box::new(sink),
            thought: String::new(),
            said: false,
            counting: false,
            written: 0,
            tail: String::new(),
        }
    }

    fn say(&mut self, kind: ProgressKind, text: &str) {
        let text = clip(text);
        if !text.is_empty() {
            (self.sink)(ProgressLine { kind, text, at: now_ms() });
        }
    }

    /// A line from CRAM itself.
    pub fn note(&mut self, text: &str) {
        self.say(ProgressKind::Note, text);
    }

    /// The writer now writes items `from + 1` to `from + size`; the count goes on from there, and a line says so.
    pub fn batch(&mut self, from: usize, size: usize) {
        self.from = from;
        self.size = size;
        let line = format!("Writing {}s {}–{} of {}", self.noun, from + 1, from + size, self.total);
        self.note(&line);
    }

    /// Reads one frame.
    pub fn frame(&mut self, v: &Value) {
        match str_at(v, "/type") {
            "message_update" if matches!(str_at(v, "/message/role"), "" | "assistant") => {
                let e = v.get("assistantMessageEvent").unwrap_or(&Value::Null);
                match str_at(e, "/type") {
                    "thinking_delta" | "text_delta" => {
                        self.thought.push_str(str_at(e, "/delta"));
                        self.paragraphs();
                    }
                    "thinking_end" | "text_end" => self.flush(),
                    "toolcall_start" => {
                        self.flush();
                        if str_at(e, "/block/name") == self.tool {
                            self.counting = true;
                            self.written = 0;
                            self.tail.clear();
                        }
                    }
                    "toolcall_delta" if self.counting => self.count(str_at(e, "/delta")),
                    "toolcall_end" => self.counting = false,
                    _ => {}
                }
            }
            "message_end" => self.flush(),
            "tool_execution_start" => {
                self.flush();
                let line = step(v);
                self.say(ProgressKind::Step, &line);
            }
            _ => {}
        }
    }

    /// Says each finished paragraph of the thought.
    fn paragraphs(&mut self) {
        while let Some(at) = self.thought.find("\n\n") {
            let paragraph: String = self.thought.drain(..at + 2).collect();
            if !std::mem::take(&mut self.said) {
                self.say(ProgressKind::Thought, &paragraph);
            }
        }
        if !self.said && self.thought.len() > PARAGRAPH {
            let long = std::mem::take(&mut self.thought);
            self.say(ProgressKind::Thought, &long);
            self.said = true;
        } else if self.said {
            self.thought.clear();
        }
    }

    fn flush(&mut self) {
        let rest = std::mem::take(&mut self.thought);
        if !std::mem::take(&mut self.said) {
            self.say(ProgressKind::Thought, &rest);
        }
    }

    fn count(&mut self, delta: &str) {
        let window = std::mem::take(&mut self.tail) + delta;
        let found = window.matches(self.key).count();
        let mut cut = window.len().saturating_sub(self.key.len() - 1);
        while !window.is_char_boundary(cut) {
            cut += 1;
        }
        self.tail = window[cut..].to_owned();
        if found > 0 {
            self.written += found;
            let at = self.from + self.written.min(self.size);
            let line = format!("Writing {} {at} of {}", self.noun, self.total);
            self.say(ProgressKind::Count, &line);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    fn heard() -> (Narrator, Arc<Mutex<Vec<ProgressLine>>>) {
        let lines: Arc<Mutex<Vec<ProgressLine>>> = Arc::default();
        let sink = Arc::clone(&lines);
        let n = Narrator::new("submit_questions", "question", "\"unitId\"", 3, move |l| {
            sink.lock().expect("lines").push(l);
        });
        (n, lines)
    }

    fn update(kind: &str, extra: Value) -> Value {
        let mut e = json!({ "type": kind });
        if let (Value::Object(e), Value::Object(x)) = (&mut e, extra) {
            e.extend(x);
        }
        json!({ "type": "message_update", "messageId": "m1", "message": { "role": "assistant" }, "assistantMessageEvent": e })
    }

    fn said(lines: &Arc<Mutex<Vec<ProgressLine>>>) -> Vec<(ProgressKind, String)> {
        lines.lock().expect("lines").iter().map(|l| (l.kind, l.text.clone())).collect()
    }

    #[test]
    fn thinking_tools_and_the_streamed_call_become_lines() {
        let (mut n, lines) = heard();
        n.frame(&update("thinking_start", json!({ "block": { "type": "thinking" } })));
        n.frame(&update("thinking_delta", json!({ "delta": "**Planning the** quiz\n" })));
        n.frame(&update("thinking_delta", json!({ "delta": "\nI'll start   with limits," })));
        n.frame(&update("thinking_delta", json!({ "delta": " then derivatives." })));
        n.frame(&update("thinking_end", json!({})));
        n.frame(&json!({ "type": "tool_execution_start", "toolCallId": "t1", "toolName": "read",
            "args": { "path": "/books/stewart.pdf", "i": "reading Stewart §2.3 p. 95" } }));
        n.frame(&json!({ "type": "tool_execution_start", "toolCallId": "t2", "toolName": "read",
            "args": { "path": "/books/notes.md" } }));
        n.frame(&update("toolcall_start", json!({ "block": { "type": "toolCall", "name": "submit_questions" } })));
        n.frame(&update("toolcall_delta", json!({ "delta": "{\"questions\":[{\"uni" })));
        n.frame(&update("toolcall_delta", json!({ "delta": "tId\":\"A\",\"prompt\":\"x\"},{" })));
        n.frame(&update("toolcall_delta", json!({ "delta": "\"unitId\":\"B\"" })));
        n.frame(&update("toolcall_end", json!({})));
        n.frame(&update("toolcall_delta", json!({ "delta": "\"unitId\"" })));
        n.note("Question 2 went back to be fixed.");
        assert_eq!(
            said(&lines),
            [
                (ProgressKind::Thought, "Planning the quiz".to_owned()),
                (ProgressKind::Thought, "I'll start with limits, then derivatives.".to_owned()),
                (ProgressKind::Step, "Reading Stewart §2.3 p. 95".to_owned()),
                (ProgressKind::Step, "Reading notes.md".to_owned()),
                (ProgressKind::Count, "Writing question 1 of 3".to_owned()),
                (ProgressKind::Count, "Writing question 2 of 3".to_owned()),
                (ProgressKind::Note, "Question 2 went back to be fixed.".to_owned()),
            ],
            "a key split across deltas counts once; nothing counts once the call has ended"
        );
    }

    #[test]
    fn a_long_unbroken_thought_is_said_once_cut_short() {
        let (mut n, lines) = heard();
        for _ in 0..40 {
            n.frame(&update("thinking_delta", json!({ "delta": "word ".repeat(10) })));
        }
        n.frame(&update("thinking_delta", json!({ "delta": "end\n\nNext thought." })));
        n.frame(&json!({ "type": "message_end", "messageId": "m1", "message": { "role": "assistant" } }));
        let said = said(&lines);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].1.ends_with('…') && said[0].1.chars().count() == LONGEST);
        assert_eq!(said[1], (ProgressKind::Thought, "Next thought.".to_owned()));
    }

    #[test]
    fn a_batch_counts_on_from_the_questions_before_it() {
        let lines: Arc<Mutex<Vec<ProgressLine>>> = Arc::default();
        let sink = Arc::clone(&lines);
        let mut n = Narrator::new("submit_questions", "question", "\"unitId\"", 100, move |l| {
            sink.lock().expect("lines").push(l);
        });
        n.batch(15, 15);
        n.frame(&update("toolcall_start", json!({ "block": { "type": "toolCall", "name": "submit_questions" } })));
        n.frame(&update("toolcall_delta", json!({ "delta": "{\"unitId\":1},{\"unitId\":2}" })));
        assert_eq!(
            said(&lines),
            [
                (ProgressKind::Note, "Writing questions 16–30 of 100".to_owned()),
                (ProgressKind::Count, "Writing question 17 of 100".to_owned()),
            ]
        );
    }

    #[test]
    fn a_count_replaces_the_count_before_it_and_the_log_keeps_the_last_fifty() {
        let line = |kind, text: &str| ProgressLine { kind, text: text.to_owned(), at: 0 };
        let mut log = VecDeque::new();
        push(&mut log, line(ProgressKind::Count, "Writing question 1 of 3"));
        push(&mut log, line(ProgressKind::Count, "Writing question 2 of 3"));
        push(&mut log, line(ProgressKind::Note, "Sent back"));
        push(&mut log, line(ProgressKind::Count, "Writing question 1 of 3"));
        let texts: Vec<&str> = log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Writing question 2 of 3", "Sent back", "Writing question 1 of 3"]);
        for i in 0..60 {
            push(&mut log, line(ProgressKind::Thought, &i.to_string()));
        }
        assert_eq!(log.len(), KEEP);
        assert_eq!(log.front().map(|l| l.text.as_str()), Some("10"));
    }
}
