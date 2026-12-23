//! What of a block is typed in. Plain text is typed as it stands. A table is typed in a cell at a
//! time, and code, math, a diagram or an alert without the marks round it, so the block keeps the
//! look and the size it has when it's only read.

use rune::{Key, KeyEvent, Tx};

use crate::app::App;
use crate::write::Block;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    All,
    /// Between the fences, or the dollars.
    Fence,
    Alert(Alert),
    /// A cell: its line in the source, where 1 is the one with the dashes, and its column.
    Cell(usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alert { Note, Tip, Important, Warning, Caution }

impl Alert {
    pub const ALL: [Alert; 5] = [Alert::Note, Alert::Tip, Alert::Important, Alert::Warning, Alert::Caution];
    pub fn name(self) -> &'static str { ["Note", "Tip", "Important", "Warning", "Caution"][self as usize] }
}

pub fn table(t: &str) -> bool { t.starts_with('|') }
pub fn fence(t: &str) -> bool { t.starts_with("```") || t.starts_with("~~~") }
/// Drawn as something other than its source, so that's typed beside it.
pub fn drawn(t: &str) -> bool { t.starts_with("$$") || t.starts_with("```mermaid") || crate::plug::block(t).is_some() }

/// A quoted line without its mark, and how long that is.
fn quoted(l: &str) -> (usize, &str) {
    let n = l.len() - l.trim_start().len();
    let Some(r) = l[n..].strip_prefix('>') else { return (0, l) };
    match r.strip_prefix(' ') { Some(r) => (n + 2, r), None => (n + 1, r) }
}

/// The kind of an alert, `> [!NOTE]` over quoted lines, and its words.
pub fn alert(t: &str) -> Option<(Alert, String)> {
    if !t.starts_with('>') { return None; }
    let (first, rest) = t.split_once('\n').unwrap_or((t, ""));
    let name = quoted(first).1.trim().strip_prefix("[!")?.strip_suffix(']')?;
    let kind = Alert::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(name))?;
    Some((kind, rest.split('\n').map(|l| quoted(l).1).collect::<Vec<_>>().join("\n")))
}

/// Where byte `at` of an alert's words is in its source.
pub fn alert_source(t: &str, at: usize) -> usize {
    let Some(mut from) = t.find('\n').map(|n| n + 1) else { return t.len() };
    let mut left = at;
    for l in t[from..].split('\n') {
        let (n, words) = quoted(l);
        if left <= words.len() { return from + n + left; }
        left -= words.len() + 1;
        from += l.len() + 1;
    }
    t.len()
}
fn alert_words(t: &str, at: usize) -> usize {
    let Some(mut from) = t.find('\n').map(|n| n + 1) else { return 0 };
    let mut out = 0;
    for l in t[from..].split('\n') {
        let (n, words) = quoted(l);
        if at <= from + l.len() { return out + at.saturating_sub(from + n).min(words.len()); }
        out += words.len() + 1;
        from += l.len() + 1;
    }
    out.saturating_sub(1)
}

/// Where a cell's words are in a table's source.
pub fn cell(t: &str, line: usize, col: usize) -> Option<(usize, usize)> {
    let from: usize = t.split('\n').take(line).map(|l| l.len() + 1).sum();
    let l = t.split('\n').nth(line)?;
    let bars: Vec<usize> = l.match_indices('|').map(|m| m.0).filter(|i| !l[..*i].ends_with('\\')).chain([l.len()]).collect();
    let (a, b) = (bars.get(col)?, bars.get(col + 1)?);
    // Past the last bar there's no cell.
    if *b == l.len() && l[a + 1..].trim().is_empty() { return None; }
    let inner = &l[a + 1..*b];
    let pad = inner.len() - inner.trim_start().len();
    if inner.trim().is_empty() { let p = a + 1 + inner.len().min(1); return Some((from + p, from + p)); }
    Some((from + a + 1 + pad, from + a + 1 + pad + inner.trim().len()))
}

/// Which cell a place in a table's source is in, or the nearest to it.
fn cell_of(t: &str, at: usize) -> (usize, usize) {
    let line = t[..at.min(t.len())].matches('\n').count();
    let line = if line == 1 { if t.split('\n').count() > 2 { 2 } else { 0 } } else { line };
    let col = (0..).take_while(|c| cell(t, line, *c).is_some()).find(|c| cell(t, line, *c).is_some_and(|s| at <= s.1));
    (line, col.unwrap_or_else(|| wide(t).saturating_sub(1)))
}

fn rows(t: &str) -> Vec<Vec<String>> {
    t.split('\n').enumerate().map(|(i, _)| (0..).map_while(|c| cell(t, i, c)).map(|(a, b)| t[a..b].to_owned()).collect()).collect()
}
fn wide(t: &str) -> usize { (0..).take_while(|c| cell(t, 0, *c).is_some()).count() }

fn source(rows: &[Vec<String>]) -> String { rows.iter().map(|r| format!("| {} |", r.join(" | "))).collect::<Vec<_>>().join("\n") }

/// A table where every row has as many cells as the first.
fn even(t: &str) -> String {
    let mut r = rows(t);
    let n = r.first().map_or(1, Vec::len).max(1);
    if r.len() > 1 && r.iter().all(|r| r.len() == n) { return t.to_owned(); }
    if r.len() < 2 { r.push(Vec::new()); }
    for (i, r) in r.iter_mut().enumerate() { r.resize(n, if i == 1 { "---".into() } else { String::new() }); }
    source(&r)
}

/// What can be done to a table's rows and columns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reshape { RowAdd, RowCut, ColAdd, ColCut }

/// A part of a block taken out to be typed in, and what goes back round it.
pub struct Cutout { pub part: Part, head: String, tail: String }

impl Cutout {
    /// All of it, or the part of it at `at`. Gives the words to type in and where the caret goes.
    pub fn of(t: &str, at: usize, whole: bool) -> (Cutout, String, usize) {
        let all = || (Cutout { part: Part::All, head: String::new(), tail: String::new() }, t.to_owned(), at);
        if whole { return all(); }
        if table(t) {
            let (line, col) = cell_of(t, at);
            let Some((a, b)) = cell(t, line, col) else { return all() };
            return (Cutout { part: Part::Cell(line, col), head: t[..a].into(), tail: t[b..].into() }, t[a..b].into(), at.clamp(a, b) - a);
        }
        if let Some((kind, words)) = alert(t) {
            let head = t.split('\n').next().unwrap_or("").to_owned();
            let at = alert_words(t, at);
            return (Cutout { part: Part::Alert(kind), head, tail: String::new() }, words, at);
        }
        let mark = if t.starts_with("$$") { "$$" } else if fence(t) { &t[..3] } else { return all() };
        // Math on one line.
        if mark == "$$" && !t.contains('\n') {
            return if t.len() > 4 && t.ends_with("$$") { (Cutout { part: Part::Fence, head: "$$".into(), tail: "$$".into() }, t[2..t.len() - 2].into(), at.saturating_sub(2).min(t.len() - 4)) } else { all() };
        }
        let (Some(a), Some(b)) = (t.find('\n'), t.rfind('\n')) else { return all() };
        if t[b + 1..].trim() != mark { return all(); }
        let inner = t.get(a + 1..b).unwrap_or("");
        (Cutout { part: Part::Fence, head: t[..=a].into(), tail: t[b..].into() }, inner.into(), at.saturating_sub(a + 1).min(inner.len()))
    }

    /// The whole block with these words in the part.
    pub fn whole(&self, words: &str) -> String {
        match self.part {
            Part::All => words.to_owned(),
            Part::Fence => format!("{}{words}{}", self.head, self.tail),
            Part::Alert(_) => std::iter::once(self.head.clone()).chain(words.split('\n').map(|l| format!("> {l}").trim_end().to_owned())).collect::<Vec<_>>().join("\n"),
            Part::Cell(..) => {
                let mut said = String::new();
                for c in words.replace('\n', " ").chars() { if c == '|' && !said.ends_with('\\') { said.push('\\'); } said.push(c); }
                format!("{}{}{}", self.head, said.trim(), self.tail)
            }
        }
    }

    /// Where a byte of the block is in the part.
    pub fn inside(&self, at: usize) -> usize {
        match self.part { Part::Alert(_) => alert_words(&format!("{}\n", self.head), at), _ => at.saturating_sub(self.head.len()) }
    }
}

/// Whether LaTeX is far enough along to be worth drawing.
pub fn closed(t: &str) -> bool {
    let (mut deep, mut dollars, mut skip) = (0i32, 0, false);
    for c in t.chars() {
        if skip { skip = false; continue; }
        match c { '\\' => skip = true, '{' => deep += 1, '}' => deep -= 1, '$' => dollars += 1, _ => {} }
        if deep < 0 { return false; }
    }
    let n = |w: &str| t.matches(w).count();
    // `\left(`, but not `\leftarrow`.
    let alone = |w: &str| t.match_indices(w).filter(|(i, _)| !t[i + w.len()..].starts_with(|c: char| c.is_ascii_alphabetic())).count();
    !skip && deep == 0 && dollars % 2 == 0 && n("\\begin{") == n("\\end{") && alone("\\left") == alone("\\right")
}

impl App {
    /// Makes sure a table has a cell everywhere before it's typed in. Gives where `at` is now.
    pub fn even_table(&mut self, i: usize, at: usize) -> usize {
        let Some(b) = self.blocks.get_mut(i).filter(|b| table(&b.text)) else { return at };
        let t = even(&b.text);
        if t == b.text { return at; }
        // Bars and spaces move, so a place is kept as its cell and how far into it.
        let (line, col) = cell_of(&b.text, at);
        let into = cell(&b.text, line, col).map_or(0, |(from, to)| at.clamp(from, to) - from);
        b.text = t;
        cell(&b.text, line, col).map_or(at, |(from, to)| (from + into).min(to))
    }

    /// To another cell of the table being typed in.
    fn go_cell(&mut self, line: usize, col: usize, end: bool) -> bool {
        let Some(i) = self.writing_at() else { return false };
        let Some((a, b)) = cell(&self.blocks[i].text, line, col) else { return false };
        self.write(i, if end { b } else { a });
        // What was in the cell is picked, so typing replaces it as it does in a spreadsheet.
        if !end && let Some(w) = &mut self.writing { let n = w.edit.text.len(); w.edit.set_selection(0, n); }
        true
    }

    pub fn writing_at(&self) -> Option<usize> { let w = self.writing.as_ref()?; self.blocks.iter().position(|b| b.id == w.id) }

    /// Adds or takes out the row or column being typed in.
    pub fn reshape(&mut self, how: Reshape) {
        let (Some(i), Some(Part::Cell(line, col))) = (self.writing_at(), self.writing.as_ref().map(|w| w.cut.part)) else { return };
        let mut r = rows(&self.blocks[i].text);
        let n = r[0].len();
        let (mut line, mut col) = (line, col);
        match how {
            Reshape::RowAdd => { line = (line + 1).max(2); r.insert(line.min(r.len()), vec![String::new(); n]); }
            Reshape::RowCut => { if line < 2 || r.len() < 4 { return; } r.remove(line); line = line.min(r.len() - 1); }
            Reshape::ColAdd => { col += 1; for (i, r) in r.iter_mut().enumerate() { r.insert(col.min(r.len()), if i == 1 { "---".into() } else { String::new() }); } }
            Reshape::ColCut => { if n < 2 { return; } for r in &mut r { if col < r.len() { r.remove(col); } } col = col.min(n - 2); }
        }
        let t = source(&r);
        let at = cell(&t, line, col).map_or(0, |c| c.0);
        self.rewrite(i, t, at, false);
    }

    /// Puts other text in the block being typed in and carries on in it, as part of the same step.
    pub fn rewrite(&mut self, i: usize, t: String, at: usize, whole: bool) {
        let Some(before) = self.writing.take().map(|w| w.before) else { return };
        self.blocks[i].text = t;
        self.write_part(i, at, whole);
        if let Some(w) = &mut self.writing { w.before = before; }
        self.sync_text();
    }

    /// Types in the block's own Markdown instead.
    pub fn as_text(&mut self) {
        let (Some(i), Some(w)) = (self.writing_at(), &self.writing) else { return };
        if w.cut.part == Part::All { return; }
        let t = self.blocks[i].text.clone();
        let n = t.len();
        self.rewrite(i, t, n, true);
    }

    /// Keys in a part of a block. `None` leaves the key to the field.
    pub fn part_key(&mut self, i: usize, e: &KeyEvent, tx: &Tx) -> Option<bool> {
        let w = self.writing.as_ref()?;
        let (part, (a, b), t) = (w.cut.part, w.edit.range(), w.edit.text.clone());
        let bare = a == b && !e.mods.shift;
        let edge = |top: bool| tx.input_at_visual_edge("write", top).unwrap_or(if top { !t[..a].contains('\n') } else { !t[b..].contains('\n') });
        if e.key == Key::Enter && e.mods.cmd { self.write_new(i + 1, String::new(), 0); return Some(true); }
        if let Part::Cell(line, col) = part {
            let n = wide(&self.blocks[i].text);
            let lines = self.blocks[i].text.split('\n').count();
            let blank = |a: &App| rows(&a.blocks[i].text).get(line).is_some_and(|r| r.iter().all(|c| c.trim().is_empty()));
            let (up, down) = (if line == 2 { Some(0) } else { line.checked_sub(1) }, Some(if line == 0 { 2 } else { line + 1 }).filter(|l| *l < lines));
            match e.key {
                Key::Tab if e.mods.shift => { if col > 0 { self.go_cell(line, col - 1, false); } else if let Some(l) = up { self.go_cell(l, n - 1, false); } }
                Key::Tab => {
                    if col + 1 < n { self.go_cell(line, col + 1, false); }
                    else if let Some(l) = down { self.go_cell(l, 0, false); }
                    else { self.reshape(Reshape::RowAdd); let l = self.blocks[i].text.split('\n').count() - 1; self.go_cell(l, 0, false); }
                }
                Key::Enter if e.mods.shift => { if let Some(l) = up { self.go_cell(l, col, false); } }
                Key::Enter => match down {
                    Some(l) => { self.go_cell(l, col, false); }
                    // Enter on an empty last row leaves the table, as it does a list.
                    None if line > 2 && blank(self) => {
                        self.reshape(Reshape::RowCut);
                        self.write_new(i + 1, String::new(), 0);
                    }
                    None => self.reshape(Reshape::RowAdd),
                },
                Key::Up if bare => match up { Some(l) => { self.go_cell(l, col, true); } None => return self.beside(i, true) },
                Key::Down if bare => match down { Some(l) => { self.go_cell(l, col, true); } None => return self.beside(i, false) },
                Key::Left if bare && a == 0 && !e.mods.alt => { if col > 0 { self.go_cell(line, col - 1, true); } else if let Some(l) = up { self.go_cell(l, n - 1, true); } }
                Key::Right if bare && b == t.len() && !e.mods.alt => {
                    let to = if col + 1 < n { Some((line, col + 1)) } else { down.map(|l| (l, 0)) };
                    if let Some((l, c)) = to { self.go_cell(l, c, true); if let Some(w) = &mut self.writing { w.edit.set_caret(0); } }
                }
                Key::Backspace if bare && a == 0 => if line > 2 && blank(self) { self.reshape(Reshape::RowCut); self.go_cell(line - 1, n - 1, true); },
                _ => return Some(false),
            }
            return Some(true);
        }
        match e.key {
            Key::Up if bare && !e.mods.alt && edge(true) => self.beside(i, true),
            Key::Down if bare && !e.mods.alt && edge(false) => self.beside(i, false),
            Key::Tab if part == Part::Fence => {
                if let Some(w) = &mut self.writing { w.edit.insert("  "); }
                self.wrote();
                Some(true)
            }
            // An empty line at the end leaves an alert.
            Key::Enter if matches!(part, Part::Alert(_)) && !e.mods.shift && bare && a == t.len() && t.ends_with('\n') => {
                if let Some(w) = &mut self.writing { w.edit.replace_text(t.trim_end().to_owned()); }
                self.wrote();
                self.write_new(i + 1, String::new(), 0);
                Some(true)
            }
            Key::Backspace if a == b && a == 0 => {
                if t.trim().is_empty() { self.rewrite(i, String::new(), 0, true); } else { self.as_text(); }
                Some(true)
            }
            _ => Some(false),
        }
    }

    /// Out of a block to the one above or below it.
    fn beside(&mut self, i: usize, up: bool) -> Option<bool> {
        let words = |b: &Block| crate::write::embed(&b.text).is_none();
        if up {
            let Some(j) = (0..i).rev().find(|j| words(&self.blocks[*j])) else { return Some(false) };
            self.write(j, usize::MAX);
        } else {
            match (i + 1..self.blocks.len()).find(|j| words(&self.blocks[*j])) { Some(j) => self.write(j, 0), None => self.write_end() }
        }
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "| a | bb |\n|---|---|\n| c |  |\n| $x$ | d\\|e |";

    #[test]
    fn every_part_goes_back_where_it_came_from() {
        for t in [T, "```rust\nlet a;\n\nb\n```", "$$\nx^2\n$$", "$$x$$", "$$\n\n$$", "> [!NOTE]\n> one\n> two", "```\n\n```", "plain", "```\nnever closed"] {
            for at in 0..=t.len() {
                let (c, words, caret) = Cutout::of(t, at, false);
                assert_eq!(c.whole(&words), t, "{at}");
                assert!(caret <= words.len(), "{t} {at}");
            }
        }
    }

    #[test]
    fn a_cell_is_found_by_where_it_is() {
        let at = |s: &str| { let (c, w, _) = Cutout::of(T, T.find(s).unwrap(), false); (c.part, w) };
        assert_eq!(at("bb"), (Part::Cell(0, 1), "bb".into()));
        assert_eq!(at("$x$"), (Part::Cell(3, 0), "$x$".into()));
        assert_eq!(at("d\\|e"), (Part::Cell(3, 1), "d\\|e".into()));
        let (c, ..) = Cutout::of(T, T.find("$x$").unwrap(), false);
        assert!(c.whole("a|b\nc").ends_with("| a\\|b c | d\\|e |"));
        assert_eq!(even("| a | b |\n|---|---|\n| c |"), "| a | b |\n| --- | --- |\n| c |  |");
    }

    #[test]
    fn alerts_read_their_kind_and_words() {
        let t = "> [!warning]\n> one\n>two";
        assert_eq!(alert(t), Some((Alert::Warning, "one\ntwo".into())));
        assert_eq!(&t[alert_source(t, 4)..], "two");
        assert_eq!(alert("> plain"), None);
        assert_eq!(alert("> [!odd]\n> x"), None);
    }

    #[test]
    fn half_typed_math_waits() {
        for t in [r"\frac{1}{2}", r"\left( x \right)", r"a \leftarrow b", ""] { assert!(closed(t), "{t}"); }
        for t in [r"\frac{1}{", r"\left( x", r"\begin{a}", "x\\", "a $x"] { assert!(!closed(t), "{t}"); }
    }
}
