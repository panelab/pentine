//! The page's text: Markdown split into blocks, each typed into where it stands while the rest
//! stays rendered. A `[[id]]` block makes room in the text for a graph, sheet, chart or image, and
//! ink drawn over words follows them when text above grows.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, Shape as Path, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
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

    /// A click on the page that isn't on words: ticks a box, or carries on after the end. False when
    /// there's a caret to place.
    pub fn click_text(&mut self, at: P, again: bool) -> bool {
        let c = self.page().column();
        let Some(tops) = self.tops() else { return true };
        if at[1] < tops[0] { return true; }
        let Some(i) = self.block_at(at[1]) else { self.write_end(); return true };
        let t = self.blocks[i].text.clone();
        if embed(&t).is_some() { return true; }
        if at[0] >= c.text_x() + 26.0 || again { return false; }
        let (n, start) = line_at(&t, at[1] - tops[i], tops[i + 1] - tops[i]);
        let full = t.split('\n').nth(n).unwrap_or("");
        let line = full.trim_start();
        for (from, to) in [("- [ ] ", "- [x] "), ("- [x] ", "- [ ] ")] {
            if !line.starts_with(from) { continue; }
            let p = start + full.len() - line.len();
            let before = self.snapshot();
            self.blocks[i].text.replace_range(p..p + from.len(), to);
            self.sync_text();
            self.commit(before);
            return true;
        }
        false
    }

    /// Starts typing about where a click landed, for when there's no drawn text to ask.
    pub fn guess_caret(&mut self, at: P) {
        let c = self.page().column();
        let (Some(tops), Some(i)) = (self.tops(), self.block_at(at[1])) else { return };
        let t = self.blocks[i].text.clone();
        let down = ((at[1] - tops[i]) / (tops[i + 1] - tops[i] - GAP).max(1.0)).clamp(0.0, 0.999);
        let lines: Vec<&str> = t.split('\n').collect();
        // The line of dashes under a table's headings isn't drawn.
        let n = if table(&t) { let n = (down * (lines.len() - 1) as f32) as usize; n + usize::from(n > 0) } else { (down * lines.len() as f32) as usize };
        let start: usize = lines[..n].iter().map(|l| l.len() + 1).sum();
        let along = ((at[0] - c.text_x()) / c.text_w()).clamp(0.0, 1.0);
        let caret = if t.starts_with("```") || t.starts_with("$$") { t.rfind('\n').unwrap_or(t.len()) } else if lines.len() > 1 {
            start + ((along * c.text_w() / 7.2) as usize).min(lines[n].len())
        } else {
            let rows = ((tops[i + 1] - tops[i] - GAP) / 23.0).round().max(1.0);
            if rows < 2.0 { ((along * c.text_w() / 7.2) as usize).min(t.len()) } else { (((down * rows).floor() + along) / rows * t.len() as f32) as usize }
        };
        self.write(i, caret);
    }

    /// Opens the slash menu in the block just opened.
    pub fn slash_start(&mut self) {
        if let Some(w) = &mut self.writing { w.edit.insert("/"); }
        self.wrote();
    }

    pub fn slashes(&self) -> Vec<Entry> {
        if let Some((_, q)) = self.writing.as_ref().and_then(|w| crate::refs::typing(&w.edit).filter(|t| w.hush != Some(t.0))) { return self.link_names(q).into_iter().map(|(n, new)| Entry::Page(n, new)).collect(); }
        let Some(q) = self.writing.as_ref().and_then(|w| w.edit.text.strip_prefix('/')).filter(|q| !q.contains('\n')) else { return Vec::new() };
        let q = q.trim().to_lowercase();
        let own = SLASHES.iter().map(Entry::Own);
        let made = plug::blocks().into_iter().map(Entry::Made);
        let mut v: Vec<Entry> = own.clone().take(FIRST).chain([Entry::Browse]).chain(made).chain(own.skip(FIRST)).collect();
        if !q.is_empty() {
            v.retain(|e| e.suits(&q).is_some());
            v.sort_by_key(|e| e.suits(&q));
        }
        v
    }

    fn slash(&mut self, e: &Entry, tx: &mut Tx) {
        let Some(w) = &self.writing else { return };
        let Some(i) = self.blocks.iter().position(|b| b.id == w.id) else { return };
        let fill = |s: &mut App, t: &str| {
            let caret = t.find('¦').unwrap_or(t.len());
            let t = t.replacen('¦', "", 1);
            if let Some(w) = &mut s.writing {
                w.edit = TextEdit::new(t);
                w.edit.set_caret(caret);
            }
            s.wrote();
            // What was put in is typed in the way it is when it's clicked.
            if let Some(b) = s.blocks.get(i).map(|b| b.text.clone()) { s.rewrite(i, b, caret, false); }
        };
        let s = match e {
            Entry::Page(name, new) => {
                let Some(w) = &mut self.writing else { return };
                let Some((from, q)) = crate::refs::typing(&w.edit) else { return };
                let (name, to) = (if *new { q.trim().to_owned() } else { name.clone() }, from + q.len());
                let mut t = w.edit.text.clone();
                // Brackets that are closed already aren't closed again.
                let shut = if t[to..].starts_with("]]") { to + 2 } else { to };
                t.replace_range(from..shut, &format!("{name}]]"));
                w.edit.replace_text(t);
                w.edit.set_caret(from + name.len() + 2);
                return self.wrote();
            }
            Entry::Own(s) => s,
            Entry::Made(m) => return fill(self, &m.fresh()),
            Entry::Browse => {
                if let Some(w) = &mut self.writing { w.edit = TextEdit::new(String::new()); }
                self.wrote();
                return crate::gallery::open(self, tx);
            }
        };
        match s.put {
            Put::Text(t) => fill(self, t),
            Put::Shape(kind) => {
                let kind = kind(self);
                self.put_shape(i, kind);
            }
            Put::Do(f) => {
                if let Some(w) = &mut self.writing { w.edit = TextEdit::new(String::new()); }
                self.wrote();
                f(self, tx);
            }
        }
    }

    /// Puts a block where I'm writing, or at the end, and opens it.
    pub fn put_block(&mut self, t: String) {
        let n = t.len();
        let (i, over) = match self.writing_at() {
            Some(i) if self.blocks[i].text.trim().is_empty() || self.blocks[i].text.starts_with('/') => (i, true),
            Some(i) => (i + 1, false),
            None => (self.landing_block(), false),
        };
        // It starts high enough up for all of it, and its form, to be seen.
        let top = self.tops().and_then(|t| t.get(i).copied());
        if over { self.rewrite(i, t, n, false); } else { self.write_new(i, t, n); }
        let mut cam = self.cam();
        if let Some(y) = top && cam.screen([0.0, y])[1] > self.pane.get()[1] * 0.4 { cam.y = 60.0 - y * cam.z; self.set_cam(cam); }
    }

    /// Where something new goes when nothing's being written: after the last block in view.
    fn landing_block(&self) -> usize {
        let Some(tops) = self.tops() else { return self.blocks.len() };
        let bottom = self.cam().world([0.0, self.pane.get()[1] - 80.0])[1];
        tops[1..].iter().position(|y| *y > bottom).map_or(self.blocks.len(), |i| i.max(1).min(self.blocks.len()))
    }

    /// Sets a new shape in the text in place of block `i`, or after the end.
    pub fn put_shape(&mut self, i: usize, kind: Kind) {
        let before = self.writing.take().map_or_else(|| self.snapshot(), |w| w.before);
        let c = self.page().column();
        let [w, h] = match &kind { Kind::Sheet { cols, cells, .. } => grid::size(cols, cells), Kind::Kanban { lanes, .. } => kanban::size(lanes), _ => [c.text_w(), graph::SIZE[1]] };
        let s = Shape::new(kind, c.text_x(), self.tops().map_or(c.y, |t| t[i.min(t.len() - 1)]), w, h, self.style);
        let (id, is_grid) = (s.id, matches!(s.kind, Kind::Sheet { .. }));
        self.page_mut().shapes.push(Rc::new(s));
        let b = Block::new(format!("[[{id}]]"));
        if i < self.blocks.len() && !self.blocks[i].text.contains("[[") { self.blocks[i] = b; } else { self.blocks.insert(i.min(self.blocks.len()), b); }
        self.sel = vec![id];
        self.grid = is_grid.then(|| Grid::at(id, (0, 0)));
        self.sync_text();
        self.commit(before);
    }

    /// Whether the block being typed in has nothing of its own to undo.
    pub fn typed_out(&self) -> bool {
        self.writing.as_ref().is_some_and(|w| { let mut e = w.edit.clone(); e.undo(); e.text == w.edit.text })
    }

    /// Keys a block needs before the field gets them. True when it took one.
    pub fn write_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(w) = &self.writing else { return false };
        let Some(i) = self.blocks.iter().position(|b| b.id == w.id) else { return false };
        let menu = self.slashes();
        if !menu.is_empty() {
            let n = menu.len();
            let pick = w.pick.min(n - 1);
            let to = match e.key {
                Key::Escape => {
                    if let Some(w) = &mut self.writing {
                        // A link's names go away. A slash goes with its menu.
                        if matches!(menu[0], Entry::Page(..)) { w.hush = crate::refs::typing(&w.edit).map(|t| t.0); return true; }
                        w.edit.replace_text(String::new());
                    }
                    self.wrote();
                    return true;
                }
                Key::Down => (pick + 1) % n,
                Key::Up => (pick + n - 1) % n,
                Key::Enter | Key::Tab => { self.slash(&menu[pick], tx); if self.asking.is_none() && self.gallery.is_none() { self.refocus(tx); } return true; }
                _ => return false,
            };
            if let Some(w) = &mut self.writing { w.pick = to; }
            return true;
        }
        if w.cut.part != Part::All && !(e.mods.alt && matches!(e.key, Key::Up | Key::Down)) {
            let took = self.part_key(i, e, tx).unwrap_or(false);
            if took { self.refocus(tx); }
            return took;
        }
        let (a, b) = w.edit.range();
        let t = w.edit.text.clone();
        let raw = ["```", "~~~", "$$", "|"].iter().any(|f| t.starts_with(f));
        let edge = |top| tx.input_at_visual_edge("write", top).unwrap_or(if top { !t[..a].contains('\n') } else { !t[b..].contains('\n') });
        match e.key {
            Key::Up | Key::Down if e.mods.alt => {
                let to = if e.key == Key::Up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < self.blocks.len()) };
                if let Some(j) = to { self.blocks.swap(i, j); self.sync_text(); }
                return true;
            }
            Key::Up if a == b && !e.mods.shift && edge(true) => {
                if let Some(j) = (0..i).rev().find(|j| embed(&self.blocks[*j].text).is_none()) { self.write(j, usize::MAX); } else { return false; }
            }
            Key::Down if a == b && !e.mods.shift && edge(false) => {
                let next = (i + 1..self.blocks.len()).find(|j| embed(&self.blocks[*j].text).is_none());
                match next { Some(j) => self.write(j, 0), None if !t.trim().is_empty() => self.write_end(), None => return false }
            }
            Key::Enter if raw && e.mods.cmd => self.write_new(i + 1, String::new(), 0),
            Key::Enter if !raw && !e.mods.shift => {
                let line = t[..a].rfind('\n').map_or(0, |p| p + 1);
                if let Some(m) = marker(&t[line..]).filter(|m| a >= line + m.len()) {
                    let m = m.to_owned();
                    let end = t[a..].find('\n').map_or(t.len(), |p| a + p);
                    if t[line + m.len()..end].trim().is_empty() {
                        // Enter on an empty item leaves the list.
                        let kept = t[..line].trim_end().to_owned();
                        let after = t[end..].trim_start_matches('\n').to_owned();
                        let gone = kept.is_empty();
                        self.blocks[i].text = kept;
                        if gone { self.blocks.remove(i); }
                        let at = if gone { i } else { i + 1 };
                        if !after.is_empty() { self.blocks.insert(at, Block::new(after)); }
                        self.write_new(at, String::new(), 0);
                    } else if let Some(w) = &mut self.writing {
                        let next = match m.trim().strip_suffix('.').and_then(|n| n.parse::<u32>().ok()) {
                            Some(n) => format!("{}{}. ", &m[..m.len() - m.trim_start().len()], n + 1),
                            None => m.replace("[x]", "[ ]"),
                        };
                        w.edit.insert(&format!("\n{next}"));
                        self.wrote();
                    }
                } else {
                    let (head, tail) = (t[..a].trim_end().to_owned(), t[b..].trim_start().to_owned());
                    self.blocks[i].text = head;
                    self.write_new(i + 1, tail, 0);
                }
            }
            Key::Tab if marker(t[..a].rsplit('\n').next().unwrap_or("")).is_some() || is_item(&t) => {
                let line = t[..a].rfind('\n').map_or(0, |p| p + 1);
                let Some(w) = &mut self.writing else { return false };
                let mut t = t;
                let caret = if e.mods.shift {
                    let n = t[line..].bytes().take(2).take_while(|c| *c == b' ').count();
                    t.replace_range(line..line + n, "");
                    a.saturating_sub(n).max(line)
                } else { t.insert_str(line, "  "); a + 2 };
                w.edit.replace_text(t);
                w.edit.set_caret(caret);
                self.wrote();
            }
            Key::Backspace if a == b && a == 0 => {
                let Some(j) = i.checked_sub(1) else { return false };
                if embed(&self.blocks[j].text).is_some() {
                    // Past a graph or a sheet: pick it, so a second press takes it out.
                    let id = embed(&self.blocks[j].text);
                    self.finish_write();
                    self.sel = id.into_iter().collect();
                    tx.blur();
                    return true;
                }
                // Words don't run on into a table, code or an alert: the caret only goes there.
                if !matches!(Cutout::of(&self.blocks[j].text, 0, false).0.part, Part::All) {
                    self.write(j, usize::MAX);
                    self.refocus(tx);
                    return true;
                }
                let before = self.writing.take().map(|w| w.before);
                self.blocks.remove(i);
                let at = self.blocks[j].text.len();
                self.blocks[j].text.push_str(&t);
                self.write(j, at);
                if let (Some(w), Some(b)) = (&mut self.writing, before) { w.before = b; }
                self.sync_text();
            }
            _ => return false,
        }
        self.refocus(tx);
        true
    }

    pub fn refocus(&self, tx: &mut Tx) {
        if self.writing.is_some() { tx.focus(self.write_focus(), false); } else { tx.blur(); }
    }

    /// The page's headings: block, level and words.
    pub fn outline(&self) -> Vec<(usize, usize, String)> {
        self.blocks.iter().enumerate().filter_map(|(i, b)| {
            let n = b.text.bytes().take_while(|c| *c == b'#').count();
            (n > 0 && n < 4 && b.text[n..].starts_with(' ')).then(|| (i, n, b.text[n..].trim().replace(['*', '`', '$'], "")))
        }).collect()
    }

    pub fn show_block(&mut self, i: usize) {
        let Some(y) = self.tops().and_then(|t| t.get(i).copied()) else { return };
        let mut cam = self.cam();
        cam.y = 60.0 - y * cam.z;
        let x = cam.screen([self.page().column().text_x(), 0.0])[0];
        if x < 0.0 || x > self.pane.get()[0] * 0.8 { cam.x += HOME[0] + 40.0 - x; }
        self.set_cam(cam);
    }
}

/// Which source line is this far down a block, and where it starts.
fn line_at(t: &str, y: f32, h: f32) -> (usize, usize) {
    let lines: Vec<&str> = t.split('\n').collect();
    let n = ((y / (h - GAP).max(1.0)).clamp(0.0, 0.999) * lines.len() as f32) as usize;
    (n, lines[..n].iter().map(|l| l.len() + 1).sum())
}

fn hash(t: &str) -> u64 { let mut h = DefaultHasher::new(); t.hash(&mut h); h.finish() }

/// A block's type while it's typed, which is close to how it will read.
fn face(t: &str, l: &Look) -> TextStyle {
    let n = t.bytes().take_while(|c| *c == b'#').count();
    match n {
        1..=3 if t[n..].starts_with(' ') => l.shapes.head(n),
        _ if fence(t) || t.starts_with("$$") || t.starts_with('|') => MONO,
        _ => l.shapes.body(),
    }
}

/// Figma-style frame bar along the top edge of the page: select & drag to move the page frame,
/// toggle Focus mode, center the frame, or mirror side shapes across the page axis.
fn frame_bar(s: &App, l: &Look, c: Column) -> El {
    let sel = s.frame_sel;
    let zen = s.zen.is_some();
    let label = if s.page().title.trim().is_empty() { "Page frame" } else { s.page().title.trim() };
    let chip = |key: &'static str, name: &'static str, on: bool| {
        row().key(key).role("button").label(name).h(22.0).px(8.0).gap(4.0).items_center().radius(l.r(5.0))
            .fill(if on { l.accent.alpha(0.18) } else { l.text.alpha(0.05) })
            .hover(if on { l.accent.alpha(0.26) } else { l.text.alpha(0.10) })
            .keyboard_focus_only()
            .child(text(name).font(SMALL).color(if on { l.accent } else { l.muted }))
    };
    let handle = row().key("frame-handle").role("button").label("Move page frame").h(24.0).px(8.0).gap(6.0).items_center().radius(l.r(6.0))
        .fill(if sel { l.accent.alpha(0.18) } else { Color::TRANSPARENT })
        .hover(if sel { l.accent.alpha(0.22) } else { l.text.alpha(0.07) })
        .cursor(if s.frame_drag.is_some() { Cursor::Grabbing } else { Cursor::Grab })
        .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
            match d.phase {
                Phase::Down => {
                    s.finish_edit();
                    s.sel.clear();
                    s.frame_sel = true;
                    s.frame_drag = Some((s.page().column(), s.snapshot()));
                }
                Phase::Move => {
                    if let Some((orig, _)) = &s.frame_drag {
                        let z = s.cam().z.max(0.1);
                        let nx = ((orig.x + d.dx / z) / 4.0).round() * 4.0;
                        let ny = ((orig.y + d.dy / z) / 4.0).round() * 4.0;
                        s.move_column_to([nx, ny]);
                    }
                }
                Phase::Up => {
                    if let Some((_, before)) = s.frame_drag.take() {
                        if !d.cancelled() && (d.dx.abs() > 1.0 || d.dy.abs() > 1.0) { s.commit(before); }
                    }
                }
            }
            tx.instant();
        })
        .child(el().size(6.0, 6.0).radius(3.0).fill(if sel { l.accent } else { l.faint }))
        .child(text(label.to_owned()).font(SMALL).color(if sel { l.accent } else { l.muted }).truncate());

    row().key("frame-bar").absolute(0.0, -30.0).w(c.w).h(26.0).gap(6.0).items_center().hover_group()
        .child(handle)
        .child(el().grow(1.0))
        .child(row().gap(4.0).items_center().group_opacity(if sel || zen { 1.0 } else { 0.35 }, 1.0)
            .child(chip("frame-focus", if zen { "Exit focus" } else { "Focus" }, zen).on_press(|s: &mut App| s.toggle_focus_mode()))
            .child(chip("frame-center", "Center", false).on_press(|s: &mut App| s.center_frame()))
            .child(chip("frame-mirror", "Mirror", false).on_press(|s: &mut App| { s.sel.clear(); s.frame_sel = true; s.mirror(true); })))
}

/// Draggable left/right edge resize handle on the page frame when selected.
fn frame_edge(right: bool, h: f32, l: &Look) -> El {
    let e = if right { crate::paper::Edge::Right } else { crate::paper::Edge::Left };
    let bar = el().key(if right { "frame-edge-r" } else { "frame-edge-l" })
        .w(8.0).h(h).cursor(Cursor::ResizeEw)
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            match d.phase {
                Phase::Down => { s.frame_drag = Some((s.page().column(), s.snapshot())); }
                Phase::Move => {
                    if let Some((orig, _)) = &s.frame_drag {
                        let z = s.cam().z.max(0.1);
                        let base = if right { orig.x + orig.w } else { orig.x };
                        s.drag_edge(e, base + d.dx / z);
                    }
                }
                Phase::Up => {
                    if let Some((_, before)) = s.frame_drag.take() {
                        if !d.cancelled() && d.dx.abs() > 1.0 { s.commit(before); }
                    }
                }
            }
            tx.instant();
        })
        .child(el().absolute(3.0, (h / 2.0 - 20.0).max(16.0)).size(2.0, 40.0).radius(1.0).fill(l.accent.alpha(0.75)));
    if right { bar.pin(None, Some(0.0), Some(-4.0), None) } else { bar.pin(Some(-4.0), Some(0.0), None, None) }
}

/// The page's text at its place on the board.
///
/// Once everything's been measured, blocks outside `seen` leave only their room behind.
/// The longest a page waits for its math.
const VEIL: Duration = Duration::from_millis(80);

pub fn sheet(s: &App, cx: &mut Cx<App>, l: &Look, seen: Rect) -> El {
    if s.veil.get() == Some(None) { s.veil.set(Some(Some(Instant::now()))); }
    let c = s.page().column();
    let wide_text = c.text_w();
    if s.set_with.replace((l.version, c.text_w().to_bits())) != (l.version, c.text_w().to_bits()) { s.whole.set(3); }
    // Text picked a letter at a time has to be drawn to stay picked.
    let lettered = s.span.as_ref().is_some_and(|x| x.whole.is_none());
    let tops = if s.whole.get() == 0 && !lettered { s.tops() } else { None };
    let lit = if lettered { None } else { s.span_blocks() };
    let (here, found) = s.lit_within();
    let mut heights = s.heights.borrow_mut();
    let mut size = |key: &str, id: u64| {
        let h = cx.layout_size(key).map(|h| h[1]);
        if let Some(h) = h && heights.get(&id).is_none_or(|was| (was - h).abs() > 0.01) {
            heights.insert(id, h);
            s.settling.set(s.settling.get().max(1));
            s.stale.set(true);
        }
    };
    size("page-head", 0);
    for b in &s.blocks { size(&format!("w{}", b.id), b.id); }
    drop(heights);

    let title = text_input(&s.title, TextStyle::new(32.0, 680.0).lh(40.0).tracking(-0.6).family(l.shapes.heads)).key("title").label("Page title").single_line().w_full()
        .color(l.text).caret(l.accent, l.accent.alpha(0.28)).placeholder("Untitled", l.faint).no_focus_ring()
        .on_edit(|s: &mut App| &mut s.title)
        .on_input_change(|s: &mut App, _| s.title_changed())
        .on_submit(|s: &mut App, tx| { if s.blocks.is_empty() { s.write_end(); } else { s.write(0, 0); } tx.focus("write", false); });
    let sheet_h = s.sheet_rect().h;
    let mut page = col().key("sheet").absolute(c.x, c.y).w(c.w).min_h(LEAST_H).pt(TOP).pb(FOOT).pl(c.left).pr(c.right)
        .child(frame_bar(s, l, c))
        .child(el().key("page-head").w_full().pb(18.0).child(title));
    if s.frame_sel {
        page = page
            .child(frame_edge(false, sheet_h, l))
            .child(frame_edge(true, sheet_h, l));
    }
    let bars = tops.is_some() && far(s.cam().z) && s.writing.is_none();
    if bars && let Some(t) = &tops { page = page.child(ruled(s, l, t)); }
    let mut gap = 0.0;
    let mut gaps = 0;
    for (i, b) in s.blocks.iter().enumerate() {
        if let Some(t) = &tops && (bars || t[i + 1] < seen.y || t[i] > seen.bottom()) && s.writing.as_ref().is_none_or(|w| w.id != b.id) { gap += t[i + 1] - t[i]; continue; }
        if gap > 0.0 { page = page.child(el().key(format!("gap{gaps}")).w_full().h(gap)); gaps += 1; gap = 0.0; }
        let mut wrap = col().key(format!("w{}", b.id)).w_full().pb(GAP);
        if s.veiled() { wrap = wrap.opacity(0.0); }
        if lit.is_some_and(|(a, z)| (a..=z).contains(&i)) { wrap = wrap.child(el().pin(Some(-8.0), Some(-GAP / 2.0), Some(-8.0), Some(GAP / 2.0)).fill(l.accent.alpha(0.24))); }
        else if found.contains(&b.id) { wrap = wrap.child(el().pin(Some(-8.0), Some(-GAP / 2.0), Some(-8.0), Some(GAP / 2.0)).radius(l.r(5.0)).fill(l.accent.alpha(if here == Some(b.id) { 0.30 } else { 0.10 }))); }
        if let Some(id) = embed(&b.text) {
            wrap = wrap.pt(0.0).child(el().w_full().h(s.get(id).map_or(0.0, |x| s.bounds(x).h + 8.0)));
        } else if let Some(w) = s.writing.as_ref().filter(|w| w.id == b.id) {
            let key = format!("m{}", b.id);
            let part = w.cut.part;
            wrap = match part {
                // The drawing stays where it is. Its source is in a panel beside it.
                Part::Fence if drawn(&b.text) => {
                    let blank = w.cut.whole("").trim() == w.shown.trim();
                    let e = if blank { row().w_full().h(34.0).items_center().child(text("Math goes here").font(BODY).color(l.faint)) } else { shown(l, &w.shown, &key, (c.text_w(), b.id)) };
                    let e = col().w_full().child(e);
                    wrap.child(if w.due.is_some() { e.child(el().absolute(0.0, 0.0).w_full().h(0.0).clip_soft(0.0).opacity(0.0).inert().child(shown(l, &b.text, &format!("p{}", b.id), (c.text_w(), b.id)))) } else { e })
                }
                Part::Fence => wrap.child(col().w_full().px(CODE[0]).py(CODE[1]).radius(l.r(6.0)).fill(plate(l)).child(typed(w, l, MONO))),
                Part::Alert(kind) => wrap.child(callout(l, kind, typed(w, l, l.shapes.body()))),
                Part::Cell(line, c) => {
                    let mut e = el().w_full().child(shown(l, &w.shown, &key, (wide_text, b.id)));
                    let wrap_key = format!("w{}", b.id);
                    let at = |k: &str| cx.layout_in(&wrap_key, k);
                    // Rune joins the empty cells at the end of a row, so where one is comes from its heading.
                    let o = cx.layout(&wrap_key).unwrap_or_default();
                    let (x, y) = (at(&format!("th/c{c}")).unwrap_or([o[0], o[1], 70.0, 35.0]), at(&if line == 0 { "th".to_owned() } else { format!("r{}", line - 2) }).unwrap_or(o));
                    let pad = if c == 0 && !l.shapes.boxed { 0.0 } else { TABLE };
                    let style = if line == 0 { TextStyle { weight: 600.0, ..l.shapes.body() } } else { l.shapes.body() };
                    let wide = (x[2] - pad + 7.0).max(76.0);
                    e = e.child(row().absolute(x[0] - o[0] + pad - 7.0, y[1] - o[1]).min_w(wide).h(y[3].max(28.0)).items_start().px(5.5).pt(TABLE_Y).radius(l.r(4.0)).fill(l.sheet).border(1.5, l.accent).raise()
                        .child(typed(w, l, style).single_line().min_w(wide - 14.0).w_fit()));
                    wrap.child(e)
                }
                // Raw Markdown can be shorter than what it draws. It keeps the room.
                Part::All => wrap.child(typed(w, l, face(&b.text, l)).w_full().min_h(if b.text == w.was.0 || b.text.contains('$') { w.was.1 } else { 0.0 })
                    .placeholder("Write, or press / for a table, graph, math, diagram", l.faint)),
            };
            if !s.slashes().is_empty() { wrap = wrap.child(slash_menu(s, w, l)); }
        } else {
            wrap = wrap.child(shown(l, &b.text, &format!("m{}", b.id), (c.text_w(), b.id)));
        }
        page = page.child(wrap);
    }
    if gap > 0.0 { page = page.child(el().key(format!("gap{gaps}")).w_full().h(gap)); }
    if s.blocks.is_empty() {
        page = page.child(text("Click to write. Draw, type or drop anything on the page.").font(BODY).color(l.faint));
    }
    page = page.selection_group(true).on_selection_change(|s: &mut App, c, tx| s.text_picked(c, tx));
    // Over words the page takes the press itself, so a drag picks text instead of drawing a box.
    if s.reading.get() { page = page.on_background_press(|s: &mut App, tx: &mut Tx| s.press_words(tx)); }
    // With a tool in hand the page is paper: strokes land on it instead of in its fields.
    if s.tool == Tool::Select && !s.space { page } else { page.inert() }
}

/// The text as bars, for when it's too far away to read.
fn ruled(s: &App, l: &Look, tops: &[f32]) -> El {
    let c = s.page().column();
    let (from, end) = (tops[0], tops[tops.len() - 1]);
    let mut p = Path::new();
    for (b, t) in s.blocks.iter().zip(tops.windows(2)) {
        if embed(&b.text).is_some() { continue; }
        let head = b.text.starts_with('#');
        let n = if head { 1.0 } else { ((t[1] - t[0] - GAP) / 23.0).round().max(1.0) };
        for i in 0..n as usize {
            let last = i + 1 == n as usize;
            let w = c.text_w() * if head { 0.4 } else if last { 0.6 } else { 0.97 };
            p = p.rect([0.0, t[0] - from + i as f32 * 23.0 + 6.0, w, if head { 12.0 } else { 8.0 }], l.text.alpha(if head { 0.7 } else { 0.32 }));
        }
    }
    el().key("ruled").absolute(c.left, from - c.y).size(c.text_w(), (end - from).max(1.0)).inert().shape(p)
}

/// The field the block being typed in has.
fn typed(w: &Writing, l: &Look, style: TextStyle) -> El {
    field(&w.edit, style, l.text, l).key("write").label("Text").w_full().wrap_anywhere()
        .on_edit_opt(|s: &mut App| s.writing.as_mut().map(|w| &mut w.edit))
        .on_input_press(|s: &mut App, p, _| s.press_field(p.offset()))
        .on_input_change(|s: &mut App, tx: &mut Tx| { s.wrote(); tx.instant(); })
}

/// The source of the math or diagram being typed, for the panel beside it.
pub fn source_field(w: &Writing, l: &Look) -> El { typed(w, l, MONO) }

/// An alert: its kind, and what it says.
pub fn callout(l: &Look, kind: Alert, body: El) -> El {
    let (ink, icon) = match kind {
        Alert::Note => (Ink::Blue, &INFO), Alert::Tip => (Ink::Green, &BULB), Alert::Important => (Ink::Violet, &FLAG),
        Alert::Warning => (Ink::Orange, &WARN), Alert::Caution => (Ink::Red, &STOP),
    };
    let c = l.ink(ink);
    row().w_full().gap(11.0).px(13.0).py(11.0).radius(l.r(8.0)).fill(c.alpha(if l.dark() { 0.10 } else { 0.07 })).items_start()
        .child(el().h(l.shapes.body().line_height).center().child(glyph(icon, 17.0, c)))
        .child(col().grow(1.0).min_w(0.0).gap(1.0).child(text(kind.name()).font(TextStyle { weight: 620.0, ..l.shapes.body() }).color(c)).child(body))
}

/// A block as it reads, for a page `width` wide.
pub fn shown(l: &Look, t: &str, key: &str, (width, id): (f32, u64)) -> El {
    if let Some((m, _)) = plug::block(t) { return block::shown(l, &m, t, key, width, &Spot::Page(id)); }
    memo(format!("k{key}"), (hash(t), l.version, math::version(key), l.pics.version(t)), || math::collect(key, || {
        if let Some((kind, words)) = alert(t) { return callout(l, kind, if words.trim().is_empty() { el().h(l.shapes.body().line_height) } else { md(l, &words, l.shapes.size, l.text, 1.0).hard_breaks(true).selectable(true).build(&l.k).selection_group(false) }); }
        // What only slides use is said quietly.
        if let Some(t) = crate::deck::aside(t) { return row().w_full().gap(8.0).items_start().child(el().pt(1.0).child(glyph(&PRESENT, 15.0, l.faint))).child(text(t).font(SMALL).color(l.muted).wrap().grow(1.0).min_w(0.0)); }
        if let Some((f, a)) = split_card(t).filter(|_| !fence(t)) {
            return row().w_full().gap(12.0).child(el().w(2.0).h_full().radius(l.r(1.0)).fill(l.accent))
                .child(col().grow(1.0).min_w(0.0).gap(2.0)
                    .child(md(l, f, l.shapes.size, l.text, 1.0).build(&l.k)).child(md(l, &inked(a, l.muted), l.shapes.size, l.muted, 1.0).build(&l.k)));
        }
        if t.trim_start().starts_with("$$") {
            crate::board::steady_md(l, key, t, l.shapes.size, l.text, true).selection_group(false)
        } else {
            md(l, t, l.shapes.size, l.text, 1.0).hard_breaks(true).selectable(true).build(&l.k).selection_group(false)
        }
    }))
}

fn slash_menu(s: &App, w: &Writing, l: &Look) -> El {
    let menu = s.slashes();
    let pick = w.pick.min(menu.len() - 1);
    let from = pick.saturating_sub(8);
    let down = if matches!(menu[0], Entry::Page(..)) { s.heights.borrow().get(&w.id).map_or(30.0, |h| h - GAP + 4.0) } else { 30.0 };
    let mut m = l.float(col().key("slash").role("listbox").label("Insert").absolute(0.0, down).w(260.0).padding(5.0).radius(l.r(10.0))).raise();
    for (i, x) in menu.iter().enumerate().skip(from).take(9) {
        let e = x.clone();
        m = m.child(row().key(format!("slash-{}", x.name())).role("option").label(x.name().to_owned()).gap(8.0).w_full().h(29.0).px(9.0).items_center().radius(l.r(6.0))
            .fill(if i == pick { l.text.alpha(0.08) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.08)).preserve_focus_on_press(true)
            .on_press(move |s: &mut App, tx: &mut Tx| { s.slash(&e, tx); if s.asking.is_none() && s.gallery.is_none() { s.refocus(tx); } })
            .child(text(x.name().to_owned()).font(UI).color(l.text).grow(1.0)).child(text(x.group().to_owned()).font(SMALL).color(l.faint)));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_splits_where_it_can_be_edited_and_joins_back() {
        let note = "# A\nwords\nmore\n\n- one\n  - two\n\n```rust\na\n\nb\n```\nQ :: A\n$$\nx\n$$\n[[12]]\n| a |\n|---|";
        let v = split(note);
        assert_eq!(v, ["# A", "words\nmore", "- one\n  - two", "```rust\na\n\nb\n```", "Q :: A", "$$\nx\n$$", "[[12]]", "| a |\n|---|"]);
        assert_eq!(split(&v.join("\n\n")), v);
        assert_eq!(split("```\nnever closed"), ["```\nnever closed"]);
        assert_eq!((marker("  - [ ] x"), marker("12. y"), marker("1.5 z")), (Some("  - [ ] "), Some("12. "), None));
    }
}
