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
