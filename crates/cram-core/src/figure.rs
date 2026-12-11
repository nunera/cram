//! Figures: the ```figure blocks of JSON agents write anywhere they write Markdown (the spec is `contract::Figure`).
//! The server checks every block an agent sends through a host tool so a bad one comes back to the agent as a precise
//! error it can fix ("figure 1: item 3 `function`: `fn` = \"sinx\": unknown name `sinx` at column 1; did you mean
//! sin(x)?"). The expression grammar here is the one the UI draws with (web/src/lib/components/figure/expr.ts); keep
//! the two in step.

use std::fmt;

use contract::{Figure, FigureExpr, FigureItem, FigureKind, FigurePoint, FigureShape, FigureSlider};
use serde_json::Value;

/// Functions of one argument, then `min`/`max` (one or more).
pub const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "exp", "ln", "log", "sqrt", "abs", "floor",
    "ceil", "sign", "min", "max",
];
pub const CONSTANTS: &[&str] = &["pi", "e"];

/// Most items a figure may have, sliders, points of a polygon and characters in an expression: enough for any
/// figure a lesson needs, small enough that drawing stays cheap.
const MAX_ITEMS: usize = 60;
const MAX_SLIDERS: usize = 6;
const MAX_POINTS: usize = 200;
const MAX_EXPR: usize = 300;

// ───────────────────────────── expressions ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Var(usize),
    Neg(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    Call(&'static str, Vec<Node>),
}

/// A parsed expression over a fixed list of variable names.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    node: Node,
}

/// Where and why an expression does not parse. `col` is 1-based, in characters.
#[derive(Debug, Clone, PartialEq)]
pub struct ExprError {
    pub col: usize,
    pub msg: String,
    pub hint: Option<String>,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at column {}", self.msg, self.col)?;
        if let Some(h) = &self.hint {
            write!(f, "; {h}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    Open,
    Close,
    Comma,
    End,
}

fn tokens(src: &str) -> Result<Vec<(Tok, usize)>, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let col = i + 1;
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let n = text
                .parse::<f64>()
                .map_err(|_| ExprError { col, msg: format!("bad number `{text}`"), hint: None })?;
            out.push((Tok::Num(n), col));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push((Tok::Ident(chars[start..i].iter().collect()), col));
        } else if c == 'π' {
            out.push((Tok::Ident("pi".to_owned()), col));
            i += 1;
        } else {
            let tok = match c {
                '*' if chars.get(i + 1) == Some(&'*') => {
                    i += 1;
                    Tok::Op('^')
                }
                '+' | '-' | '*' | '/' | '^' => Tok::Op(c),
                '−' => Tok::Op('-'),
                '·' | '×' => Tok::Op('*'),
                '(' => Tok::Open,
                ')' => Tok::Close,
                ',' => Tok::Comma,
                _ => {
                    let hint = match c {
                        '|' => Some("write abs(…) for an absolute value".to_owned()),
                        '[' | ']' | '{' | '}' => Some("use ( and ) for grouping".to_owned()),
                        '=' | '<' | '>' => Some("give just the expression, without `y =`".to_owned()),
                        _ => None,
                    };
                    return Err(ExprError { col, msg: format!("unexpected `{c}`"), hint });
                }
            };
            out.push((tok, col));
            i += 1;
        }
    }
    out.push((Tok::End, chars.len() + 1));
    Ok(out)
}

fn arity(name: &str) -> Option<usize> {
    match name {
        "min" | "max" => None,
        _ => Some(1),
    }
}

/// How an unknown name was probably meant: `sinx` → `sin(x)`, `ax` → `a*x`, `x2` → `x^2`, `Sin` → `sin`.
fn suggest(name: &str, vars: &[&str]) -> Option<String> {
    let known = |s: &str| FUNCTIONS.contains(&s) || CONSTANTS.contains(&s) || vars.contains(&s);
    let lower = name.to_ascii_lowercase();
    if lower != name && known(&lower) {
        return Some(format!("did you mean {lower}?"));
    }
    let alias = match lower.as_str() {
        "arcsin" => Some("asin"),
        "arccos" => Some("acos"),
        "arctan" => Some("atan"),
        "log10" => Some("log"),
        "loge" => Some("ln"),
        "root" | "sqr" => Some("sqrt"),
        "abs_" => Some("abs"),
        _ => None,
    };
    if let Some(a) = alias {
        return Some(format!("did you mean {a}(…)?"));
    }
    match lower.as_str() {
        "sec" => return Some("write 1/cos(…)".to_owned()),
        "csc" => return Some("write 1/sin(…)".to_owned()),
        "cot" => return Some("write 1/tan(…)".to_owned()),
        "inf" | "infinity" => return Some("give a number; a window or interval end can be left out instead".to_owned()),
        _ => {}
    }
    // split into known names and digit runs, fewest parts first
    let chars: Vec<char> = name.chars().collect();
    let n = chars.len();
    let mut best: Vec<Option<Vec<String>>> = vec![None; n + 1];
    best[0] = Some(Vec::new());
    for i in 0..n {
        let Some(prev) = best[i].clone() else { continue };
        for j in i + 1..=n {
            let part: String = chars[i..j].iter().collect();
            if !(known(&part) || part.chars().all(|c| c.is_ascii_digit())) {
                continue;
            }
            let mut next = prev.clone();
            next.push(part);
            if best[j].as_ref().is_none_or(|b| b.len() > next.len()) {
                best[j] = Some(next);
            }
        }
    }
    let parts = best[n].take()?;
    if parts.len() < 2 {
        return None;
    }
    Some(format!("did you mean {}?", join_parts(&parts)))
}

fn join_parts(parts: &[String]) -> String {
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if let [name, power] = parts
        && !digits(name)
        && digits(power)
        && !FUNCTIONS.contains(&name.as_str())
    {
        return format!("{name}^{power}");
    }
    let mut out = String::new();
    for (k, p) in parts.iter().enumerate() {
        if FUNCTIONS.contains(&p.as_str()) && k + 1 < parts.len() {
            out.push_str(p);
            out.push('(');
            out.push_str(&join_parts(&parts[k + 1..]));
            out.push(')');
            return out;
        }
        if k > 0 && !(digits(&parts[k - 1]) && !digits(p)) {
            out.push('*');
        }
        out.push_str(p);
    }
    out
}

struct Parser<'a> {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    vars: &'a [&'a str],
}

impl Parser<'_> {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }
    fn col(&self) -> usize {
        self.toks[self.pos].1
    }
    fn bump(&mut self) -> (Tok, usize) {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn err<T>(&self, col: usize, msg: impl Into<String>, hint: Option<String>) -> Result<T, ExprError> {
        Err(ExprError { col, msg: msg.into(), hint })
    }

    fn sum(&mut self) -> Result<Node, ExprError> {
        let mut left = self.term()?;
        loop {
            let op = match self.peek() {
                Tok::Op('+') => Op::Add,
                Tok::Op('-') => Op::Sub,
                _ => return Ok(left),
            };
            self.bump();
            let right = self.term()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn term(&mut self) -> Result<Node, ExprError> {
        let mut left = self.unary()?;
        loop {
            let (op, right) = match self.peek() {
                Tok::Op('*') => {
                    self.bump();
                    (Op::Mul, self.unary()?)
                }
                Tok::Op('/') => {
                    self.bump();
                    (Op::Div, self.unary()?)
                }
                // implicit product: 2x, x(x+1), (x-1)(x+1), 2 sin(x)
                Tok::Num(_) | Tok::Ident(_) | Tok::Open => (Op::Mul, self.power()?),
                _ => return Ok(left),
            };
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Result<Node, ExprError> {
        match self.peek() {
            Tok::Op('-') => {
                self.bump();
                Ok(Node::Neg(Box::new(self.unary()?)))
            }
            Tok::Op('+') => {
                self.bump();
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Node, ExprError> {
        let base = self.primary()?;
        if self.peek() == &Tok::Op('^') {
            self.bump();
            let exp = self.unary()?;
            return Ok(Node::Bin(Op::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<Node, ExprError> {
        let (tok, col) = self.bump();
        match tok {
            Tok::Num(n) => Ok(Node::Num(n)),
            Tok::Open => {
                let inner = self.sum()?;
                if self.peek() != &Tok::Close {
                    return self.err(col, "missing `)` for this `(`", None);
                }
                self.bump();
                Ok(inner)
            }
            Tok::Ident(name) => self.name(&name, col),
            Tok::End => self.err(col, "the expression ends too soon", None),
            Tok::Close => self.err(col, "unexpected `)`", None),
            Tok::Comma => self.err(col, "unexpected `,`", None),
            Tok::Op(c) => self.err(col, format!("unexpected `{c}`"), None),
        }
    }

    fn name(&mut self, name: &str, col: usize) -> Result<Node, ExprError> {
        if let Some(f) = FUNCTIONS.iter().find(|f| **f == name) {
            if self.peek() != &Tok::Open {
                return self.err(col, format!("`{f}` needs its argument in parentheses"), Some(format!("write {f}(…)")));
            }
            let open = self.col();
            self.bump();
            let mut args = vec![self.sum()?];
            while self.peek() == &Tok::Comma {
                self.bump();
                args.push(self.sum()?);
            }
            if self.peek() != &Tok::Close {
                return self.err(open, format!("missing `)` for `{f}(`"), None);
            }
            self.bump();
            if let Some(n) = arity(f)
                && args.len() != n
            {
                return self.err(col, format!("`{f}` takes 1 argument, not {}", args.len()), None);
            }
            return Ok(Node::Call(f, args));
        }
        match name {
            "pi" => return Ok(Node::Num(std::f64::consts::PI)),
            "e" => return Ok(Node::Num(std::f64::consts::E)),
            _ => {}
        }
        if let Some(i) = self.vars.iter().position(|v| *v == name) {
            return Ok(Node::Var(i));
        }
        let hint = suggest(name, self.vars).or_else(|| {
            Some(if self.vars.is_empty() {
                "this expression is a number: it can use pi, e and functions, but no variables".to_owned()
            } else {
                format!("this expression can use {}", self.vars.join(", "))
            })
        });
        self.err(col, format!("unknown name `{name}`"), hint)
    }
}

impl Expr {
    /// Parses `src` over the variables `vars` (their order is the order `eval` takes values in).
    pub fn parse(src: &str, vars: &[&str]) -> Result<Expr, ExprError> {
        if src.chars().count() > MAX_EXPR {
            return Err(ExprError { col: 1, msg: format!("longer than {MAX_EXPR} characters"), hint: None });
        }
        let toks = tokens(src)?;
        if toks.len() == 1 {
            return Err(ExprError { col: 1, msg: "empty expression".to_owned(), hint: None });
        }
        let mut p = Parser { toks, pos: 0, vars };
        let node = p.sum()?;
        match p.peek() {
            Tok::End => Ok(Expr { node }),
            Tok::Close => p.err(p.col(), "unexpected `)` with no `(` before it", None),
            _ => p.err(p.col(), "unexpected text after the expression", None),
        }
    }

    pub fn eval(&self, vals: &[f64]) -> f64 {
        eval(&self.node, vals)
    }
}

fn eval(n: &Node, vals: &[f64]) -> f64 {
    match n {
        Node::Num(x) => *x,
        Node::Var(i) => vals.get(*i).copied().unwrap_or(f64::NAN),
        Node::Neg(a) => -eval(a, vals),
        Node::Bin(op, a, b) => {
            let (a, b) = (eval(a, vals), eval(b, vals));
            match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div => a / b,
                Op::Pow => a.powf(b),
            }
        }
        Node::Call(f, args) => {
            let x = args.first().map_or(f64::NAN, |a| eval(a, vals));
            match *f {
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                "atan" => x.atan(),
                "sinh" => x.sinh(),
                "cosh" => x.cosh(),
                "tanh" => x.tanh(),
                "exp" => x.exp(),
                "ln" => x.ln(),
                "log" => x.log10(),
                "sqrt" => x.sqrt(),
                "abs" => x.abs(),
                "floor" => x.floor(),
                "ceil" => x.ceil(),
                // like JavaScript's Math.sign: 0 stays 0
                "sign" => {
                    if x > 0.0 {
                        1.0
                    } else if x < 0.0 {
                        -1.0
                    } else {
                        x
                    }
                }
                "min" => args.iter().map(|a| eval(a, vals)).fold(f64::INFINITY, f64::min),
                "max" => args.iter().map(|a| eval(a, vals)).fold(f64::NEG_INFINITY, f64::max),
                _ => f64::NAN,
            }
        }
    }
}

// ───────────────────────────── figure specs ─────────────────────────────

const TYPES: &[(&str, &[&str])] = &[
    ("function", &["fn", "domain", "open", "closed"]),
    ("parametric", &["x", "y", "t"]),
    ("point", &["at", "open"]),
    ("vline", &["x"]),
    ("hline", &["y"]),
    ("vector", &["to", "from"]),
    ("segment", &["from", "to"]),
    ("line", &["through"]),
    ("polygon", &["points"]),
    ("circle", &["center", "r"]),
    ("area", &["under", "between", "from", "to"]),
    ("tangent", &["fn", "at"]),
    ("secant", &["fn", "at"]),
    ("text", &["at", "text"]),
    ("angle", &["at", "from", "to"]),
];
const COMMON: &[&str] = &["type", "label", "color", "dashed"];

/// What an expression may use, and the values it is checked at.
struct Scope<'a> {
    names: Vec<&'a str>,
    vals: Vec<f64>,
}

impl<'a> Scope<'a> {
    fn new(sliders: &'a [FigureSlider]) -> Self {
        Scope {
            names: sliders.iter().map(|s| s.name.as_str()).collect(),
            vals: sliders.iter().map(|s| s.value.unwrap_or(s.min)).collect(),
        }
    }
    fn with(&self, var: &'a str) -> Scope<'a> {
        let mut names = vec![var];
        names.extend(&self.names);
        let mut vals = vec![0.0];
        vals.extend(&self.vals);
        Scope { names, vals }
    }

    fn parse(&self, field: &str, src: &str) -> Result<Expr, String> {
        Expr::parse(src, &self.names).map_err(|e| format!("`{field}` = \"{src}\": {e}"))
    }

    /// A coordinate: a number, or an expression of the sliders that comes out finite.
    fn num(&self, field: &str, e: &FigureExpr) -> Result<f64, String> {
        let v = match e {
            FigureExpr::Num(n) => *n,
            FigureExpr::Text(s) => self.parse(field, s)?.eval(&self.vals),
        };
        if !v.is_finite() {
            let shown = match e {
                FigureExpr::Num(n) => n.to_string(),
                FigureExpr::Text(s) => format!("\"{s}\""),
            };
            return Err(format!("`{field}` = {shown} is not a finite number"));
        }
        Ok(v)
    }

    fn point(&self, field: &str, p: &FigurePoint) -> Result<(f64, f64), String> {
        Ok((self.num(&format!("{field}[0]"), &p[0])?, self.num(&format!("{field}[1]"), &p[1])?))
    }

    fn at(&self, var: f64) -> Vec<f64> {
        let mut v = self.vals.clone();
        v[0] = var;
        v
    }
}

fn range(scope: &Scope, field: &str, p: &FigurePoint) -> Result<(f64, f64), String> {
    let (a, b) = scope.point(field, p)?;
    if a >= b {
        return Err(format!("`{field}` must be [min, max] with min < max, not [{a}, {b}]"));
    }
    Ok((a, b))
}

/// A curve must draw something: finite somewhere across the window.
fn drawable(scope: &Scope, field: &str, src: &str, e: &Expr, (a, b): (f64, f64)) -> Result<(), String> {
    let finite = (0..=200).any(|i| e.eval(&scope.at(a + (b - a) * f64::from(i) / 200.0)).is_finite());
    if finite {
        Ok(())
    } else {
        Err(format!("`{field}` = \"{src}\" is undefined everywhere on [{a}, {b}], so it draws nothing"))
    }
}

/// Where a dot at `x` sits on a curve: its value there, or, where it is undefined (a hole like (x^2-4)/(x-2) at 2, a
/// domain end), its limit from inside `lo..=hi`. `None` at a pole or a jump: no one place for the dot.
fn dot_y(f: impl Fn(f64) -> f64, x: f64, (lo, hi): (f64, f64)) -> Option<f64> {
    let y = f(x);
    if y.is_finite() {
        return Some(y);
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(1.0);
    let h = 1e-6 * x.abs().max(1.0);
    // a one-sided limit: two steps in, settled on one value
    let side = |d: f64| {
        if !(lo..=hi).contains(&(x + 2.0 * d)) {
            return None;
        }
        let (a, b) = (f(x + d), f(x + 2.0 * d));
        (a.is_finite() && b.is_finite() && near(a, b)).then_some(a)
    };
    match (side(-h), side(h)) {
        (Some(l), Some(r)) => near(l, r).then_some((l + r) / 2.0),
        (l, r) => l.or(r),
    }
}

fn check_item(it: &FigureItem, base: &Scope, window: (f64, f64)) -> Result<(), String> {
    let xs = base.with("x");
    let curve = |field: &str, src: &str, over: (f64, f64)| -> Result<Expr, String> {
        let e = xs.parse(field, src)?;
        drawable(&xs, field, src, &e, over)?;
        Ok(e)
    };
    match &it.shape {
        FigureShape::Function { f, domain, open, closed } => {
            let over = match domain {
                Some(d) => range(base, "domain", d)?,
                None => window,
            };
            let e = curve("fn", f, over)?;
            // a dot may sit off the window, but not off the curve's own domain
            let bounds = if domain.is_some() { over } else { (f64::NEG_INFINITY, f64::INFINITY) };
            for (name, list) in [("open", open), ("closed", closed)] {
                for (i, at) in list.iter().flatten().enumerate() {
                    let field = format!("{name}[{i}]");
                    let x = base.num(&field, at)?;
                    if !(bounds.0..=bounds.1).contains(&x) {
                        return Err(format!("`{field}` x = {x} is outside the domain [{}, {}]", over.0, over.1));
                    }
                    if dot_y(|v| e.eval(&xs.at(v)), x, bounds).is_none() {
                        return Err(format!("`{field}` x = {x}: `fn` = \"{f}\" has no value there, and no limit to put a dot at"));
                    }
                }
            }
        }
        FigureShape::Parametric { x, y, t } => {
            let ts = base.with("t");
            let over = range(base, "t", t)?;
            for (field, src) in [("x", x), ("y", y)] {
                let e = ts.parse(field, src)?;
                drawable(&ts, field, src, &e, over)?;
            }
        }
        FigureShape::Point { at, .. } | FigureShape::Text { at, .. } => {
            base.point("at", at)?;
        }
        FigureShape::Vline { x } => {
            base.num("x", x)?;
        }
        FigureShape::Hline { y } => {
            base.num("y", y)?;
        }
        FigureShape::Vector { to, from } => {
            base.point("to", to)?;
            if let Some(from) = from {
                base.point("from", from)?;
            }
        }
        FigureShape::Segment { from, to } => {
            base.point("from", from)?;
            base.point("to", to)?;
        }
        FigureShape::Line { through } => {
            let a = base.point("through[0]", &through[0])?;
            let b = base.point("through[1]", &through[1])?;
            if a == b {
                return Err("`through` needs two different points".to_owned());
            }
        }
        FigureShape::Polygon { points } => {
            if points.len() < 3 || points.len() > MAX_POINTS {
                return Err(format!("`points` needs 3 to {MAX_POINTS} points, not {}", points.len()));
            }
            for (i, p) in points.iter().enumerate() {
                base.point(&format!("points[{i}]"), p)?;
            }
        }
        FigureShape::Circle { center, r } => {
            base.point("center", center)?;
            let r = base.num("r", r)?;
            if r <= 0.0 {
                return Err(format!("`r` must be positive, not {r}"));
            }
        }
        FigureShape::Area { under, between, from, to } => {
            let a = base.num("from", from)?;
            let b = base.num("to", to)?;
            let over = (a.min(b), a.max(b));
            match (under, between) {
                (Some(f), None) => {
                    curve("under", f, over)?;
                }
                (None, Some([top, bottom])) => {
                    curve("between[0]", top, over)?;
                    curve("between[1]", bottom, over)?;
                }
                _ => return Err("give exactly one of `under` (a function) or `between` ([top, bottom])".to_owned()),
            }
        }
        FigureShape::Tangent { f, at } => {
            let e = xs.parse("fn", f)?;
            let a = base.num("at", at)?;
            let h = 1e-4 * a.abs().max(1.0);
            let (y, l, r) = (e.eval(&xs.at(a)), e.eval(&xs.at(a - h)), e.eval(&xs.at(a + h)));
            if !(y.is_finite() && l.is_finite() && r.is_finite()) {
                return Err(format!("`fn` = \"{f}\" has no tangent at x = {a}: it is undefined there"));
            }
        }
        FigureShape::Secant { f, at } => {
            let e = xs.parse("fn", f)?;
            let (a, b) = base.point("at", at)?;
            for x in [a, b] {
                if !e.eval(&xs.at(x)).is_finite() {
                    return Err(format!("`fn` = \"{f}\" is undefined at x = {x}"));
                }
            }
        }
        FigureShape::Angle { at, from, to } => {
            let v = base.point("at", at)?;
            for (field, p) in [("from", from), ("to", to)] {
                if base.point(field, p)? == v {
                    return Err(format!("`{field}` must differ from the vertex `at`"));
                }
            }
        }
    }
    Ok(())
}

/// One item from JSON: its type and fields checked by name first, so a typo reads as a typo.
fn parse_item(v: Value) -> Result<FigureItem, String> {
    let Value::Object(obj) = &v else {
        return Err("an item is an object like {\"type\": \"function\", \"fn\": \"x^2\"}".to_owned());
    };
    let Some(ty) = obj.get("type").and_then(Value::as_str) else {
        let types: Vec<&str> = TYPES.iter().map(|(t, _)| *t).collect();
        return Err(format!("every item needs a `type`: one of {}", types.join(", ")));
    };
    let Some((_, fields)) = TYPES.iter().find(|(t, _)| *t == ty) else {
        let types: Vec<&str> = TYPES.iter().map(|(t, _)| *t).collect();
        return Err(format!("unknown type `{ty}`; types are {}", types.join(", ")));
    };
    for k in obj.keys() {
        if !fields.contains(&k.as_str()) && !COMMON.contains(&k.as_str()) {
            return Err(format!(
                "unknown field `{k}`; `{ty}` takes {}, label, color, dashed",
                fields.join(", ")
            ));
        }
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn check_sliders(sliders: &[FigureSlider]) -> Result<(), String> {
    if sliders.len() > MAX_SLIDERS {
        return Err(format!("at most {MAX_SLIDERS} sliders"));
    }
    for (i, s) in sliders.iter().enumerate() {
        let at = format!("slider {} `{}`", i + 1, s.name);
        if !ident(&s.name) {
            return Err(format!("{at}: a name is letters, digits and _ starting with a letter (like h, c, a1)"));
        }
        if FUNCTIONS.contains(&s.name.as_str()) || CONSTANTS.contains(&s.name.as_str()) || ["x", "t"].contains(&s.name.as_str())
        {
            return Err(format!("{at}: `{}` is taken (functions, pi, e, x and t); pick another name", s.name));
        }
        if sliders[..i].iter().any(|o| o.name == s.name) {
            return Err(format!("{at}: two sliders are called `{}`", s.name));
        }
        if !(s.min.is_finite() && s.max.is_finite() && s.min < s.max) {
            return Err(format!("{at}: needs min < max, not {} and {}", s.min, s.max));
        }
        if let Some(step) = s.step
            && !(step > 0.0 && step.is_finite())
        {
            return Err(format!("{at}: `step` must be positive"));
        }
        if let Some(v) = s.value
            && !(s.min..=s.max).contains(&v)
        {
            return Err(format!("{at}: `value` {v} is outside [{}, {}]", s.min, s.max));
        }
    }
    Ok(())
}

/// Checks one figure's JSON source and returns the spec. Errors name the item and the field.
pub fn check(src: &str) -> Result<Figure, String> {
    let v: Value = serde_json::from_str(src).map_err(|e| format!("not valid JSON: {e}"))?;
    let Value::Object(mut obj) = v else {
        return Err("a figure is one JSON object, like {\"items\": [{\"type\": \"function\", \"fn\": \"x^2\"}]}".to_owned());
    };
    let items = obj.remove("items");
    let mut fig: Figure = serde_json::from_value(Value::Object(obj)).map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    match items {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_ITEMS {
                return Err(format!("at most {MAX_ITEMS} items"));
            }
            for (i, it) in items.into_iter().enumerate() {
                let ty = it.get("type").and_then(Value::as_str).map(|t| format!(" `{t}`")).unwrap_or_default();
                list.push(parse_item(it).map_err(|e| format!("item {}{ty}: {e}", i + 1))?);
            }
        }
        Some(_) => return Err("`items` must be a list".to_owned()),
    }
    let sliders = fig.sliders.clone().unwrap_or_default();
    check_sliders(&sliders)?;
    let scope = Scope::new(&sliders);
    let x = fig.x.as_ref().map(|r| range(&scope, "x", r)).transpose()?;
    if let Some(r) = &fig.y {
        range(&scope, "y", r)?;
    }
    if let Some(a) = fig.aspect
        && !(0.2..=5.0).contains(&a)
    {
        return Err(format!("`aspect` (width over height) must be between 0.2 and 5, not {a}"));
    }
    let points = fig.points.as_deref().unwrap_or_default();
    let intervals = fig.intervals.as_deref().unwrap_or_default();
    match fig.kind.unwrap_or_default() {
        FigureKind::Numberline => {
            if !list.is_empty() {
                return Err("a number line draws `points` and `intervals`, not `items`".to_owned());
            }
            if points.is_empty() && intervals.is_empty() {
                return Err("a number line needs `points` or `intervals`".to_owned());
            }
            for (i, p) in points.iter().enumerate() {
                scope.num("at", &p.at).map_err(|e| format!("point {}: {e}", i + 1))?;
            }
            for (i, iv) in intervals.iter().enumerate() {
                let end = |field: &str, e: &Option<FigureExpr>| e.as_ref().map(|e| scope.num(field, e)).transpose();
                let ends = end("from", &iv.from).and_then(|a| Ok((a, end("to", &iv.to)?)));
                match ends.map_err(|e| format!("interval {}: {e}", i + 1))? {
                    (Some(a), Some(b)) if a > b => {
                        return Err(format!("interval {}: `from` {a} is past `to` {b}", i + 1));
                    }
                    _ => {}
                }
            }
        }
        FigureKind::Plot => {
            if !points.is_empty() || !intervals.is_empty() {
                return Err("`points` and `intervals` belong to a number line (\"kind\": \"numberline\"); a plot draws `items`".to_owned());
            }
            if list.is_empty() {
                return Err("a figure needs at least one item in `items`".to_owned());
            }
            let window = x.unwrap_or((-10.0, 10.0));
            for (i, it) in list.iter().enumerate() {
                check_item(it, &scope, window).map_err(|e| format!("item {} `{}`: {e}", i + 1, type_name(&it.shape)))?;
            }
        }
    }
    fig.items = Some(list);
    check_texts(&fig)?;
    Ok(fig)
}

/// A single backslash before b, f, n, r or t in the JSON is a control character, not KaTeX (`"$\frac12$"` is a form
/// feed and "rac12"): say so, rather than drawing a broken label.
fn check_texts(fig: &Figure) -> Result<(), String> {
    let mut texts: Vec<(String, &str)> = Vec::new();
    for (field, t) in [("title", &fig.title), ("caption", &fig.caption)] {
        texts.extend(t.as_deref().map(|t| (format!("`{field}`"), t)));
    }
    for (i, it) in fig.items.iter().flatten().enumerate() {
        let at = format!("item {} `{}`", i + 1, type_name(&it.shape));
        texts.extend(it.label.as_deref().map(|t| (format!("{at}: `label`"), t)));
        if let FigureShape::Text { text, .. } = &it.shape {
            texts.push((format!("{at}: `text`"), text));
        }
    }
    for (i, p) in fig.points.iter().flatten().enumerate() {
        texts.extend(p.label.as_deref().map(|t| (format!("point {}: `label`", i + 1), t)));
    }
    for (i, p) in fig.intervals.iter().flatten().enumerate() {
        texts.extend(p.label.as_deref().map(|t| (format!("interval {}: `label`", i + 1), t)));
    }
    for (i, s) in fig.sliders.iter().flatten().enumerate() {
        texts.extend(s.label.as_deref().map(|t| (format!("slider {}: `label`", i + 1), t)));
    }
    for (at, t) in texts {
        if let Some(c) = t.chars().find(|c| matches!(c, '\u{8}' | '\u{c}' | '\n' | '\r' | '\t')) {
            let letter = match c {
                '\u{8}' => 'b',
                '\u{c}' => 'f',
                '\n' => 'n',
                '\r' => 'r',
                _ => 't',
            };
            return Err(format!(
                "{at} has a control character where a KaTeX command was meant (a single backslash before `{letter}`): inside the JSON write the backslash twice, like \"$\\\\{letter}…$\""
            ));
        }
    }
    Ok(())
}

fn type_name(s: &FigureShape) -> &'static str {
    match s {
        FigureShape::Function { .. } => "function",
        FigureShape::Parametric { .. } => "parametric",
        FigureShape::Point { .. } => "point",
        FigureShape::Vline { .. } => "vline",
        FigureShape::Hline { .. } => "hline",
        FigureShape::Vector { .. } => "vector",
        FigureShape::Segment { .. } => "segment",
        FigureShape::Line { .. } => "line",
        FigureShape::Polygon { .. } => "polygon",
        FigureShape::Circle { .. } => "circle",
        FigureShape::Area { .. } => "area",
        FigureShape::Tangent { .. } => "tangent",
        FigureShape::Secant { .. } => "secant",
        FigureShape::Text { .. } => "text",
        FigureShape::Angle { .. } => "angle",
    }
}

// ───────────────────────────── in markdown ─────────────────────────────

/// An opening or closing fence: its character, its length, and the info string after it.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then(|| (c, n, t[n..].trim()))
}

/// The ```figure blocks in some markdown, in order: each one's source, or `None` when it is never closed.
pub fn blocks(md: &str) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut lines = md.lines();
    while let Some(line) = lines.next() {
        let Some((c, n, info)) = fence(line) else { continue };
        let is_figure = info == "figure";
        let mut body = Vec::new();
        let mut closed = false;
        for l in lines.by_ref() {
            if let Some((c2, n2, rest)) = fence(l)
                && c2 == c
                && n2 >= n
                && rest.is_empty()
            {
                closed = true;
                break;
            }
            body.push(l);
        }
        if is_figure {
            out.push(closed.then(|| body.join("\n")));
        }
    }
    out
}

/// Checks every ```figure block in some markdown.
pub fn check_markdown(md: &str) -> Result<(), String> {
    for (i, b) in blocks(md).into_iter().enumerate() {
        let n = i + 1;
        match b {
            None => return Err(format!("figure {n}: the ```figure block is never closed with ```")),
            Some(src) => {
                check(&src).map_err(|e| format!("figure {n}: {e}"))?;
            }
        }
    }
    Ok(())
}

/// Checks every ```figure block in every string of a tool call's arguments; the error names where it is
/// (`` `workedExample[1].step`, figure 1: … ``). A question's `choices` take no figure at all: a choice is one line on
/// a button, so the picture goes in the prompt and the choices refer to it.
pub fn check_args(v: &Value) -> Result<(), String> {
    fn walk(v: &Value, path: &mut String) -> Result<(), String> {
        match v {
            Value::String(s) if s.contains("figure") => {
                check_markdown(s).map_err(|e| if path.is_empty() { e } else { format!("`{path}`, {e}") })
            }
            Value::Array(a) => {
                let choices = path == "choices" || path.ends_with(".choices");
                for (i, x) in a.iter().enumerate() {
                    let len = path.len();
                    path.push_str(&format!("[{i}]"));
                    if choices && x.as_str().is_some_and(|s| !blocks(s).is_empty()) {
                        return Err(format!(
                            "`{path}`: a choice can't hold a figure; draw it once in the prompt and let the choices \
                             refer to it (\"the curve labelled $g$\", \"on $(-1, 1)$\")"
                        ));
                    }
                    walk(x, path)?;
                    path.truncate(len);
                }
                Ok(())
            }
            Value::Object(o) => {
                for (k, x) in o {
                    let len = path.len();
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(k);
                    walk(x, path)?;
                    path.truncate(len);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    walk(v, &mut String::new())
}

#[cfg(test)]
mod tests;
