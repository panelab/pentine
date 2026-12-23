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
