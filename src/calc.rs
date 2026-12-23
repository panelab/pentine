//! The spreadsheet's arithmetic: what `=SUM(A1:A5) * 2` comes to.

use std::cell::RefCell;
use std::collections::HashMap;

pub type Cell = (usize, usize);

#[derive(Clone, PartialEq, Debug)]
pub enum Val { Empty, Num(f64), Text(String), Bad(&'static str) }

impl Val {
    pub fn show(&self) -> String {
        match self {
            Val::Empty => String::new(),
            Val::Num(n) => number(*n),
            Val::Text(t) => t.clone(),
            Val::Bad(e) => format!("#{e}"),
        }
    }
    pub fn num(&self) -> Option<f64> { if let Val::Num(n) = self { Some(*n) } else { None } }
}

/// Up to ten significant digits, without the noise binary fractions leave at the end.
pub fn number(n: f64) -> String {
    if n == 0.0 { return "0".into(); }
    let mag = n.abs().log10().floor();
    if !(-6.0..15.0).contains(&mag) { return format!("{n:.4e}"); }
    let s = format!("{n:.*}", (9.0 - mag).clamp(0.0, 12.0) as usize);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s }
}

/// `A`, `B`, up to `Z`, then `AA`.
pub fn col_name(mut c: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 { return s; }
        c = c / 26 - 1;
    }
}
pub fn cell_name((r, c): Cell) -> String { format!("{}{}", col_name(c), r + 1) }

/// Reads a reference like `B12` or `$B$12` off the front of `s`: the cell, which parts are fixed
/// by a `$`, and how many bytes it took.
fn read_ref(s: &str) -> Option<(Cell, [bool; 2], usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    let fix_c = b.first() == Some(&b'$');
    i += usize::from(fix_c);
    let from = i;
    let mut col = 0usize;
    while i < b.len() && b[i].is_ascii_alphabetic() && i - from < 3 {
        col = col * 26 + (b[i].to_ascii_uppercase() - b'A') as usize + 1;
        i += 1;
    }
    if i == from { return None; }
    let fix_r = b.get(i) == Some(&b'$');
    i += usize::from(fix_r);
    let digits = i;
    while i < b.len() && b[i].is_ascii_digit() { i += 1; }
    let row: usize = s[digits..i].parse().ok()?;
    let next = b.get(i);
    if row == 0 || next.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'(') { return None; }
    Some(((row - 1, col - 1), [fix_r, fix_c], i))
}

/// Calls `f` on every reference in a formula, and puts what it returns in its place.
fn each_ref(src: &str, mut f: impl FnMut(Cell, [bool; 2], &str) -> String) -> String {
    let (mut out, mut i, mut quoted, mut word) = (String::with_capacity(src.len()), 0, false, false);
    while let Some(c) = src[i..].chars().next() {
        if c == '"' { quoted = !quoted; }
        if !quoted && !word && let Some((cell, fixed, n)) = read_ref(&src[i..]) {
            out.push_str(&f(cell, fixed, &src[i..i + n]));
            i += n;
            word = true;
            continue;
        }
        word = c.is_alphanumeric() || c == '_';
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// A formula as it reads `down` rows and `across` columns away: `=A1` a row down is `=A2`.
pub fn shifted(src: &str, down: isize, across: isize) -> String {
    if !src.starts_with('=') { return src.to_owned(); }
    each_ref(src, |(r, c), [fix_r, fix_c], was| {
        let r = if fix_r { Some(r) } else { r.checked_add_signed(down) };
        let c = if fix_c { Some(c) } else { c.checked_add_signed(across) };
        let (Some(r), Some(c)) = (r, c) else { return was.to_owned() };
        let d = |on| if on { "$" } else { "" };
        format!("{}{}{}{}", d(fix_c), col_name(c), d(fix_r), r + 1)
    })
}

/// The formula after a row or column went in at (`by` 1) or came out from (`by` -1) index `at`.
pub fn respaced(src: &str, rows: bool, at: usize, by: isize) -> String {
    if !src.starts_with('=') { return src.to_owned(); }
    each_ref(src, |(r, c), [fix_r, fix_c], was| {
        let k = if rows { r } else { c };
        if k < at { return was.to_owned(); }
        if by < 0 && k == at { return "#REF".into(); }
        let k = k.saturating_add_signed(by);
        let (r, c) = if rows { (k, c) } else { (r, k) };
        let d = |on| if on { "$" } else { "" };
        format!("{}{}{}{}", d(fix_c), col_name(c), d(fix_r), r + 1)
    })
}

/// The cells and ranges a formula reads, for outlining while it's typed.
pub fn refs(src: &str) -> Vec<(Cell, Cell)> {
    if !src.starts_with('=') { return Vec::new(); }
    let mut hits: Vec<Cell> = Vec::new();
    let marked = each_ref(src, |c, _, _| { hits.push(c); "\u{1}".into() });
    let (mut out, mut at) = (Vec::new(), 0);
    let mut it = marked.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1}' { continue; }
        let a = hits[at];
        at += 1;
        let mut look = it.clone();
        if look.next() == Some(':') && look.next() == Some('\u{1}') {
            out.push((a, hits[at]));
            at += 1;
            it = look;
        } else {
            out.push((a, a));
        }
    }
    out
}

/// Works cells out as they're asked for and remembers them.
pub struct Calc<'a> { cells: &'a [Vec<String>], done: RefCell<HashMap<Cell, Option<Val>>> }

impl<'a> Calc<'a> {
    pub fn new(cells: &'a [Vec<String>]) -> Self { Calc { cells, done: RefCell::default() } }

    pub fn get(&self, at: Cell) -> Val {
        let raw = self.cells.get(at.0).and_then(|r| r.get(at.1)).map_or("", |s| s.trim());
        let Some(f) = raw.strip_prefix('=') else { return plain(raw) };
        match self.done.borrow().get(&at) {
            Some(Some(v)) => return v.clone(),
            Some(None) => return Val::Bad("LOOP"),
            None => {}
        }
        self.done.borrow_mut().insert(at, None);
        let v = self.formula(f).unwrap_or_else(Val::Bad);
        let v = match v { Val::Num(n) if !n.is_finite() => Val::Bad("DIV/0"), Val::Empty => Val::Num(0.0), v => v };
        self.done.borrow_mut().insert(at, Some(v.clone()));
        v
    }

    fn formula(&self, src: &str) -> Result<Val, &'static str> {
        let mut p = Reader { calc: self, src, at: 0, depth: 0 };
        let v = p.compare()?;
        p.space();
        if p.at < src.len() { Err("ERROR") } else { Ok(v) }
    }
}

fn plain(raw: &str) -> Val {
    if raw.is_empty() { return Val::Empty; }
    let pct = raw.strip_suffix('%').and_then(|t| t.trim().parse::<f64>().ok()).map(|n| n / 100.0);
    // `inf` and `nan` parse as numbers, but in a table they're words.
    let num = if raw.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) { raw.replace(',', "").parse::<f64>().ok().or(pct) } else { None };
    num.filter(|n| n.is_finite()).map_or_else(|| Val::Text(raw.to_owned()), Val::Num)
}

struct Reader<'a> { calc: &'a Calc<'a>, src: &'a str, at: usize, depth: u32 }

type Out = Result<Val, &'static str>;

fn num(v: Val) -> Result<f64, &'static str> {
    match v { Val::Num(n) => Ok(n), Val::Empty => Ok(0.0), Val::Bad(e) => Err(e), Val::Text(_) => Err("VALUE") }
}

impl Reader<'_> {
    fn rest(&self) -> &str { &self.src[self.at..] }
    fn space(&mut self) { self.at += self.rest().len() - self.rest().trim_start().len(); }
    fn eat(&mut self, t: &str) -> bool {
        self.space();
        let hit = self.rest().starts_with(t);
        if hit { self.at += t.len(); }
        hit
    }

    fn compare(&mut self) -> Out {
        self.depth += 1;
        if self.depth > 48 { return Err("ERROR"); }
        let mut a = self.sum()?;
        for op in ["<=", ">=", "<>", "=", "<", ">"] {
            if !self.eat(op) { continue; }
            let b = self.sum()?;
            let ord = match (&a, &b) {
                (Val::Text(x), Val::Text(y)) => x.to_lowercase().partial_cmp(&y.to_lowercase()),
                (Val::Text(_), Val::Num(_)) => Some(std::cmp::Ordering::Greater),
                (Val::Num(_), Val::Text(_)) => Some(std::cmp::Ordering::Less),
                _ => num(a)?.partial_cmp(&num(b)?),
            };
            let yes = ord.is_some_and(|o| match op {
                "<=" => o.is_le(), ">=" => o.is_ge(), "<>" => o.is_ne(), "=" => o.is_eq(), "<" => o.is_lt(), _ => o.is_gt(),
            });
            a = Val::Num(f64::from(u8::from(yes)));
            break;
        }
        self.depth -= 1;
        Ok(a)
    }

    fn sum(&mut self) -> Out {
        let mut a = self.product()?;
        loop {
            if self.eat("+") { a = Val::Num(num(a)? + num(self.product()?)?); }
            else if self.eat("-") { a = Val::Num(num(a)? - num(self.product()?)?); }
            else if self.eat("&") { let b = self.product()?; a = Val::Text(a.show() + &b.show()); }
            else { return Ok(a); }
        }
    }

    fn product(&mut self) -> Out {
        let mut a = self.unary()?;
        loop {
            if self.eat("*") { a = Val::Num(num(a)? * num(self.unary()?)?); }
            else if self.eat("/") {
                let (n, d) = (num(a)?, num(self.unary()?)?);
                if d == 0.0 { return Err("DIV/0"); }
                a = Val::Num(n / d);
            } else { return Ok(a); }
        }
    }

    fn unary(&mut self) -> Out {
        let mut neg = false;
        loop {
            if self.eat("-") { neg = !neg; } else if !self.eat("+") { break; }
        }
        let mut a = self.atom()?;
        if self.eat("^") {
            self.depth += 1;
            if self.depth > 48 { return Err("ERROR"); }
            let e = num(self.unary()?)?;
            self.depth -= 1;
            a = Val::Num(num(a)?.powf(e));
        }
        if self.eat("%") { a = Val::Num(num(a)? / 100.0); }
        if neg { Ok(Val::Num(-num(a)?)) } else { Ok(a) }
    }

    fn atom(&mut self) -> Out {
        if self.eat("(") {
            let v = self.compare()?;
            return if self.eat(")") { Ok(v) } else { Err("ERROR") };
        }
        self.space();
        if self.eat("\"") {
            let end = self.rest().find('"').ok_or("ERROR")?;
            let t = self.rest()[..end].to_owned();
            self.at += end + 1;
            return Ok(Val::Text(t));
        }
        // Two names look like cells.
        for (name, plain) in [("ATAN2", "ATANTWO"), ("LOG10", "LOGTEN")] {
            if self.rest().get(..5).is_some_and(|t| t.eq_ignore_ascii_case(name)) && self.rest()[5..].trim_start().starts_with('(') { self.at += 5; return self.called(plain); }
        }
        if let Some((cell, _, n)) = read_ref(self.rest()) {
            self.at += n;
            return match self.calc.get(cell) { Val::Bad(e) => Err(e), v => Ok(v) };
        }
        let rest = self.rest();
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
        if digits > 0 {
            let n = rest[..digits].parse().map_err(|_| "ERROR")?;
            self.at += digits;
            return Ok(Val::Num(n));
        }
        if rest.starts_with("#REF") { return Err("REF"); }
        let word = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
        let name = rest[..word].to_ascii_uppercase();
        self.at += word;
        match name.as_str() {
            "" => return Err("ERROR"),
            "PI" if !self.eat("(") => return Ok(Val::Num(std::f64::consts::PI)),
            "PI" => return if self.eat(")") { Ok(Val::Num(std::f64::consts::PI)) } else { Err("ERROR") },
            "TRUE" => return Ok(Val::Num(1.0)),
            "FALSE" => return Ok(Val::Num(0.0)),
            _ => {}
        }
        self.called(&name)
    }

    /// A function's brackets, and what comes of it.
    fn called(&mut self, name: &str) -> Out {
        if !self.eat("(") { return Err("NAME"); }
        if name == "IF" || name == "IFERROR" { return self.choose(name); }
        let mut all = Vec::new();
        if !self.eat(")") {
            loop {
                self.argument(&mut all)?;
                if self.eat(")") { break; }
                if !self.eat(",") && !self.eat(";") { return Err("ERROR"); }
            }
        }
        call(name, all)
    }

    /// `IF` and `IFERROR`, where an error in the branch not taken doesn't count.
    fn choose(&mut self, name: &str) -> Out {
        let mut parts = Vec::new();
        loop {
            parts.push(self.branch());
            if self.eat(")") { break; }
            if !self.eat(",") && !self.eat(";") { return Err("ERROR"); }
        }
        let mut it = parts.into_iter();
        let first = it.next().ok_or("ERROR")?;
        if name == "IFERROR" { return first.or_else(|_| it.next().unwrap_or(Ok(Val::Empty))); }
        let yes = num(first?)? != 0.0;
        let (a, b) = (it.next().ok_or("ERROR")?, it.next().unwrap_or(Ok(Val::Num(0.0))));
        if yes { a } else { b }
    }

    fn branch(&mut self) -> Out {
        let from = self.at;
        let v = self.compare();
        if v.is_err() {
            // Skip to where this argument ends, so the next one can still be read.
            let (mut depth, mut quoted) = (0, false);
            let end = self.src[from..].char_indices().find(|&(_, c)| {
                match c { '"' => quoted = !quoted, '(' if !quoted => depth += 1, ')' if !quoted => depth -= 1, _ => {} }
                !quoted && (depth < 0 || (depth == 0 && matches!(c, ',' | ';')))
            });
            self.at = end.map_or(self.src.len(), |(i, _)| from + i);
        }
        v
    }

    fn argument(&mut self, all: &mut Vec<Val>) -> Result<(), &'static str> {
        self.space();
        let from = self.at;
        if let Some((a, _, n)) = read_ref(self.rest()) {
            self.at += n;
            if self.eat(":") {
                self.space();
                let (b, _, n) = read_ref(self.rest()).ok_or("ERROR")?;
                self.at += n;
                for r in a.0.min(b.0)..=a.0.max(b.0).min(self.calc.cells.len()) {
                    for c in a.1.min(b.1)..=a.1.max(b.1).min(702) {
                        match self.calc.get((r, c)) { Val::Bad(e) => return Err(e), Val::Empty => {} v => all.push(v) }
                    }
                }
                return Ok(());
            }
            self.at = from;
        }
        all.push(self.compare()?);
        Ok(())
    }
}

fn call(name: &str, all: Vec<Val>) -> Out {
    let nums: Vec<f64> = all.iter().filter_map(Val::num).collect();
    let n = nums.len() as f64;
    let one = |f: fn(f64) -> f64| match all.as_slice() { [v] => num(v.clone()).map(|v| Val::Num(f(v))), _ => Err("ERROR") };
    let mean = || if nums.is_empty() { Err("DIV/0") } else { Ok(nums.iter().sum::<f64>() / n) };
    let spread = |less: f64| {
        let m = mean()?;
        if n <= less { Err("DIV/0") } else { Ok(nums.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (n - less)) }
    };
    let digits = |f: fn(f64) -> f64| match nums.as_slice() {
        [v] => Ok(Val::Num(f(*v))),
        [v, d] => { let k = 10f64.powi(*d as i32); Ok(Val::Num(f(v * k) / k)) }
        _ => Err("ERROR"),
    };
    Ok(Val::Num(match name {
        "SUM" => nums.iter().sum(),
        "PRODUCT" => nums.iter().product(),
        "AVERAGE" | "AVG" | "MEAN" => mean()?,
        "MIN" => nums.iter().copied().reduce(f64::min).unwrap_or(0.0),
        "MAX" => nums.iter().copied().reduce(f64::max).unwrap_or(0.0),
        "COUNT" => n,
        "COUNTA" => all.len() as f64,
        "MEDIAN" => {
            let mut v = nums.clone();
            v.sort_by(f64::total_cmp);
            let m = v.len() / 2;
            if v.is_empty() { return Err("DIV/0"); } else if v.len() % 2 == 1 { v[m] } else { (v[m - 1] + v[m]) / 2.0 }
        }
        "VAR" => spread(1.0)?,
        "STDEV" => spread(1.0)?.sqrt(),
        "STDEVP" => spread(0.0)?.sqrt(),
        "ROUND" => return digits(f64::round),
        "ROUNDUP" | "CEILING" => return digits(f64::ceil),
        "ROUNDDOWN" | "FLOOR" => return digits(f64::floor),
        "ABS" => return one(f64::abs),
        "SQRT" => return match nums.as_slice() { [v] if *v < 0.0 => Err("NUM"), _ => one(f64::sqrt) },
        "SIN" => return one(f64::sin),
        "COS" => return one(f64::cos),
        "TAN" => return one(f64::tan),
        "EXP" => return one(f64::exp),
        "LN" => return one(f64::ln),
        "LOG" => return one(f64::log10),
        "ASIN" => return one(f64::asin), "ACOS" => return one(f64::acos), "ATAN" => return one(f64::atan),
        "SINH" => return one(f64::sinh), "COSH" => return one(f64::cosh), "TANH" => return one(f64::tanh),
        "SEC" => return one(|v| 1.0 / v.cos()), "CSC" => return one(|v| 1.0 / v.sin()), "COT" => return one(|v| 1.0 / v.tan()),
        "DEGREES" => return one(f64::to_degrees), "RADIANS" => return one(f64::to_radians), "SIGN" => return one(|v| if v == 0.0 { 0.0 } else { v.signum() }),
        "CBRT" => return one(f64::cbrt), "LOGTEN" => return one(f64::log10), "FACT" => return one(crate::plot::fact),
        // Excel's order: across, then up.
        "ATANTWO" => match nums.as_slice() { [x, y] => y.atan2(*x), _ => return Err("ERROR") },
        "COMBIN" => match nums.as_slice() { [n, k] => crate::plot::choose(*n, *k), _ => return Err("ERROR") },
        "PERMUT" => match nums.as_slice() { [n, k] => crate::plot::fact(*n) / crate::plot::fact(n - k), _ => return Err("ERROR") },
        "GCD" => nums.iter().fold(0.0, |a, b| gcd(a, *b)),
        "LCM" => nums.iter().fold(1.0, |a, b| if *b == 0.0 { 0.0 } else { (a * b).abs() / gcd(a, *b) }),
        "SUMSQ" => nums.iter().map(|v| v * v).sum(),
        "INT" => return one(f64::floor),
        "MOD" => match nums.as_slice() { [a, b] if *b != 0.0 => a.rem_euclid(*b), _ => return Err("DIV/0") },
        "POWER" => match nums.as_slice() { [a, b] => a.powf(*b), _ => return Err("ERROR") },
        "AND" => f64::from(u8::from(nums.iter().all(|v| *v != 0.0))),
        "OR" => f64::from(u8::from(nums.iter().any(|v| *v != 0.0))),
        "NOT" => return one(|v| f64::from(u8::from(v == 0.0))),
        "LEN" => return Ok(Val::Num(all.first().map_or(0, |v| v.show().chars().count()) as f64)),
        "CONCAT" => return Ok(Val::Text(all.iter().map(Val::show).collect())),
        // One a plugin added.
        _ => {
            let name = name.to_ascii_lowercase();
            if crate::plug::func(&name).is_none() { return Err("NAME"); }
            if all.iter().any(|v| matches!(v, Val::Text(_))) { return Err("VALUE"); }
            crate::plug::call(&name, &nums).ok().filter(|v| !v.is_nan()).ok_or("ERROR")?
        }
    }))
}

fn gcd(a: f64, b: f64) -> f64 { let (mut a, mut b) = (a.abs(), b.abs()); while b > 1e-9 && b.is_finite() { (a, b) = (b, a % b); } a }

/// What the fill handle writes `n` cells past the end of `from`: formulas shift, a run of numbers
/// keeps its step, and anything else repeats.
pub fn filled(from: &[String], n: usize, down: bool) -> String {
    let len = from.len();
    let nums: Option<Vec<f64>> = from.iter().map(|s| s.trim().parse().ok()).collect();
    if let Some(v) = nums && len > 1 {
        let step = v[len - 1] - v[len - 2];
        let even = v.windows(2).all(|w| (w[1] - w[0] - step).abs() < 1e-9);
        if even { return number(v[len - 1] + step * (n + 1) as f64); }
    }
    let src = &from[n % len];
    let by = (len + n - n % len) as isize;
    if down { shifted(src, by, 0) } else { shifted(src, 0, by) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> { rows.iter().map(|r| r.iter().map(|c| (*c).to_owned()).collect()).collect() }
    fn eval(rows: &[&[&str]], f: &str) -> String {
        let mut g = grid(rows);
        g.push(vec![f.into()]);
        Calc::new(&g).get((g.len() - 1, 0)).show()
    }

    #[test]
    fn formulas_read_cells_ranges_and_functions() {
        let g: &[&[&str]] = &[&["1", "2"], &["3", "4"], &["x", ""]];
        for (f, want) in [
            ("=A1+B2*2", "9"), ("=SUM(A1:B2)", "10"), ("=average(A1:A3)", "2"), ("=-2^2", "-4"), ("=(1+2)*3", "9"),
            ("=IF(A1<B1, \"yes\", 1/0)", "yes"), ("=1/0", "#DIV/0"), ("=A3+1", "#VALUE"), ("=nope(1)", "#NAME"), ("=MAX(A1:F3)", "4"),
            ("=ROUND(2/3, 2)", "0.67"), ("=0.1+0.2", "0.3"), ("=\"a\"&A1", "a1"), ("=STDEV(1,2,3)", "1"), ("=50%*8", "4"), ("=IFERROR(1/0, 7)", "7"),
            ("=ROUND(DEGREES(ATAN2(1, 1)), 6)", "45"), ("=LOG10(1000)", "3"), ("=COMBIN(5, 2)", "10"), ("=GCD(12, 18)+LCM(4, 6)", "18"), ("=ROUND(SIN(RADIANS(30)), 6)", "0.5"), ("=HYPOT(3, 4)", "5"), ("=ROUND(NORMAL(0, 0, 1), 3)", "0.399"), ("=HYPOT(A3)", "#VALUE"),
        ] { assert_eq!(eval(g, f), want, "{f}"); }
    }

    #[test]
    fn a_loop_is_caught() {
        let g = grid(&[&["=B1", "=A1"]]);
        assert_eq!(Calc::new(&g).get((0, 0)), Val::Bad("LOOP"));
    }

    #[test]
    fn references_move_with_their_formula() {
        assert_eq!(shifted("=A1+$B$2+SUM(C1:C3)", 1, 1), "=B2+$B$2+SUM(D2:D4)");
        assert_eq!(respaced("=A1+A3+LOG(4)", true, 1, 1), "=A1+A4+LOG(4)");
        assert_eq!(respaced("=A1+A2", true, 1, -1), "=A1+#REF");
        assert_eq!(refs("=SUM(A1:B2)+C3"), [((0, 0), (1, 1)), ((2, 2), (2, 2))]);
        assert_eq!((col_name(25), col_name(26), cell_name((9, 27))), ("Z".into(), "AA".into(), "AB10".into()));
    }

    #[test]
    fn the_fill_handle_carries_a_pattern_on() {
        let f = |v: &[&str], n| filled(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), n, true);
        assert_eq!((f(&["1", "3"], 0), f(&["1", "3"], 1)), ("5".into(), "7".into()));
        assert_eq!((f(&["=A1*2"], 0), f(&["=A1*2"], 2)), ("=A2*2".into(), "=A4*2".into()));
        assert_eq!(f(&["a", "b"], 3), "b");
    }
}
