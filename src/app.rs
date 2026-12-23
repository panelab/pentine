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
    /// The set of LaTeX buttons on show, and the one pointed at.
    pub signs: (usize, Option<usize>),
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
            signs: (0, None), picking: None, title: TextEdit::default(), blocks: Vec::new(), writing: None, reading: Cell::new(false), span: None, sweeping: false, held: false, clicked: None, edge: 0.0, cut: None, heights: RefCell::default(), anchors: HashMap::new(),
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
        let ids = self.sel.clone();
        self.change(|a| for id in ids { a.modify(id, |s| { s.x += by[0]; s.y += by[1]; }); });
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
}
