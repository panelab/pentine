//! Picking the page's text. A drag over rendered words picks them to the letter, across as many
//! paragraphs as it covers. One that starts where I'm typing and leaves that block picks whole
//! blocks, as Ctrl+A does. Both come down to a stretch of the Markdown, which is what's copied, cut
//! and typed over.

use std::rc::Rc;

use rune::{Key, KeyEvent, SelectionChange, TextHit, Tx};

use crate::app::{App, Tool};
use crate::model::*;
use crate::geom::Rect;
use crate::part::{Part, alert, alert_source, cell, fence, table};
use crate::write::{Block, GAP, embed, marker};

/// From a byte of one block to a byte of another, in the order they're on the page.
#[derive(Clone, PartialEq, Debug)]
pub struct Span {
    pub from: (u64, usize),
    pub to: (u64, usize),
    /// Whole blocks, lit by the page rather than by Rune, and which of the two ends stays put.
    pub whole: Option<u64>,
}

/// What was last copied out of a page with the shapes set in it, and the words that went to the
/// clipboard for it.
pub struct Cut { pub words: String, full: String, shapes: Vec<Rc<Shape>> }


/// The line of a table's source a path leads to, and the column when it gets that far.
fn place_in(path: &str) -> Option<(usize, Option<usize>)> {
    let num = |p: &str, c: char| p.strip_prefix(c).and_then(|n| n.parse::<usize>().ok());
    let line = path.split('/').find_map(|p| if p == "th" { Some(0) } else { num(p, 'r').map(|n| n + 2) })?;
    Some((line, path.split('/').find_map(|p| num(p, 'c'))))
}

/// Where a text drawn from a block begins in its source, and where it ends. `path` is Rune's, from
/// the block down: `b0/i1/#1/b0` is the second item of a list, `b0/r0/c1` a cell.
fn piece(src: &str, path: &str) -> (usize, usize) {
    let num = |p: &str, c: char| p.strip_prefix(c).and_then(|n| n.parse::<usize>().ok());
    if fence(src) {
        let from = src.find('\n').map_or(src.len(), |n| n + 1);
        return (from, src.rfind('\n').filter(|n| *n >= from).unwrap_or(src.len()));
    }
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut at = 0;
    for l in src.split('\n') { lines.push((at, l)); at += l.len() + 1; }
    if table(src) {
        let (row, col) = place_in(path).map_or((0, 0), |(r, c)| (r, c.unwrap_or(0)));
        return cell(src, row, col).unwrap_or_else(|| lines.get(row).map_or((0, src.len()), |(from, l)| (*from, from + l.len())));
    }
    let mut picks = path.split('/').filter_map(|p| num(p, 'i')).peekable();
    if picks.peek().is_none() { return (0, src.len()); }
    // Down through the list: each level's items are the lines indented like its first.
    let deep = |l: &str| l.len() - l.trim_start().len();
    let (mut lo, mut hi) = (0, lines.len());
    for n in picks {
        let Some(first) = (lo..hi).find(|i| marker(lines[*i].1).is_some()) else { break };
        let d = deep(lines[first].1);
        let heads: Vec<usize> = (first..hi).filter(|i| marker(lines[*i].1).is_some() && deep(lines[*i].1) <= d).collect();
        let Some(&i) = heads.get(n) else { break };
        // Past the item's own line, for whatever is nested in it.
        (lo, hi) = (i + 1, heads.get(n + 1).copied().unwrap_or(hi));
    }
    let i = lo.saturating_sub(1);
    let end = (lo..hi).find(|k| marker(lines[*k].1).is_some()).unwrap_or(hi).max(i + 1);
    let from = lines[i].0 + marker(lines[i].1).map_or(0, str::len);
    (from, lines[end - 1].0 + lines[end - 1].1.len())
}

/// The byte of `src` that byte `to` of the text drawn from it stands for. `end` stops before markup
/// that closes there instead of going past it.
fn source(src: &str, path: &str, to: usize, end: bool) -> usize {
    if let Some((_, words)) = alert(src) { return alert_source(src, source(&words, path, to, end)); }
    let (from, stop) = piece(src, path);
    if fence(src) { return (from + to).min(stop); }
    let b = src.as_bytes();
    let is = |i: usize, c: u8| i < stop && b[i] == c;
    let mut i = from;
    if from == 0 {
        let n = src.bytes().take_while(|c| *c == b'#').count();
        if n > 0 && is(n, b' ') { i = n + 1; }
    }
    let mut drawn = 0;
    let mut line = true;
    let mut last = i;
    while i < stop {
        if line {
            while is(i, b' ') || is(i, b'>') { i += 1; }
            line = false;
            if i >= stop { break; }
        }
        if end && drawn >= to { break; }
        let c = b[i];
        // A run of formatting marks, or a link's brackets: nothing of it is drawn.
        let run = b[i..stop].iter().take_while(|x| **x == c).count();
        let gap = |x: Option<&u8>| x.is_none_or(u8::is_ascii_whitespace);
        let (l, r) = (i.checked_sub(1).and_then(|k| b.get(k)), b.get(i + run));
        let word = |x: Option<&u8>| x.is_some_and(|x| x.is_ascii_alphanumeric());
        let skip = match c {
            b'*' if !(gap(l) && gap(r)) => run,
            b'_' if !(gap(l) && gap(r)) && !(word(l) && word(r)) => run,
            b'~' if run == 2 => 2,
            b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                if drawn >= to { return i; }
                drawn += 1;
                i += 2;
                last = i;
                continue;
            }
            // A link to a page, and past the page's name when it shows other words.
            b'[' if run == 2 && src[i..stop].contains("]]") => { let end = src[i..stop].find("]]").unwrap_or(0); src[i..i + end].find('|').map_or(2, |n| n + 1) }
            b']' if run >= 2 && src[..i].rfind("[[").is_some_and(|n| !src[n..i].contains("]]")) => 2,
            b'{' if run == 2 && src[i..stop].contains("}}") => 2,
            b'}' if run >= 2 && src[..i].rfind("{{").is_some_and(|n| !src[n..i].contains("}}")) => 2,
            b'[' if src[i..stop].find("](").is_some_and(|n| src[i + n..stop].contains(')')) => 1,
            b']' if is(i + 1, b'(') => src[i..stop].find(')').map_or(1, |n| n + 1),
            _ => 0,
        };
        if skip > 0 { i += skip; continue; }
        // Maths and code are set apart by marks of Rune's own, before and after.
        let tick = "`".repeat(run);
        let close = match c {
            b'$' => src[i + run..stop].find(&src[i..i + run]).map(|n| (i + run * 2 + n, 3)),
            b'`' => src[i + run..stop].find(&tick).map(|n| (i + run * 2 + n, 12)),
            _ => None,
        };
        if let Some((close, pad)) = close {
            let (a, z) = if c == b'`' { (i + run, close - run) } else { (i, close) };
            let len = z - a + pad * 2;
            if to < drawn + len { return a + (to - drawn).saturating_sub(pad).min(z - a); }
            drawn += len;
            i = close;
            last = i;
            continue;
        }
        if drawn >= to { return i; }
        let n = src[i..].chars().next().map_or(1, char::len_utf8);
        drawn += n;
        i += n;
        last = i;
        line = c == b'\n';
    }
    if end { last } else { i.min(stop) }
}

/// The block a text belongs to, and its path from there.
fn owner(path: &str) -> Option<(u64, &str)> {
    let (_, rest) = path.split_once("/sheet/w")?;
    let (id, rest) = rest.split_once('/').unwrap_or((rest, ""));
    Some((id.parse().ok()?, rest))
}
