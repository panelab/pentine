//! The app's state and everything that changes it. Nothing here draws: the views in `ui` read
//! this and call it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use rune::{ColorScheme, Cursor, Image, TextEdit, Waker};
use rune_kit::math;
use serde::{Deserialize, Serialize};

use crate::graph;
use crate::grid::{self, Grid};
use crate::geom::{Rect, along, arc, arc_mid, bend_to, dist, edge_point, label_spot, lean, length, outline, path_dist, reroute, simplify, soften, steps};
use crate::media::keeps;
use crate::model::*;
use crate::srs::{Grade, Sched};
use crate::paper::{Edge, Unit};
use crate::settings::Settings;
use crate::side::{Naming, PageMenu};
use crate::store::{Prefs, Store};
use crate::theme::{self, Look, Shapes, Theme};
use crate::write::{Anchor, Block, Writing, embed};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool { Select, Hand, Draw, Marker, Erase, Geo, Arrow, Line, Text, Note, Math, Plot, Sheet, Card, Cover, Hide, Kanban, Laser }

/// A resize handle by the edges it moves: -1 is left or top, 1 right or bottom.
pub type Handle = (i8, i8);
pub const HANDLES: [Handle; 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinePart { Start, End, Bend }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip { Box(Handle), Line(Id, LinePart) }

#[derive(Default)]
pub enum Gesture {
    #[default]
    Idle,
    Pan { cam: Cam },
    /// Down on a shape and not moved yet. `narrow` picks this one alone if it comes up in place.
    Press { at: P, narrow: Option<Id> },
    Move { at: P, orig: Vec<Rc<Shape>>, bounds: Rect },
    Marquee { at: P, to: P, base: Vec<Id> },
    Resize { handle: Handle, from: Rect, orig: Vec<Rc<Shape>> },
    Line { id: Id, part: LinePart },
    /// Words of a PDF being picked. `moved` once there's more than a click.
    Quote { moved: bool },
    /// An arrow pulled out of a box's side.
    Sprout { from: Id, side: usize, line: Id, at: P },
    Draw { id: Id, raw: Vec<P> },
    Create { id: Id, at: P },
    Erase { last: P, hit: HashSet<Id> },
    /// Inside a graph, a sheet or a chart, which look after their own dragging.
    Graph(graph::Hold),
    Grid(grid::Hold),
    Guide(usize),
    Margin(Edge),
}

pub struct Editing {
    pub id: Id,
    pub main: TextEdit,
    pub back: TextEdit,
    pub before: Snapshot,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CardKey { Shape(Id), Note(String) }

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CardRef { pub page: Id, pub key: CardKey }

impl CardRef {
    /// The same number for the same card on every computer, to tell its answers from others'.
    pub fn mark(&self) -> u64 {
        match &self.key {
            CardKey::Shape(id) => *id,
            CardKey::Note(front) => front.bytes().chain(self.page.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)),
        }
    }
}

#[derive(Default)]
pub struct Study {
    pub queue: Vec<CardRef>,
    pub shown: bool,
    pub done: usize,
    /// Only this page's cards, or every page's.
    pub page: Option<Id>,
    /// How it's all going, shown in place of the cards.
    pub progress: Option<crate::progress::Progress>,
}

#[derive(Default)]
pub struct Search { pub query: TextEdit, pub pick: usize }

/// A command the search box offers beside what it finds.
pub type Command = (&'static str, &'static str, fn(&mut App, &mut rune::Tx));

#[derive(Clone, PartialEq, Debug)]
pub struct Hit { pub page: Id, pub shape: Option<Id>, pub title: String, pub line: String, pub kind: &'static str, pub at: usize, pub command: Option<usize> }

#[derive(Serialize, Deserialize)]
struct Clip { canvas: Vec<Rc<Shape>> }

/// All of a page that undo brings back.
#[derive(Clone, Default)]
pub struct Snapshot { shapes: Vec<Rc<Shape>>, blocks: Vec<Block>, column: Column, guides: Vec<Guide> }

const UNDO: usize = 200;

pub struct App {
    pub pages: Vec<Page>,
    pub cur: usize,
    pub store: Option<Store>,
    pub dirty: BTreeSet<Id>,
    /// The camera moved on some page.
    moved: bool,
    pub scribe: crate::store::Scribe,
    /// When the oldest unsaved change came, on the app clock, and when it's due on disk.
    save_at: Option<(f64, f64)>,
    /// Something changed since that was worked out.
    fresh: bool,
    failed: bool,
    pub problem: Option<String>,
    /// Only for a picture: no bars or buttons, and nothing saved.
    pub bare: bool,
    /// New arrows between shapes run in right angles.
    pub elbow: bool,
    /// A line said in passing, and when it goes.
    pub said: Option<(String, Option<f64>)>,

    pub prefs: Prefs,
    pub prefs_dirty: bool,
    pub settings: Option<Settings>,
    /// Themes I made or brought in, and the one the desktop wears.
    pub themes: Vec<Theme>,
    pub desktop: Option<Theme>,
    /// Whether the system was dark when the last frame was drawn.
    pub dusk: Cell<bool>,
    /// What the window was last told: its light or dark side, and its fonts.
    told: Option<(ColorScheme, String, String)>,
    pub naming: Option<Naming>,
    pub page_menu: Option<PageMenu>,
    pub new_menu: bool,
    pub setup_open: bool,
    /// LaTeX symbol palette, search filter, and inline `\command` autocomplete state.
    pub tex: crate::symbols::TexUi,
    /// Whether the page frame itself is selected (for moving, resizing, mirroring, or focusing).
    pub frame_sel: bool,
    /// Focus mode: stores the previous `(sidebar, rulers)` visibility so leaving restores it.
    pub zen: Option<(bool, bool)>,
    /// In-flight page frame drag: `(origin_col, before_snapshot)`.
    pub frame_drag: Option<(Column, Snapshot)>,
    pub picking: Option<crate::fonts::Picker>,
    pub title: TextEdit,
    /// The page's text, split where it can be edited a piece at a time.
    pub blocks: Vec<Block>,
    pub writing: Option<Writing>,
    /// The pointer is over words with nothing on top of them.
    pub reading: Cell<bool>,
    /// What's picked of the text, and whether a drag is still picking whole blocks of it.
    pub span: Option<crate::select::Span>,
    pub sweeping: bool,
    /// The last press went into the field being typed in.
    pub held: bool,
    /// When a click opened a block, where, and how many have landed there since.
    pub clicked: Option<(std::time::Instant, usize, u8)>,
    /// How fast the page moves under a drag that's reached its edge.
    pub edge: f32,
    pub cut: Option<crate::select::Cut>,
    pub heights: RefCell<HashMap<u64, f32>>,
    pub anchors: HashMap<Id, Anchor>,
    /// Frames still to draw before sizes measured by the last one are all in use.
    pub settling: Cell<u8>,
    /// A page's math isn't drawn yet: since the first frame of it, once there's been one.
    pub veil: Cell<Option<Option<Instant>>>,
    /// Pages opened since the start, whose math is drawn.
    pub opened: HashSet<Id>,
    /// Frames still to draw with every block of the text in them, so all are measured.
    pub whole: Cell<u8>,
    /// The look and width the text was last set with.
    pub set_with: Cell<(u64, u32)>,
    /// Something changed that could move what follows the text.
    pub stale: Cell<bool>,
    /// Where each shape is in the page's list. Checked on use, so it may be out of date.
    index: RefCell<HashMap<Id, usize>>,
    /// Every page's words, for searching.
    pub index_of: RefCell<crate::find::Indexes>,
    /// Pages links were followed from, to go back to.
    pub back: Vec<Id>,
    /// Words being looked for on the page, its older versions, and every card I've answered.
    pub within: Option<crate::within::Within>,
    pub past: Option<crate::past::Past>,
    pub reviews: Vec<crate::store::Review>,
    /// The page whose title is being typed, and what it was before.
    pub titled: Option<(Id, String)>,
    /// What lists say about each page, as of a version of it.
    pub glances: RefCell<crate::glance::Glances>,
    skin: RefCell<Option<(Theme, Shapes, Rc<Look>)>>,
    pub grid: Option<Grid>,
    /// Cells last copied, and where from.
    pub copied: Option<(String, crate::calc::Cell)>,
    /// The graph or chart under the pointer, which redraws as it moves.
    pub hot: Option<Id>,
    pub playing: Option<graph::Play>,
    pub play_from: Option<Snapshot>,
    pub study: Option<Study>,
    pub tasks: Option<crate::kanban::Tasks>,
    pub desk: crate::kanban::Desk,
    pub search: Option<Search>,
    pub confirm_delete: bool,

    pub tool: Tool,
    pub geo: Geo,
    pub style: Style,
    pub sel: Vec<Id>,
    pub gesture: Gesture,
    pub guides: Vec<(P, P)>,
    pub editing: Option<Editing>,
    pub menu: Option<P>,
    pub space: bool,
    pub cursor: Cursor,
    pub pointer: P,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pasted: u32,
    /// The shapes as they were when the pointer went down.
    pub gesture_before: Option<Snapshot>,

    pub lens: crate::lens::Lens,
    /// Sizes of shapes that fit their content, as last laid out.
    pub measured: RefCell<HashMap<Id, [f32; 2]>>,
    pub pane: Cell<[f32; 2]>,
    pub math: math::Client,
    pub pics: Rc<crate::pics::Pics>,
    /// Frame the page's shapes once the pane has a size.
    pub fit_soon: bool,
    /// A block to bring to the top once it's laid out.
    pub show: Option<usize>,

    pub links: crate::media::Links,
    pub papers: crate::pdf::Papers,
    /// Words picked on a page of a PDF.
    pub quote: Option<crate::pdf::Quote>,
    pub focus: crate::focus::Focus,
    pub sync: crate::sync::Sync,
    /// The recording that's running, the one being finished, and the one that's open to listen to.
    pub take: Option<crate::sound::Take>,
    pub taken: Option<crate::sound::Take>,
    pub heard: Option<crate::sound::Heard>,
    /// The map of linked pages, while it's open.
    pub map: Option<crate::map::Map>,
    /// Pixels to a point in the window.
    pub dots: Cell<f32>,
    /// The video that's playing.
    pub reel: Option<crate::film::Reel>,
    /// A video or website that was double-clicked, to play or open.
    pub wanted: Option<Id>,
    pub asking: Option<crate::media::Ask>,

    /// The laser on the board. A talk has its own.
    pub laser: crate::laser::Laser,
    pub talk: Option<crate::talk::Talk>,
    /// Start presenting from this slide once the page is laid out.
    pub talk_soon: Option<usize>,
    /// A talk ended because another page opened, and the window still fills the screen.
    pub talk_left: bool,
    /// The window fills the screen.
    pub filled: Cell<bool>,
    /// What's being drawn is only a picture of itself: a slide in the overview or my window.
    pub still: Cell<bool>,
    /// A block being changed by its own slider or handle.
    pub tuning: Option<crate::block::Tuning>,
    /// Blocks tried out in the gallery, as they've been changed there, by name.
    pub tried: HashMap<String, String>,
    pub gallery: Option<crate::gallery::Gallery>,
    /// How tall parts of slides were last time they were laid out.
    pub sized: crate::talk::Sized,
}

impl App {
    pub fn new(pages: Vec<Page>, store: Option<Store>) -> App {
        let mut app = App {
            pages, cur: 0, store, dirty: BTreeSet::new(), moved: false, scribe: Default::default(), save_at: None, fresh: false, failed: false, problem: None, bare: false, elbow: true, said: None,
            prefs: Prefs::default(), prefs_dirty: false, settings: None, themes: Vec::new(), desktop: None, dusk: Cell::new(true), told: None, naming: None, page_menu: None, new_menu: false, setup_open: false,
            tex: Default::default(), frame_sel: false, zen: None, frame_drag: None, picking: None, title: TextEdit::default(), blocks: Vec::new(), writing: None, reading: Cell::new(false), span: None, sweeping: false, held: false, clicked: None, edge: 0.0, cut: None, heights: RefCell::default(), anchors: HashMap::new(),
            settling: Cell::new(3), veil: Cell::default(), opened: HashSet::new(), whole: Cell::new(3), set_with: Cell::default(), stale: Cell::new(true), index: RefCell::default(), index_of: RefCell::default(), back: Vec::new(), within: None, past: None, reviews: Vec::new(), titled: None, glances: RefCell::default(), skin: RefCell::default(), grid: None, copied: None, hot: None, playing: None, play_from: None,
            study: None, tasks: None, desk: Default::default(), search: None, confirm_delete: false,
            tool: Tool::Select, geo: Geo::Rect, style: Style::default(), sel: Vec::new(),
            gesture: Gesture::Idle, guides: Vec::new(), editing: None, menu: None, space: false,
            cursor: Cursor::Default, pointer: [0.0; 2], undo: Vec::new(), redo: Vec::new(), pasted: 0, gesture_before: None,
            lens: Default::default(), measured: RefCell::default(), pane: Cell::new([0.0; 2]), math: math::Client::default(),
            pics: Default::default(), fit_soon: false, show: None, links: Default::default(), papers: Default::default(), quote: None, focus: Default::default(), sync: Default::default(), take: None, taken: None, heard: None, map: None, dots: Cell::new(1.0), reel: None, wanted: None, asking: None,
            laser: Default::default(), talk: None, talk_soon: None, talk_left: false, filled: Cell::new(false), still: Cell::new(false), tuning: None, tried: HashMap::new(), gallery: None, sized: Default::default(),
        };
        *app.pics.dir.borrow_mut() = app.store.as_ref().map(|s| s.image_path(""));
        if app.pages.is_empty() { app.pages.push(Page::new("")); }
        for p in &mut app.pages { p.settle(); }
        let last = app.pages.iter().enumerate().max_by_key(|(_, p)| p.edited).map_or(0, |(i, _)| i);
        app.open(last);
        app
    }

    pub fn setup(&mut self, wake: Waker) {
        self.math.set_waker(wake.clone());
        self.scribe.set_waker(wake.clone());
        self.links.wire.set_waker(wake.clone());
        self.pics.set_waker(wake);
        if let Some(s) = self.store.as_ref().filter(|_| !self.bare) { let _ = crate::link::listen(s); }
    }

    // Pages.

    pub fn page(&self) -> &Page { &self.pages[self.cur] }
    pub fn page_mut(&mut self) -> &mut Page { &mut self.pages[self.cur] }
    pub fn cam(&self) -> Cam { self.page().cam }
    /// The zoom that formulas are drawn for.
    pub fn sharp(&self) -> f32 { if self.talk.is_some() { 2.0 } else { self.cam().z } }

    pub fn set_cam(&mut self, cam: Cam) {
        self.pages[self.cur].cam = cam;
        // Where I was looking is kept apart, so moving about never writes the page again.
        self.moved = true;
        (self.fresh, self.failed) = (true, false);
    }

    /// Notes that the open page changed.
    pub fn touch(&mut self) {
        let p = self.page_mut();
        (p.edited, p.rev) = (now_ms(), next_rev());
        self.stale.set(true);
        self.mark();
    }

    /// Marks the open page for saving.
    pub fn mark(&mut self) {
        self.dirty.insert(self.page().id);
        // A save that failed waits for the next change.
        (self.fresh, self.failed) = (true, false);
    }

    /// Has what changed on other pages saved too.
    pub fn fresh_save(&mut self) { (self.fresh, self.failed) = (true, false); }

    /// Marks every page for saving: the first-run pages aren't on disk yet.
    pub fn touch_all(&mut self) { self.dirty.extend(self.pages.iter().map(|p| p.id)); }

    pub fn open(&mut self, i: usize) {
        self.finish_edit();
        self.stop();
        if let Some(t) = self.talk.take() { self.talk_left = !t.full; }
        self.reel = None;
        self.heard = None;
        self.settings = None;
        self.tasks = None;
        self.map = None;
        self.tuning = None;
        self.gallery = None;
        (self.past, self.within, self.quote) = (None, None, None);
        self.cur = i.min(self.pages.len() - 1);
        self.sel.clear();
        self.undo.clear();
        self.redo.clear();
        self.gesture = Gesture::Idle;
        self.guides.clear();
        self.menu = None;
        self.tool = Tool::Select;
        self.confirm_delete = false;
        self.measured.borrow_mut().clear();
        self.title = TextEdit::new(self.page().title.clone());
        self.load_text();
        if self.cam().z <= 0.0 {
            let c = self.page().column();
            self.page_mut().cam = Cam { x: HOME[0] - c.x, y: HOME[1] - c.y, z: 1.0 };
            self.fit_soon = true;
        }
        self.grid = None;
        self.hot = None;
        self.page_menu = None;
        self.naming = None;
    }

    pub fn open_id(&mut self, id: Id) {
        if let Some(i) = self.pages.iter().position(|p| p.id == id) { self.open(i); }
    }

    pub fn new_page(&mut self) {
        let [w, side] = self.prefs.page;
        self.add_page(Page { paper: self.prefs.paper, column: Some(Column { w, left: side, right: side, ..Column::default() }), ..Page::new("") });
    }

    pub fn add_page(&mut self, page: Page) {
        self.pages.push(page);
        self.study = None;
        self.open(self.pages.len() - 1);
        self.fit_soon = true;
        self.touch();
    }

    pub fn delete_page(&mut self) {
        let id = self.page().id;
        self.scribe.flush();
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.delete(id)) {
            self.problem = Some(format!("Couldn't delete the page: {e}"));
            return;
        }
        self.dirty.remove(&id);
        self.editing = None;
        self.writing = None;
        self.grid = None;
        self.pages.remove(self.cur);
        if self.pages.is_empty() { self.pages.push(Page::new("")); }
        self.open(self.cur);
    }

    /// Says something in passing.
    pub fn tell_me(&mut self, t: impl Into<String>) { self.said = Some((t.into(), None)); }

    /// Says what came in from outside the window.
    pub fn tell_agent(&mut self, page: usize, what: &str) {
        let to = if page == self.cur { String::new() } else { format!(" on {}", crate::side::title_of(&self.pages[page])) };
        self.tell_me(format!("Added {what}{to}"));
    }

    pub fn title_changed(&mut self) {
        let (id, was) = (self.page().id, self.page().title.clone());
        if self.titled.as_ref().is_none_or(|t| t.0 != id) { self.retitled(); self.titled = Some((id, was)); }
        self.pages[self.cur].title = self.title.text.clone();
        self.touch();
    }

    /// Saves changes once they pause, or every few seconds while they don't. Returns how long until
    /// the next save is due.
    pub fn autosave(&mut self, now: f64) -> Option<f64> {
        self.written();
        if self.dirty.is_empty() && !self.prefs_dirty && !self.moved { return None; }
        if self.failed { return None; }
        if std::mem::take(&mut self.fresh) || self.save_at.is_none() {
            let first = self.save_at.map_or(now, |s| s.0);
            self.save_at = Some((first, (now + 0.5).min(first + 4.0)));
        }
        let due = self.save_at.map_or(now, |s| s.1);
        if now < due { return Some(due - now); }
        self.write_out(false);
        None
    }

    /// Saves everything, and comes back once it's on disk.
    pub fn save(&mut self) {
        self.scribe.flush();
        self.written();
        self.write_out(true);
    }

    /// Waits for what's still being written, for reading or moving the files themselves.
    pub fn settle_files(&mut self) { self.scribe.flush(); self.written(); }

    /// Hears how pages written in the background went.
    fn written(&mut self) {
        for (id, e) in self.scribe.failed() {
            self.problem = Some(format!("Couldn't save “{}”: {e}", self.pages.iter().find(|p| p.id == id).map_or("a page", |p| p.title.as_str())));
            self.dirty.insert(id);
            self.failed = true;
        }
    }

    fn write_out(&mut self, wait: bool) {
        (self.save_at, self.fresh) = (None, false);
        let Some(store) = self.store.clone().filter(|_| !self.bare) else { self.dirty.clear(); (self.prefs_dirty, self.moved) = (false, false); return };
        if std::mem::take(&mut self.prefs_dirty) && let Err(e) = store.save_prefs(&self.prefs) {
            self.problem = Some(format!("Couldn't save my settings: {e}"));
        }
        if std::mem::take(&mut self.moved) && let Err(e) = store.save_views(&self.pages) { self.problem = Some(format!("Couldn't save where I was on the page: {e}")); }
        let mut failed = BTreeSet::new();
        for id in std::mem::take(&mut self.dirty) {
            let Some(page) = self.pages.iter().find(|p| p.id == id) else { continue };
            self.sync.wrote.insert(id);
            // Turning it into text takes this thread. The disk doesn't.
            let done = serde_json::to_vec(page).map_err(std::io::Error::from).and_then(|b| if wait { store.put(id, &b) } else { self.scribe.write(&store, id, b); Ok(()) });
            if let Err(e) = done {
                self.problem = Some(format!("Couldn't save “{}”: {e}", page.title));
                failed.insert(id);
            }
        }
        self.failed = !failed.is_empty();
        self.dirty = failed;
    }

    // Shapes.

    pub fn get(&self, id: Id) -> Option<&Rc<Shape>> { self.page().shapes.get(self.spot(id)?) }

    fn spot(&self, id: Id) -> Option<usize> {
        let shapes = &self.page().shapes;
        let is = |i: usize| shapes.get(i).is_some_and(|s| s.id == id);
        if let Some(&i) = self.index.borrow().get(&id) && is(i) { return Some(i); }
        let i = shapes.iter().position(|s| s.id == id)?;
        *self.index.borrow_mut() = shapes.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        Some(i)
    }

    /// What's picked, with what's on it: labels and highlights go where their picture goes.
    pub fn picked_all(&self) -> Vec<Rc<Shape>> {
        let mut all = self.picked();
        let on: HashSet<Id> = all.iter().filter(|s| crate::hide::holds(&s.kind)).map(|s| s.id).collect();
        if on.is_empty() { return all; }
        let have: HashSet<Id> = all.iter().map(|s| s.id).collect();
        all.extend(self.page().shapes.iter().filter(|s| s.on().is_some_and(|o| on.contains(&o)) && !have.contains(&s.id)).cloned());
        all
    }

    pub fn picked(&self) -> Vec<Rc<Shape>> {
        // Usually one or a few, which the index finds straight away. Order is the page's.
        if self.sel.len() < 32 {
            let mut at: Vec<usize> = self.sel.iter().filter_map(|id| self.spot(*id)).collect();
            at.sort_unstable();
            at.dedup();
            return at.into_iter().map(|i| self.page().shapes[i].clone()).collect();
        }
        let sel: HashSet<Id> = self.sel.iter().copied().collect();
        self.page().shapes.iter().filter(|s| sel.contains(&s.id)).cloned().collect()
    }

    pub fn modify(&mut self, id: Id, f: impl FnOnce(&mut Shape)) {
        if let Some(i) = self.spot(id) {
            let s = Rc::make_mut(&mut self.pages[self.cur].shapes[i]);
            let was = [s.x, s.y, s.w, s.h];
            f(s);
            s.rev = next_rev();
            if crate::hide::holds(&s.kind) && [s.x, s.y, s.w, s.h] != was { self.relabel(id, was); }
        }
        self.touch();
    }

    pub fn snapshot(&self) -> Snapshot {
        let p = self.page();
        Snapshot { shapes: p.shapes.clone(), blocks: self.blocks.clone(), column: p.column(), guides: p.guides.clone() }
    }

    fn restore(&mut self, s: Snapshot) {
        let p = self.page_mut();
        p.shapes = s.shapes;
        p.column = Some(s.column);
        p.guides = s.guides;
        self.blocks = s.blocks;
        self.span = None;
        self.anchors.clear();
        self.page_mut().flow.clear();
        self.sync_text();
    }

    /// Makes what changed since `before` one step to undo.
    pub fn commit(&mut self, before: Snapshot) {
        let (p, was) = (self.page(), &before.shapes);
        let same = was.len() == p.shapes.len() && was.iter().zip(&p.shapes).all(|(a, b)| Rc::ptr_eq(a, b))
            && before.blocks == self.blocks && before.column == p.column() && before.guides == p.guides;
        if same { return; }
        self.undo.push(before);
        if self.undo.len() > UNDO { self.undo.remove(0); }
        self.redo.clear();
        self.touch();
    }

    pub fn change(&mut self, f: impl FnOnce(&mut App)) {
        // What's playing ends as a step of its own, so steps to undo never overlap.
        self.stop();
        let before = self.snapshot();
        f(self);
        self.commit(before);
    }

    pub fn undo(&mut self) { self.travel(true); }
    pub fn redo(&mut self) { self.travel(false); }

    fn travel(&mut self, back: bool) {
        self.finish_edit();
        let Some(to) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return };
        let now = self.snapshot();
        self.restore(to);
        // Reviews aren't edits: a card keeps its schedule through undo.
        for s in &mut self.pages[self.cur].shapes {
            let Some(sched) = s.sched() else { continue };
            let Some(latest) = now.shapes.iter().find(|n| n.id == s.id).and_then(|n| n.sched()) else { continue };
            if latest != sched { Rc::make_mut(s).set_sched(latest); }
        }
        if back { self.redo.push(now) } else { self.undo.push(now) }
        let have: HashSet<Id> = self.page().shapes.iter().map(|s| s.id).collect();
        self.sel.retain(|id| have.contains(id));
        if self.grid.as_ref().is_some_and(|g| !have.contains(&g.id)) { self.grid = None; }
        self.settling.set(3);
        self.touch();
    }

    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }

    pub fn bounds(&self, s: &Shape) -> Rect {
        let m = self.measured.borrow().get(&s.id).copied();
        let f = s.style.size.font();
        match &s.kind {
            Kind::Line { .. } => {
                Rect::of(&self.way(s))
            }
            Kind::Draw { pts, .. } => {
                let r = Rect::of(pts);
                Rect { x: r.x + s.x, y: r.y + s.y, ..r }
            }
            Kind::Text { .. } | Kind::Math { .. } => {
                let [w, h] = m.unwrap_or([f * 3.0, f * 1.4]);
                Rect::new(s.x, s.y, w, h)
            }
            Kind::Note { .. } | Kind::Card { .. } | Kind::Kanban { .. } => Rect::new(s.x, s.y, s.w, s.h.max(m.map_or(0.0, |m| m[1]))),
            _ => Rect::new(s.x, s.y, s.w, s.h),
        }
    }

    pub fn bounds_of(&self, shapes: &[Rc<Shape>]) -> Option<Rect> {
        shapes.iter().map(|s| self.bounds(s)).reduce(Rect::union)
    }

    /// A line's ends where they show, and its bend: a bound end stops short of its shape's outline.
    pub fn ends(&self, s: &Shape) -> (P, P, f32) {
        let Kind::Line { from, to, bend, route, .. } = s.kind else { return ([s.x, s.y], [s.x + s.w, s.y + s.h], 0.0) };
        if route != Route::Curve { let c = self.corners(s); return (c[0], c[c.len() - 1], bend); }
        let (a, b) = ([s.x, s.y], [s.x + s.w, s.y + s.h]);
        let find = |id: Option<Id>| {
            let t = self.get(id?)?;
            if matches!(t.kind, Kind::Line { .. }) { return None; }
            let geo = if let Kind::Geo { geo, .. } = t.kind { geo } else { Geo::Rect };
            Some((geo, self.bounds(t).grow(6.0)))
        };
        let (fa, fb) = (find(from), find(to));
        let ca = fa.map_or(a, |(_, r)| r.center());
        let cb = fb.map_or(b, |(_, r)| r.center());
        let mid = arc_mid(ca, cb, bend * 2.0);
        let (mut a, mut b) = (fa.map_or(a, |(g, r)| edge_point(g, r, mid)), fb.map_or(b, |(g, r)| edge_point(g, r, mid)));
        // Between shapes almost in line, an arrow is drawn quite straight.
        if bend == 0.0 && fa.is_some() && fb.is_some() {
            for (i, j) in [(0, 1), (1, 0)] {
                if (a[i] - b[i]).abs() < 12.0 && (a[j] - b[j]).abs() > (a[i] - b[i]).abs() * 3.0 { let m = (a[i] + b[i]) / 2.0; (a[i], b[i]) = (m, m); }
            }
        }
        (a, b, bend)
    }

    /// What a line's ends are at: the shapes it's tied to, or points.
    fn ties(&self, s: &Shape) -> (Rect, Rect) {
        let Kind::Line { from, to, .. } = s.kind else { return Default::default() };
        let at = |id: Option<Id>, p: P| id.and_then(|id| self.get(id)).filter(|t| !matches!(t.kind, Kind::Line { .. })).map_or(Rect::new(p[0], p[1], 0.0, 0.0), |t| self.bounds(t));
        (at(from, [s.x, s.y]), at(to, [s.x + s.w, s.y + s.h]))
    }

    fn corners(&self, s: &Shape) -> Vec<P> {
        let Kind::Line { bend, route, .. } = s.kind else { return Vec::new() };
        let (a, b) = self.ties(s);
        let mut c = steps(a, b, route, bend);
        // A hair short of the outline, so the head's point stays sharp.
        if b.w > 0.0 && length(&c) > 12.0 { let n = c.len(); let p = along(&c, -1.5); if dist(c[n - 2], c[n - 1]) > 1.5 { c[n - 1] = p; } }
        c
    }

    /// Every point a line goes through.
    pub fn way(&self, s: &Shape) -> Vec<P> {
        if !matches!(s.kind, Kind::Line { route: Route::Curve, .. }) { return soften(&self.corners(s), 10.0); }
        let (a, b, bend) = self.ends(s);
        arc(a, b, bend)
    }

    /// The middle of a line, which bends it when dragged, and where its words go.
    pub fn middle(&self, s: &Shape) -> (P, P) {
        if matches!(s.kind, Kind::Line { route: Route::Curve, .. }) { let (a, b, bend) = self.ends(s); let m = arc_mid(a, b, bend); return (m, m); }
        let c = self.corners(s);
        (along(&c, length(&c) / 2.0), label_spot(&c))
    }

    /// Makes lines run in right angles, or straight.
    pub fn set_route(&mut self, elbow: bool) {
        self.elbow = elbow;
        let lines: Vec<(Id, Route)> = self.picked().iter().filter(|s| matches!(s.kind, Kind::Line { .. })).map(|s| (s.id, if elbow { let (a, b) = self.ties(s); lean(a, b) } else { Route::Curve })).collect();
        if lines.is_empty() { return; }
        self.change(|a| for (id, r) in lines { a.modify(id, |s| if let Kind::Line { route, bend, .. } = &mut s.kind && route.is_curve() == elbow { (*route, *bend) = (r, 0.0); }); });
    }

    fn hits(&self, s: &Shape, p: P, tol: f32, hollow: bool) -> bool {
        let r = self.bounds(s);
        if !r.grow(tol + s.style.size.stroke() * 3.0).contains(p) { return false; }
        let stroke = s.style.size.stroke() / 2.0 + tol;
        match &s.kind {
            Kind::Draw { pts, marker } => {
                path_dist([p[0] - s.x, p[1] - s.y], pts) <= stroke * if *marker { 4.0 } else { 1.0 }
            }
            Kind::Line { .. } => {
                path_dist(p, &self.way(s)) <= stroke
            }
            Kind::Geo { geo, .. } => {
                path_dist(p, &outline(*geo, r)) <= stroke || ((hollow || s.style.fill != Fill::None) && r.contains(p))
            }
            Kind::Mark { rects, .. } => rects.iter().any(|b| Rect::new(s.x + b[0], s.y + b[1], b[2], b[3]).grow(tol / 2.0).contains(p)),
            _ => r.grow(tol).contains(p),
        }
    }

    /// The topmost shape a press would take hold of. A page of a PDF is paper to write on, so it
    /// has to be picked from the menu first.
    pub fn touched(&self, p: P) -> Option<Id> { self.hit(p).filter(|id| self.sel.contains(id) || !self.get(*id).is_some_and(|s| matches!(s.kind, Kind::Pdf { .. }))) }

    /// The topmost shape at `p`. The empty middle of an unfilled shape counts only when nothing
    /// else is there, so it never hides what it surrounds.
    pub fn hit(&self, p: P) -> Option<Id> {
        let tol = 6.0 / self.cam().z;
        let find = |hollow| self.page().shapes.iter().rev().find(|s| self.hits(s, p, tol, hollow)).map(|s| s.id);
        find(false).or_else(|| find(true))
    }

    fn bindable(&self, p: P, not: &[Id]) -> Option<Id> {
        self.page().shapes.iter().rev()
            .find(|s| !not.contains(&s.id) && !matches!(s.kind, Kind::Line { .. } | Kind::Draw { .. } | Kind::Pdf { .. } | Kind::Mark { .. }) && self.bounds(s).contains(p))
            .map(|s| s.id)
    }

    /// What a line being drawn would attach to right now.
    pub fn target(&self) -> Option<Id> {
        let (id, part) = match &self.gesture { Gesture::Line { id, part } => (id, part), Gesture::Sprout { line, .. } => (line, &LinePart::End), _ => return None };
        match (self.get(*id)?.kind.clone(), part) {
            (Kind::Line { from, .. }, LinePart::Start) => from,
            (Kind::Line { to, .. }, LinePart::End) => to,
            _ => None,
        }
    }

    /// Cuts the ties of `line` to anything `keep` refuses, leaving the ends where they show.
    fn unbind(&mut self, line: Id, keep: impl Fn(Id) -> bool) {
        let Some(s) = self.get(line).cloned() else { return };
        let Kind::Line { arrow, from, to, bend, route, label } = s.kind.clone() else { return };
        let cut = |e: Option<Id>| e.is_some_and(|e| !keep(e));
        if !cut(from) && !cut(to) { return; }
        let (a, b, _) = self.ends(&s);
        self.modify(line, |s| {
            [s.x, s.y] = a;
            [s.w, s.h] = [b[0] - a[0], b[1] - a[1]];
            s.kind = Kind::Line { arrow, from: from.filter(|e| keep(*e)), to: to.filter(|e| keep(*e)), bend, route, label };
        });
    }

    pub fn remove(&mut self, ids: &HashSet<Id>) {
        // What's on a picture goes with it.
        let ids = &self.page().shapes.iter().filter(|s| ids.contains(&s.id) || s.on().is_some_and(|on| ids.contains(&on))).map(|s| s.id).collect::<HashSet<Id>>();
        if self.quote.is_some_and(|q| ids.contains(&q.on)) { self.quote = None; }
        let lines: Vec<Id> = self.page().shapes.iter()
            .filter(|s| matches!(s.kind, Kind::Line { .. }) && !ids.contains(&s.id)).map(|s| s.id).collect();
        for l in lines { self.unbind(l, |e| !ids.contains(&e)); }
        self.pages[self.cur].shapes.retain(|s| !ids.contains(&s.id));
        self.sel.retain(|s| !ids.contains(s));
        if self.grid.as_ref().is_some_and(|g| ids.contains(&g.id)) { self.grid = None; }
        self.blocks.retain(|b| embed(&b.text).is_none_or(|id| !ids.contains(&id)));
        self.sync_text();
        self.touch();
    }

    pub fn delete_picked(&mut self) {
        let ids: HashSet<Id> = self.sel.iter().copied().collect();
        self.change(|a| a.remove(&ids));
    }

    /// Copies of `shapes` with ids of their own, moved by `by`. Ties and groups inside the set
    /// carry over.
    pub fn copies(&self, shapes: &[Rc<Shape>], by: P) -> Vec<Rc<Shape>> {
        let ids: HashMap<Id, Id> = shapes.iter().map(|s| (s.id, new_id())).collect();
        let mut groups: HashMap<Id, Id> = HashMap::new();
        shapes.iter().map(|s| {
            let mut n = (**s).clone();
            if let Kind::Line { from, to, .. } = &mut n.kind {
                if from.is_some_and(|f| !ids.contains_key(&f)) || to.is_some_and(|t| !ids.contains_key(&t)) {
                    let (a, b, _) = self.ends(s);
                    [n.x, n.y] = a;
                    [n.w, n.h] = [b[0] - a[0], b[1] - a[1]];
                }
                *from = from.and_then(|f| ids.get(&f).copied());
                *to = to.and_then(|t| ids.get(&t).copied());
            }
            n.set_sched(Sched::default());
            // A label stays on the picture it was on, or goes with its copy.
            if let Kind::Hide { on, .. } | Kind::Mark { on, .. } = &mut n.kind && let Some(new) = ids.get(on) { *on = *new; }
            // A chart copied with its sheet draws the copy.
            if let Kind::Chart { sheet, .. } = &mut n.kind && let Some(new) = ids.get(sheet) { *sheet = *new; }
            n.id = ids[&s.id];
            n.group = n.group.map(|g| *groups.entry(g).or_insert_with(new_id));
            n.x += by[0];
            n.y += by[1];
            n.rev = next_rev();
            Rc::new(n)
        }).collect()
    }

    pub fn add(&mut self, shapes: Vec<Rc<Shape>>) {
        self.sel = shapes.iter().map(|s| s.id).collect();
        self.pages[self.cur].shapes.extend(shapes);
        self.touch();
    }

    pub fn duplicate(&mut self) {
        let new = self.copies(&self.picked_all(), [24.0, 24.0]);
        self.change(|a| a.add(new));
    }

    pub fn copy(&mut self) -> Option<String> {
        self.pasted = 0;
        let canvas = self.picked_all();
        if canvas.is_empty() { None } else { serde_json::to_string(&Clip { canvas }).ok() }
    }

    /// Shapes copied from any page, or else the text: `$$` round it makes it math, the rest is a text shape.
    pub fn paste(&mut self, text: &str) {
        if let Ok(clip) = serde_json::from_str::<Clip>(text) {
            self.pasted += 1;
            let off = 24.0 * self.pasted as f32;
            let mut new = self.copies(&clip.canvas, [off, off]);
            // From somewhere else on the board, or another page: bring it to the middle.
            let seen = self.visible();
            if let Some(b) = self.bounds_of(&new) && !b.meets(seen) {
                let (c, m) = (b.center(), seen.center());
                new = self.copies(&new, [m[0] - c[0], m[1] - c[1]]);
            }
            self.change(|a| a.add(new));
            return;
        }
        // Cells copied from Excel or Google Sheets come in as a sheet.
        if text.contains('\t') && self.paste_sheet(text) { return; }
        let text = text.trim();
        if text.is_empty() { return; }
        let at = if self.visible().contains(self.pointer) { self.pointer } else { self.visible().center() };
        let tex = text.strip_prefix("$$").and_then(|t| t.strip_suffix("$$"));
        let (kind, w) = match tex {
            Some(t) => (Kind::Math { src: t.trim().to_owned() }, 0.0),
            None => (Kind::Text { src: text.to_owned() }, if text.len() > 60 { 480.0 } else { 0.0 }),
        };
        let s = Rc::new(Shape::new(kind, at[0], at[1], w, 0.0, self.style));
        self.change(|a| a.add(vec![s]));
    }

    pub fn select_all(&mut self) { self.sel = self.page().shapes.iter().map(|s| s.id).collect(); }

    pub fn raise(&mut self, front: bool) {
        let ids: HashSet<Id> = self.picked_all().iter().map(|s| s.id).collect();
        self.change(|a| {
            let shapes = &mut a.pages[a.cur].shapes;
            let (picked, rest): (Vec<_>, Vec<_>) = shapes.drain(..).partition(|s| ids.contains(&s.id));
            let (low, high) = if front { (rest, picked) } else { (picked, rest) };
            shapes.extend(low);
            shapes.extend(high);
        });
    }

    pub fn grouped(&self) -> bool { self.picked().iter().any(|s| s.group.is_some()) }

    pub fn toggle_group(&mut self) {
        let group = if self.grouped() { None } else { Some(new_id()) };
        let ids = self.sel.clone();
        self.change(|a| for id in ids { a.modify(id, |s| s.group = group); });
    }

    pub fn nudge(&mut self, by: P) {
        if self.sel.is_empty() && self.frame_sel {
            let mut c = self.page().column();
            c.x += by[0];
            c.y += by[1];
            self.change(|a| a.move_column_to([c.x, c.y]));
            return;
        }
        let ids = self.sel.clone();
        self.change(|a| for id in ids { a.modify(id, |s| { s.x += by[0]; s.y += by[1]; }); });
    }

    /// Moves the page frame to `to`, carrying anchored ink and embedded blocks along with it.
    pub fn move_column_to(&mut self, to: P) {
        let mut c = self.page().column();
        let (dx, dy) = (to[0] - c.x, to[1] - c.y);
        if dx.abs() < 0.01 && dy.abs() < 0.01 { return; }
        c.x = to[0];
        c.y = to[1];
        self.page_mut().column = Some(c);
        // Move shapes anchored to the page's text (ink drawn over words) along with the column.
        let anchored: Vec<Id> = self.anchors.keys().copied().collect();
        for id in anchored { self.modify(id, |s| { s.x += dx; s.y += dy; }); }
        self.settling.set(3);
        self.stale.set(true);
        self.touch();
    }

    /// Centers the camera squarely on the page frame at comfortable reading zoom.
    pub fn center_frame(&mut self) {
        let [w, h] = self.pane.get();
        if w < 1.0 || h < 1.0 { return; }
        let page = self.sheet_rect();
        let z = ((w - 80.0) / page.w).clamp(0.75, 1.0);
        self.set_cam(Cam { x: (w - page.w * z) / 2.0 - page.x * z, y: 40.0 - page.y * z, z });
    }

    /// Distraction-free focus mode centered on the page frame.
    pub fn toggle_focus_mode(&mut self) {
        if let Some((sidebar, rulers)) = self.zen.take() {
            self.prefer(|p| { p.sidebar = sidebar; p.rulers = rulers; });
            self.tell_me("Left focus mode");
        } else {
            self.zen = Some((self.prefs.sidebar, self.prefs.rulers));
            self.sel.clear();
            self.frame_sel = false;
            self.prefer(|p| { p.sidebar = false; p.rulers = false; });
            self.center_frame();
            self.tell_me("Focus mode  (Esc to exit)");
        }
    }

    /// Mirrors selected shapes (or, when the page frame is selected, free shapes around the page)
    /// across their horizontal (`horizontal = true`) or vertical center axis.
    pub fn mirror(&mut self, horizontal: bool) {
        let (ids, axis): (Vec<Id>, f32) = if !self.sel.is_empty() {
            let picked = self.picked();
            let Some(all) = self.bounds_of(&picked) else { return };
            (self.sel.clone(), if horizontal { all.center()[0] } else { all.center()[1] })
        } else if self.frame_sel {
            let embedded: HashSet<Id> = self.blocks.iter().filter_map(|b| crate::write::embed(&b.text)).collect();
            let ids: Vec<Id> = self.page().shapes.iter()
                .filter(|s| !embedded.contains(&s.id) && !self.anchors.contains_key(&s.id))
                .map(|s| s.id).collect();
            if ids.is_empty() { self.tell_me("No shapes beside the page to mirror"); return; }
            let sheet = self.sheet_rect();
            (ids, if horizontal { sheet.center()[0] } else { sheet.center()[1] })
        } else {
            return;
        };
        let bounds: HashMap<Id, Rect> = ids.iter().filter_map(|&id| Some((id, self.bounds(self.get(id)?)))).collect();
        self.change(|a| {
            for id in ids {
                let Some(r) = bounds.get(&id).copied() else { continue };
                a.modify(id, |s| {
                    if horizontal {
                        let new_x = 2.0 * axis - (r.x + r.w);
                        let dx = new_x - r.x;
                        match &mut s.kind {
                            Kind::Draw { pts, .. } => {
                                let w = r.w;
                                for p in pts { p[0] = w - p[0]; }
                                s.x += dx;
                            }
                            Kind::Line { from, to, bend, .. } => {
                                if from.is_none() && to.is_none() {
                                    let (x1, x2) = (s.x, s.x + s.w);
                                    s.x = 2.0 * axis - x1;
                                    s.w = (2.0 * axis - x2) - s.x;
                                }
                                *bend = -*bend;
                            }
                            _ => { s.x += dx; }
                        }
                    } else {
                        let new_y = 2.0 * axis - (r.y + r.h);
                        let dy = new_y - r.y;
                        match &mut s.kind {
                            Kind::Draw { pts, .. } => {
                                let h = r.h;
                                for p in pts { p[1] = h - p[1]; }
                                s.y += dy;
                            }
                            Kind::Line { from, to, bend, .. } => {
                                if from.is_none() && to.is_none() {
                                    let (y1, y2) = (s.y, s.y + s.h);
                                    s.y = 2.0 * axis - y1;
                                    s.h = (2.0 * axis - y2) - s.y;
                                }
                                *bend = -*bend;
                            }
                            _ => { s.y += dy; }
                        }
                    }
                });
            }
        });
    }

    /// Changes the look of what's picked, and of what's drawn next.
    pub fn restyle(&mut self, f: impl Fn(&mut Style)) {
        f(&mut self.style);
        let ids = self.sel.clone();
        self.change(|a| for id in ids { a.modify(id, |s| f(&mut s.style)); });
    }

    pub fn set_geo(&mut self, geo: Geo) {
        self.geo = geo;
        let ids: Vec<Id> = self.picked().iter().filter(|s| matches!(s.kind, Kind::Geo { .. })).map(|s| s.id).collect();
        self.change(|a| for id in ids {
            a.modify(id, |s| if let Kind::Geo { geo: g, .. } = &mut s.kind { *g = geo });
        });
    }

    fn with_group(&self, id: Id) -> Vec<Id> {
        match self.get(id).and_then(|s| s.group) {
            Some(g) => self.page().shapes.iter().filter(|s| s.group == Some(g)).map(|s| s.id).collect(),
            None => vec![id],
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.finish_edit();
        self.tool = tool;
        self.menu = None;
        if !matches!(tool, Tool::Select | Tool::Hand) { self.sel.clear(); }
        self.cursor = self.cursor_at(self.pointer);
    }

    // Camera.

    pub fn visible(&self) -> Rect {
        let [w, h] = self.pane.get();
        let c = self.cam();
        Rect::between(c.world([0.0, 0.0]), c.world([w, h]))
    }

    pub fn zoom_by(&mut self, k: f32) {
        let [w, h] = self.pane.get();
        self.set_cam(self.cam().zoom_at([w / 2.0, h / 2.0], self.cam().z * k));
    }

    /// Makes everything in the window bigger or smaller, a step at a time, or `None` for the usual size.
    pub fn scale_by(&mut self, up: Option<bool>) {
        const STEPS: [f32; 11] = [0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5];
        let now = self.prefs.scale;
        let to = match up {
            None => 1.0,
            Some(true) => STEPS.into_iter().find(|s| *s > now + 0.01).unwrap_or(2.5),
            Some(false) => STEPS.into_iter().rev().find(|s| *s < now - 0.01).unwrap_or(0.6),
        };
        self.prefer(|p| p.scale = to);
        self.tell_me(format!("Window at {:.0}%", to * 100.0));
    }

    pub fn zoom_to(&mut self, r: Rect, most: f32) {
        let [w, h] = self.pane.get();
        if w < 1.0 || h < 1.0 { return; }
        // Clear of the toolbar at the bottom.
        let h = (h - 60.0).max(60.0);
        let z = ((w - 80.0) / r.w.max(1.0)).min((h - 60.0) / r.h.max(1.0)).clamp(0.1, most);
        let c = r.center();
        self.set_cam(Cam { x: w / 2.0 - c[0] * z, y: h / 2.0 - c[1] * z, z });
    }

    /// Shows the page at a size that reads well, with what's drawn beside it when there's room.
    pub fn frame_page(&mut self) {
        let [w, h] = self.pane.get();
        if w < 1.0 || h < 1.0 { return; }
        let page = self.sheet_rect();
        let all = self.bounds_of(&self.page().shapes).map_or(page, |r| r.union(page));
        let room = w - 72.0;
        let r = if all.w * 0.7 <= room { all } else { page };
        let z = (room / r.w).clamp(0.7, 1.0);
        self.set_cam(Cam { x: 46.0 + ((room - r.w * z) / 2.0).max(0.0) - r.x * z, y: 46.0 - page.y * z, z });
    }

    pub fn zoom_fit(&mut self) {
        let r = self.bounds_of(&self.page().shapes).map_or(self.sheet_rect(), |r| r.union(self.sheet_rect()));
        self.zoom_to(r, 1.0);
    }

    // Editing text.

    pub fn edit(&mut self, id: Id) {
        self.finish_edit();
        let Some(s) = self.get(id) else { return };
        let (main, back) = match &s.kind {
            Kind::Geo { label: t, .. } | Kind::Text { src: t } | Kind::Note { src: t } | Kind::Math { src: t }
            | Kind::Plot { src: t, .. } | Kind::Sheet { name: t, .. } | Kind::Kanban { name: t, .. } | Kind::Line { label: t, .. } => (t.clone(), String::new()),
            Kind::Card { front, back, .. } => (front.clone(), back.clone()),
            Kind::Hide { hint, .. } => (hint.clone(), String::new()),
            Kind::Web { .. } | Kind::Video { .. } => { (self.wanted, self.sel) = (Some(id), vec![id]); return; }
            _ => return,
        };
        let mut main = TextEdit::new(main);
        main.set_caret(main.text.len());
        self.editing = Some(Editing { id, main, back: TextEdit::new(back), before: self.snapshot() });
        self.sel = vec![id];
        self.tool = Tool::Select;
    }

    /// Writes the open editor's text into its shape, which redraws as it's typed.
    pub fn edited(&mut self) {
        let Some(e) = &self.editing else { return };
        let (id, main, b) = (e.id, e.main.text.clone(), e.back.text.clone());
        self.modify(id, |s| match &mut s.kind {
            Kind::Geo { label: t, .. } | Kind::Text { src: t } | Kind::Note { src: t } | Kind::Math { src: t }
            | Kind::Plot { src: t, .. } | Kind::Line { label: t, .. } => *t = main,
            Kind::Sheet { name, .. } | Kind::Kanban { name, .. } => *name = main.replace('\n', " "),
            Kind::Card { front, back, .. } => { *front = main; *back = b; }
            Kind::Hide { hint, .. } => *hint = main.replace('\n', " "),
            _ => {}
        });
    }

    pub fn finish_edit(&mut self) {
        self.retitled();
        self.finish_task();
        self.finish_write();
        self.finish_cell(true);
        let Some(e) = self.editing.take() else { return };
        let empty = self.get(e.id).is_some_and(|s| match &s.kind {
            Kind::Text { src } | Kind::Math { src } => src.trim().is_empty(),
            _ => false,
        });
        if empty { self.remove(&HashSet::from([e.id])); }
        self.commit(e.before);
    }

    /// Types a LaTeX snippet at the caret. `|` marks where the caret goes; text gets `$` around it.
    pub fn insert_tex(&mut self, tex: &str) {
        if self.editing.is_none() && self.writing.is_none() { self.write_end(); }
        let in_math = self.editing.as_ref().and_then(|e| self.get(e.id)).is_some_and(|s| matches!(s.kind, Kind::Math { .. }))
            || self.writing.as_ref().is_some_and(|w| w.whole().starts_with("$$"));
        let on_shape = self.editing.is_some();
        let edit = match &mut self.editing {
            Some(e) if e.back.focused => &mut e.back,
            Some(e) => &mut e.main,
            None => match &mut self.writing { Some(w) => &mut w.edit, None => return },
        };
        let at = edit.range().0.min(edit.text.len());
        // Already between dollars on this line: an odd number of them comes before the caret.
        let line = edit.text[..at].rsplit('\n').next().unwrap_or_default();
        let bare = in_math || line.matches('$').count() % 2 == 1;
        let tex = if bare { tex.to_owned() } else { format!("${tex}$") };
        let caret = tex.find('|').unwrap_or(tex.len());
        edit.insert(&tex.replacen('|', "", 1));
        edit.set_caret(at + caret);
        if on_shape { self.edited() } else { self.wrote() }
    }

    // The pointer on the canvas, in the canvas's own points.

    pub fn grip_at(&self, w: P) -> Option<Grip> {
        if self.editing.is_some() { return None; }
        let tol = 9.0 / self.cam().z;
        let picked = self.picked();
        if let [s] = picked.as_slice() && let Kind::Line { .. } = s.kind {
            let (a, b, _) = self.ends(s);
            return [(a, LinePart::Start), (b, LinePart::End), (self.middle(s).0, LinePart::Bend)].into_iter()
                .find(|(p, _)| dist(*p, w) <= tol).map(|(_, part)| Grip::Line(s.id, part));
        }
        if !picked.iter().any(|s| resizable(s)) { return None; }
        let r = self.bounds_of(&picked)?.grow(4.0 / self.cam().z);
        if !r.grow(tol).contains(w) { return None; }
        let (l, rt) = ((w[0] - r.x).abs() <= tol, (w[0] - r.right()).abs() <= tol);
        let (t, b) = ((w[1] - r.y).abs() <= tol, (w[1] - r.bottom()).abs() <= tol);
        let h = (i8::from(rt) - i8::from(l && !rt), i8::from(b) - i8::from(t && !b));
        (h != (0, 0)).then_some(Grip::Box(h))
    }

    pub fn cursor_at(&self, w: P) -> Cursor {
        if self.space { return Cursor::Grab; }
        match self.tool {
            Tool::Hand => Cursor::Grab,
            Tool::Laser => Cursor::Hidden,
            Tool::Select if self.grip_at(w).is_none() && self.guide_at(w).is_some() => {
                if self.guide_at(w).is_some_and(|i| self.page().guides[i].down) { Cursor::ResizeEw } else { Cursor::ResizeNs }
            }
            Tool::Select if self.sprout_at(w).is_some() => Cursor::Crosshair,
            Tool::Select => match self.grip_at(w) {
                Some(Grip::Box((0, _))) => Cursor::ResizeNs,
                Some(Grip::Box((_, 0))) => Cursor::ResizeEw,
                Some(Grip::Box((x, y))) => if x == y { Cursor::ResizeNwse } else { Cursor::ResizeNesw },
                Some(Grip::Line(..)) => Cursor::Grab,
                None if self.pdf_under(w).is_some() => if self.pdf_under(w).is_some_and(|id| self.word_at(id, w, false).is_some()) { Cursor::Text } else { Cursor::Default },
                None => match self.touched(w).and_then(|id| self.get(id)) {
                    Some(s) => self.inner_cursor(s, w).unwrap_or(Cursor::Move),
                    None if self.sheet_rect().contains(w) => Cursor::Text,
                    None => Cursor::Default,
                },
            },
            Tool::Text => Cursor::Text,
            _ => Cursor::Crosshair,
        }
    }

    pub fn down(&mut self, s: P, clicks: u32, shift: bool, pan: bool) {
        let w = self.cam().world(s);
        self.pointer = w;
        self.menu = None;
        self.span = None;
        self.setup_open = false;
        self.new_menu = false;
        // Pointing at a cell while a formula is typed puts the cell in the formula.
        if !pan && self.point_ref(w) { return; }
        self.finish_edit();
        self.cancel_gesture();
        if !pan && self.playing.as_ref().is_some_and(|p| self.hit(w) != Some(p.id)) { self.stop(); }
        if pan || self.space || self.tool == Tool::Hand {
            self.gesture = Gesture::Pan { cam: self.cam() };
            return;
        }
        match self.tool {
            Tool::Select => if shift || !self.down_sprout(w) { self.down_select(w, clicks, shift) },
            Tool::Hand | Tool::Laser => {}
            Tool::Erase => {
                self.gesture_before = Some(self.snapshot());
                self.gesture = Gesture::Erase { last: w, hit: HashSet::new() };
                self.drag_erase(w);
            }
            Tool::Draw | Tool::Marker => {
                self.gesture_before = Some(self.snapshot());
                let kind = Kind::Draw { pts: vec![[0.0, 0.0]], marker: self.tool == Tool::Marker };
                let shape = Shape::new(kind, w[0], w[1], 0.0, 0.0, self.style);
                self.gesture = Gesture::Draw { id: shape.id, raw: vec![[0.0, 0.0]] };
                self.pages[self.cur].shapes.push(Rc::new(shape));
            }
            Tool::Arrow | Tool::Line => {
                self.gesture_before = Some(self.snapshot());
                let from = self.bindable(w, &[]);
                let kind = Kind::Line { arrow: self.tool == Tool::Arrow, from, to: None, bend: 0.0, route: Route::Curve, label: String::new() };
                let shape = Shape::new(kind, w[0], w[1], 0.0, 0.0, Style { fill: Fill::None, ..self.style });
                self.gesture = Gesture::Line { id: shape.id, part: LinePart::End };
                self.pages[self.cur].shapes.push(Rc::new(shape));
            }
            tool => {
                self.gesture_before = Some(self.snapshot());
                let empty = String::new;
                let kind = match tool {
                    Tool::Geo => Kind::Geo { geo: self.geo, label: empty() },
                    Tool::Note => Kind::Note { src: empty() },
                    Tool::Math => Kind::Math { src: empty() },
                    Tool::Plot => graph::fresh(),
                    Tool::Sheet => grid::fresh(self.next_sheet_name()),
                    Tool::Kanban => crate::kanban::fresh("Board"),
                    Tool::Cover => Kind::Cover { open: false },
                    Tool::Hide => Kind::Hide { on: 0, hint: empty(), open: false, sched: Sched::default() },
                    Tool::Card => Kind::Card { front: empty(), back: empty(), sched: Sched::default() },
                    _ => Kind::Text { src: empty() },
                };
                let shape = Shape::new(kind, w[0], w[1], 0.0, 0.0, self.style);
                self.gesture = Gesture::Create { id: shape.id, at: w };
                self.pages[self.cur].shapes.push(Rc::new(shape));
            }
        }
    }

    fn down_select(&mut self, w: P, clicks: u32, shift: bool) {
        let grip = self.grip_at(w);
        self.quote = None;
        if grip.is_none() && !shift && self.down_quote(w, clicks) { return; }
        if grip.is_none() {
            if let Some(id) = self.touched(w) {
                if self.grid.as_ref().is_some_and(|g| g.id != id) { self.grid = None; }
                if self.down_graph(id, w, clicks) || self.down_grid(id, w, clicks, shift) { return; }
            } else if let Some(i) = self.guide_at(w) {
                self.gesture_before = Some(self.snapshot());
                self.gesture = Gesture::Guide(i);
                return;
            }
        }
        if self.touched(w).is_none() { self.grid = None; }
        if clicks == 2 && grip.is_none() {
            match self.touched(w) {
                Some(id) => self.edit(id),
                // Words of the page: the first click opened them.
                None if self.sheet_rect().contains(w) => if !self.click_text(w, true) { self.guess_caret(w); },
                None => {
                    let before = self.snapshot();
                    let s = Shape::new(Kind::Text { src: String::new() }, w[0], w[1] - self.style.size.font() * 0.7, 0.0, 0.0, self.style);
                    let id = s.id;
                    self.pages[self.cur].shapes.push(Rc::new(s));
                    self.edit(id);
                    if let Some(e) = &mut self.editing { e.before = before; }
                }
            }
            return;
        }
        self.gesture_before = Some(self.snapshot());
        match grip {
            Some(Grip::Line(id, part)) => { self.gesture = Gesture::Line { id, part }; return; }
            Some(Grip::Box(handle)) => {
                let orig = self.picked();
                if let Some(from) = self.bounds_of(&orig) { self.gesture = Gesture::Resize { handle, from, orig }; }
                return;
            }
            None => {}
        }
        let Some(id) = self.touched(w) else {
            if !shift { self.sel.clear(); self.frame_sel = false; }
            self.gesture = Gesture::Marquee { at: w, to: w, base: self.sel.clone() };
            return;
        };
        self.frame_sel = false;
        let set = self.with_group(id);
        let was = self.sel.contains(&id);
        if shift {
            if was { self.sel.retain(|s| !set.contains(s)); } else { self.sel.extend(set); }
        } else if !was {
            self.sel = set;
        }
        self.gesture = Gesture::Press { at: w, narrow: (was && !shift && self.sel.len() > 1).then_some(id) };
    }

    pub fn drag(&mut self, s: P, from: P, shift: bool, alt: bool) {
        let w = self.cam().world(s);
        self.pointer = w;
        if let Gesture::Press { at, .. } = self.gesture {
            if dist(at, w) * self.cam().z < 4.0 || self.sel.is_empty() { return; }
            if alt {
                let new = self.copies(&self.picked_all(), [0.0, 0.0]);
                self.add(new);
            }
            for id in self.sel.clone() {
                let sel = self.sel.clone();
                self.unbind(id, |e| sel.contains(&e));
            }
            let orig = self.picked();
            let bounds = self.bounds_of(&orig).unwrap_or_default();
            self.gesture = Gesture::Move { at, orig, bounds };
        }
        match std::mem::take(&mut self.gesture) {
            Gesture::Pan { cam } => {
                self.set_cam(Cam { x: cam.x + s[0] - from[0], y: cam.y + s[1] - from[1], z: cam.z });
                self.gesture = Gesture::Pan { cam };
            }
            Gesture::Move { at, orig, bounds } => {
                let mut by = [w[0] - at[0], w[1] - at[1]];
                if shift { if by[0].abs() > by[1].abs() { by[1] = 0.0 } else { by[0] = 0.0 } }
                let snap = self.snap(Rect { x: bounds.x + by[0], y: bounds.y + by[1], ..bounds });
                if by[0] != 0.0 { by[0] += snap[0]; }
                if by[1] != 0.0 { by[1] += snap[1]; }
                for o in &orig { self.modify(o.id, |s| { s.x = o.x + by[0]; s.y = o.y + by[1]; }); }
                self.gesture = Gesture::Move { at, orig, bounds };
            }
            Gesture::Marquee { at, base, .. } => {
                let r = Rect::between(at, w);
                self.sel = base.clone();
                let hit: Vec<Id> = self.page().shapes.iter().filter(|s| { let b = self.bounds(s); if matches!(s.kind, Kind::Pdf { .. }) { r.covers(b) } else { b.meets(r) } }).map(|s| s.id).collect();
                let hit: Vec<Id> = hit.into_iter().flat_map(|id| self.with_group(id)).collect();
                for id in hit {
                    if !self.sel.contains(&id) { self.sel.push(id); }
                }
                self.span = self.boxed_text(at, w);
                self.gesture = Gesture::Marquee { at, to: w, base };
            }
            Gesture::Resize { handle, from, orig } => {
                self.resize(handle, from, &orig, w, shift);
                self.gesture = Gesture::Resize { handle, from, orig };
            }
            Gesture::Line { id, part } => {
                self.drag_line(id, part, w, shift);
                self.gesture = Gesture::Line { id, part };
            }
            Gesture::Sprout { from, side, line, at } => {
                self.drag_line(line, LinePart::End, w, shift);
                self.gesture = Gesture::Sprout { from, side, line, at };
            }
            Gesture::Draw { id, mut raw } => {
                if let Some(s) = self.get(id) {
                    let p = [w[0] - s.x, w[1] - s.y];
                    if shift { raw.truncate(1); }
                    if raw.last().is_none_or(|l| dist(*l, p) * self.cam().z > 1.5) { raw.push(p); }
                    let pts = raw.clone();
                    self.modify(id, |s| if let Kind::Draw { pts: d, .. } = &mut s.kind { *d = pts });
                }
                self.gesture = Gesture::Draw { id, raw };
            }
            Gesture::Create { id, at } => {
                let mut r = Rect::between(at, w);
                if shift {
                    let side = r.w.max(r.h);
                    r = Rect::between(at, [at[0] + side.copysign(w[0] - at[0]), at[1] + side.copysign(w[1] - at[1])]);
                }
                self.modify(id, |s| { [s.x, s.y, s.w, s.h] = [r.x, r.y, r.w, r.h]; });
                self.gesture = Gesture::Create { id, at };
            }
            g @ Gesture::Erase { .. } => { self.gesture = g; self.drag_erase(w); }
            Gesture::Graph(h) => { let h = self.drag_graph(h, w); self.gesture = Gesture::Graph(h); }
            Gesture::Grid(h) => { let h = self.drag_grid(h, w); self.gesture = Gesture::Grid(h); }
            Gesture::Margin(e) => { self.drag_edge(e, w[0]); self.gesture = Gesture::Margin(e); }
            Gesture::Guide(i) => {
                if let Some(g) = self.page_mut().guides.get_mut(i) { g.at = if g.down { w[0] } else { w[1] }; }
                self.gesture = Gesture::Guide(i);
            }
            Gesture::Quote { moved } => { let moved = self.drag_quote(w) || moved; self.gesture = Gesture::Quote { moved }; }
            g => self.gesture = g,
        }
    }

    fn drag_erase(&mut self, w: P) {
        let Gesture::Erase { last, mut hit } = std::mem::take(&mut self.gesture) else { return };
        let steps = (dist(last, w) * self.cam().z / 4.0).ceil().max(1.0) as usize;
        let tol = 4.0 / self.cam().z;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = [last[0] + (w[0] - last[0]) * t, last[1] + (w[1] - last[1]) * t];
            for s in &self.page().shapes { if !matches!(s.kind, Kind::Pdf { .. }) && self.hits(s, p, tol, false) { hit.insert(s.id); } }
        }
        self.gesture = Gesture::Erase { last: w, hit };
    }

    fn drag_line(&mut self, id: Id, part: LinePart, w: P, shift: bool) {
        let Some(s) = self.get(id).cloned() else { return };
        let (a, b, _) = self.ends(&s);
        if part == LinePart::Bend {
            if let Kind::Line { route, .. } = s.kind && route != Route::Curve {
                let (a, b) = self.ties(&s);
                let to = reroute(a, b, route, w);
                self.modify(id, |s| if let Kind::Line { bend, route, .. } = &mut s.kind { (*route, *bend) = to; });
                return;
            }
            let bend = bend_to(a, b, w);
            let bend = if bend.abs() * self.cam().z < 6.0 { 0.0 } else { bend };
            self.modify(id, |s| if let Kind::Line { bend: v, .. } = &mut s.kind { *v = bend });
            return;
        }
        let mut p = w;
        let other = if part == LinePart::End { a } else { b };
        if shift {
            let (len, step) = (dist(other, w), std::f32::consts::FRAC_PI_8);
            let ang = ((w[1] - other[1]).atan2(w[0] - other[0]) / step).round() * step;
            p = [other[0] + len * ang.cos(), other[1] + len * ang.sin()];
        }
        let taken = if let Kind::Line { from, to, .. } = s.kind { if part == LinePart::End { from } else { to } } else { None };
        let not: Vec<Id> = [Some(id), taken].into_iter().flatten().collect();
        let bind = self.bindable(p, &not);
        self.modify(id, |s| {
            let (start, end) = ([s.x, s.y], [s.x + s.w, s.y + s.h]);
            let (start, end) = if part == LinePart::End { (start, p) } else { (p, end) };
            [s.x, s.y, s.w, s.h] = [start[0], start[1], end[0] - start[0], end[1] - start[1]];
            if let Kind::Line { from, to, .. } = &mut s.kind { *(if part == LinePart::End { to } else { from }) = bind; }
        });
    }

    fn resize(&mut self, (hx, hy): Handle, r0: Rect, orig: &[Rc<Shape>], w: P, shift: bool) {
        const LEAST: f32 = 12.0;
        let mut r = r0;
        if hx > 0 { r.w = (w[0] - r0.x).max(LEAST); }
        if hx < 0 { r.w = (r0.right() - w[0]).max(LEAST); }
        if hy > 0 { r.h = (w[1] - r0.y).max(LEAST); }
        if hy < 0 { r.h = (r0.bottom() - w[1]).max(LEAST); }
        let fixed = shift || orig.iter().any(|s| keeps(s).is_some());
        if fixed && hx != 0 && hy != 0 {
            let k = (r.w / r0.w.max(1.0)).max(r.h / r0.h.max(1.0));
            [r.w, r.h] = [r0.w * k, r0.h * k];
        }
        if hx < 0 { r.x = r0.right() - r.w; }
        if hy < 0 { r.y = r0.bottom() - r.h; }
        let k = [r.w / r0.w.max(1.0), r.h / r0.h.max(1.0)];
        if let [one] = orig && matches!(one.kind, Kind::Sheet { .. }) { self.resize_grid(one, r); return; }
        for o in orig {
            let old = self.bounds(o);
            // A link's title stays the size it is under the picture.
            if let ([_], Some(words)) = (orig, keeps(o)) && hx != 0 {
                let w = (o.w * k[0]).max(80.0);
                let h = if o.h <= words { o.h } else { (o.h - words) * w / o.w + words };
                self.modify(o.id, |s| [s.x, s.y, s.w, s.h] = [if hx < 0 { r0.right() - w } else { r0.x }, if hy < 0 { r0.bottom() - h } else { r0.y }, w, h]);
                continue;
            }
            if keeps(o).is_some() && orig.len() == 1 { continue; }
            self.modify(o.id, |s| {
                s.x = r.x + (o.x - r0.x) * k[0];
                s.y = r.y + (o.y - r0.y) * k[1];
                match (&mut s.kind, &o.kind) {
                    (Kind::Draw { pts, .. }, Kind::Draw { pts: from, .. }) => {
                        *pts = from.iter().map(|p| [p[0] * k[0], p[1] * k[1]]).collect();
                    }
                    (Kind::Math { .. } | Kind::Kanban { .. }, _) => {}
                    (Kind::Text { .. }, _) => if hx != 0 { s.w = (if o.w > 0.0 { o.w } else { old.w }) * k[0]; },
                    (Kind::Line { .. }, _) => [s.w, s.h] = [o.w * k[0], o.h * k[1]],
                    (Kind::Note { .. } | Kind::Card { .. }, _) => [s.w, s.h] = [(o.w * k[0]).max(80.0), (o.h * k[1]).max(48.0)],
                    (Kind::Plot { .. } | Kind::Chart { .. }, _) => [s.w, s.h] = [(o.w * k[0]).max(240.0), (o.h * k[1]).max(200.0)],
                    _ => [s.w, s.h] = [o.w * k[0], o.h * k[1]],
                }
            });
        }
    }

    /// How far to shift `r` to line up with a shape in view, noting the guides to draw.
    fn snap(&mut self, r: Rect) -> P {
        let tol = 5.0 / self.cam().z;
        let seen = self.visible();
        let others: Vec<Rect> = self.page().shapes.iter()
            .filter(|s| !self.sel.contains(&s.id) && !matches!(s.kind, Kind::Line { .. } | Kind::Draw { .. }))
            .map(|s| self.bounds(s)).filter(|b| b.meets(seen)).collect();
        let stops = |lo: f32, len: f32| [lo, lo + len / 2.0, lo + len];
        let best = |mine: [f32; 3], theirs: &dyn Fn(&Rect) -> [f32; 3]| {
            others.iter().flat_map(|o| theirs(o).into_iter().map(move |t| (t, *o)))
                .flat_map(|(t, o)| mine.into_iter().map(move |m| (t - m, t, o)))
                .filter(|(d, ..)| d.abs() <= tol).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
        };
        // The page's edges and margins, and lines pulled out of the rulers, catch shapes as well.
        let c = self.page().column();
        let edges = [c.x, c.text_x(), c.text_x() + c.text_w(), c.x + c.w];
        let line = |down: bool| self.page().guides.iter().filter(move |g| g.down == down).map(|g| g.at);
        let lines = |mine: [f32; 3], at: &mut dyn Iterator<Item = f32>, down: bool| at
            .flat_map(|t| mine.map(|m| (t - m, t)))
            .filter(|(d, _)| d.abs() <= tol).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
            .map(|(d, t)| (d, t, if down { Rect::new(t, r.y, 0.0, r.h) } else { Rect::new(r.x, t, r.w, 0.0) }));
        let near = |a: Option<(f32, f32, Rect)>, b: Option<(f32, f32, Rect)>| [a, b].into_iter().flatten().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        let (sx, sy) = (stops(r.x, r.w), stops(r.y, r.h));
        let x = near(lines(sx, &mut edges.into_iter().chain(line(true)), true), best(sx, &|o| stops(o.x, o.w)));
        let y = near(lines(sy, &mut line(false), false), best(sy, &|o| stops(o.y, o.h)));
        let by = [x.map_or(0.0, |x| x.0), y.map_or(0.0, |y| y.0)];
        let r = Rect { x: r.x + by[0], y: r.y + by[1], ..r };
        self.guides.clear();
        if let Some((_, t, o)) = x { let u = r.union(o); self.guides.push(([t, u.y], [t, u.bottom()])); }
        if let Some((_, t, o)) = y { let u = r.union(o); self.guides.push(([u.x, t], [u.right(), t])); }
        by
    }

    pub fn up(&mut self) {
        let before = self.gesture_before.take();
        self.guides.clear();
        match std::mem::take(&mut self.gesture) {
            Gesture::Press { narrow, at } => {
                if let Some(id) = narrow { self.sel = self.with_group(id); }
                if let Some(id) = self.hit(at) && matches!(self.get(id).map(|s| &s.kind), Some(Kind::Cover { .. } | Kind::Hide { .. })) {
                    self.modify(id, |s| if let Kind::Cover { open } | Kind::Hide { open, .. } = &mut s.kind { *open = !*open });
                    return;
                }
            }
            Gesture::Move { .. } => self.dock(),
            Gesture::Marquee { at, to, .. } if dist(at, to) * self.cam().z < 4.0 && self.sel.is_empty() => {
                if self.sheet_rect().contains(at) { if !self.click_text(at, false) { self.guess_caret(at); } return; }
            }
            Gesture::Grid(h) => { self.up_grid(h); }
            Gesture::Guide(i) => self.drop_guide(i),
            Gesture::Draw { id, raw } => {
                let tol = 0.6 / self.cam().z;
                self.modify(id, |s| if let Kind::Draw { pts, .. } = &mut s.kind { *pts = simplify(&raw, tol) });
            }
            Gesture::Erase { hit, .. } => self.remove(&hit),
            Gesture::Line { id, .. } => {
                let short = self.get(id).is_some_and(|s| {
                    let (a, b, _) = self.ends(s);
                    dist(a, b) * self.cam().z < 6.0
                });
                if short && self.tool != Tool::Select {
                    self.remove(&HashSet::from([id]));
                } else {
                    // Between two shapes, it finds its own way.
                    let new = self.tool != Tool::Select && self.elbow;
                    if new && let Some(s) = self.get(id).cloned() && matches!(s.kind, Kind::Line { from: Some(_), to: Some(_), .. }) {
                        let (a, b) = self.ties(&s);
                        self.modify(id, |s| if let Kind::Line { route, .. } = &mut s.kind { *route = lean(a, b); });
                    }
                    self.sel = vec![id];
                }
                self.tool = Tool::Select;
            }
            Gesture::Sprout { from, side, line, at } => {
                self.up_sprout(from, side, line, at);
                // Words for the new box are typed straight away, all one step to undo.
                if let [id] = self.sel[..] && id != line {
                    self.edit(id);
                    if let (Some(e), Some(b)) = (&mut self.editing, before) { e.before = b; }
                    return;
                }
            }
            Gesture::Quote { moved } => { self.up_quote(moved); return; }
            Gesture::Create { id, .. } if self.tool == Tool::Hide => {
                if !self.hidden(id) { self.remove(&HashSet::from([id])); self.tell_me("Draw a box over a label on a picture or a PDF page"); }
                self.sel.clear();
            }
            Gesture::Create { id, at } => { self.created(id, at, before); self.dock(); return; }
            _ => {}
        }
        if let Some(b) = before { self.commit(b); }
    }

    /// A shape's drag ended: a click gets the usual size, and what holds text opens for typing.
    fn created(&mut self, id: Id, at: P, before: Option<Snapshot>) {
        let small = 10.0 / self.cam().z;
        self.modify(id, |s| {
            let clicked = s.w < small && s.h < small;
            let usual = match s.kind {
                Kind::Geo { .. } => [160.0, 100.0],
                Kind::Note { .. } => [240.0, 140.0],
                Kind::Plot { .. } => graph::SIZE,
                Kind::Cover { .. } => [200.0, 40.0],
                Kind::Kanban { .. } => crate::kanban::size(&[Lane::default(), Lane::default(), Lane::default()]),
                Kind::Card { .. } => [280.0, 160.0],
                _ => [0.0, 0.0],
            };
            if clicked { [s.w, s.h] = usual; [s.x, s.y] = [at[0] - usual[0] / 2.0, at[1] - usual[1] / 2.0]; }
            match s.kind {
                Kind::Text { .. } => { s.h = 0.0; if clicked { s.w = 0.0; s.y -= s.style.size.font() * 0.7; } }
                Kind::Math { .. } => [s.w, s.h] = [0.0, 0.0],
                Kind::Plot { .. } => [s.w, s.h] = [s.w.max(240.0), s.h.max(200.0)],
                Kind::Kanban { .. } => [s.w, s.h] = usual,
                Kind::Note { .. } | Kind::Card { .. } => [s.w, s.h] = [s.w.max(80.0), s.h.max(48.0)],
                _ => {}
            }
        });
        self.fit_grid(id);
        let types = self.get(id).is_some_and(|s| !matches!(s.kind, Kind::Geo { .. } | Kind::Plot { .. } | Kind::Sheet { .. } | Kind::Cover { .. } | Kind::Kanban { .. }));
        self.tool = Tool::Select;
        self.sel = vec![id];
        if types {
            // One step to undo covers making it and typing in it.
            self.edit(id);
            if let (Some(e), Some(b)) = (&mut self.editing, before) { e.before = b; }
        } else if let Some(b) = before {
            self.commit(b);
        }
        if self.get(id).is_some_and(|s| matches!(s.kind, Kind::Sheet { .. })) { self.grid = Some(Grid::at(id, (0, 0))); }
    }

    /// Puts everything back as it was before the pointer went down.
    pub fn cancel_gesture(&mut self) {
        self.guides.clear();
        self.gesture = Gesture::Idle;
        if let Some(b) = self.gesture_before.take() { self.restore(b); }
    }

    pub fn menu_at(&mut self, s: P) {
        let w = self.cam().world(s);
        self.finish_edit();
        self.pointer = w;
        self.menu_cell(w);
        if let Some(id) = self.hit(w) {
            if !self.sel.contains(&id) { self.sel = self.with_group(id); }
        } else {
            self.sel.clear();
        }
        self.menu = Some(s);
    }

    pub fn image(&self, file: &str) -> Option<Image> {
        self.pics.get(file)
    }

    // Flashcards.

    /// Front, back and schedule of a card, if it still exists.
    pub fn card(&self, c: &CardRef) -> Option<(String, String, Sched)> {
        let page = self.pages.iter().find(|p| p.id == c.page)?;
        match &c.key {
            CardKey::Shape(id) => match &page.shapes.iter().find(|s| s.id == *id)?.kind {
                Kind::Card { front, back, sched } => Some((front.clone(), back.clone(), *sched)),
                Kind::Hide { hint, sched, .. } => Some((if hint.trim().is_empty() { "What's hidden here?".into() } else { hint.clone() }, String::new(), *sched)),
                _ => None,
            },
            CardKey::Note(front) => {
                let (f, b) = note_cards(&page.note).into_iter().find(|(f, _)| f == front)?;
                let sched = page.reviews.get(&f).copied().unwrap_or_default();
                Some((f, b, sched))
            }
        }
    }

    pub fn cards(&self, only: Option<Id>) -> Vec<CardRef> {
        self.due(only, i64::MAX)
    }

    pub fn due(&self, only: Option<Id>, now: i64) -> Vec<CardRef> {
        self.scheds(only).into_iter().filter(|c| c.1.due <= now).map(|c| c.0).collect()
    }

    /// Every card with its schedule, without reading what it says.
    pub fn scheds(&self, only: Option<Id>) -> Vec<(CardRef, Sched)> {
        self.pages.iter().filter(|p| only.is_none_or(|id| id == p.id)).flat_map(|p| self.glance(p).cards.clone()).collect()
    }

    /// How FSRS takes my memory to work: the usual way, or as fitted to me.
    pub fn memory(&self) -> crate::srs::Memory {
        crate::srs::Memory { w: self.prefs.recall.as_slice().try_into().unwrap_or(crate::srs::USUAL), keep: self.prefs.keep }
    }

    /// What's waiting on every page: all that's due again, and as many new ones as today still takes.
    pub fn due_count(&self, now: i64) -> usize {
        let [again, new] = self.pages.iter().map(|p| self.glance(p).ready(now)).fold([0, 0], |a, b| [a[0] + b[0], a[1] + b[1]]);
        again + new.min(self.fresh_left())
    }

    /// How many more new cards today takes.
    pub fn fresh_left(&self) -> usize {
        if self.prefs.fresh == 0 { return usize::MAX; }
        let day = crate::progress::midnight(crate::kanban::today());
        let had = self.reviews.iter().rev().take_while(|r| r.at >= day).filter(|r| r.days == 0.0 && r.since == 0.0).count();
        (self.prefs.fresh as usize).saturating_sub(had)
    }

    pub fn start_study(&mut self, page: Option<Id>, all: bool) {
        self.finish_edit();
        let mut queue = if all { self.cards(page) } else { self.due(page, now_ms()) };
        if page.is_none() && !all {
            let mut left = self.fresh_left();
            let new: HashSet<u64> = self.scheds(None).into_iter().filter(|c| c.1.due == 0).map(|c| c.0.mark()).collect();
            queue.retain(|c| !new.contains(&c.mark()) || { let more = left > 0; left = left.saturating_sub(1); more });
        }
        (self.tasks, self.map) = (None, None);
        self.study = Some(Study { queue, page, ..Study::default() });
    }

    pub fn grade(&mut self, g: Grade) {
        let Some(st) = &mut self.study else { return };
        if !st.shown || st.queue.is_empty() { return; }
        let c = st.queue.remove(0);
        st.shown = false;
        // A missed card comes round again before the session ends.
        if g == Grade::Again { st.queue.push(c.clone()); } else { st.done += 1; }
        let Some((.., sched)) = self.card(&c) else { return };
        let next = sched.graded(g, now_ms(), &self.memory());
        let since = if sched.due == 0 { 0.0 } else { ((now_ms() - sched.seen()) as f32 / 86_400_000.0).max(0.0) };
        let r = crate::store::Review { at: now_ms(), page: c.page, grade: g as u8 + 1, days: sched.interval, card: c.mark(), since };
        self.reviews.push(r);
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.log_review(&r)) { self.problem = Some(format!("Couldn't note the answer down: {e}")); }
        let Some(page) = self.pages.iter_mut().find(|p| p.id == c.page) else { return };
        match c.key {
            CardKey::Shape(id) => {
                if let Some(s) = page.shapes.iter_mut().find(|s| s.id == id) {
                    let s = Rc::make_mut(s);
                    s.set_sched(next);
                    s.rev = next_rev();
                }
            }
            CardKey::Note(front) => { page.reviews.insert(front, next); }
        }
        page.rev = next_rev();
        self.dirty.insert(c.page);
    }

    // Search.

    /// What the search box lists: commands, then what's on my pages. Every page before a word is typed.
    pub fn find(&self, query: &str) -> Vec<Hit> {
        let q = query.trim().to_lowercase();
        let hit = |page, title: String, command| Hit { page, shape: None, title, line: String::new(), kind: "page", at: 0, command };
        if q.is_empty() {
            let mut all: Vec<&Page> = self.pages.iter().collect();
            all.sort_by_key(|p| std::cmp::Reverse(p.edited));
            return all.into_iter().take(40).map(|p| hit(p.id, crate::side::called(p), None)).collect();
        }
        let mut out: Vec<Hit> = crate::ui::COMMANDS.iter().enumerate().filter(|(_, c)| c.0.to_lowercase().contains(&q)).map(|(i, c)| hit(0, c.0.into(), Some(i))).collect();
        out.extend(self.seek(&q, &Default::default(), 3, 40));
        out
    }

    pub fn go(&mut self, h: &Hit) {
        self.search = None;
        self.study = None;
        self.open_id(h.page);
        if let Some(s) = h.shape.and_then(|id| self.get(id).cloned()) {
            self.zoom_to(self.bounds(&s), 1.5);
            self.sel = vec![s.id];
        } else if h.kind == "text" && let Some(i) = self.block_of_line(&h.line) {
            // Its place is known once the page has been laid out.
            if self.tops().is_some() && !self.fit_soon { self.show_block(i); } else { (self.show, self.fit_soon) = (Some(i), true); }
        }
    }
}

impl App {

    // How it looks.

    pub fn dark(&self) -> bool { if self.prefs.system { self.dusk.get() } else { !self.prefs.light } }

    pub fn themed(&self, id: &str) -> Option<&Theme> {
        theme::built().iter().chain(&self.desktop).chain(&self.themes).find(|t| t.id == id)
    }

    /// The theme for a side, or Pentine's own when it's gone.
    pub fn theme_for(&self, dark: bool) -> &Theme {
        let (id, usual) = if dark { (&self.prefs.night, theme::DARK) } else { (&self.prefs.day, theme::LIGHT) };
        self.themed(id).or_else(|| self.themed(usual)).unwrap_or(&theme::built()[0])
    }

    /// The theme in use: the one being made, while there is one.
    pub fn theme(&self) -> &Theme {
        self.settings.as_ref().and_then(|s| s.draft.as_ref()).map_or_else(|| self.theme_for(self.dark()), |d| &d.theme)
    }

    pub fn shapes(&self) -> Shapes { Shapes { round: self.prefs.round, boxed: self.prefs.boxed, size: self.prefs.size, lead: self.prefs.lead, words: crate::fonts::family(&self.prefs.words), heads: crate::fonts::family(if self.prefs.heads.is_empty() { &self.prefs.words } else { &self.prefs.heads }) } }
    pub fn look(&self) -> Rc<Look> {
        let (t, shapes) = (self.theme(), self.shapes());
        let mut skin = self.skin.borrow_mut();
        if let Some((was, with, l)) = &*skin && was == t && *with == shapes { return l.clone(); }
        let l = Rc::new({ let mut l = Look::new(t, shapes); l.pics = self.pics.clone(); l });
        *skin = Some((t.clone(), shapes, l.clone()));
        l
    }

    /// Wears a theme, on the side it suits.
    pub fn wear(&mut self, id: &str) {
        let Some(dark) = self.themed(id).map(Theme::dark) else { return };
        self.prefer(|p| {
            // The desktop's goes light and dark on its own.
            if dark || id == theme::DESKTOP { p.night = id.into(); }
            if !dark || id == theme::DESKTOP { p.day = id.into(); }
            if !p.system { p.light = !dark; }
        });
    }

    /// Reads the desktop's theme again, in case it changed.
    pub fn read_desktop(&mut self) {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return };
        self.desktop = [".local/state/omarchy/current/theme", ".config/omarchy/current/theme"].iter().find_map(|at| std::fs::read_to_string(home.join(at).join("colors.toml")).ok())
            .and_then(|t| Theme::read(&t, "This desktop").ok()).and_then(|v| v.into_iter().next()).map(|t| Theme { id: theme::DESKTOP.into(), ..t });
    }

    /// Tells the window its light or dark side and its fonts, when they changed.
    pub fn tell(&mut self, tx: &mut rune::Tx) {
        let scheme = if self.prefs.system { ColorScheme::System } else if self.theme().dark() { ColorScheme::Dark } else { ColorScheme::Light };
        let or = |mine: &str, usual: &str| if mine.trim().is_empty() { usual.to_owned() } else { format!("{}, {usual}", mine.trim()) };
        let want = (scheme, or(&self.prefs.font, "Inter"), or(&self.prefs.mono, "ui-monospace"));
        if self.told.as_ref() == Some(&want) { return; }
        if self.told.is_none() { crate::fonts::load(tx); }
        tx.set_color_scheme(scheme);
        // Asking for what's there already costs nothing.
        tx.set_font_families(want.1.clone(), want.2.clone());
        self.settling.set(3);
        self.whole.set(3);
        self.told = Some(want);
    }

    pub fn unit(&self) -> Unit { self.prefs.unit }
    pub fn prefer(&mut self, f: impl FnOnce(&mut Prefs)) { f(&mut self.prefs); self.prefs_dirty = true; }
}

pub fn resizable(s: &Shape) -> bool { !matches!(s.kind, Kind::Math { .. } | Kind::Kanban { .. } | Kind::Mark { .. }) }
