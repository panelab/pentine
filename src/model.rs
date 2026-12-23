//! What a page holds: its text, the shapes on and around it, and the review state of its cards.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::srs::Sched;

pub type Id = u64;
pub type P = [f32; 2];

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Unique across runs: the clock seeds it and every call moves past the last one handed out.
pub fn new_id() -> Id {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = now_ms() as u64 * 1000;
    let last = LAST.fetch_max(now, Ordering::Relaxed);
    if last < now { now } else { LAST.fetch_add(1, Ordering::Relaxed) + 1 }
}

/// A shape's version, for the view's memo. Undo brings an old shape back with its old version.
pub fn next_rev() -> u64 {
    static REV: AtomicU64 = AtomicU64::new(1);
    REV.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::enum_variant_names)]
pub enum Ink { #[default] Ink, Grey, Blue, Green, Red, Orange, Violet, Yellow }

impl Ink {
    pub const ALL: [Ink; 8] =
        [Ink::Ink, Ink::Grey, Ink::Blue, Ink::Green, Ink::Red, Ink::Orange, Ink::Violet, Ink::Yellow];

    pub fn name(self) -> &'static str {
        match self {
            Ink::Ink => "Ink", Ink::Grey => "Grey", Ink::Blue => "Blue", Ink::Green => "Green",
            Ink::Red => "Red", Ink::Orange => "Orange", Ink::Violet => "Violet", Ink::Yellow => "Yellow",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Fill { #[default] None, Tint, Solid }

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Size { S, #[default] M, L, XL }

impl Size {
    pub const ALL: [Size; 4] = [Size::S, Size::M, Size::L, Size::XL];
    pub fn stroke(self) -> f32 { [1.5, 2.5, 4.0, 7.0][self as usize] }
    pub fn font(self) -> f32 { [14.0, 18.0, 26.0, 40.0][self as usize] }
    pub fn name(self) -> &'static str { ["S", "M", "L", "XL"][self as usize] }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct Style { pub ink: Ink, pub fill: Fill, pub dashed: bool, pub size: Size }

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Geo { #[default] Rect, Ellipse, Diamond, Triangle, Pill, Cylinder, Hexagon }

/// How a line gets from one end to the other: straight or bowed, or in right angles that leave
/// downwards or sideways. The number is how far along the gap it turns.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Route { #[default] Curve, Down(f32), Across(f32) }

impl Route { pub fn is_curve(&self) -> bool { *self == Route::Curve } }

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Bars { #[default] Bar, Line, Pie }

impl Bars {
    pub const ALL: [Bars; 3] = [Bars::Bar, Bars::Line, Bars::Pie];
    pub fn name(self) -> &'static str { ["Bars", "Lines", "Pie"][self as usize] }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    /// Points are relative to the shape's `x, y`.
    Draw { pts: Vec<P>, marker: bool },
    Geo { geo: Geo, label: String },
    /// Runs from `x, y` to `x + w, y + h`. An end bound to a shape follows it. In right angles,
    /// `bend` is how far to the side of both ends it runs.
    Line { arrow: bool, from: Option<Id>, to: Option<Id>, bend: f32, #[serde(default, skip_serializing_if = "Route::is_curve")] route: Route, #[serde(default, skip_serializing_if = "String::is_empty")] label: String },
    /// `w` is 0 until the text is given a width to wrap at.
    Text { src: String },
    Note { src: String },
    Math { src: String },
    /// `view` is the window it was panned or zoomed to, `[x0, x1, y0, y1]`.
    Plot { src: String, #[serde(default, skip_serializing_if = "Option::is_none")] view: Option<[f64; 4]> },
    /// A spreadsheet. The shape's size follows from its columns and rows.
    Sheet { name: String, cols: Vec<f32>, cells: Vec<Vec<String>> },
    /// Draws the numbers of a sheet on the same page.
    Chart { sheet: Id, look: Bars },
    /// A strip hiding what's under it until it's clicked.
    Cover { open: bool },
    Card { front: String, back: String, sched: Sched },
    /// A label on a picture to recall: it covers what's under it on the shape it's `on`. `hint` is
    /// what can be asked besides "what's here".
    Hide { on: Id, #[serde(default, skip_serializing_if = "String::is_empty")] hint: String, #[serde(default)] open: bool, #[serde(default)] sched: Sched },
    /// Words marked on the page of a PDF it's `on`: a box for each line of them, from the shape's corner.
    Mark { on: Id, rects: Vec<[f32; 4]>, #[serde(default)] words: String },
    /// Page `n` of a PDF in the data folder, and what it says.
    Pdf { file: String, n: u32, #[serde(default)] words: String },
    /// A recording: when each shape was drawn and each line typed while it ran, in seconds.
    Sound { file: String, #[serde(default)] name: String, #[serde(default)] secs: f32, #[serde(default, skip_serializing_if = "Vec::is_empty")] ink: Vec<(Id, f32)>, #[serde(default, skip_serializing_if = "Vec::is_empty")] lines: Vec<(String, f32)> },
    Image { file: String, #[serde(default, skip_serializing_if = "String::is_empty")] name: String },
    /// A video of mine, and a still from it once there is one.
    Video { file: String, #[serde(default)] name: String, #[serde(default)] picture: String },
    /// A website, or a film on one. `known` once it's been read.
    Web { url: String, #[serde(default)] title: String, #[serde(default)] about: String, #[serde(default)] site: String, #[serde(default)] by: String, #[serde(default)] picture: String, #[serde(default)] film: bool, #[serde(default)] known: bool },
    /// Tasks in lanes. The shape's width follows from its lanes.
    Kanban { name: String, lanes: Vec<Lane> },
}

impl Kind {
    /// What it's called when an agent asks for one, or I search for one.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Draw { marker, .. } => if *marker { "marker" } else { "pen" },
            Kind::Geo { geo, .. } => match geo { Geo::Rect => "box", Geo::Ellipse => "ellipse", Geo::Diamond => "diamond", Geo::Triangle => "triangle", Geo::Pill => "pill", Geo::Cylinder => "cylinder", Geo::Hexagon => "hexagon" },
            Kind::Line { arrow, .. } => if *arrow { "arrow" } else { "line" },
            Kind::Text { .. } => "text", Kind::Note { .. } => "note", Kind::Math { .. } => "math", Kind::Plot { .. } => "graph", Kind::Sheet { .. } => "table",
            Kind::Chart { .. } => "chart", Kind::Cover { .. } => "cover", Kind::Card { .. } => "card", Kind::Hide { .. } => "hidden label", Kind::Mark { .. } => "highlight", Kind::Pdf { .. } => "pdf page", Kind::Sound { .. } => "recording", Kind::Image { .. } => "image", Kind::Video { .. } => "video", Kind::Web { film, .. } => if *film { "film" } else { "website" }, Kind::Kanban { .. } => "board",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Lane {
    pub name: String,
    #[serde(default)]
    pub ink: Ink,
    /// Tasks here are finished.
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub tasks: Vec<Task>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Task {
    #[serde(default = "new_id")]
    pub id: Id,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<jiff::civil::Date>,
    #[serde(default)]
    pub ink: Ink,
}

impl Task {
    pub fn new(text: impl Into<String>) -> Task { Task { id: new_id(), text: text.into(), note: String::new(), due: None, ink: Ink::Ink } }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Shape {
    pub id: Id,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub style: Style,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    pub kind: Kind,
    #[serde(skip, default = "next_rev")]
    pub rev: u64,
}

impl Shape {
    pub fn new(kind: Kind, x: f32, y: f32, w: f32, h: f32, style: Style) -> Shape {
        Shape { id: new_id(), x, y, w, h, style, group: None, kind, rev: next_rev() }
    }

    /// The schedule of a shape that's a card.
    pub fn sched(&self) -> Option<Sched> { match &self.kind { Kind::Card { sched, .. } | Kind::Hide { sched, .. } => Some(*sched), _ => None } }
    pub fn set_sched(&mut self, to: Sched) { if let Kind::Card { sched, .. } | Kind::Hide { sched, .. } = &mut self.kind { *sched = to; } }

    /// The picture or PDF page it's part of and moves with.
    pub fn on(&self) -> Option<Id> { match self.kind { Kind::Hide { on, .. } | Kind::Mark { on, .. } => Some(on), _ => None } }

    /// The text a search looks through.
    pub fn text(&self) -> String {
        match &self.kind {
            Kind::Geo { label: s, .. } | Kind::Text { src: s } | Kind::Note { src: s } | Kind::Math { src: s }
            | Kind::Plot { src: s, .. } | Kind::Line { label: s, .. } => s.clone(),
            Kind::Kanban { name, lanes } => {
                let tasks = lanes.iter().flat_map(|l| &l.tasks).map(|t| if t.note.is_empty() { t.text.clone() } else { format!("{}\n{}", t.text, t.note) });
                std::iter::once(name.clone()).chain(tasks).collect::<Vec<_>>().join("\n")
            }
            Kind::Sheet { name, cells, .. } => {
                let rows = cells.iter().map(|r| r.iter().filter(|c| !c.is_empty()).map(String::as_str).collect::<Vec<_>>().join("  "));
                std::iter::once(name.clone()).chain(rows).collect::<Vec<_>>().join("\n")
            }
            Kind::Card { front, back, .. } => format!("{front}\n{back}"),
            Kind::Hide { hint, .. } => hint.clone(),
            Kind::Mark { words, .. } | Kind::Pdf { words, .. } => words.clone(),
            Kind::Image { name, .. } | Kind::Video { name, .. } | Kind::Sound { name, .. } => name.clone(),
            Kind::Web { url, title, about, site, by, .. } => [title, about, site, by, url].map(String::as_str).join("\n"),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Cam { pub x: f32, pub y: f32, pub z: f32 }

impl Default for Cam {
    fn default() -> Self { Cam { x: 0.0, y: 0.0, z: 1.0 } }
}

impl Cam {
    pub fn world(self, s: P) -> P { [(s[0] - self.x) / self.z, (s[1] - self.y) / self.z] }
    pub fn screen(self, w: P) -> P { [w[0] * self.z + self.x, w[1] * self.z + self.y] }
    /// Zooms to `z`, keeping the world point under screen point `at` where it is.
    pub fn zoom_at(self, at: P, z: f32) -> Cam {
        let z = z.clamp(0.1, 8.0);
        let w = self.world(at);
        Cam { x: at[0] - w[0] * z, y: at[1] - w[1] * z, z }
    }
}

/// What's printed behind the page.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Paper { Plain, #[default] Dots, Grid, Ruled }

impl Paper {
    pub const ALL: [Paper; 4] = [Paper::Plain, Paper::Dots, Paper::Grid, Paper::Ruled];
    pub fn name(self) -> &'static str { ["Plain", "Dots", "Grid", "Ruled"][self as usize] }
}

/// Where the text runs on the board, and the margins either side of the words.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Column { pub x: f32, pub y: f32, pub w: f32, pub left: f32, pub right: f32 }

impl Default for Column {
    fn default() -> Self { Column { x: 0.0, y: 0.0, w: 760.0, left: 64.0, right: 64.0 } }
}

impl Column {
    pub const LEAST: f32 = 200.0;
    pub fn text_x(&self) -> f32 { self.x + self.left }
    pub fn text_w(&self) -> f32 { (self.w - self.left - self.right).max(Column::LEAST) }
}

/// A line dragged out of a ruler. It runs down the board at `at`, or across it.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Guide { pub down: bool, pub at: f32 }

/// Clear of the rulers, with the page's corner in view.
pub const HOME: P = [56.0, 48.0];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub id: Id,
    pub title: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub shapes: Vec<Rc<Shape>>,
    /// Review state of the note's `front :: back` lines, by front.
    #[serde(default)]
    pub reviews: BTreeMap<String, Sched>,
    #[serde(default)]
    pub cam: Cam,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub edited: i64,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub paper: Paper,
    #[serde(default)]
    pub guides: Vec<Guide>,
    /// Missing from pages saved when the text had a pane of its own.
    #[serde(default)]
    pub column: Option<Column>,
    /// Where each block of the text started when last laid out, so ink over the words can follow.
    #[serde(default)]
    pub flow: Vec<f32>,
    /// Changes with anything on the page.
    #[serde(skip, default = "next_rev")]
    pub rev: u64,
}

impl Page {
    pub fn new(title: impl Into<String>) -> Page {
        Page {
            id: new_id(), title: title.into(), note: String::new(), shapes: Vec::new(),
            reviews: BTreeMap::new(), cam: Cam { x: HOME[0], y: HOME[1], z: 1.0 }, created: now_ms(),
            edited: now_ms(), folder: String::new(), pinned: false, paper: Paper::default(), guides: Vec::new(),
            column: Some(Column::default()), flow: Vec::new(), rev: next_rev(),
        }
    }

    pub fn column(&self) -> Column { self.column.unwrap_or_default() }

    /// Gives an older page's text a place on its board, to the left of everything drawn there.
    pub fn settle(&mut self) {
        if self.column.is_some() { return; }
        let mut c = Column::default();
        let loose = || self.shapes.iter().filter(|s| !matches!(s.kind, Kind::Line { from: Some(_), to: Some(_), .. }));
        let (x, y) = loose().fold((f32::INFINITY, f32::INFINITY), |(x, y), s| (x.min(s.x), y.min(s.y)));
        if x.is_finite() { [c.x, c.y] = [x - c.w - 60.0, y - 40.0]; }
        self.column = Some(c);
        self.edited = self.edited.max(self.created);
        // No zoom yet: the page is framed when it's first opened.
        self.cam = Cam { x: 0.0, y: 0.0, z: 0.0 };
    }
}

/// A `front :: back` line in two, without its list bullet. A `::` inside inline code is just code.
pub fn split_card(line: &str) -> Option<(&str, &str)> {
    let mut seps = line.match_indices(" :: ").map(|(i, _)| i);
    let at = seps.find(|&i| line[..i].matches('`').count().is_multiple_of(2))?;
    let (front, back) = (line[..at].trim(), line[at + 4..].trim());
    // Only a bullet with a space after it: `**bold**` keeps its stars.
    let front = ["- ", "* ", "+ "].iter().find_map(|b| front.strip_prefix(b)).unwrap_or(front).trim();
    (!front.is_empty() && !back.is_empty()).then_some((front, back))
}

/// The `front :: back` lines of a note, outside code fences.
pub fn note_cards(note: &str) -> Vec<(String, String)> {
    let mut fenced = false;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut had = std::collections::HashSet::new();
    let mut maths = false;
    for line in note.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced { continue; }
        // A formula over several lines can have braces of its own.
        if line.starts_with("$$") && (line.len() < 4 || !line.ends_with("$$")) { maths = !maths; continue; }
        if maths { maths = !line.ends_with("$$"); continue; }
        let made = match split_card(line) { Some((f, b)) => vec![(f.to_owned(), b.to_owned())], None => crate::refs::blanks(line) };
        for (front, back) in made { if had.insert(front.clone()) { out.push((front, back)); } }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_lines_become_cards_but_code_does_not() {
        let note = "# Limits\n- What is $e$? :: about 2.718\n```rust\nstd :: fs\n```\nplain\nA :: B\nA :: C";
        assert_eq!(note_cards(note), [
            ("What is $e$?".to_owned(), "about 2.718".to_owned()),
            ("A".to_owned(), "B".to_owned()),
        ]);
    }

    #[test]
    fn a_bold_front_keeps_its_stars_and_inline_code_is_no_card() {
        assert_eq!(split_card("- **Bold** term :: yes"), Some(("**Bold** term", "yes")));
        assert_eq!(split_card("**Bold** :: yes"), Some(("**Bold**", "yes")));
        assert_eq!(split_card("Put ` :: ` between them"), None);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let cam = Cam { x: 30.0, y: -12.0, z: 0.7 };
        let at = [210.0, 95.0];
        let (before, after) = (cam.world(at), cam.zoom_at(at, 2.5).world(at));
        assert!((before[0] - after[0]).abs() < 1e-3 && (before[1] - after[1]).abs() < 1e-3);
    }

    #[test]
    fn ids_never_repeat() {
        let ids: std::collections::HashSet<_> = (0..5000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 5000);
    }
}
