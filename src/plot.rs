//! The plot card's little language. One statement a line:
//!
//! ```text
//! y = a sin(b x)      a curve (the `y =` is optional)
//! f(x) = x^2          a named curve, usable in later lines
//! y = d(f(x))         the derivative of anything
//! a = 1.5             a parameter, which gets a slider
//! (1, 2)              a point; (a, f(a)) can be dragged, and moves a
//! area(f(x), 0, a)    the area under a curve, shaded and measured
//! x = -5..5           the window; the same works for y
//! y = max(x, 0)       functions of more than one thing, and any a plugin adds
//! ```

use std::collections::BTreeMap;
use std::f64::consts;

#[derive(Clone, Debug)]
enum Ex {
    Num(f64),
    X,
    Var(String),
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
    Fun(Fun, Box<Ex>),
    Two(fn(f64, f64) -> f64, Box<Ex>, Box<Ex>),
    /// One a plugin added.
    Added(String, Vec<Ex>),
    Call(String, Box<Ex>),
    Diff(Box<Ex>),
}

type Fun = fn(f64) -> f64;

fn builtin(name: &str) -> Option<Fun> {
    Some(match name {
        "sin" => f64::sin, "cos" => f64::cos, "tan" => f64::tan,
        "asin" | "arcsin" => f64::asin, "acos" | "arccos" => f64::acos, "atan" | "arctan" => f64::atan,
        "sec" => |v| 1.0 / v.cos(), "csc" | "cosec" => |v| 1.0 / v.sin(), "cot" => |v| 1.0 / v.tan(),
        "asinh" => f64::asinh, "acosh" => f64::acosh, "atanh" => f64::atanh, "cbrt" => f64::cbrt,
        "sinh" => f64::sinh, "cosh" => f64::cosh, "tanh" => f64::tanh,
        "exp" => f64::exp, "ln" => f64::ln, "log" => f64::log10,
        "sqrt" => f64::sqrt, "abs" => f64::abs, "floor" => f64::floor, "ceil" => f64::ceil,
        "sign" => |v| if v == 0.0 { 0.0 } else { v.signum() },
        _ => return None,
    })
}

/// The factorial, and what runs between whole numbers.
pub fn fact(v: f64) -> f64 {
    if v < 0.0 || v > 170.0 { return f64::NAN; }
    if v.fract() == 0.0 { return (2..=v as u64).fold(1.0, |a, b| a * b as f64); }
    // Lanczos's approximation of the gamma function.
    const G: [f64; 8] = [676.520_368_121_885_1, -1_259.139_216_722_402_8, 771.323_428_777_653_1, -176.615_029_162_140_6, 12.507_343_278_686_905, -0.138_571_095_265_720_12, 9.984_369_578_019_572e-6, 1.505_632_735_149_311_6e-7];
    let t = v + 7.5;
    (consts::TAU).sqrt() * t.powf(v + 0.5) * (-t).exp() * G.iter().enumerate().fold(0.999_999_999_999_809_9, |a, (i, g)| a + g / (v + i as f64 + 1.0))
}
pub fn choose(n: f64, k: f64) -> f64 { if k < 0.0 || k.fract() != 0.0 || k > 1000.0 { f64::NAN } else { (1..=k as u32).fold(1.0, |a, i| a * (n - k + f64::from(i)) / f64::from(i)) } }

/// Ones that are only read as functions with a bracket after them, since they were words before.
fn worded(name: &str) -> Option<Fun> {
    Some(match name { "round" => f64::round, "deg" => f64::to_degrees, "rad" => f64::to_radians, "fact" => fact, _ => return None })
}
fn two(name: &str) -> Option<fn(f64, f64) -> f64> {
    Some(match name { "min" => f64::min, "max" => f64::max, "mod" => |a, b| a - b * (a / b).floor(), "atan2" => f64::atan2, "root" => |x, n| if x < 0.0 && n % 2.0 == 1.0 { -(-x).powf(1.0 / n) } else { x.powf(1.0 / n) }, "logb" => |x, b| x.ln() / b.ln(), "choose" => choose, _ => return None })
}
fn inverse(name: &str) -> Option<Fun> { builtin(&format!("a{name}")).filter(|_| matches!(name, "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh")) }

#[derive(Clone, Debug)]
pub struct Param { pub name: String, pub value: f64, pub line: usize }

#[derive(Clone, Debug)]
pub struct Curve { pub label: String, ex: Ex }

/// A point worth reading off a graph.
#[derive(Clone, Debug)]
pub struct Mark { pub what: &'static str, pub at: [f64; 2], pub curve: usize }

/// A point, and the parameters dragging it sideways or up and down would set.
#[derive(Clone, Debug)]
pub struct Point { pub at: [f64; 2], pub moves: [Option<Param>; 2] }

#[derive(Clone, Debug)]
pub struct Shade { pub curve: Curve, pub from: f64, pub to: f64 }

#[derive(Clone, Debug, Default)]
pub struct Plot {
    pub curves: Vec<Curve>,
    pub points: Vec<Point>,
    pub areas: Vec<Shade>,
    pub params: Vec<Param>,
    pub x: Option<[f64; 2]>,
    pub y: Option<[f64; 2]>,
    pub errors: Vec<String>,
    vars: BTreeMap<String, f64>,
    funs: BTreeMap<String, Ex>,
}

const DEPTH: u32 = 24;

impl Plot {
    pub fn parse(src: &str) -> Plot {
        let mut p = Plot::default();
        // Names first, so a curve can use a parameter or function defined under it.
        let mut names: Vec<String> = Vec::new();
        for line in src.lines() {
            if let Some((l, _)) = line.split_once('=') {
                let l = l.trim();
                names.push(l.strip_suffix("(x)").unwrap_or(l).trim().to_owned());
            }
        }
        names.retain(|n| is_name(n) && n != "x" && n != "y");
        // Numbers next, so a line can use one set further down.
        for (i, line) in src.lines().enumerate() {
            let Some((l, r)) = line.split_once('=') else { continue };
            let l = l.trim();
            if let Ok(value) = r.trim().parse::<f64>() && names.iter().any(|n| n == l) && !reserved(l) {
                p.vars.insert(l.to_owned(), value);
                p.params.push(Param { name: l.to_owned(), value, line: i });
            }
        }
        for (i, line) in src.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            if let Err(e) = p.statement(line, &names) { p.errors.push(format!("Line {}: {e}", i + 1)); }
        }
        p
    }

    fn statement(&mut self, line: &str, names: &[String]) -> Result<(), String> {
        if let Some((l, r)) = line.split_once('=') {
            let (l, r) = (l.trim(), r.trim());
            if matches!(l, "x" | "y") && let Some((a, b)) = r.split_once("..") {
                let range = [self.constant(a, names)?, self.constant(b, names)?];
                if range[0] >= range[1] { return Err("the range runs backwards".into()); }
                *(if l == "x" { &mut self.x } else { &mut self.y }) = Some(range);
                return Ok(());
            }
            if l == "y" { return self.curve(line, r, names); }
            if let Some(name) = l.strip_suffix("(x)").map(str::trim) {
                if !is_name(name) || builtin(name).is_some() || name == "d" { return Err(format!("can't define {name}(x)")); }
                let ex = parse(r, names)?;
                self.funs.insert(name.to_owned(), ex.clone());
                self.curves.push(Curve { label: line.to_owned(), ex });
                return Ok(());
            }
            if !is_name(l) || reserved(l) {
                return Err(format!("can't assign to {l}"));
            }
            let value = self.constant(r, names)?;
            self.vars.insert(l.to_owned(), value);
            return Ok(());
        }
        if let Some([a, b]) = line.strip_prefix('(').and_then(|l| l.strip_suffix(')')).map(args).as_deref() {
            let at = [self.constant(a, names)?, self.constant(b, names)?];
            let moves = [a, b].map(|t| self.params.iter().find(|p| p.name == t.trim()).cloned());
            self.points.push(Point { at, moves });
            return Ok(());
        }
        if let Some(inner) = line.strip_prefix("area(").and_then(|l| l.strip_suffix(')')) {
            let parts = args(inner);
            let [f, a, b] = parts.as_slice() else { return Err("area needs a curve and two ends: area(x^2, 0, 1)".into()) };
            let curve = Curve { label: line.to_owned(), ex: parse(f, names)? };
            let (from, to) = (self.constant(a, names)?, self.constant(b, names)?);
            self.areas.push(Shade { curve, from, to });
            return Ok(());
        }
        self.curve(line, line, names)
    }

    fn curve(&mut self, label: &str, src: &str, names: &[String]) -> Result<(), String> {
        let ex = parse(src, names)?;
        self.curves.push(Curve { label: label.to_owned(), ex });
        Ok(())
    }

    fn constant(&self, src: &str, names: &[String]) -> Result<f64, String> {
        let v = self.eval(&parse(src, names)?, f64::NAN, DEPTH);
        if v.is_finite() { Ok(v) } else { Err(format!("{} isn't a number", src.trim())) }
    }

    pub fn at(&self, c: &Curve, x: f64) -> f64 { self.eval(&c.ex, x, DEPTH) }

    fn eval(&self, e: &Ex, x: f64, depth: u32) -> f64 {
        if depth == 0 { return f64::NAN; }
        match e {
            Ex::Num(n) => *n,
            Ex::X => x,
            Ex::Var(v) => self.vars.get(v).copied().unwrap_or(f64::NAN),
            Ex::Neg(a) => -self.eval(a, x, depth),
            Ex::Bin(op, a, b) => {
                let (a, b) = (self.eval(a, x, depth), self.eval(b, x, depth));
                match op { '+' => a + b, '-' => a - b, '*' => a * b, '/' => a / b, _ => a.powf(b) }
            }
            Ex::Fun(f, a) => f(self.eval(a, x, depth)),
            Ex::Two(f, a, b) => f(self.eval(a, x, depth), self.eval(b, x, depth)),
            Ex::Added(f, a) => { let v: Vec<f64> = a.iter().map(|a| self.eval(a, x, depth)).collect(); if v.iter().any(|v| v.is_nan()) { f64::NAN } else { crate::plug::call(f, &v).unwrap_or(f64::NAN) } }
            Ex::Call(f, a) => match self.funs.get(f) {
                Some(body) => self.eval(body, self.eval(a, x, depth), depth - 1),
                None => f64::NAN,
            },
            Ex::Diff(a) => {
                let h = 1e-5 * x.abs().max(1.0);
                (self.eval(a, x + h, depth - 1) - self.eval(a, x - h, depth - 1)) / (2.0 * h)
            }
        }
    }

    /// The slope of the curve at `x`.
    pub fn slope(&self, c: &Curve, x: f64) -> f64 {
        let h = 1e-5 * x.abs().max(1.0);
        (self.at(c, x + h) - self.at(c, x - h)) / (2.0 * h)
    }

    /// The signed area under a shaded curve, by Simpson's rule.
    pub fn integral(&self, s: &Shade) -> f64 {
        const N: usize = 400;
        let h = (s.to - s.from) / N as f64;
        let f = |i: usize| self.at(&s.curve, s.from + h * i as f64) * if i == 0 || i == N { 1.0 } else if i % 2 == 1 { 4.0 } else { 2.0 };
        (0..=N).map(f).sum::<f64>() * h / 3.0
    }

    /// Where curves cross the x axis, turn round, or meet each other, between `x0` and `x1`.
    pub fn landmarks(&self, x0: f64, x1: f64) -> Vec<Mark> {
        const N: usize = 240;
        let mut out: Vec<Mark> = Vec::new();
        let step = (x1 - x0) / N as f64;
        let mut look = |what: &'static str, f: &dyn Fn(f64) -> f64, y: &dyn Fn(f64) -> f64, curve: usize| {
            // Off the grid a little, so a crossing at a round number falls between two samples.
            let at = |i: usize| x0 + step * (i as f64 + 0.137);
            for i in 0..N {
                let (mut a, mut b) = (at(i), at(i + 1));
                let (fa, fb) = (f(a), f(b));
                if !(fa.is_finite() && fb.is_finite()) || fa * fb >= 0.0 { continue; }
                for _ in 0..40 {
                    let m = (a + b) / 2.0;
                    if f(m) * fa > 0.0 { a = m } else { b = m }
                }
                let x = (a + b) / 2.0;
                // A pole changes sign too, but nothing there is near zero.
                if f(x).abs() > 1e-3 * (fa.abs() + fb.abs()).max(1e-9) { continue; }
                if out.len() < 60 { out.push(Mark { what, at: [x, y(x)], curve }); }
            }
        };
        for (i, c) in self.curves.iter().enumerate() {
            look("Zero", &|x| self.at(c, x), &|_| 0.0, i);
            look("Turn", &|x| self.slope(c, x), &|x| self.at(c, x), i);
            for d in &self.curves[i + 1..] { look("Meet", &|x| self.at(c, x) - self.at(d, x), &|x| self.at(c, x), i); }
        }
        out
    }

    /// The curve as polylines in a `w` by `h` box showing `win` (`[x0, x1, y0, y1]`), broken where
    /// it is undefined or jumps.
    pub fn trace(&self, c: &Curve, win: [f64; 4], w: f32, h: f32) -> Vec<Vec<[f32; 2]>> {
        let [x0, x1, y0, y1] = win;
        let n = (w as usize).clamp(64, 800);
        let mut out = vec![Vec::new()];
        let mut last: Option<f64> = None;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let v = self.at(c, x0 + (x1 - x0) * t);
            let py = (y1 - v) / (y1 - y0) * f64::from(h);
            let jumped = last.is_some_and(|l| (l < 0.0 && py > f64::from(h)) || (py < 0.0 && l > f64::from(h)));
            if !v.is_finite() || jumped { out.push(Vec::new()); }
            if v.is_finite() {
                let far = f64::from(h) * 4.0;
                if let Some(run) = out.last_mut() { run.push([(t * f64::from(w)) as f32, py.clamp(-far, far) as f32]); }
                last = Some(py);
            } else {
                last = None;
            }
        }
        out.retain(|r| r.len() > 1);
        out
    }

    /// The window shown: what `x =` and `y =` set, else -5 to 5 with equal units on both axes.
    pub fn window(&self, w: f32, h: f32) -> [f64; 4] {
        let [x0, x1] = self.x.unwrap_or([-5.0, 5.0]);
        let half = (x1 - x0) * f64::from(h) / f64::from(w.max(1.0)) / 2.0;
        let [y0, y1] = self.y.unwrap_or([-half, half]);
        [x0, x1, y0, y1]
    }
}

/// `src` with the parameter on line `line` set to `value`, as its slider does.
pub fn set_param(src: &str, line: usize, name: &str, value: f64) -> String {
    let value = (value * 100.0).round() / 100.0;
    let mut lines: Vec<String> = src.lines().map(str::to_owned).collect();
    if let Some(l) = lines.get_mut(line) { *l = format!("{name} = {value}"); }
    lines.join("\n")
}

/// A round step giving about `n` ticks over `span`.
pub fn tick(span: f64, n: f64) -> f64 {
    let raw = span / n;
    let mag = 10f64.powf(raw.log10().floor());
    let m = raw / mag;
    mag * if m < 1.5 { 1.0 } else if m < 3.5 { 2.0 } else if m < 7.5 { 5.0 } else { 10.0 }
}

/// Splits on the commas that aren't inside brackets.
fn args(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => { out.push(&s[from..i]); from = i + 1; }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

fn reserved(s: &str) -> bool { matches!(s, "x" | "y" | "e" | "pi" | "d" | "area") || builtin(s).is_some() }

fn is_name(s: &str) -> bool {
    s.chars().next().is_some_and(char::is_alphabetic) && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

#[derive(Clone, Debug, PartialEq)]
enum Tok { Num(f64), Name(String), Op(char) }

/// Splits a run of letters no name matches into known pieces, so `ax` reads `a * x`.
fn split_name(run: &str, called: bool, names: &[String]) -> Result<Vec<Tok>, String> {
    let known = |s: &str| s == "x" || s == "e" || s == "pi" || s == "π" || s == "d" || builtin(s).is_some() || names.iter().any(|n| n == s);
    let (mut rest, mut out) = (run, Vec::new());
    while !rest.is_empty() {
        let end = if called && !names.iter().any(|n| n == rest) && (worded(rest).is_some() || two(rest).is_some() || crate::plug::func(rest).is_some()) { Some(rest.len()) }
            else { rest.char_indices().map(|(i, c)| i + c.len_utf8()).rev().find(|&i| known(&rest[..i])) };
        let Some(end) = end else { return Err(format!("I don't know {run}")) };
        out.push(Tok::Name(rest[..end].to_owned()));
        rest = &rest[end..];
    }
    Ok(out)
}

fn lex(src: &str, names: &[String]) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut it = src.char_indices().peekable();
    while let Some(&(i, c)) = it.peek() {
        let mut take = |ok: fn(char) -> bool| {
            let mut end = i;
            while let Some(&(j, c)) = it.peek() {
                if !ok(c) { break; }
                end = j + c.len_utf8();
                it.next();
            }
            &src[i..end]
        };
        if c.is_ascii_digit() || c == '.' {
            let n = take(|c| c.is_ascii_digit() || c == '.');
            out.push(Tok::Num(n.parse().map_err(|_| format!("{n} isn't a number"))?));
        } else if c.is_alphabetic() {
            let run = take(|c| c.is_alphanumeric() || c == '_');
            let called = src[i + run.len()..].trim_start().starts_with('(');
            out.extend(split_name(run, called, names)?);
        } else {
            it.next();
            match c {
                ' ' | '\t' => {}
                '·' | '×' => out.push(Tok::Op('*')),
                '−' => out.push(Tok::Op('-')),
                '+' | '-' | '*' | '/' | '^' | '(' | ')' | ',' | '!' => out.push(Tok::Op(c)),
                _ => return Err(format!("{c} isn't something I can read")),
            }
        }
    }
    Ok(out)
}

fn parse(src: &str, names: &[String]) -> Result<Ex, String> {
    let toks = lex(src, names)?;
    let mut p = Parser { toks, at: 0, depth: 0 };
    let e = p.sum()?;
    if p.at < p.toks.len() { return Err("there's something extra at the end".into()); }
    Ok(e)
}

struct Parser { toks: Vec<Tok>, at: usize, depth: u32 }

impl Parser {
    fn op(&mut self, ops: &str) -> Option<char> {
        match self.toks.get(self.at) {
            Some(Tok::Op(c)) if ops.contains(*c) => { self.at += 1; Some(*c) }
            _ => None,
        }
    }

    fn sum(&mut self) -> Result<Ex, String> {
        self.depth += 1;
        if self.depth > 64 { return Err("that's nested too deep".into()); }
        let mut a = self.product()?;
        while let Some(op) = self.op("+-") { a = Ex::Bin(op, Box::new(a), Box::new(self.product()?)); }
        self.depth -= 1;
        Ok(a)
    }

    fn product(&mut self) -> Result<Ex, String> {
        let mut a = self.unary()?;
        loop {
            if let Some(op) = self.op("*/") {
                a = Ex::Bin(op, Box::new(a), Box::new(self.unary()?));
            } else if matches!(self.toks.get(self.at), Some(Tok::Num(_) | Tok::Name(_) | Tok::Op('('))) {
                a = Ex::Bin('*', Box::new(a), Box::new(self.power()?));
            } else {
                return Ok(a);
            }
        }
    }

    fn unary(&mut self) -> Result<Ex, String> {
        let mut neg = false;
        while let Some(op) = self.op("+-") { neg ^= op == '-'; }
        let e = self.power()?;
        Ok(if neg { Ex::Neg(Box::new(e)) } else { e })
    }

    fn power(&mut self) -> Result<Ex, String> {
        let mut base = self.atom()?;
        while self.op("!").is_some() { base = Ex::Fun(fact, Box::new(base)); }
        if self.op("^").is_none() { return Ok(base); }
        self.depth += 1;
        if self.depth > 64 { return Err("that's nested too deep".into()); }
        let e = self.unary()?;
        self.depth -= 1;
        Ok(Ex::Bin('^', Box::new(base), Box::new(e)))
    }

    fn group(&mut self) -> Result<Ex, String> {
        let e = self.sum()?;
        self.op(")").ok_or("a ) is missing")?;
        Ok(e)
    }

    fn atom(&mut self) -> Result<Ex, String> {
        let tok = self.toks.get(self.at).cloned().ok_or("the line stops early")?;
        self.at += 1;
        match tok {
            Tok::Num(n) => Ok(Ex::Num(n)),
            Tok::Op('(') => self.group(),
            Tok::Op(c) => Err(format!("{c} is in the wrong place")),
            Tok::Name(n) if n == "x" => Ok(Ex::X),
            Tok::Name(n) if n == "e" => Ok(Ex::Num(consts::E)),
            Tok::Name(n) if n == "pi" || n == "π" => Ok(Ex::Num(consts::PI)),
            Tok::Name(n) if n == "d" => {
                self.op("(").ok_or("d needs brackets: d(x^2)")?;
                Ok(Ex::Diff(Box::new(self.group()?)))
            }
            Tok::Name(n) if self.toks.get(self.at) == Some(&Tok::Op('(')) && builtin(&n).is_none() && (worded(&n).is_some() || two(&n).is_some() || crate::plug::func(&n).is_some()) => {
                self.at += 1;
                let mut a = vec![self.sum()?];
                while self.op(",").is_some() { a.push(self.sum()?); }
                self.op(")").ok_or("a ) is missing")?;
                let needs = |k: usize| Err(format!("{n} needs {k} number{} in its brackets", if k == 1 { "" } else { "s" }));
                if let Some(f) = worded(&n) { return if a.len() == 1 { Ok(Ex::Fun(f, Box::new(a.remove(0)))) } else { needs(1) }; }
                if let Some(f) = two(&n) {
                    if a.len() < 2 || (a.len() > 2 && !matches!(n.as_str(), "min" | "max")) { return needs(2); }
                    let first = a.remove(0);
                    return Ok(a.into_iter().fold(first, |x, y| Ex::Two(f, Box::new(x), Box::new(y))));
                }
                match crate::plug::func(&n) { Some(k) if k >= 0 && a.len() > k as usize => needs(k as usize), _ => Ok(Ex::Added(n, a)) }
            }
            Tok::Name(n) => match builtin(&n) {
                // `sin^-1 x` is the inverse, not one over it.
                Some(_) if inverse(&n).is_some() && self.toks[self.at..].starts_with(&[Tok::Op('^'), Tok::Op('-'), Tok::Num(1.0)]) => {
                    self.at += 3;
                    let arg = if self.op("(").is_some() { self.group()? } else { self.power()? };
                    Ok(Ex::Fun(inverse(&n).unwrap_or(f64::asin), Box::new(arg)))
                }
                Some(f) => {
                    // `sin^2(x)` as it's written by hand.
                    let pow = if self.op("^").is_some() { Some(self.atom()?) } else { None };
                    let arg = if self.op("(").is_some() { self.group()? } else { self.power()? };
                    let e = Ex::Fun(f, Box::new(arg));
                    Ok(match pow { Some(p) => Ex::Bin('^', Box::new(e), Box::new(p)), None => e })
                }
                None if self.toks.get(self.at) == Some(&Tok::Op('(')) && n.len() == 1 && "fghpq".contains(&n) => {
                    self.at += 1;
                    Ok(Ex::Call(n, Box::new(self.group()?)))
                }
                None => Ok(Ex::Var(n)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn y(src: &str, x: f64) -> f64 {
        let p = Plot::parse(src);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        p.at(p.curves.last().expect("a curve"), x)
    }

    #[track_caller]
    fn near(a: f64, b: f64) { assert!((a - b).abs() < 1e-6, "{a} vs {b}"); }

    #[test]
    fn arithmetic_reads_the_way_it_is_written() {
        near(y("2x^2 + 3x - 1", 2.0), 13.0);
        near(y("-x^2", 3.0), -9.0);
        near(y("2^3^2", 0.0), 512.0);
        near(y("1/2x", 4.0), 2.0);
        near(y("2(x+1)(x-1)", 3.0), 16.0);
        near(y("x^-1", 4.0), 0.25);
        near(y("sin(pi/2) + cos 0", 0.0), 2.0);
        near(y("sin^2(x) + cos^2(x)", 1.3), 1.0);
        near(y("e^x", 1.0), consts::E);
    }

    #[test]
    fn functions_of_more_than_one_thing_and_from_plugins() {
        near(y("sec(x) - 1/cos x", 0.4), 0.0);
        near(y("max(x, 2, 1) + min(x, 0)", -3.0), -1.0);
        near(y("mod(-1, 5) + atan2(1, 1)", 0.0), 4.0 + consts::FRAC_PI_4);
        near(y("sin^-1(x)", 0.5), consts::FRAC_PI_6);
        near(y("5! + fact(3) + choose(5, 2)", 0.0), 136.0);
        near(y("fact(x)", 0.5), 0.886_226_925);
        near(y("y = 2normal(x, 0, 1)", 0.0), 2.0 * 0.398_942_280);
        near(y("y = logistic(a x)\na = 2", 0.0), 0.5);
        // Letters that spell one of them are still letters.
        near(y("y = m a x\ny = max\nm = 2\na = 3", 1.0), 6.0);
        near(y("y = root + x\nroot = 4", 1.0), 5.0);
        assert_eq!(Plot::parse("y = max(1)").errors.len() + Plot::parse("y = logistic(1, 2)").errors.len(), 2);
    }

    #[test]
    fn parameters_and_functions_work_in_any_order() {
        near(y("y = ax + b\na = 2\nb = 1", 5.0), 11.0);
        near(y("f(x) = x^2\ny = f(x+1)", 2.0), 9.0);
        assert!((y("f(x) = x^3\ny = d(f(x))", 2.0) - 12.0).abs() < 1e-4);
    }

    #[test]
    fn mistakes_are_reported_not_drawn() {
        for bad in ["y = 2 +", "y = foo(x)", "sin = 3", "x = 5..1", "y = (x", "y = x $ 2"] {
            let p = Plot::parse(bad);
            assert_eq!((p.errors.len(), p.curves.len()), (1, 0), "{bad}");
        }
        let p = Plot::parse("f(x) = f(x)");
        assert!(p.at(&p.curves[0], 1.0).is_nan(), "a function calling itself stops");
        assert_eq!(Plot::parse(&"(".repeat(5000)).errors.len(), 1);
        assert_eq!(Plot::parse(&"2^".repeat(5000)).errors.len(), 1);
    }

    #[test]
    fn a_pole_breaks_the_curve() {
        let p = Plot::parse("1/x");
        assert_eq!(p.trace(&p.curves[0], p.window(400.0, 300.0), 400.0, 300.0).len(), 2);
    }

    #[test]
    fn a_slider_rewrites_its_own_line() {
        let src = "y = a x\na = 1";
        let p = Plot::parse(src);
        assert_eq!(set_param(src, p.params[0].line, "a", 2.456), "y = a x\na = 2.46");
    }
}
