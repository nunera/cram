//! A unit's notes as the notes writer delivers them (docs/architecture.md § "Unit notes"): Markdown + KaTeX with two
//! kinds of block and citations back into the sources.
//!
//! - A worked example: `:::example <the problem>`, then its steps as a numbered list, then `:::`.
//! - A self-check: `:::check`, the question, `:::answer`, the answer, then `:::`.
//! - A citation: a link `[Stewart p. 210](source:<sourceId>?page=232)`, the page being the 1-based PDF page; a source
//!   without pages is cited as `source:<sourceId>`.
//!
//! The web reads the same shapes (web/src/lib/components/unit/notes.ts).

use contract::NotesForm;

/// The longest notes taken, in characters: a whole chapter's worth, well past any one unit.
pub const MAX_CHARS: usize = 80_000;

/// A citation in the notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cite {
    pub source_id: String,
    /// 1-based PDF page; `None` for a source without pages.
    pub page: Option<u32>,
}

/// How many blocks of each kind the notes hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shape {
    pub examples: usize,
    pub checks: usize,
}

/// Every `source:` link, in order. A page that isn't a whole number from 1 up is an error naming the link.
pub fn citations(body: &str) -> Result<Vec<Cite>, String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find("](source:") {
        let after = &rest[at + "](source:".len()..];
        let end = after.find(')').ok_or("A citation link `(source:…` is never closed with `)`.")?;
        let target = after[..end].trim();
        let (id, query) = target.split_once('?').unwrap_or((target, ""));
        let id = id.trim();
        if id.is_empty() {
            return Err("A citation `source:` link names no source id.".to_owned());
        }
        let page = match query.strip_prefix("page=") {
            None if query.is_empty() => None,
            Some(n) => match n.trim().parse::<u32>() {
                Ok(p) if p >= 1 => Some(p),
                _ => return Err(format!("The citation `source:{target}` has a page that isn't a PDF page number from 1 up.")),
            },
            None => return Err(format!("The citation `source:{target}` should be `source:<id>` or `source:<id>?page=N`.")),
        };
        out.push(Cite { source_id: id.to_owned(), page });
        rest = &after[end..];
    }
    Ok(out)
}

/// A numbered step line: `1. …` or `1) …` at the start of the line.
fn is_step(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && matches!(line.as_bytes().get(digits), Some(b'.' | b')')) && line[digits + 1..].starts_with(' ')
}

/// The blocks, checked: each opened block is closed, none sits inside another, an example has numbered steps, a check
/// has a question and an answer. Lines inside code fences are left alone.
pub fn shape(body: &str) -> Result<Shape, String> {
    #[derive(PartialEq)]
    enum Open {
        None,
        Example { steps: usize },
        Question { text: bool },
        Answer { text: bool },
    }
    let mut shape = Shape::default();
    let mut open = Open::None;
    let mut fence: Option<&str> = None;
    for (n, raw) in body.lines().enumerate() {
        let line = raw.trim();
        let at = n + 1;
        if let Some(f) = fence {
            if line.starts_with(f) {
                fence = None;
            }
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            fence = Some(&line[..3]);
        } else if let Some(name) = line.strip_prefix(":::") {
            let name = name.trim();
            open = match (open, name) {
                (Open::None, "") => return Err(format!("Line {at}: a `:::` closes no block.")),
                (Open::None, "check") => Open::Question { text: false },
                (Open::None, n) if n == "example" || n.starts_with("example ") => Open::Example { steps: 0 },
                (Open::None, other) => {
                    return Err(format!(
                        "Line {at}: `:::{other}` isn't a block; use `:::example <problem>` or `:::check`."
                    ));
                }
                (Open::Example { steps: 0 }, "") => {
                    return Err(format!("Line {at}: a worked example needs its steps as a numbered list."));
                }
                (Open::Example { .. }, "") => {
                    shape.examples += 1;
                    Open::None
                }
                (Open::Question { text: false }, "answer") => {
                    return Err(format!("Line {at}: a self-check needs its question before `:::answer`."));
                }
                (Open::Question { text: true }, "answer") => Open::Answer { text: false },
                (Open::Answer { text: true }, "") => {
                    shape.checks += 1;
                    Open::None
                }
                (Open::Question { .. } | Open::Answer { .. }, "") => {
                    return Err(format!("Line {at}: a self-check needs `:::answer` and an answer before `:::`."));
                }
                (_, other) => {
                    return Err(format!("Line {at}: `:::{other}` opens inside another block; close that one first."));
                }
            };
            continue;
        }
        if line.is_empty() {
            continue;
        }
        match &mut open {
            Open::Example { steps } if is_step(raw) => *steps += 1,
            Open::Question { text } | Open::Answer { text } => *text = true,
            _ => {}
        }
    }
    match open {
        Open::None => Ok(shape),
        Open::Example { .. } => Err("A worked example is never closed with `:::`.".to_owned()),
        _ => Err("A self-check is never closed with `:::`.".to_owned()),
    }
}

/// The notes as stored, trimmed, or what to fix: not empty, not over `MAX_CHARS`, well-formed blocks, every citation
/// naming one of `sources` (at least one citation when there are any), and Interactive notes with self-checks.
pub fn check(body: &str, form: NotesForm, sources: &[&str]) -> Result<String, String> {
    let body = body.trim();
    if body.is_empty() {
        return Err("The notes are empty.".to_owned());
    }
    if body.chars().count() > MAX_CHARS {
        return Err(format!("The notes run past {MAX_CHARS} characters; tighten them."));
    }
    let shape = shape(body)?;
    let cites = citations(body)?;
    if let Some(c) = cites.iter().find(|c| !sources.contains(&c.source_id.as_str())) {
        return Err(format!(
            "The citation `source:{}` names no source of this course; cite one of: {}.",
            c.source_id,
            sources.join(", ")
        ));
    }
    if cites.is_empty() && !sources.is_empty() {
        return Err(
            "The notes cite no source. Cite the page each part comes from as `[Book p. N](source:<sourceId>?page=N)`."
                .to_owned(),
        );
    }
    if form == NotesForm::Interactive && shape.checks == 0 {
        return Err("Interactive notes need self-check questions: `:::check`, the question, `:::answer`, the \
                    answer, `:::`."
            .to_owned());
    }
    Ok(body.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "SRC1";

    #[test]
    fn citations_are_read_with_their_pages() {
        let body = "Implicit [Stewart p. 210](source:SRC1?page=232), the key [sheet](source:KEY) and [web](https://x.y).";
        assert_eq!(
            citations(body).unwrap(),
            [Cite { source_id: "SRC1".into(), page: Some(232) }, Cite { source_id: "KEY".into(), page: None }]
        );
        assert!(citations("[p](source:SRC1?page=0)").unwrap_err().contains("page"));
        assert!(citations("[p](source:SRC1?page=two)").unwrap_err().contains("page"));
        assert!(citations("[p](source:SRC1?at=3)").unwrap_err().contains("page=N"));
        assert!(citations("[p](source:?page=3)").unwrap_err().contains("no source id"));
        assert!(citations("[p](source:SRC1").unwrap_err().contains("never closed"));
    }

    #[test]
    fn blocks_are_counted_when_well_formed() {
        let body = "## Method\n\n:::example Find $y'$ for $x^2 + y^2 = 25$.\n1. Differentiate both sides.\n\n   $$2x + 2yy' = 0$$\n2. Solve: $y' = -x/y$.\n:::\n\n:::check\nWhat factor does $y^3$ pick up?\n:::answer\n$3y^2 y'$.\n:::\n";
        assert_eq!(shape(body).unwrap(), Shape { examples: 1, checks: 1 });
        // a `:::` inside a code block is code, not a block
        assert_eq!(shape("```\n:::\n```\n").unwrap(), Shape::default());
    }

    #[test]
    fn broken_blocks_say_what_to_fix() {
        let err = |b: &str| shape(b).unwrap_err();
        assert!(err(":::example Find it\nJust prose.\n:::").contains("numbered list"));
        assert!(err(":::example Find it\n1. Step.\n").contains("never closed"));
        assert!(err(":::check\n:::answer\nyes\n:::").contains("question"));
        assert!(err(":::check\nWhy?\n:::").contains(":::answer"));
        assert!(err(":::check\nWhy?\n:::answer\n:::").contains("answer"));
        assert!(err(":::check\nWhy?\n:::answer\nBecause.\n").contains("never closed"));
        assert!(err(":::example A\n1. x\n:::check\n").contains("inside another"));
        assert!(err(":::\n").contains("closes no block"));
        assert!(err(":::note\nhi\n:::").contains("isn't a block"));
    }

    #[test]
    fn notes_must_cite_this_course_and_interactive_ones_must_check() {
        let cited = "Text [p. 3](source:SRC1?page=3).";
        assert_eq!(check(&format!("  {cited}\n"), NotesForm::Detailed, &[S]).unwrap(), cited);
        assert!(check("   ", NotesForm::Summary, &[S]).unwrap_err().contains("empty"));
        assert!(check("No citations.", NotesForm::Detailed, &[S]).unwrap_err().contains("cite no source"));
        // a course without sources has nothing to cite
        assert!(check("No citations.", NotesForm::Detailed, &[]).is_ok());
        let e = check("[p](source:OTHER?page=1)", NotesForm::Detailed, &[S]).unwrap_err();
        assert!(e.contains("OTHER") && e.contains(S), "{e}");
        assert!(check(cited, NotesForm::Interactive, &[S]).unwrap_err().contains("self-check"));
        let interactive = format!("{cited}\n\n:::check\nWhy?\n:::answer\nBecause.\n:::");
        assert!(check(&interactive, NotesForm::Interactive, &[S]).is_ok());
        let long = format!("{cited} {}", "x".repeat(MAX_CHARS));
        assert!(check(&long, NotesForm::Detailed, &[S]).unwrap_err().contains("characters"));
    }
}
