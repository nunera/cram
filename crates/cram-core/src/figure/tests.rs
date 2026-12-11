use serde_json::json;

use super::*;

fn ev(src: &str, vars: &[&str], vals: &[f64]) -> f64 {
    Expr::parse(src, vars).unwrap_or_else(|e| panic!("{src}: {e}")).eval(vals)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn arithmetic_precedence_and_implicit_products() {
    let x = &["x"];
    assert!(close(ev("1 + 2*3", &[], &[]), 7.0));
    assert!(close(ev("2^3^2", &[], &[]), 512.0));
    assert!(close(ev("-x^2", x, &[3.0]), -9.0));
    assert!(close(ev("2x", x, &[3.0]), 6.0));
    assert!(close(ev("2x^2", x, &[3.0]), 18.0));
    assert!(close(ev("x(x+1)", x, &[3.0]), 12.0));
    assert!(close(ev("(x-1)(x+1)", x, &[3.0]), 8.0));
    assert!(close(ev("2 sin(pi/2)", &[], &[]), 2.0));
    assert!(close(ev("x^-1", x, &[4.0]), 0.25));
    assert!(close(ev("2**3", &[], &[]), 8.0));
    assert!(close(ev("−x · 2", x, &[1.5]), -3.0));
    assert!(close(ev("πx", x, &[1.0]), std::f64::consts::PI));
    assert!(close(ev(".5x", x, &[4.0]), 2.0));
    assert!(close(ev("e^x", x, &[0.0]), 1.0));
}

#[test]
fn functions_and_constants() {
    assert!(close(ev("ln(e)", &[], &[]), 1.0));
    assert!(close(ev("log(1000)", &[], &[]), 3.0));
    assert!(close(ev("sqrt(16) + abs(-2)", &[], &[]), 6.0));
    assert!(close(ev("min(3, 1, 2) + max(4, 5)", &[], &[]), 6.0));
    assert!(close(ev("sign(0) + sign(-3)", &[], &[]), -1.0));
    assert!(close(ev("floor(2.7) + ceil(2.1)", &[], &[]), 5.0));
    assert!(ev("sqrt(-1)", &[], &[]).is_nan());
    assert!(ev("1/x", &["x"], &[0.0]).is_infinite());
}

#[test]
fn errors_point_at_the_column_with_a_hint() {
    let e = Expr::parse("sinx", &["x"]).unwrap_err();
    assert_eq!(e.to_string(), "unknown name `sinx` at column 1; did you mean sin(x)?");
    let e = Expr::parse("2 + ax", &["x", "a"]).unwrap_err();
    assert_eq!(e.col, 5);
    assert_eq!(e.hint.as_deref(), Some("did you mean a*x?"));
    assert_eq!(Expr::parse("x2", &["x"]).unwrap_err().hint.as_deref(), Some("did you mean x^2?"));
    assert_eq!(Expr::parse("Sin(x)", &["x"]).unwrap_err().hint.as_deref(), Some("did you mean sin?"));
    assert_eq!(Expr::parse("y", &["x", "h"]).unwrap_err().hint.as_deref(), Some("this expression can use x, h"));
    assert_eq!(Expr::parse("sin x", &["x"]).unwrap_err().to_string(), "`sin` needs its argument in parentheses at column 1; write sin(…)");
    assert_eq!(Expr::parse("(x+1", &["x"]).unwrap_err().to_string(), "missing `)` for this `(` at column 1");
    assert_eq!(Expr::parse("x+1)", &["x"]).unwrap_err().col, 4);
    assert_eq!(Expr::parse("|x|", &["x"]).unwrap_err().hint.as_deref(), Some("write abs(…) for an absolute value"));
    assert_eq!(Expr::parse("x +", &["x"]).unwrap_err().msg, "the expression ends too soon");
    assert_eq!(Expr::parse("", &[]).unwrap_err().msg, "empty expression");
    assert_eq!(Expr::parse("sin(1, 2)", &[]).unwrap_err().msg, "`sin` takes 1 argument, not 2");
    assert_eq!(Expr::parse("arcsin(x)", &["x"]).unwrap_err().hint.as_deref(), Some("did you mean asin(…)?"));
}

const TANGENT: &str = r#"{"x": [-1, 3], "items": [
  {"type": "function", "fn": "x^2", "label": "$y = x^2$"},
  {"type": "tangent", "fn": "x^2", "at": 1, "label": "slope $2$"}
]}"#;

#[test]
fn good_specs_pass() {
    check(TANGENT).unwrap();
    check(
        r#"{"items": [
          {"type": "vector", "to": [3, 0], "label": "$\\vec a$"},
          {"type": "vector", "from": [3, 0], "to": [3, 4], "color": "a2"},
          {"type": "vector", "to": ["3c", "4c"], "color": "accent", "dashed": true},
          {"type": "angle", "at": [3, 0], "from": [0, 0], "to": [3, 4]},
          {"type": "polygon", "points": [[0,0],[3,0],[3,4]]},
          {"type": "circle", "center": [0, 0], "r": 5}
        ], "sliders": [{"name": "c", "min": 0, "max": 2, "value": 1}]}"#,
    )
    .unwrap();
    check(
        r#"{"x": [0, 3], "items": [
          {"type": "function", "fn": "x^2"},
          {"type": "area", "under": "x^2", "from": 0, "to": "b"},
          {"type": "secant", "fn": "x^2", "at": [1, "1 + h"]},
          {"type": "parametric", "x": "cos(t)", "y": "sin(t)", "t": [0, "2pi"]},
          {"type": "area", "between": ["x", "x^2"], "from": 0, "to": 1},
          {"type": "text", "at": [1, 2], "text": "$A$"},
          {"type": "line", "through": [[0, 0], [1, 1]]},
          {"type": "segment", "from": [0, 0], "to": [1, 0]},
          {"type": "point", "at": ["b", "b^2"]}
        ], "sliders": [{"name": "b", "min": 0.5, "max": 3, "value": 2}, {"name": "h", "min": 0.01, "max": 1, "value": 1}]}"#,
    )
    .unwrap();
    check(
        r#"{"kind": "numberline", "x": [-4, 6], "points": [{"at": 3, "open": true}],
           "intervals": [{"to": 3, "ends": "()", "label": "$x < 3$"}, {"from": -2, "to": 0, "ends": "[)"}]}"#,
    )
    .unwrap();
}

fn err(src: &str) -> String {
    check(src).unwrap_err()
}

#[test]
fn bad_specs_say_what_and_where() {
    assert_eq!(
        err(r#"{"items": [{"type": "function", "fn": "x"}, {"type": "point", "at": [0, 0]}, {"type": "function", "fn": "sinx"}]}"#),
        "item 3 `function`: `fn` = \"sinx\": unknown name `sinx` at column 1; did you mean sin(x)?"
    );
    assert!(err(r#"{"items": [{"type": "fucntion", "fn": "x"}]}"#).starts_with("item 1 `fucntion`: unknown type `fucntion`; types are function,"));
    assert_eq!(
        err(r#"{"items": [{"type": "function", "f": "x"}]}"#),
        "item 1 `function`: unknown field `f`; `function` takes fn, domain, open, closed, label, color, dashed"
    );
    assert!(err(r#"{"items": [{"type": "vector"}]}"#).contains("missing field `to`"));
    assert!(err(r#"{"items": [{"type": "point", "at": [0, 0], "color": "red"}]}"#).contains("unknown variant `red`"));
    assert!(err(r#"{"itms": []}"#).contains("unknown field `itms`"));
    assert!(err("{\"items\": [}").starts_with("not valid JSON: "));
    assert_eq!(err(r#"{"items": []}"#), "a figure needs at least one item in `items`");
    assert_eq!(err(r#"{"x": [3, 1], "items": [{"type": "function", "fn": "x"}]}"#), "`x` must be [min, max] with min < max, not [3, 1]");
    assert_eq!(
        err(r#"{"x": [-5, -1], "items": [{"type": "function", "fn": "ln(x)"}]}"#),
        "item 1 `function`: `fn` = \"ln(x)\" is undefined everywhere on [-5, -1], so it draws nothing"
    );
    assert_eq!(
        err(r#"{"items": [{"type": "point", "at": ["k", 0]}]}"#),
        "item 1 `point`: `at[0]` = \"k\": unknown name `k` at column 1; this expression is a number: it can use pi, e and functions, but no variables"
    );
    assert_eq!(
        err("{\"items\": [{\"type\": \"point\", \"at\": [1, 2], \"label\": \"$\\frac12$\"}]}"),
        "item 1 `point`: `label` has a control character where a KaTeX command was meant (a single backslash before `f`): inside the JSON write the backslash twice, like \"$\\\\f…$\""
    );
    assert_eq!(
        err(r#"{"items": [{"type": "area", "from": 0, "to": 1}]}"#),
        "item 1 `area`: give exactly one of `under` (a function) or `between` ([top, bottom])"
    );
    assert_eq!(err(r#"{"items": [{"type": "circle", "center": [0, 0], "r": -1}]}"#), "item 1 `circle`: `r` must be positive, not -1");
    assert_eq!(
        err(r#"{"items": [{"type": "tangent", "fn": "sqrt(x)", "at": -1}]}"#),
        "item 1 `tangent`: `fn` = \"sqrt(x)\" has no tangent at x = -1: it is undefined there"
    );
    assert!(err(r#"{"items": [{"type": "point", "at": [0, 0]}], "sliders": [{"name": "sin", "min": 0, "max": 1}]}"#).contains("`sin` is taken"));
    assert!(err(r#"{"items": [{"type": "point", "at": [0, 0]}], "sliders": [{"name": "h", "min": 0, "max": 1, "value": 2}]}"#).contains("outside [0, 1]"));
    assert_eq!(
        err(r#"{"kind": "numberline", "items": [{"type": "point", "at": [0, 0]}]}"#),
        "a number line draws `points` and `intervals`, not `items`"
    );
    assert!(err(r#"{"kind": "numberline", "intervals": [{"from": 3, "to": 1}]}"#).contains("`from` 3 is past `to` 1"));
    assert!(err(r#"{"kind": "numberline", "intervals": [{"from": 0, "ends": "[["}]}"#).contains("unknown variant `[[`"));
}

#[test]
fn finds_figures_in_markdown_and_tool_arguments() {
    let md = format!("Look:\n\n```figure\n{TANGENT}\n```\n\nand code:\n\n```text\n```figure\n```\n");
    assert_eq!(blocks(&md).len(), 1);
    check_markdown(&md).unwrap();
    assert_eq!(
        check_markdown("```figure\n{\"items\": []}\n```\n\n~~~~figure\n{}\n~~~~").unwrap_err(),
        "figure 1: a figure needs at least one item in `items`"
    );
    assert_eq!(check_markdown("```figure\n{\"items\": []}").unwrap_err(), "figure 1: the ```figure block is never closed with ```");
    let args = json!({
        "title": "Tangents",
        "picture": format!("```figure\n{TANGENT}\n```"),
        "workedExample": [
            { "step": "ok", "why": "fine" },
            { "step": "```figure\n{\"items\": [{\"type\": \"function\", \"fn\": \"2xx\"}]}\n```", "why": "" }
        ]
    });
    assert_eq!(
        check_args(&args).unwrap_err(),
        "`workedExample[1].step`, figure 1: item 1 `function`: `fn` = \"2xx\": unknown name `xx` at column 2; did you mean x*x?"
    );
    check_args(&json!({ "prompt": "No figure here, just the word figure." })).unwrap();
}

#[test]
fn piecewise_ends_holes_and_asymptotes() {
    check(
        r#"{"x": [-6, 8], "y": [-8, 8], "items": [
          {"type": "function", "fn": "-(x+3)", "domain": [-6, 3], "open": [3]},
          {"type": "function", "fn": "x-3", "domain": [3, 8], "closed": [3]},
          {"type": "function", "fn": "(x^2-4)/(x-2)", "open": [2], "closed": ["1 + 1"]},
          {"type": "point", "at": [3, -6], "open": true},
          {"type": "vline", "x": 2, "dashed": true, "label": "$x = 2$"},
          {"type": "hline", "y": "0.5", "dashed": true}
        ]}"#,
    )
    .unwrap();
    assert_eq!(
        err(r#"{"items": [{"type": "function", "fn": "x", "domain": [0, 1], "open": [2]}]}"#),
        "item 1 `function`: `open[0]` x = 2 is outside the domain [0, 1]"
    );
    assert_eq!(
        err(r#"{"items": [{"type": "function", "fn": "1/x", "closed": [0]}]}"#),
        "item 1 `function`: `closed[0]` x = 0: `fn` = \"1/x\" has no value there, and no limit to put a dot at"
    );
    assert_eq!(
        err(r#"{"items": [{"type": "function", "fn": "1/x", "domain": [0, 2], "open": [0]}]}"#),
        "item 1 `function`: `open[0]` x = 0: `fn` = \"1/x\" has no value there, and no limit to put a dot at"
    );
    assert_eq!(err(r#"{"items": [{"type": "vline", "y": 2}]}"#), "item 1 `vline`: unknown field `y`; `vline` takes x, label, color, dashed");
    assert!(err(r#"{"items": [{"type": "point", "at": [0, 0], "open": 1}]}"#).contains("invalid type"));
}

#[test]
fn a_choice_holds_no_figure() {
    let good = format!("```figure\n{TANGENT}\n```");
    let args = json!({ "questions": [
        { "prompt": format!("Read the slope off the tangent:\n\n{good}"), "choices": ["$2$", "$1$", "$0$"] },
        { "prompt": "Which is the graph of $x^2$?", "choices": ["the first", good, "neither"] }
    ]});
    assert_eq!(
        check_args(&args).unwrap_err(),
        "`questions[1].choices[1]`: a choice can't hold a figure; draw it once in the prompt and let the choices refer \
         to it (\"the curve labelled $g$\", \"on $(-1, 1)$\")"
    );
    // the chat's ask_learner sends `choices` at the top
    assert!(check_args(&json!({ "prompt": "p", "choices": [good] })).unwrap_err().starts_with("`choices[0]`: a choice"));
    // a choice that only says "figure" is fine
    check_args(&json!({ "prompt": "p", "choices": ["the figure on the left", "neither"] })).unwrap();
}
