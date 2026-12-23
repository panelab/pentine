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

impl App {
    fn place(&self, id: u64) -> Option<usize> { self.blocks.iter().position(|b| b.id == id) }

    /// The first and last block of what's picked.
    pub fn span_blocks(&self) -> Option<(usize, usize)> {
        let s = self.span.as_ref()?;
        Some((self.place(s.from.0)?, self.place(s.to.0)?))
    }

    /// Whether the pointer is over the page's words with nothing on top, so a press is theirs.
    pub fn over_words(&self, w: P) -> bool {
        let c = self.page().column();
        self.tool == Tool::Select && !self.space && w[0] > c.text_x() - 12.0 && w[0] < c.text_x() + c.text_w() + 12.0 && self.tops().is_some_and(|t| w[1] >= t[0])
    }

    /// Rune picked, or let go of, some of the text.
    pub fn text_picked(&mut self, c: &SelectionChange, tx: &mut Tx) {
        if c.started() {
            self.finish_edit();
            self.sel.clear();
            self.grid = None;
        }
        let Some(sel) = c.selection() else {
            if self.span.as_ref().is_some_and(|s| s.whole.is_none()) { self.span = None; }
            self.edge = 0.0;
            return;
        };
        if !c.dragging() { self.edge = 0.0; }
        if c.dragging() && !self.reading.get() && self.span.is_none() { tx.clear_text_selection(); return; }
        let texts: Vec<_> = sel.texts().iter().filter(|t| t.is_selected()).collect();
        let (Some(a), Some(b)) = (texts.first(), texts.last()) else { return };
        let (Some((i, p)), Some((j, q))) = (owner(a.path()), owner(b.path())) else { return };
        let (Some(from), Some(to)) = (self.place(i).map(|i| &self.blocks[i].text), self.place(j).map(|j| &self.blocks[j].text)) else { return };
        let several = texts.len() > 1;
        let mut start = source(from, p, a.range().start, false);
        let mut stop = source(to, q, b.range().end, true);
        if several && a.range().start == 0 && !fence(from) && !table(from) { start = from[..start].rfind('\n').map_or(0, |n| n + 1); }
        if several && i != j && a.range().start == 0 && (fence(from) || table(from)) { start = 0; }
        if several && b.range().end == b.len() { stop = if i != j && (fence(to) || table(to)) { to.len() } else { to[stop..].find('\n').map_or(to.len(), |n| stop + n) }; }
        if i == j && stop < start { stop = start; }
        self.span = Some(Span { from: (i, start), to: (j, stop), whole: None });
    }

    /// A press on the words that wasn't a drag: puts the caret exactly there.
    pub fn press_words(&mut self, tx: &mut Tx) {
        let Some(p) = tx.press_point() else { return };
        let c = self.page().column();
        let at = [c.x + p.x, c.y + p.y];
        self.pointer = at;
        (self.menu, self.setup_open, self.new_menu, self.grid) = (None, false, false, None);
        self.stop();
        if tx.mods().shift {
            let from = self.writing.as_ref().map(|w| w.id).or_else(|| self.span.as_ref().map(|s| s.whole.unwrap_or(s.from.0)));
            if let (Some(from), Some(to)) = (from, self.block_near(at[1])) { self.pick_blocks(from, to, tx); return; }
        }
        self.span = None;
        tx.clear_text_selection();
        // A box to tick, or past the end of the text.
        if self.click_text(at, false) { crate::board::focus_open(self, tx); return; }
        // A block from a plugin opens its form wherever it's pressed.
        if let Some(i) = self.block_near(at[1]).and_then(|b| self.place(b)).filter(|i| crate::plug::block(&self.blocks[*i].text).is_some()) {
            self.write(i, usize::MAX);
            crate::board::focus_open(self, tx);
            return;
        }
        // A cell has no words to land on when it's empty.
        if self.block_near(at[1]).and_then(|b| self.place(b)).is_some_and(|i| table(&self.blocks[i].text)) {
            tx.elements_at_in("sheet", p.window_x, p.window_y, move |s: &mut App, over: Vec<rune::Picked>, tx: &mut Tx| {
                let hit = over.iter().find_map(|x| {
                    let (id, path) = owner(x.path.as_str())?;
                    let i = s.place(id)?;
                    let (line, col) = place_in(path)?;
                    Some((i, cell(&s.blocks[i].text, line, col?)?))
                });
                if let Some((i, (_, end))) = hit { s.write(i, end); } else { s.guess_caret(at); }
                if let Some(w) = &mut s.writing && !matches!(w.cut.part, Part::Cell(..)) { w.edit.set_caret(w.edit.text.len()); }
                crate::board::focus_open(s, tx);
            });
            return;
        }
        tx.text_at_in("sheet", p.window_x, p.window_y, true, move |s: &mut App, hit: Option<TextHit>, tx: &mut Tx| {
            let found = hit.as_ref().and_then(|h| { let (id, path) = owner(h.path())?; let i = s.place(id)?; Some((i, source(&s.blocks[i].text, path, h.offset(), true))) });
            match found.filter(|(i, _)| s.block_near(at[1]).is_some_and(|b| s.place(b) == Some(*i))) {
                Some((i, caret)) => { s.write(i, caret); s.clicked = Some((std::time::Instant::now(), caret, 1)); }
                None => s.guess_caret(at),
            }
            crate::board::focus_open(s, tx);
        });
    }

    /// A press in the field being typed in. The click that opened it went to the drawn words, so the
    /// one after is the field's first, and has to be told it's a second. True when it took the press.
    pub fn press_field(&mut self, at: Option<usize>) -> bool {
        self.held = true;
        let (Some((when, was, n)), Some(at), Some(w)) = (self.clicked.take(), at, &mut self.writing) else { return false };
        if when.elapsed().as_millis() > 450 || at.abs_diff(was) > 2 { return false; }
        let t = &w.edit.text;
        let part = |c: char| if n == 1 { c.is_alphanumeric() || c == '_' || c == '\'' } else { c != '\n' };
        let from = t[..at].char_indices().rev().take_while(|c| part(c.1)).last().map_or(at, |c| c.0);
        let to = at + t[at..].chars().take_while(|c| part(*c)).map(char::len_utf8).sum::<usize>();
        w.edit.set_selection(from, to);
        self.held = false;
        if n == 1 { self.clicked = Some((std::time::Instant::now(), at, 2)); }
        true
    }

    /// The block at a height of the board, or the nearest one.
    fn block_near(&self, y: f32) -> Option<u64> {
        let t = self.tops()?;
        let i = t.windows(2).position(|w| y < w[1]).unwrap_or(self.blocks.len().saturating_sub(1));
        self.blocks.get(i).map(|b| b.id)
    }

    /// The blocks of text a box drawn from `at` to `to` reaches, if any of them has words.
    pub fn boxed_text(&self, at: P, to: P) -> Option<Span> {
        let (r, c, tops) = (Rect::between(at, to), self.page().column(), self.tops()?);
        if r.right() < c.text_x() || r.x > c.text_x() + c.text_w() { return None; }
        let hit = |i: usize| r.bottom() > tops[i] && r.y < tops[i + 1] - GAP;
        let (i, j) = ((0..self.blocks.len()).find(|i| hit(*i))?, (0..self.blocks.len()).rfind(|i| hit(*i))?);
        // A box round a graph alone picks the graph.
        if self.blocks[i..=j].iter().all(|b| embed(&b.text).is_some()) { return None; }
        let (a, b) = (&self.blocks[i], &self.blocks[j]);
        Some(Span { from: (a.id, 0), to: (b.id, b.text.len()), whole: Some(if at[1] <= to[1] { a.id } else { b.id }) })
    }

    /// Picks every block from one to another.
    pub fn pick_blocks(&mut self, anchor: u64, to: u64, tx: &mut Tx) {
        let next = (self.place(anchor), self.place(to));
        self.finish_edit();
        tx.blur();
        tx.clear_text_selection();
        self.sel.clear();
        // Typing over can leave the block it began in empty, and gone.
        let last = self.blocks.len().saturating_sub(1);
        let (Some(a), Some(b)) = (self.place(anchor).or(next.0.map(|i| i.min(last))), self.place(to).or(next.1.map(|i| i.min(last)))) else { return };
        if self.blocks.is_empty() { return; }
        let (i, j) = (a.min(b), a.max(b));
        self.span = Some(Span { from: (self.blocks[i].id, 0), to: (self.blocks[j].id, self.blocks[j].text.len()), whole: Some(self.blocks[a].id) });
    }

    /// The pointer moved. When it's dragging out of the block I'm typing in, that picks blocks.
    pub fn sweep(&mut self, pressing: bool, y: f32, tx: &mut Tx) -> bool {
        if !pressing { (self.sweeping, self.held) = (false, false); return false; }
        if self.span.as_ref().is_some_and(|s| s.whole.is_none()) {
            // Near the top or bottom, the page comes along.
            let h = self.pane.get()[1];
            self.edge = if y < 28.0 { (28.0 - y).min(40.0) } else if y > h - 28.0 { -(y - h + 28.0).min(40.0) } else { 0.0 };
            if self.edge != 0.0 { tx.wake_after(std::time::Duration::from_millis(16)); }
            return false;
        }
        let from = match (&self.writing, &self.span) {
            (Some(w), _) if self.held => w.id,
            (None, Some(Span { whole: Some(a), .. })) if self.sweeping => *a,
            _ => return false,
        };
        let Some(to) = self.block_near(self.pointer[1]) else { return false };
        if self.writing.is_some() && to == from { return false; }
        self.sweeping = true;
        self.pick_blocks(from, to, tx);
        true
    }

    /// Everything on the page: its text and its shapes.
    pub fn pick_all(&mut self, tx: &mut Tx) {
        if let (Some(a), Some(b)) = (self.blocks.first().map(|b| b.id), self.blocks.last().map(|b| b.id)) { self.pick_blocks(a, b, tx); }
        self.select_all();
    }

    /// The Markdown that's picked.
    pub fn span_text(&self) -> Option<String> {
        let (s, (i, j)) = (self.span.as_ref()?, self.span_blocks()?);
        let cut = |k: usize| {
            let t = &self.blocks[k].text;
            t.get(if k == i { s.from.1.min(t.len()) } else { 0 }..if k == j { s.to.1.min(t.len()) } else { t.len() }).unwrap_or("").to_owned()
        };
        Some((i..=j).map(cut).collect::<Vec<_>>().join("\n\n"))
    }

    /// Copies what's picked: its words for anywhere, and with its graphs and tables for here.
    pub fn copy_span(&mut self) -> Option<String> {
        let full = self.span_text()?;
        let words = full.split("\n\n").filter(|t| embed(t).is_none()).collect::<Vec<_>>().join("\n\n");
        let (i, j) = self.span_blocks()?;
        let mut ids: Vec<Id> = self.blocks[i..=j].iter().filter_map(|b| embed(&b.text)).collect();
        ids.extend(self.sel.iter().filter(|id| self.embedded(**id).is_none()));
        let shapes: Vec<Rc<Shape>> = self.page().shapes.iter().filter(|s| ids.contains(&s.id)).cloned().collect();
        // A page of nothing but shapes copies as they do.
        if words.trim().is_empty() && !shapes.is_empty() { self.sel = ids; return self.copy(); }
        self.cut = (!shapes.is_empty()).then(|| Cut { words: words.clone(), full, shapes });
        Some(words)
    }

    /// What was copied with shapes in it, when that's still what the clipboard has: they come in as
    /// new ones, and the text names them.
    pub fn uncut(&mut self, text: &str) -> Option<(String, Vec<Rc<Shape>>)> {
        let c = self.cut.as_ref().filter(|c| c.words.replace('\r', "") == text.replace('\r', ""))?;
        let (mut full, shapes) = (c.full.clone(), c.shapes.clone());
        let new = self.copies(&shapes, [0.0, 0.0]);
        for (a, b) in shapes.iter().zip(&new) { full = full.replace(&format!("[[{}]]", a.id), &format!("[[{}]]", b.id)); }
        Some((full, new))
    }

    /// Puts words in place of what's picked and leaves the caret after them, as one step to undo.
    pub fn type_over(&mut self, with: &str, new: Vec<Rc<Shape>>, tx: &mut Tx) {
        let (Some(s), Some((i, j))) = (self.span.clone(), self.span_blocks()) else { return };
        self.span = None;
        let before = self.snapshot();
        let mut gone: Vec<Id> = self.blocks[i..=j].iter().filter_map(|b| embed(&b.text)).collect();
        gone.append(&mut self.sel);
        let (a, b) = (&self.blocks[i].text, &self.blocks[j].text);
        let (from, to) = (s.from.1.min(a.len()), s.to.1.min(b.len()));
        let (mut head, mut tail) = (a.get(..from).unwrap_or("").to_owned(), b.get(to..).unwrap_or("").to_owned());
        let mut rest = None;
        if i == j && table(a) {
            // Out of a table go the words, not its lines.
            let kept: String = a.get(from..to).unwrap_or("").split('\n').map(|l| if l.contains("---") { l.to_owned() } else { l.chars().filter(|c| *c == '|').collect::<Vec<_>>().iter().map(|_| " | ").collect::<String>().trim_matches(' ').to_owned() }).collect::<Vec<_>>().join("\n");
            tail = kept + &tail;
        } else if i != j {
            if fence(a) && from > 0 && from < a.len() { head = format!("{}\n{}", head.trim_end(), &a[..3]); rest = Some(tail.clone()); tail.clear(); }
            if fence(b) && to < b.len() && to > 0 { rest = Some(format!("{}\n{}", b.lines().next().unwrap_or("```"), tail.trim_start_matches('\n'))); tail.clear(); }
        }
        let kept = i != j && fence(a) && from > 0;
        let caret = head.len() + with.len();
        self.blocks.drain(i + 1..=j);
        self.blocks[i] = Block::new(if kept { head } else { head + with + &tail });
        let mut at = i;
        if kept { at += 1; self.blocks.insert(at, Block::new(with)); }
        if let Some(r) = rest.filter(|r| !r.trim().is_empty()) { self.blocks.insert(at + 1, Block::new(r)); }
        let id = self.blocks[at].id;
        if !gone.is_empty() { self.remove(&gone.into_iter().collect()); }
        self.page_mut().shapes.extend(new);
        self.sync_text();
        if let Some(at) = self.place(id) { self.write(at, if kept { with.len() } else { caret }); }
        if let Some(w) = &mut self.writing { w.before = before; }
        self.touch();
        tx.clear_text_selection();
        tx.focus("write", false);
    }

    /// Keys while text is picked. True when it took one.
    pub fn span_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some((i, j)) = self.span_blocks() else { self.span = None; return false };
        let whole = self.span.as_ref().and_then(|s| s.whole);
        match &e.key {
            Key::Command(c) => match c.to_ascii_lowercase() {
                'c' => if let Some(t) = self.copy_span() { tx.copy(t); },
                'x' => if let Some(t) = self.copy_span() { tx.copy(t); self.type_over("", Vec::new(), tx); },
                'v' => crate::ui::paste(e.mods.shift, tx),
                'a' => self.pick_all(tx),
                k @ ('b' | 'i' | 'e') if i == j && whole.is_none() => self.mark_picked(k, tx),
                _ => return false,
            },
            Key::Escape => { self.span = None; self.sel.clear(); tx.clear_text_selection(); }
            Key::Delete | Key::Backspace => self.type_over("", Vec::new(), tx),
            Key::Enter => {
                // What's after goes to a block of its own.
                self.type_over("\n\n", Vec::new(), tx);
                let i = self.writing.as_ref().and_then(|w| self.place(w.id)).unwrap_or(i);
                self.finish_write();
                let n = (i + 1).min(self.blocks.len());
                if n < self.blocks.len() { self.write(n, 0); } else { self.write_end(); }
                tx.focus("write", false);
            }
            Key::Up | Key::Down if e.mods.shift => {
                let Some(a) = whole.and_then(|a| self.place(a)) else { return false };
                let b = if a == i { j } else { i };
                let b = if e.key == Key::Up { b.saturating_sub(1) } else { (b + 1).min(self.blocks.len() - 1) };
                self.pick_blocks(self.blocks[a].id, self.blocks[b].id, tx);
            }
            Key::Up | Key::Left | Key::Down | Key::Right if !e.mods.shift => {
                let first = matches!(e.key, Key::Up | Key::Left);
                let at = self.span.take().map(|s| if first { s.from.1 } else { s.to.1 }).unwrap_or(0);
                tx.clear_text_selection();
                self.write(if first { i } else { j }, at);
                tx.focus("write", false);
            }
            Key::Text(t) if !e.mods.cmd && !e.mods.alt && !e.mods.ctrl => self.type_over(t, Vec::new(), tx),
            _ => return false,
        }
        true
    }

    /// Opens the block what's picked is in with it picked there, then marks it.
    fn mark_picked(&mut self, k: char, tx: &mut Tx) {
        let (Some((i, _)), Some(s)) = (self.span_blocks(), self.span.take()) else { return };
        self.write(i, s.to.1);
        if let Some(w) = &mut self.writing { let (a, b) = (w.cut.inside(s.from.1), w.cut.inside(s.to.1)); w.edit.set_selection(a.min(w.edit.text.len()), b.min(w.edit.text.len())); }
        self.embolden(k);
        tx.clear_text_selection();
        tx.focus("write", false);
    }

    /// Bold, italic or code round what's picked in the field, or off it again.
    pub fn embolden(&mut self, k: char) {
        let m = match k { 'b' => "**", 'i' => "*", _ => "`" };
        let Some(w) = &mut self.writing else { return };
        let (a, b) = w.edit.range();
        let t = w.edit.text.clone();
        let n = m.len();
        let bare = |x: &str| k != 'i' || !x.contains("**");
        let (s, from, to) = if a >= n && t.get(a - n..a) == Some(m) && t.get(b..b + n) == Some(m) && bare(&t[(a - n).saturating_sub(1)..a]) {
            (format!("{}{}{}", &t[..a - n], &t[a..b], &t[b + n..]), a - n, b - n)
        } else {
            (format!("{}{m}{}{m}{}", &t[..a], &t[a..b], &t[b..]), a + n, b + n)
        };
        w.edit.replace_text(s);
        w.edit.set_selection(from, to);
        self.wrote();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_text_leads_back_to_its_source() {
        let at = |src: &str, path: &str, n: usize| source(src, path, n, false);
        assert_eq!(at("# Head **one**", "k/b0", 0), 2);
        assert_eq!(at("# Head **one**", "k/b0", 5), 9);
        assert_eq!(source("# Head **one**", "k/b0", 8, true), 12);
        // `$x^2$` is drawn with three bytes either side, code with twelve.
        assert_eq!(at("a $x^2$ fox", "k/b0", 14), 8);
        assert_eq!(at("a `co` b", "k/b0", 29), 7);
        assert_eq!(at("see [the site](http://a.b) now", "k/b0", 4), 5);
        assert_eq!(at("see [the site](http://a.b) now", "k/b0", 13), 27);
        assert_eq!(at("2 * 3 snake_case", "k/b0", 6), 6);
        let list = "- first\n  - nested **b** x\n- [ ] second\n- third";
        assert_eq!(&list[at(list, "k/b0/i0/#1/b0", 0)..][..5], "first");
        assert_eq!(&list[at(list, "k/b0/i0/#1/b1/i0/#1/b0", 7)..][..1], "b");
        assert_eq!(&list[at(list, "k/b0/i1/#1/b0", 0)..][..6], "second");
        assert_eq!(&list[at(list, "k/b0/i2/#1/b0", 2)..], "ird");
        let t = "| a | bb |\n|---|---|\n| c | dd |";
        assert_eq!(&t[at(t, "k/b0/r0/c1/#0", 1)..][..1], "d");
        assert_eq!(at("> one\n> two", "k/b0/#1/b0", 4), 8);
        assert_eq!(at("```rust\nlet a;\n```", "k/b0/#0/#0", 4), 12);
    }
}
