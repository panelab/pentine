//! The page's text: Markdown split into blocks, each typed into where it stands while the rest
//! stays rendered. A `[[id]]` block makes room in the text for a graph, sheet, chart or image, and
//! ink drawn over words follows them when text above grows.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Color, Cx, El, Key, KeyEvent, Shape as Path, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
use rune_kit::math;

use crate::app::{App, Gesture, Snapshot, Tool};
use crate::board::{CODE, TABLE, TABLE_Y, far, field, inked, md, plate};
use crate::geom::Rect;
use crate::graph;
use crate::kanban;
use crate::grid::{self, Grid};
use crate::model::*;
use crate::part::{Alert, Cutout, Part, alert, closed, drawn, fence, table};
use crate::theme::*;
use crate::plug::{self, Made};
use crate::block::{self, Form, Spot};

const TOP: f32 = 52.0;
const FOOT: f32 = 140.0;
pub const GAP: f32 = 10.0;
const LEAST_H: f32 = 1040.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Block { pub id: u64, pub text: String }

impl Block { pub fn new(text: impl Into<String>) -> Block { Block { id: new_id(), text: text.into() } } }

pub struct Writing {
    pub id: u64,
    pub edit: TextEdit,
    pub before: Snapshot,
    /// Which line of the slash menu is lit.
    pub pick: usize,
    /// What of the block the field has.
    pub cut: Cutout,
    /// The block as it's drawn while it's typed: a table as it was when I came to the cell, math
    /// and diagrams as they last made sense.
    pub shown: String,
    /// The form for a plugin's block.
    pub form: Option<Form>,
    /// When what's typed gets drawn, if that's still to come.
    due: Option<Instant>,
    /// Escape put the names away for the link that starts here.
    hush: Option<usize>,
    /// How the block read and how tall it was before.
    was: (String, f32),
}

impl Writing {
    /// The whole block, with what's typed in it.
    pub fn whole(&self) -> String { self.cut.whole(&self.edit.text) }
}

/// How long math gets to render out of sight before it takes the old one's place.
const RENDER: Duration = Duration::from_millis(60);

/// The block a loose shape sits over, how far below its top, and where that last put the shape.
pub struct Anchor { block: u64, dy: f32, y: f32 }

/// The shape a `[[id]]` block makes room for. A short number is a page's name, like `[[2024]]`.
pub fn embed(text: &str) -> Option<Id> { text.trim().strip_prefix("[[")?.strip_suffix("]]")?.parse().ok().filter(|id| *id > 99_999_999) }

pub fn docks(k: &Kind) -> bool { matches!(k, Kind::Plot { .. } | Kind::Sheet { .. } | Kind::Chart { .. } | Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. } | Kind::Kanban { .. } | Kind::Sound { .. }) }

fn is_item(t: &str) -> bool { marker(t).is_some() }

/// A list line's indent and bullet, `  - [ ] ` or `3. `.
pub fn marker(t: &str) -> Option<&str> {
    let body = t.trim_start();
    let pad = t.len() - body.len();
    for b in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] { if body.starts_with(b) { return Some(&t[..pad + b.len()]); } }
    let n = body.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && body[n..].starts_with(". ")).then(|| &t[..pad + n + 2])
}

/// Markdown split into the pieces that are edited one at a time.
pub fn split(note: &str) -> Vec<String> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut kind = ' ';
    let mut lines = note.lines();
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.is_empty() { kind = ' '; continue; }
        let fence = ["```", "~~~", "$$", "<!--"].into_iter().find(|f| t.starts_with(f));
        let end = |f: &'static str| if f == "<!--" { "-->" } else { f };
        if let Some(f) = fence && !(matches!(f, "$$" | "<!--") && t.len() > 3 && t.ends_with(end(f))) {
            let mut run = vec![line];
            for l in lines.by_ref() {
                run.push(l);
                if l.trim().ends_with(end(f)) { break; }
            }
            out.push(run);
            kind = ' ';
            continue;
        }
        let k = if fence.is_some() || t.starts_with('#') || t == "---" || embed(t).is_some() || split_card(t).is_some() { '1' }
            else if t.starts_with('|') { '|' } else if t.starts_with('>') { '>' }
            else if is_item(t) || (kind == '-' && line.starts_with(' ')) { '-' } else { 'p' };
        match out.last_mut() {
            Some(run) if k == kind && k != '1' => run.push(line),
            _ => out.push(vec![line]),
        }
        kind = k;
    }
    out.into_iter().map(|r| r.join("\n")).collect()
}

/// A line of the slash menu: its name, what else finds it, and what it puts in.
pub struct Slash { name: &'static str, also: &'static str, put: Put }
enum Put { Text(&'static str), Shape(fn(&App) -> Kind), Do(fn(&mut App, &mut Tx)) }

/// `¦` marks where the caret goes.
const SLASHES: [Slash; 37] = [
    Slash { name: "Table", also: "sheet excel spreadsheet grid", put: Put::Shape(|a| grid::fresh(a.next_sheet_name())) },
    Slash { name: "Graph", also: "plot function curve", put: Put::Shape(|_| graph::fresh()) },
    Slash { name: "Kanban board", also: "tasks todo lanes project", put: Put::Shape(|_| kanban::fresh("Board")) },
    Slash { name: "Picture or video", also: "image photo upload file media film", put: Put::Do(|a, tx| a.choose_files(tx)) },
    Slash { name: "YouTube", also: "video film vimeo embed", put: Put::Do(|a, tx| a.ask(tx)) },
    Slash { name: "Website", also: "link url page bookmark embed web", put: Put::Do(|a, tx| a.ask(tx)) },
    Slash { name: "Math", also: "latex equation formula", put: Put::Text("$$\n¦\n$$") },
    Slash { name: "Diagram", also: "mermaid flowchart", put: Put::Text("```mermaid\nflowchart LR\n  A[¦Start] --> B[Next]\n```") },
    Slash { name: "Flashcard", also: "question answer review", put: Put::Text("¦ :: ") },
    Slash { name: "Link to a page", also: "wiki reference note connect", put: Put::Text("[[¦") },
    Slash { name: "Words to recall", also: "blank cloze fill in hide flashcard", put: Put::Text("The answer is {{¦here}}") },
    Slash { name: "Heading 1", also: "title h1", put: Put::Text("# ¦") },
    Slash { name: "Heading 2", also: "section h2", put: Put::Text("## ¦") },
    Slash { name: "Heading 3", also: "h3", put: Put::Text("### ¦") },
    Slash { name: "To-do", also: "task checkbox", put: Put::Text("- [ ] ¦") },
    Slash { name: "Bullet list", also: "ul", put: Put::Text("- ¦") },
    Slash { name: "Numbered list", also: "ol", put: Put::Text("1. ¦") },
    Slash { name: "Quote", also: "", put: Put::Text("> ¦") },
    Slash { name: "Note", also: "alert callout info", put: Put::Text("> [!NOTE]\n> ¦") },
    Slash { name: "Tip", also: "alert callout hint", put: Put::Text("> [!TIP]\n> ¦") },
    Slash { name: "Important", also: "alert callout", put: Put::Text("> [!IMPORTANT]\n> ¦") },
    Slash { name: "Warning", also: "alert callout careful", put: Put::Text("> [!WARNING]\n> ¦") },
    Slash { name: "Caution", also: "alert callout danger", put: Put::Text("> [!CAUTION]\n> ¦") },
    Slash { name: "Code", also: "program rust python", put: Put::Text("```python\n¦\n```") },
    Slash { name: "Sequence diagram", also: "mermaid", put: Put::Text("```mermaid\nsequenceDiagram\n  Me->>Server: ¦ask\n  Server-->>Me: answer\n```") },
    Slash { name: "Mind map", also: "mermaid tree", put: Put::Text("```mermaid\nmindmap\n  root((¦Topic))\n    One\n      Detail\n    Two\n    Three\n```") },
    Slash { name: "State diagram", also: "mermaid machine", put: Put::Text("```mermaid\nstateDiagram-v2\n  [*] --> ¦Draft\n  Draft --> Review: submit\n  Review --> Draft: changes\n  Review --> [*]: approve\n```") },
    Slash { name: "Class diagram", also: "mermaid uml types", put: Put::Text("```mermaid\nclassDiagram\n  class ¦Animal {\n    +name\n    +eat()\n  }\n  Animal <|-- Dog\n  Animal <|-- Cat\n```") },
    Slash { name: "Database tables", also: "mermaid er entity relationship", put: Put::Text("```mermaid\nerDiagram\n  USER ||--o{ POST : ¦writes\n  USER {\n    int id PK\n    string name\n  }\n  POST {\n    int id PK\n    int user_id FK\n  }\n```") },
    Slash { name: "Gantt chart", also: "mermaid schedule plan project", put: Put::Text("```mermaid\ngantt\n  dateFormat YYYY-MM-DD\n  section ¦Plan\n  Read :a, 2026-01-05, 4d\n  Practise :b, after a, 5d\n  Test :after b, 1d\n```") },
    Slash { name: "Git graph", also: "mermaid branch commit", put: Put::Text("```mermaid\ngitGraph\n  commit id: \"¦start\"\n  branch feature\n  commit\n  checkout main\n  merge feature\n```") },
    Slash { name: "Sankey diagram", also: "mermaid flow energy", put: Put::Text("```mermaid\nsankey-beta\n¦Sun,Plants,60\nPlants,Animals,20\nPlants,Heat,40\n```") },
    Slash { name: "New slide", also: "present page break divider", put: Put::Text("---\n\n## ¦") },
    Slash { name: "Slide layout", also: "present cover center two columns background transition", put: Put::Text("---\nlayout: ¦two-cols\n---") },
    Slash { name: "Speaker notes", also: "present slide comment", put: Put::Text("<!-- ¦ -->") },
    Slash { name: "Pause", also: "present slide click reveal step", put: Put::Text("+++¦") },
    Slash { name: "Divider", also: "line rule", put: Put::Text("---¦") },
];

/// The blocks at the top of the menu before anything's typed to find one.
const FIRST: usize = 8;

/// Something the slash menu can put in.
#[derive(Clone)]
pub enum Entry { Own(&'static Slash), Made(Rc<Made>), Browse, Page(String, bool) }

impl Entry {
    fn name(&self) -> &str { match self { Entry::Own(s) => s.name, Entry::Made(m) => &m.title, Entry::Browse => "Browse every block", Entry::Page(n, _) => n } }
    fn also(&self) -> &str { match self { Entry::Own(s) => s.also, Entry::Made(m) => &m.also, Entry::Browse => "plugins gallery", Entry::Page(..) => "" } }
    fn group(&self) -> &str { match self { Entry::Made(m) => &m.group, Entry::Page(_, true) => "New page", _ => "" } }
    /// How well it goes with what's typed, less being better.
    fn suits(&self, q: &str) -> Option<usize> {
        let n = self.name().to_lowercase();
        if n.starts_with(q) { Some(0) } else if n.split(' ').any(|w| w.starts_with(q)) { Some(1) } else if self.also().split(' ').any(|w| w.starts_with(q)) { Some(2) }
        else if n.contains(q) || self.also().contains(q) || self.group().to_lowercase().starts_with(q) { Some(3) } else { None }
    }
}

impl App {
    pub fn load_text(&mut self) {
        self.blocks = split(&self.page().note).into_iter().map(Block::new).collect();
        self.span = None;
        self.writing = None;
        self.heights.borrow_mut().clear();
        self.anchors.clear();
        self.settling.set(4);
        self.whole.set(4);
        let p = self.page();
        let (id, math) = (p.id, math::may_have_math(&p.note));
        self.veil.set((self.opened.insert(id) && math).then_some(None));
    }

    /// Whether the page's words are held back. A formula shows as its source until it's drawn, two
    /// frames or so, and the page would jump when it came.
    pub fn veiled(&self) -> bool { !self.bare && self.veil.get().is_some() }

    /// Shows the page once its math has come, or has had long enough. True when it changed.
    pub fn unveil(&mut self, rendered: bool, tx: &mut Tx) -> bool {
        let Some(Some(since)) = self.veil.get() else { return false };
        // The sizes of what came take two frames to put everything in place.
        let since = if rendered { since.min(Instant::now() - (VEIL - crate::FRAME * 2)) } else { since };
        let left = VEIL.saturating_sub(since.elapsed());
        self.veil.set((!left.is_zero()).then_some(Some(since)));
        if !left.is_zero() { tx.wake_after(left); }
        left.is_zero()
    }

    /// Writes the blocks back into the page as one piece of Markdown.
    pub fn sync_text(&mut self) {
        let note = self.blocks.iter().map(|b| b.text.trim_end()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        self.settling.set(self.settling.get().max(3));
        if self.page().note != note { self.page_mut().note = note; self.touch(); }
    }

    /// Puts a changed copy of the open page in its place, as one step to undo. What's being typed
    /// carries on when its words weren't touched.
    pub fn take_in(&mut self, p: Page) {
        let text = p.note != self.page().note;
        if text { self.finish_edit(); }
        // The shape being typed in keeps what's been typed.
        let mut old: Vec<Option<Block>> = self.blocks.iter().cloned().map(Some).collect();
        self.change(|a| {
            let q = a.page_mut();
            (q.shapes, q.column, q.guides) = (p.shapes, p.column, p.guides);
            if text {
                // A block that says the same is the same one, so it isn't measured again.
                a.blocks = split(&p.note).into_iter().map(|t| old.iter_mut().find(|b| b.as_ref().is_some_and(|b| b.text == t)).and_then(Option::take).unwrap_or_else(|| Block::new(t))).collect();
                a.sync_text();
            }
            a.touch();
        });
        let have: std::collections::HashSet<Id> = self.page().shapes.iter().map(|s| s.id).collect();
        self.sel.retain(|id| have.contains(id));
        if self.editing.as_ref().is_some_and(|e| !have.contains(&e.id)) { self.editing = None; }
        if self.grid.as_ref().is_some_and(|g| !have.contains(&g.id)) { self.grid = None; }
        self.settling.set(3);
        self.whole.set(3);
    }

    // Where things stand.

    /// Where each block starts on the board, then where the text ends. Nothing until all are measured.
    pub fn tops(&self) -> Option<Vec<f32>> {
        let h = self.heights.borrow();
        let mut y = self.page().column().y + TOP + h.get(&0)?;
        let mut out = vec![y];
        for b in &self.blocks { y += h.get(&b.id)?; out.push(y); }
        Some(out)
    }

    pub fn sheet_rect(&self) -> Rect {
        let c = self.page().column();
        let end = self.tops().and_then(|t| t.last().copied()).unwrap_or(c.y);
        Rect::new(c.x, c.y, c.w, (end - c.y + FOOT).max(LEAST_H))
    }

    pub fn block_at(&self, y: f32) -> Option<usize> { self.tops()?.windows(2).position(|w| y >= w[0] && y < w[1]) }

    pub fn embedded(&self, id: Id) -> Option<usize> { self.blocks.iter().position(|b| embed(&b.text) == Some(id)) }

    /// Puts what's set in the text where the text now has it, and carries ink along with the words
    /// under it. True when something moved.
    pub fn settle(&mut self) -> bool {
        self.whole.set(self.whole.get().saturating_sub(1));
        if self.settling.get() > 0 { self.settling.set(self.settling.get() - 1); self.stale.set(true); return true; }
        // Nothing has moved since the last look.
        if !self.stale.get() { return self.whole.get() > 0; }
        let Some(tops) = self.tops() else { return self.whole.get() > 0 };
        self.stale.set(false);
        let c = self.page().column();
        let held = matches!(self.gesture, Gesture::Move { .. } | Gesture::Resize { .. } | Gesture::Draw { .. } | Gesture::Create { .. } | Gesture::Line { .. } | Gesture::Sprout { .. });
        let mut moves: Vec<(Id, P)> = Vec::new();
        for (b, y) in self.blocks.iter().zip(&tops) {
            let Some(s) = embed(&b.text).and_then(|id| self.get(id)) else { continue };
            if !(held && self.sel.contains(&s.id)) && ((s.x - c.text_x()).abs() > 0.01 || (s.y - y).abs() > 0.01) { moves.push((s.id, [c.text_x(), *y])); }
        }
        if !held {
            let flow = &self.page().flow;
            let was: Vec<f32> = if flow.len() == tops.len() { flow.iter().map(|y| y + c.y).collect() } else { tops.clone() };
            let mut anchors = std::mem::take(&mut self.anchors);
            anchors.retain(|_, a| self.blocks.iter().any(|b| b.id == a.block));
            for s in &self.page().shapes {
                if self.embedded(s.id).is_some() || s.on().is_some() || matches!(s.kind, Kind::Line { from: Some(_), to: Some(_), .. }) { continue; }
                if let Some(a) = anchors.get_mut(&s.id) && (a.y - s.y).abs() < 0.01 {
                    let y = self.blocks.iter().position(|b| b.id == a.block).map_or(s.y, |i| tops[i] + a.dy);
                    if (y - s.y).abs() > 0.01 { moves.push((s.id, [s.x, y])); a.y = y; }
                    continue;
                }
                // New, or moved by hand: it belongs to the block it's over now.
                let fresh = !anchors.contains_key(&s.id);
                let old = if fresh { &was } else { &tops };
                let mid = self.bounds(s).center();
                let i = old.windows(2).position(|w| mid[1] >= w[0] && mid[1] < w[1]).filter(|_| mid[0] > c.x && mid[0] < c.x + c.w);
                match i {
                    Some(i) => {
                        let dy = s.y - old[i];
                        let y = tops[i] + dy;
                        if (y - s.y).abs() > 0.01 { moves.push((s.id, [s.x, y])); }
                        anchors.insert(s.id, Anchor { block: self.blocks[i].id, dy, y });
                    }
                    None => { anchors.remove(&s.id); }
                }
            }
            self.anchors = anchors;
            let flow: Vec<f32> = tops.iter().map(|y| y - c.y).collect();
            if self.page().flow != flow { self.page_mut().flow = flow; self.mark(); }
        }
        // Labels and highlights go with their picture.
        let mut with: Vec<(Id, P)> = Vec::new();
        for (id, at) in &moves {
            let Some(s) = self.get(*id).filter(|s| crate::hide::holds(&s.kind)) else { continue };
            with.extend(self.labels(*id).iter().map(|x| (x.id, [x.x + at[0] - s.x, x.y + at[1] - s.y])));
        }
        moves.extend(with);
        for &(id, at) in &moves {
            // Not a change to the shape itself, so what's drawn of it stands.
            if let Some(s) = self.page_mut().shapes.iter_mut().find(|s| s.id == id) { [Rc::make_mut(s).x, Rc::make_mut(s).y] = at; }
        }
        if !moves.is_empty() { self.page_mut().rev = next_rev(); self.mark(); }
        !moves.is_empty()
    }

    /// Where in the text the shape being dragged would land.
    pub fn landing(&self) -> Option<(usize, f32)> {
        let Gesture::Move { .. } = self.gesture else { return None };
        let [id] = self.sel.as_slice() else { return None };
        self.slot_for(*id)
    }

    fn slot_for(&self, id: Id) -> Option<(usize, f32)> {
        let s = self.get(id).filter(|s| docks(&s.kind))?;
        let (r, tops) = (self.bounds(s), self.tops()?);
        if !self.sheet_rect().contains([r.center()[0], r.y]) { return None; }
        tops.iter().copied().enumerate().min_by(|a, b| (a.1 - r.y).abs().total_cmp(&(b.1 - r.y).abs()))
    }

    /// A graph, sheet, chart or image let go over the text goes into it; one dragged off comes out.
    pub fn dock(&mut self) {
        let [id] = self.sel[..] else { return };
        if !self.get(id).is_some_and(|s| docks(&s.kind)) { return; }
        let slot = self.slot_for(id);
        let was = self.embedded(id);
        let mut at = slot.map(|s| s.0);
        if let Some(i) = was {
            self.blocks.remove(i);
            if let Some(a) = &mut at && *a > i { *a -= 1; }
        }
        if let Some(i) = at {
            self.blocks.insert(i, Block::new(format!("[[{id}]]")));
            self.fit_width(id);
        }
        self.anchors.remove(&id);
        self.sync_text();
    }

    /// Keeps what's set in the text inside its margins.
    fn fit_width(&mut self, id: Id) {
        let w = self.page().column().text_w();
        self.modify(id, |s| match s.kind {
            Kind::Plot { .. } | Kind::Chart { .. } => s.w = w,
            Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. } if s.w > w => { let words = crate::media::keeps(s).unwrap_or(0.0); s.h = (s.h - words) * w / s.w + words; s.w = w; }
            _ => {}
        });
    }

    pub fn fit_widths(&mut self) {
        for id in self.blocks.iter().filter_map(|b| embed(&b.text)).collect::<Vec<_>>() { self.fit_width(id); }
    }

    // Writing.

    pub fn write(&mut self, i: usize, caret: usize) { self.write_part(i, caret, false); }

    /// Types in block `i`, in the part of it the caret falls in, or in all its Markdown.
    pub fn write_part(&mut self, i: usize, caret: usize, whole: bool) {
        let Some(id) = self.blocks.get(i).map(|b| b.id) else { return };
        // Leaving another block can drop it, so this one is found again by its id.
        self.finish_edit();
        let before = self.snapshot();
        let Some(i) = self.blocks.iter().position(|b| b.id == id) else { return };
        let caret = if whole { caret } else { self.even_table(i, caret) };
        let b = &self.blocks[i];
        let mut caret = caret.min(b.text.len());
        while !b.text.is_char_boundary(caret) { caret -= 1; }
        let (cut, words, mut caret) = Cutout::of(&b.text, caret, whole);
        while !words.is_char_boundary(caret) { caret -= 1; }
        let tall = self.heights.borrow().get(&id).map_or(0.0, |h| h - GAP);
        let (shown, was) = (b.text.clone(), (b.text.clone(), tall));
        let mut edit = TextEdit::new(words);
        edit.set_caret(caret);
        self.sel.clear();
        self.span = None;
        self.grid = None;
        self.tool = Tool::Select;
        let form = if cut.part == Part::Fence { plug::block(&shown).map(|(m, src)| Form::of(m, src)) } else { None };
        self.writing = Some(Writing { id, edit, before, pick: 0, cut, shown, form, due: None, hush: None, was });
        self.settling.set(3);
    }

    pub fn write_new(&mut self, i: usize, text: String, caret: usize) {
        let before = self.writing.take().map_or_else(|| self.snapshot(), |w| w.before);
        let i = i.min(self.blocks.len());
        self.blocks.insert(i, Block::new(text));
        self.write(i, caret);
        if let Some(w) = &mut self.writing { w.before = before; }
        self.sync_text();
    }

    pub fn write_end(&mut self) {
        match self.blocks.last() {
            Some(b) if b.text.trim().is_empty() => self.write(self.blocks.len() - 1, 0),
            _ => self.write_new(self.blocks.len(), String::new(), 0),
        }
    }

    /// What was typed goes into the page as it's typed.
    pub fn wrote(&mut self) {
        let Some(t) = self.writing.as_ref().map(Writing::whole) else { return };
        let plugged = self.test_block(&t);
        // One that can't be drawn leaves the last that could.
        let keep = plugged.as_ref().is_some_and(Result::is_err) && self.writing.as_ref().is_some_and(|w| self.test_block(&w.shown).is_some_and(|r| r.is_ok()));
        let Some(w) = &mut self.writing else { return };
        w.pick = 0;
        let id = w.id;
        if t.starts_with("$$") { if closed(&w.edit.text) { w.due.get_or_insert_with(|| Instant::now() + RENDER); } }
        else if plugged.is_some() { if !keep { w.shown = t.clone(); } }
        else if !matches!(w.cut.part, Part::Cell(..)) && (!drawn(&t) || rune_kit::mermaid::supported(&w.edit.text)) { w.shown = t.clone(); }
        if let Some(b) = self.blocks.iter_mut().find(|b| b.id == id) { b.text = t; }
        self.sync_text();
    }

    /// Draws the math being typed once it's had time to render. True when it changed.
    pub fn redraw_typed(&mut self, rendered: bool, tx: &mut Tx) -> bool {
        let Some(w) = &mut self.writing else { return false };
        let Some(due) = w.due else { return false };
        let left = due.saturating_duration_since(Instant::now());
        if !rendered && !left.is_zero() { tx.wake_after(left); return false; }
        w.due = None;
        if closed(&w.edit.text) { w.shown = w.whole(); }
        self.settling.set(self.settling.get().max(1));
        true
    }

    pub fn finish_write(&mut self) {
        let Some(w) = self.writing.take() else { return };
        if let Some(i) = self.blocks.iter().position(|b| b.id == w.id) {
            let parts = split(&self.blocks[i].text);
            if let [first, rest @ ..] = parts.as_slice() {
                self.blocks[i].text = first.clone();
                for (k, t) in rest.iter().enumerate() { self.blocks.insert(i + 1 + k, Block::new(t.clone())); }
            }
        }
        self.blocks.retain(|b| !b.text.trim().is_empty());
        self.sync_text();
        self.commit(w.before);
    }
}
