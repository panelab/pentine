//! Presenting a page: its slides full screen with their graphs, tables and videos still working,
//! a laser and a pen to point with, and a window of my own with the notes and what comes next.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{
    Align, Color, Cursor, Cx, Drag, El, Icon, Key, KeyEvent, Phase, ScrollSpec, Shape as Path, SharedWindowSpec, SurfaceFit, TextStyle, Transition, Tx, col, el, row, text,
};
use rune_kit::markdown::MarkdownStyle;
use rune_kit::{Markdown, math};

use crate::app::{App, Gesture, Tool};
use crate::board::{inked, placed, plate};
use crate::deck::{Bit, Layout, Slide, Turn, What, slides};
use crate::geom::{Rect, smooth};
use crate::laser::Laser;
use crate::model::*;
use crate::theme::*;
use crate::write::embed;

/// A slide's own size. It's scaled to whatever screen it's on.
pub const SIZE: P = [1280.0, 720.0];
const SIDE_PAD: f32 = 84.0;
const ROOM: Rect = Rect { x: SIDE_PAD, y: 64.0, w: SIZE[0] - SIDE_PAD * 2.0, h: SIZE[1] - 64.0 - 60.0 };
const TEXT: f32 = 27.0;
/// The size of code, less when a line of it is long, and how much taller its lines are.
const CODE: f32 = 20.0;
const CODE_LINE: f32 = 1.6;
const CODE_PAD: [f32; 2] = [26.0, 22.0];
/// How long the buttons stay after the pointer stops.
const LINGER: Duration = Duration::from_millis(2200);
const DESK: &str = "presenter";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Hand { #[default] Free, Laser, Pen }

pub struct Talk {
    pub slides: Vec<Slide>,
    pub at: usize,
    pub step: usize,
    pub hand: Hand,
    pub laser: Laser,
    /// Every slide at once, and the one that's lit.
    pub grid: Option<usize>,
    pub help: bool,
    /// The screen gone black, or white.
    pub blank: Option<bool>,
    /// The number typed so far, for going to a slide.
    pub typed: String,
    pub began: Instant,
    /// My window with the notes is open.
    pub desk: bool,
    back: bool,
    /// The second my clock last showed.
    tick: Cell<u64>,
    ink: HashMap<usize, Vec<Vec<P>>>,
    /// How far each slide is shrunk so that everything on it fits.
    fits: RefCell<HashMap<usize, f32>>,
    looks: RefCell<HashMap<(usize, u64), Rc<Look>>>,
    moved: Cell<Option<Instant>>,
    /// The window filled the screen before it began.
    pub full: bool,
}

impl Talk {
    pub fn new(slides: Vec<Slide>, at: usize) -> Talk {
        Talk {
            at: at.min(slides.len().saturating_sub(1)), slides, step: 0, hand: Hand::Free, laser: Laser::default(), grid: None, help: false, blank: None, typed: String::new(), began: Instant::now(), desk: false,
            back: false, tick: Cell::new(0), ink: HashMap::new(), fits: RefCell::default(), looks: RefCell::default(), moved: Cell::new(None), full: false,
        }
    }

    pub fn slide(&self) -> &Slide { &self.slides[self.at] }
    fn near(&self) -> bool { self.moved.get().is_some_and(|t| t.elapsed() < LINGER) }
    fn stir(&self) -> bool { let was = self.near(); self.moved.set(Some(Instant::now())); !was }
}

// Going through it.

impl App {
    /// The open page as slides. Shapes beside the text go with the slide they're next to, and
    /// those over its words stay on the page.
    pub fn deck(&self) -> Vec<Slide> {
        let mut out = slides(&self.page().title, self.blocks.iter().map(|b| b.text.as_str()));
        let c = self.page().column();
        let tops = self.tops().unwrap_or_default();
        let end = tops.last().copied().unwrap_or(c.y);
        let mut beside: Vec<Vec<Id>> = vec![Vec::new(); out.len()];
        let mut loose = Vec::new();
        for s in &self.page().shapes {
            if self.embedded(s.id).is_some() || matches!(s.kind, Kind::Line { from: Some(_), to: Some(_), .. }) { continue; }
            let [x, y] = self.bounds(s).center();
            if self.blocks.is_empty() || y >= end { loose.push(s.id); continue; }
            if x > c.text_x() && x < c.text_x() + c.text_w() { continue; }
            let i = tops.windows(2).position(|w| y < w[1]).unwrap_or(0);
            match out.iter().rposition(|s| s.from <= i) { Some(n) => beside[n].push(s.id), None => loose.push(s.id) }
        }
        let alone = |from, ids| Slide { from, layout: Layout::Full, cols: [vec![Bit { what: What::Shapes(self.with_lines(ids)), at: 0 }], Vec::new()], ..Slide::default() };
        out = out.into_iter().zip(beside).flat_map(|(mut s, ids)| {
            if ids.is_empty() { return vec![s]; }
            // Next to a picture there's no room for another, so it follows on a slide of its own.
            if s.layout == Layout::Cover || !s.cols[1].is_empty() || s.cols[0].iter().any(|b| Slide::is_big(&b.what)) { let next = alone(s.from, ids); return vec![s, next]; }
            let busy = !s.cols[0].is_empty();
            s.cols[usize::from(busy)].push(Bit { what: What::Shapes(self.with_lines(ids)), at: 0 });
            if busy { s.layout = Layout::Split; } else if s.layout == Layout::Center { s.layout = Layout::Plain; }
            vec![s]
        }).collect();
        // What lies under the text, or on a page with none, is a slide for each group of it.
        let from = self.blocks.len();
        out.extend(self.islands(&loose).into_iter().map(|ids| alone(from, ids)));
        out
    }

    /// Those shapes and the arrows that run between them, in the page's order.
    fn with_lines(&self, ids: Vec<Id>) -> Vec<Id> {
        self.page().shapes.iter().filter(|s| ids.contains(&s.id) || matches!(s.kind, Kind::Line { from: Some(a), to: Some(b), .. } if ids.contains(&a) && ids.contains(&b))).map(|s| s.id).collect()
    }

    /// Shapes in groups: near each other, or joined by an arrow. Two graphs or videos only by an
    /// arrow, since each fills a slide. In the order they're read.
    fn islands(&self, ids: &[Id]) -> Vec<Vec<Id>> {
        let mut all: Vec<(Vec<Id>, Rect)> = ids.iter().filter_map(|id| self.get(*id)).map(|s| (vec![s.id], self.bounds(s))).collect();
        let joined = |a: &[Id], b: &[Id]| self.page().shapes.iter().any(|s| matches!(s.kind, Kind::Line { from: Some(f), to: Some(t), .. } if a.contains(&f) && b.contains(&t) || a.contains(&t) && b.contains(&f)));
        let whole = |ids: &[Id]| ids.iter().any(|id| self.get(*id).is_some_and(|s| crate::write::docks(&s.kind)));
        let mut i = 0;
        while i < all.len() {
            match (i + 1..all.len()).find(|&j| all[i].1.grow(70.0).meets(all[j].1) && !(whole(&all[i].0) && whole(&all[j].0)) || joined(&all[i].0, &all[j].0)) {
                Some(j) => { let (ids, r) = all.swap_remove(j); all[i].0.extend(ids); all[i].1 = all[i].1.union(r); i = 0; }
                None => i += 1,
            }
        }
        all.sort_by(|a, b| if a.1.y < b.1.bottom() && b.1.y < a.1.bottom() { a.1.x.total_cmp(&b.1.x) } else { a.1.y.total_cmp(&b.1.y) });
        all.into_iter().map(|a| a.0).collect()
    }

    /// Starts from the first slide, or from the one that's on screen now.
    pub fn present_page(&mut self, here: bool, tx: &mut Tx) {
        self.finish_edit();
        self.cancel_gesture();
        let deck = self.deck();
        if deck.is_empty() { return self.tell_me("There's nothing on this page to present yet"); }
        let seen = self.visible().center()[1];
        let at = if here { self.tops().and_then(|t| t.windows(2).position(|w| seen < w[1])).and_then(|i| deck.iter().rposition(|s| s.from <= i)).unwrap_or(0) } else { 0 };
        (self.study, self.tasks, self.settings, self.menu, self.search) = (None, None, None, None, None);
        self.setup_open = false;
        self.sel.clear();
        self.span = None;
        self.grid = None;
        self.tool = Tool::Select;
        self.laser.off();
        let mut t = Talk::new(deck, at);
        t.full = self.filled.get();
        self.talk = Some(t);
        tx.blur();
        tx.set_full_screen(true);
        tx.set_keep_awake(true);
    }

    pub fn end_talk(&mut self, tx: &mut Tx) {
        let Some(t) = self.talk.take() else { return };
        if !t.full { tx.set_full_screen(false); }
        tx.set_keep_awake(false);
        self.reel = None;
        self.stop();
        self.sel.clear();
        self.hot = None;
        self.cursor = Cursor::Default;
        // Back to the page where the talk was.
        if t.at > 0 { self.show = Some(t.slide().from.min(self.blocks.len().saturating_sub(1))); self.fit_soon = true; }
    }

    pub fn show_slide(&mut self, i: usize, step: usize) {
        let Some(t) = &mut self.talk else { return };
        let i = i.min(t.slides.len() - 1);
        t.back = i < t.at;
        (t.at, t.step) = (i, step.min(t.slides[i].steps));
        (t.blank, t.grid) = (None, None);
        t.typed.clear();
        let on: Vec<Id> = t.slide().cols.iter().flatten().filter_map(|b| if let What::Shapes(ids) = &b.what { Some(ids.clone()) } else { None }).flatten().collect();
        if self.reel.as_ref().is_some_and(|r| !on.contains(&r.id)) { self.reel = None; }
        if self.playing.as_ref().is_some_and(|p| !on.contains(&p.id)) { self.stop(); }
        self.hot = None;
    }

    /// The next click of this slide, or the next slide. `whole` skips what's left of this one.
    pub fn onward(&mut self, whole: bool) {
        let Some(t) = &mut self.talk else { return };
        if t.blank.take().is_some() { return; }
        if t.step < t.slide().steps && !whole { t.step += 1; return; }
        if t.at + 1 < t.slides.len() { let i = t.at + 1; self.show_slide(i, 0); }
    }

    pub fn backward(&mut self, whole: bool) {
        let Some(t) = &mut self.talk else { return };
        if t.blank.take().is_some() { return; }
        if t.step > 0 && !whole { t.step -= 1; return; }
        // A slide gone back to is as it was left.
        if t.at > 0 { let i = t.at - 1; self.show_slide(i, if whole { 0 } else { usize::MAX }); }
    }

    /// Writes the slides to a PDF beside my other downloads, on a thread of its own.
    pub fn save_pdf(&mut self, _: &mut Tx) {
        self.finish_edit();
        self.save();
        if self.deck().is_empty() { return self.tell_me("There's nothing on this page to present yet"); }
        let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else { return };
        let dir = Some(home.join("Downloads")).filter(|d| d.is_dir()).unwrap_or(home);
        let name: String = crate::side::title_of(self.page()).chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
        // One that's there already is left alone.
        let to = (1..).map(|n| dir.join(if n == 1 { format!("{}.pdf", name.trim()) } else { format!("{} {n}.pdf", name.trim()) })).find(|p| !p.exists()).expect("there's always another number");
        let (id, dark) = (self.page().id.to_string(), self.dark());
        self.tell_me("Making the PDF");
        self.links.wire.aside(move |say| {
            let made = std::env::current_exe().and_then(|me| std::process::Command::new(me).args(["slides", &id, "-o"]).arg(&to).arg(if dark { "--dark" } else { "--light" }).output());
            say(crate::web::News::Said(match made {
                Ok(o) if o.status.success() => format!("Saved the slides to {}", to.display()),
                Ok(o) => String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("pentine: ").to_owned(),
                Err(e) => format!("Couldn't make the PDF: {e}"),
            }));
        });
    }

    fn take_up(&mut self, h: Hand) { if let Some(t) = &mut self.talk { t.laser.off(); t.hand = if t.hand == h { Hand::Free } else { h }; } }

    fn open_desk(&mut self, tx: &mut Tx) {
        let Some(t) = &mut self.talk else { return };
        if std::mem::replace(&mut t.desk, true) { tx.focus_window(DESK); return; }
        let _ = tx.open_shared_window(window());
    }

    /// What moves by itself: a tail fading, the buttons going away. True when it shows.
    pub fn talk_on(&mut self, tx: &mut Tx) -> bool {
        if let Some(at) = self.talk_soon && self.pane.get()[0] > 0.0 && self.tops().is_some() {
            self.talk_soon = None;
            self.present_page(false, tx);
            self.show_slide(at, 0);
            return true;
        }
        if std::mem::take(&mut self.talk_left) { tx.set_full_screen(false); tx.set_keep_awake(false); }
        let mut changed = false;
        if self.laser.fade() { tx.instant(); tx.wake_after(Duration::from_millis(8)); changed = true; }
        let Some(t) = &self.talk else { return changed };
        if t.laser.fade() { tx.wake_after(Duration::from_millis(8)); changed = true; }
        if let Some(m) = t.moved.get() {
            let gone = m.elapsed();
            if gone >= LINGER { t.moved.set(None); changed = true; } else { tx.wake_after(LINGER - gone + Duration::from_millis(10)); }
        }
        changed
    }
}

pub fn window() -> SharedWindowSpec<App> {
    SharedWindowSpec::new(DESK, "Presenter", (1180.0, 640.0), desk).min_size((720.0, 460.0))
        .on_key_capture(|s: &mut App, e, tx| {
            // From here, Escape puts this window away and leaves the slides up.
            if e.key == Key::Escape { if let Some(t) = &mut s.talk { t.desk = false; } tx.close_window(); return true; }
            on_key(s, e, tx)
        })
        .poll(|s, _, tx| { if s.talk.is_none() && s.talk_soon.is_none() { tx.close_window(); return false; } tx.wake_after(Duration::from_millis(250)); s.talk.as_ref().is_some_and(|t| { let now = t.began.elapsed().as_secs(); t.tick.replace(now) != now }) })
        .on_close(|s: &mut App, _| if let Some(t) = &mut s.talk { t.desk = false; })
}

pub fn on_key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(t) = &mut s.talk else { return false };
    let shift = e.mods.shift;
    if t.help { t.help = false; if e.key == Key::Escape { return true; } }
    if let Some(p) = t.grid {
        let n = t.slides.len();
        let to = match &e.key {
            Key::Left => p.saturating_sub(1),
            Key::Right => (p + 1).min(n - 1),
            Key::Up => p.checked_sub(ACROSS).unwrap_or(p),
            Key::Down => if p + ACROSS < n { p + ACROSS } else { p },
            Key::Home => 0,
            Key::End => n - 1,
            Key::Enter => { s.show_slide(p, 0); return true; }
            Key::Text(k) if k == " " => { s.show_slide(p, 0); return true; }
            Key::Escape => { t.grid = None; return true; }
            Key::Text(k) if matches!(k.as_str(), "o" | "g") => { t.grid = None; return true; }
            _ => return true,
        };
        t.grid = Some(to);
        return true;
    }
    match &e.key {
        Key::Escape => if t.hand != Hand::Free { s.take_up(Hand::Free); } else if t.blank.take().is_none() && t.typed.is_empty() { s.end_talk(tx); } else { t.typed.clear(); },
        Key::Right | Key::Down | Key::PageDown => s.onward(shift),
        Key::Left | Key::Up | Key::PageUp | Key::Backspace => s.backward(shift),
        Key::Enter => match t.typed.parse::<usize>() { Ok(n) => s.show_slide(n.max(1) - 1, 0), Err(_) => s.onward(shift) },
        Key::Home => s.show_slide(0, 0),
        Key::End => s.show_slide(usize::MAX, 0),
        Key::Function(5) => s.end_talk(tx),
        Key::Function(11) => { let on = s.filled.get(); tx.set_full_screen(!on); }
        Key::Text(k) if !e.mods.cmd && !e.mods.alt => match k.to_lowercase().as_str() {
            " " => if shift { s.backward(false) } else { s.onward(false) },
            "l" | "x" => s.take_up(Hand::Laser),
            "d" => s.take_up(Hand::Pen),
            "c" => { let at = t.at; t.ink.remove(&at); }
            "z" => { let at = t.at; if let Some(i) = t.ink.get_mut(&at) { i.pop(); } }
            "o" | "g" => { t.laser.off(); t.grid = Some(t.at); }
            "b" | "." => t.blank = if t.blank == Some(true) { None } else { Some(true) },
            "w" => t.blank = if t.blank == Some(false) { None } else { Some(false) },
            "p" | "n" => s.open_desk(tx),
            "f" => { let on = s.filled.get(); tx.set_full_screen(!on); }
            "t" => crate::side::flip(s, tx),
            "?" | "h" => t.help = true,
            n if n.bytes().all(|b| b.is_ascii_digit()) && t.typed.len() < 4 => t.typed.push_str(n),
            _ => {}
        },
        _ => {}
    }
    true
}

// Drawing one.

/// Markdown in a slide's type.
fn md(l: &Look, src: &str, size: f32, ink: Color, code: f32) -> Markdown {
    let head = |k: f32| TextStyle::new((size * k).round(), 680.0).lh((size * k * 1.25).round()).tracking(-0.4).family(l.shapes.heads);
    let style = MarkdownStyle::from_kit(&l.k).body_font(TextStyle::new(size, 420.0).lh((size * 1.5).round()).family(l.shapes.words)).text(ink).heading_color(ink)
        .heading_font(1, head(1.5)).heading_font(2, head(1.3)).heading_font(3, head(1.12)).math_scale(3.0)
        .list(size * 1.35, size * 0.42).quote(l.accent, 4.0, 24.0, l.muted)
        .code_block(plate(l), l.edge).code_block_font(TextStyle { size: code, line_height: (code * CODE_LINE).round(), ..MONO }).code_block_padding(CODE_PAD[0], CODE_PAD[1]).code_block_radius(l.r(12.0))
        .table_outline(None).table_header_fill(Color::TRANSPARENT).table_header_rule(l.text.alpha(0.34)).table_rules(l.text.alpha(0.13)).table_flush_left(true)
        .diagram_surface(l.sheet, Color::TRANSPARENT, l.text.alpha(0.05));
    Markdown::new(crate::refs::plain(src).into_owned()).style(style).tasks_read_only()
}

fn set(l: &Look, key: String, src: &str, size: f32, ink: Color) -> El { set_code(l, key, src, size, ink, CODE) }

fn set_code(l: &Look, key: String, src: &str, size: f32, ink: Color, code: f32) -> El {
    // A formula on lines of its own is put on one, where a colour can go before it.
    let src = if src.starts_with("```") { src.to_owned() } else if src.starts_with("$$") { inked(&src.lines().map(str::trim).collect::<Vec<_>>().join(" ").replace("$$ ", "$$").replace(" $$", "$$"), ink) } else { inked(src, ink) };
    rune::memo(format!("t{key}"), (src.clone(), l.version, size.to_bits(), ink.hex(), code.to_bits(), math::version(&key)), || math::collect(&key, || md(l, &src, size, ink, code).build(&l.k)))
}

/// Something `size` big, scaled about its corner to fit in `most`.
fn scaled(e: El, [w, h]: P, most: P, limit: f32) -> El {
    let k = (most[0] / w.max(1.0)).min(most[1] / h.max(1.0)).min(limit);
    el().size(w * k, h * k).child(el().absolute(0.0, 0.0).origin(0.0, 0.0).scale(k).transition(Transition::none()).child(e))
}

/// Shapes off the page as they are there, at the size the slide has for them. While `live` a graph
/// is dragged and zoomed, a video plays and a cover opens.
fn shapes(s: &App, cx: &mut Cx<App>, l: &Look, ids: &[Id], most: P, live: bool) -> El {
    let on: Vec<Rc<Shape>> = ids.iter().filter_map(|id| s.get(*id)).cloned().collect();
    // Things of a size set in a row line up; a drawing keeps its places.
    let row_of = on.len() > 1 && on.iter().all(|x| s.embedded(x.id).is_some());
    if row_of {
        let gap = 28.0;
        let each = [(most[0] - gap * (on.len() - 1) as f32) / on.len() as f32, most[1]];
        return on.iter().fold(row().gap(gap).items_center(), |r, x| r.child(shapes(s, cx, l, &[x.id], each, live)));
    }
    let Some(all) = on.iter().map(|x| s.bounds(x)).reduce(Rect::union) else { return el() };
    let all = all.grow(if on.len() > 1 { 6.0 } else { 0.0 });
    let k = (most[0] / all.w.max(1.0)).min(most[1] / all.h.max(1.0)).min(2.4);
    let mut world = el().size(1.0, 1.0).absolute(0.0, 0.0).origin(0.0, 0.0).scale(k).transition(Transition::none());
    let mut inner = el().size(1.0, 1.0).absolute(-all.x, -all.y);
    for x in &on {
        let e = placed(s, cx, l, x, false).transition(Transition::none());
        inner = inner.child(if live && matches!(x.kind, Kind::Video { .. } | Kind::Web { .. }) { e } else { e.inert() });
    }
    world = world.child(inner);
    let mut out = el().size(all.w * k, all.h * k).child(world);
    if !live { return out; }
    for x in on.iter().filter(|x| matches!(x.kind, Kind::Plot { .. } | Kind::Cover { .. })) {
        let (id, r) = (x.id, s.bounds(x));
        let pad = el().key(format!("touch-{id}")).absolute((r.x - all.x) * k, (r.y - all.y) * k).size(r.w * k, r.h * k);
        if matches!(x.kind, Kind::Cover { .. }) {
            out = out.child(pad.role("button").label("Reveal").on_press(move |s: &mut App| s.modify(id, |x| if let Kind::Cover { open } = &mut x.kind { *open = !*open })));
            continue;
        }
        let at = move |x: f32, y: f32| [r.x + x / k, r.y + y / k];
        out = out.child(pad.role("figure").label("Graph").cursor(s.cursor)
            .on_pointer_move_local(move |s: &mut App, p, _| {
                (s.pointer, s.hot) = (at(p.x, p.y), Some(id));
                let c = s.get(id).cloned().and_then(|x| s.graph_cursor(&x, s.pointer));
                s.cursor = c.unwrap_or(Cursor::Default);
                if let Some(t) = &s.talk { t.stir(); }
            })
            .on_hover_change(|s: &mut App, over, _| if !over { s.hot = None; s.cursor = Cursor::Default; })
            .on_wheel(move |s: &mut App, e, tx| { (s.pointer, s.hot) = (at(e.x, e.y), Some(id)); tx.instant(); s.wheel_graph(s.pointer, e.dy, true) })
            .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
                let w = at(d.x, d.y);
                s.pointer = w;
                match d.phase {
                    // The pencil in its corner is for the page.
                    Phase::Down => if w[1] - r.y > crate::graph::HEAD || w[0] < r.right() - 34.0 { s.down_graph(id, w, 1); }
                    Phase::Move => if let Gesture::Graph(h) = std::mem::take(&mut s.gesture) { let h = s.drag_graph(h, w); s.gesture = Gesture::Graph(h); }
                    Phase::Up => if matches!(s.gesture, Gesture::Graph(_)) { s.up(); }
                }
                tx.instant();
            }));
    }
    out
}

/// About how tall words will be, to know what's left for a picture under them.
fn tall(t: &str, w: f32) -> f32 {
    let each = |l: &str| ((l.chars().count() as f32 * TEXT * 0.5 / w).ceil().max(1.0)) * TEXT * 1.5;
    t.lines().map(each).sum::<f32>() + 20.0
}

/// How the words of a column are set.
#[derive(Clone, Copy)]
struct Voice { size: f32, ink: Color, center: bool }

struct Place<'a> { i: usize, step: usize, live: bool, l: &'a Look }

/// The pieces of one column. `least` is what a big one gets however many words there are.
fn pieces(s: &App, cx: &mut Cx<App>, p: &Place<'_>, bits: &[Bit], n: usize, [w, h]: P, Voice { size, ink, center }: Voice) -> El {
    let l = p.l;
    let big = bits.iter().filter(|b| Slide::is_big(&b.what)).count().max(1) as f32;
    let words: f32 = bits.iter().map(|b| match &b.what { What::Text(t) | What::Head(t) => tall(t, w), What::Code { src, .. } => src.lines().count() as f32 * CODE * CODE_LINE + 20.0, _ => 22.0 }).sum();
    let room = [w, ((h - words) / big).max(h * 0.42 / big)];
    let mut c = col().w(w);
    if center { c = c.items_center(); }
    for (j, b) in bits.iter().enumerate() {
        let key = format!("{}-{n}-{j}", p.i);
        let e = match &b.what {
            What::Head(t) => set(l, key.clone(), &format!("# {t}"), size, ink),
            What::Text(t) if t.starts_with('|') || crate::part::alert(t).is_some() => {
                // Tables and alerts keep a size of their own, so one is scaled up to the words round it.
                let (k, name) = (size / if t.starts_with('|') { 15.0 } else { l.shapes.size }, format!("table-{key}"));
                let tall = cx.layout_size(&name).map_or(200.0, |z| z[1]);
                note(s, cx, &name, tall);
                let drawn = match crate::part::alert(t) {
                    Some((kind, words)) => crate::write::callout(l, kind, crate::board::md(l, &words, l.shapes.size, l.text, 2.0).hard_breaks(true).build(&l.k)),
                    None => crate::board::md(l, t, 15.0, ink, 2.0).build(&l.k),
                };
                scaled(col().key(name).w(w / k).child(drawn), [w / k, tall], [w, f32::MAX], k)
            }
            // Words with no marks in them can be set to the middle.
            What::Text(t) if center && !t.contains(['$', '`', '*', '[', '_', '~', '<']) && crate::write::marker(t).is_none() && !t.starts_with(['>', '#', '|']) =>
                text(t.replace('\n', " ")).font(TextStyle::new(size, 420.0).lh((size * 1.5).round()).family(l.shapes.words)).color(ink).wrap().align(Align::Center),
            What::Text(t) => { let e = set(l, key.clone(), t, size, ink); if center { e.w_fit() } else { e } }
            What::Code { src, lit } => code(l, key.clone(), src, lit, p.step.saturating_sub(b.at), w),
            What::Diagram(t) => {
                let name = format!("drawn-{key}");
                let z = cx.layout_size(&name);
                note(s, cx, &name, z.map_or(0.0, |z| z[1]));
                let e = col().key(name).w_fit().child(crate::board::md(l, t, 15.0, l.text, 2.0).build(&l.k).w_fit());
                row().w_full().justify_center().child(scaled(e, z.unwrap_or([600.0, 300.0]), room, 2.4))
            }
            What::Block(t) => match crate::plug::block(t) {
                Some((m, _)) => {
                    let name = format!("drawn-{key}");
                    let z = cx.layout_size(&name);
                    note(s, cx, &name, z.map_or(0.0, |z| z[1]));
                    // As wide as it is on the page, so it's laid out the same, then made to fit.
                    let wide = s.page().column().text_w();
                    let e = col().key(name).w(wide).child(crate::block::shown(l, &m, t, &format!("s{key}"), wide, &crate::block::Spot::Slide));
                    row().w_full().justify_center().child(scaled(e, [wide, z.map_or(300.0, |z| z[1])], room, 2.4))
                }
                None => el(),
            },
            What::Shapes(ids) => row().w_full().justify_center().child(shapes(s, cx, l, ids, room, p.live && p.step >= b.at)),
        };
        let list = |b: &Bit| matches!(&b.what, What::Text(t) if crate::write::marker(t).is_some());
        // The items of a list stay as close as they'd be in one piece.
        let gap = if j == 0 { 0.0 } else if list(b) && list(&bits[j - 1]) { size * 0.42 } else { size * 0.85 };
        let on = p.step >= b.at;
        c = c.child(el().key(format!("bit-{key}")).w_full().pt(gap).child(
            { let e = if center { col().w_full().items_center().child(e) } else { col().w_full().child(e) }; let e = e.opacity(if on { 1.0 } else { 0.0 }).offset(0.0, if on { 0.0 } else { 10.0 }); if on { e } else { e.inert() } }));
    }
    c
}

/// Asks for another frame when something was laid out at another size than last time.
fn note(s: &App, _: &mut Cx<App>, key: &str, h: f32) {
    if s.sized.borrow_mut().insert(key.to_owned(), h).is_none_or(|was| (was - h).abs() > 0.5) { s.settling.set(s.settling.get().max(2)); }
}

/// Code, with the lines that aren't being talked about dimmed.
fn code(l: &Look, key: String, src: &str, lit: &[Vec<(usize, usize)>], step: usize, w: f32) -> El {
    let long = src.lines().skip(1).map(|l| l.chars().count()).max().unwrap_or(0).max(1) as f32;
    let size = ((w - CODE_PAD[0] * 2.0 - 4.0) / (long * 0.605)).clamp(11.0, CODE);
    let high = (size * CODE_LINE).round();
    let body = set_code(l, key.clone(), src, TEXT, l.text, size);
    let Some(on) = lit.get(step.min(lit.len().saturating_sub(1))) else { return body };
    let lines = src.lines().count().saturating_sub(2);
    let mut over = el().absolute(0.0, 0.0).w_full().h_full().inert();
    for i in 0..lines {
        let dim = !on.is_empty() && !on.iter().any(|(a, b)| (*a..=*b).contains(&i));
        over = over.child(el().key(format!("dim-{key}-{i}")).absolute(2.0, 1.0 + CODE_PAD[1] + i as f32 * high).w_full().pr(4.0).h(high)
            .child(el().w_full().h_full().fill(plate(l).alpha(0.74))).opacity(if dim { 1.0 } else { 0.0 }));
    }
    el().w_full().child(body).child(over)
}

/// The look a slide with a background of its own is drawn in.
fn dressed(s: &App, t: &Talk, i: usize, l: &Rc<Look>) -> (Rc<Look>, Option<Id>) {
    let Some(b) = &t.slides[i].back else { return (l.clone(), None) };
    let picture = embed(b);
    let c = if picture.is_some() { "#0b0b0d".to_owned() } else { b.clone() };
    if rune::color::hex(&c).is_none() { return (l.clone(), None); }
    let made = t.looks.borrow_mut().entry((i, l.version)).or_insert_with(|| {
        let mut own = Theme { canvas: c.clone(), ..s.theme().clone() };
        own.colors.retain(|k, _| Ink::ALL.iter().any(|i| i.name().eq_ignore_ascii_case(k)));
        own.colors.insert("surface".into(), c);
        Rc::new(Look::new(&own, s.shapes()))
    }).clone();
    (made, picture)
}

/// Slide `i` at `k` times its own size.
fn stage(s: &App, cx: &mut Cx<App>, i: usize, step: usize, k: f32, live: bool) -> El {
    let (Some(t), base) = (&s.talk, s.look()) else { return el() };
    let slide = &t.slides[i];
    let (l, picture) = dressed(s, t, i, &base);
    let l = &*l;
    let was = s.still.replace(!live);
    let p = Place { i, step, live, l };
    let plain = Voice { size: TEXT, ink: l.text, center: false };

    let mut e = el().size(SIZE[0], SIZE[1]).absolute(0.0, 0.0).origin(0.0, 0.0).scale(k).clip_soft(0.0).fill(l.sheet);
    if let Some(img) = picture.and_then(|id| s.get(id)).and_then(|x| match &x.kind { Kind::Image { file, .. } => s.image(file), Kind::Web { picture, .. } | Kind::Video { picture, .. } => s.image(picture), _ => None }) {
        e = e.child(el().absolute(0.0, 0.0).size(SIZE[0], SIZE[1]).pixels_fit(img.pixels(), SurfaceFit::Fill)).child(el().absolute(0.0, 0.0).size(SIZE[0], SIZE[1]).fill(Color::BLACK.alpha(0.58)));
    }
    let grand = matches!(slide.layout, Layout::Cover | Layout::Center | Layout::Fact | Layout::Quote);
    if grand && picture.is_none() {
        // A little of the accent in the corner, as light on the wall.
        let a = if l.dark() { 0.20 } else { 0.13 };
        e = e.child(el().absolute(SIZE[0] - 760.0, -480.0).size(1100.0, 960.0).inert().radial_gradient([0.5, 0.5], [550.0, 480.0], [(0.0, l.accent.alpha(a)), (0.5, l.accent.alpha(a * 0.35)), (1.0, l.accent.alpha(0.0))]));
    }

    // Laid out as wide as it is when shrunk, so a slide with too much on it still fills its width.
    let f = t.fits.borrow().get(&i).copied().unwrap_or(1.0);
    let room = [ROOM.w / f, ROOM.h / f];
    let title = |size: f32, c: Color| slide.head.first().map(|b| match &b.what { What::Head(h) => (h.clone(), size, c), _ => (String::new(), size, c) });
    let head = |t: Option<(String, f32, Color)>, weight: f32, center: bool| t.map(|(h, size, c)| {
        let style = TextStyle::new(size, weight).lh((size * 1.12).round()).tracking(-size * 0.022).family(l.shapes.heads);
        if h.contains(['$', '`', '*', '[']) { let e = set(l, format!("head-{i}"), &h, size, c); return if center { e.w_fit() } else { e }; }
        let e = text(h).font(style).color(c).wrap();
        if center { e.align(Align::Center) } else { e }
    });
    let [a, b] = &slide.cols;
    let mut body = col().key(format!("fit-{i}")).absolute(0.0, 0.0).w(room[0]);
    let mut middle = true;
    match slide.layout {
        Layout::Cover => {
            if let Some(h) = head(title(80.0, l.text), 720.0, false) { body = body.child(el().max_w(980.0).child(h)); }
            body = body.child(el().w(72.0).h(6.0).radius(3.0).fill(l.accent).mt(30.0).mb(28.0)).child(pieces(s, cx, &p, a, 0, [room[0].min(900.0), room[1] * 0.5], Voice { size: 30.0, ink: l.muted, center: false }));
        }
        Layout::Center => {
            body = body.items_center();
            if let Some(h) = head(title(68.0, l.text), 720.0, true) { body = body.child(el().max_w(1000.0).pb(if a.is_empty() { 0.0 } else { 30.0 }).child(h)); }
            body = body.child(pieces(s, cx, &p, a, 0, [room[0], room[1] * 0.7], Voice { size: 30.0, ink: if slide.head.is_empty() { l.text } else { l.muted }, center: true }));
        }
        Layout::Fact => {
            body = body.items_center();
            if let Some(h) = head(title(168.0, l.accent), 760.0, true) { body = body.child(h); }
            body = body.child(el().pt(18.0).child(pieces(s, cx, &p, a, 0, [room[0].min(860.0), room[1] * 0.5], Voice { size: 32.0, ink: l.muted, center: true })));
        }
        Layout::Quote => {
            if let Some(h) = head(title(30.0, l.muted), 600.0, false) { body = body.child(el().pb(26.0).child(h)); }
            body = body.child(text("\u{201c}").font(TextStyle::new(150.0, 700.0).lh(96.0)).color(l.accent));
            for (n, b) in a.iter().enumerate() {
                let said = if let What::Text(t) = &b.what { t.lines().map(|l| l.trim_start_matches('>').trim()).collect::<Vec<_>>().join("\n") } else { String::new() };
                let e = if said.is_empty() { pieces(s, cx, &p, std::slice::from_ref(b), 10 + n, room, plain) }
                    else if n == 0 { col().max_w(1040.0).child(set(l, format!("said-{i}"), &said, 44.0, l.text)) }
                    else { el().pt(26.0).child(set(l, format!("by-{i}-{n}"), &said, 26.0, l.muted)) };
                body = body.child(e.opacity(if step >= b.at { 1.0 } else { 0.0 }));
            }
        }
        Layout::Full if slide.head.is_empty() && a.len() + b.len() == 1 && Slide::is_big(&a.iter().chain(b).next().expect("one").what) => {
            let wide = [SIZE[0] - 72.0, SIZE[1] - 72.0];
            let bits = pieces(s, cx, &p, if a.is_empty() { b } else { a }, 0, wide, Voice { center: true, ..plain });
            s.still.set(was);
            return framed(s, t, i, k, live, l, e.child(row().absolute(36.0, 36.0).size(wide[0], wide[1]).center().child(bits)));
        }
        Layout::Plain | Layout::Split | Layout::Flipped | Layout::Full => {
            let mut left = room[1];
            if let Some(h) = head(title(48.0, l.text), 700.0, false) { left -= 54.0 * (slide.title.chars().count() as f32 * 24.0 / room[0]).ceil().max(1.0) + 30.0; body = body.child(el().w_full().pb(30.0).child(h)); }
            if !b.is_empty() && !a.is_empty() || slide.layout == Layout::Flipped {
                let gap = 56.0;
                // Words get a little less than what's shown beside them.
                let alone = |c: &[Bit]| c.iter().all(|b| Slide::is_big(&b.what));
                let share = if alone(b) && !alone(a) { 0.46 } else if alone(a) && !alone(b) { 0.54 } else { 0.5 };
                let w = room[0] - gap;
                let (x, y) = (pieces(s, cx, &p, a, 0, [w * share, left], plain), pieces(s, cx, &p, b, 1, [w * (1.0 - share), left], plain));
                let sides = if slide.layout == Layout::Flipped { [y, x] } else { [x, y] };
                let r = row().w_full().gap(gap);
                body = body.child(if alone(a) || alone(b) { r.items_center().min_h(left * 0.92) } else { r.items_start() }.children(sides));
            } else {
                let bits = if a.is_empty() { b } else { a };
                let e = pieces(s, cx, &p, bits, 0, [room[0], left], plain);
                // With nothing to read above it, a picture sits in the middle of what's left.
                body = body.child(if bits.iter().all(|b| Slide::is_big(&b.what)) { e.min_h(left).justify_center() } else { e });
            }
            middle = slide.head.is_empty();
        }
    }
    let tall = cx.layout_size(&format!("fit-{i}")).map(|z| z[1]);
    let mut top = 0.0;
    if let Some(h) = tall {
        note(s, cx, &format!("fit-{i}"), h);
        let over = h * f / ROOM.h;
        if over > 1.005 && f > 0.3 {
            t.fits.borrow_mut().insert(i, (f * (1.0 / over).sqrt().min(0.97)).max(0.3));
            s.settling.set(s.settling.get().max(2));
        }
        if middle { top = ((ROOM.h - h * f) / 2.0).max(0.0); }
    }
    s.still.set(was);
    // Nothing jumps into place: a slide shows once it's been measured.
    let ready = tall.is_some_and(|h| h * f / ROOM.h <= 1.005 || f <= 0.3);
    e = e.child(el().absolute(ROOM.x, ROOM.y + top).size(ROOM.w, ROOM.h).origin(0.0, 0.0).scale(f).transition(Transition::none()).opacity(if ready { 1.0 } else { 0.0 }).child(body));
    framed(s, t, i, k, live, l, e)
}

/// The number in the corner, ink over the slide, and its place on the screen.
fn framed(s: &App, t: &Talk, i: usize, k: f32, live: bool, l: &Look, mut e: El) -> El {
    if i > 0 && t.slides[i].layout != Layout::Full {
        e = e.child(row().absolute(ROOM.x, SIZE[1] - 42.0).size(ROOM.w, 20.0).items_center().inert()
            .child(text(crate::side::title_of(s.page()).to_owned()).font(TextStyle::new(14.0, 480.0).lh(20.0)).color(l.faint).grow(1.0).truncate()).child(text((i + 1).to_string()).font(TextStyle::new(14.0, 520.0).lh(20.0)).color(l.faint)));
    }
    if let Some(all) = t.ink.get(&i) {
        let c = l.ink(Ink::Red);
        let p = all.iter().fold(Path::new(), |p, pts| p.stroke(smooth(pts), 4.5, c));
        e = e.child(el().absolute(0.0, 0.0).size(SIZE[0], SIZE[1]).inert().shape(p));
    }
    let e = el().size(SIZE[0] * k, SIZE[1] * k).child(e);
    if live { e } else { e.inert() }
}

/// A sheet over a slide that points at it or draws on it, `k` times its size.
fn hand(s: &App, t: &Talk, k: f32, key: &str) -> El {
    let e = el().key(key.to_owned()).absolute(0.0, 0.0).size(SIZE[0] * k, SIZE[1] * k);
    let at = move |x: f32, y: f32| [x / k, y / k];
    let _ = s;
    match t.hand {
        Hand::Free => e.inert(),
        Hand::Laser => e.cursor(Cursor::Hidden)
            .on_pointer_move_local(move |s: &mut App, p, tx| if let Some(t) = &s.talk { t.laser.to(at(p.x, p.y), p.pressing); tx.instant(); })
            .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| if let Some(t) = &s.talk { t.laser.to(at(d.x, d.y), d.phase != Phase::Up); tx.instant(); })
            .on_hover_change(|s: &mut App, over, _| if !over && let Some(t) = &s.talk { t.laser.off(); }),
        Hand::Pen => e.cursor(Cursor::Crosshair).on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let Some(t) = &mut s.talk else { return };
            let all = t.ink.entry(t.at).or_default();
            if d.phase == Phase::Down { all.push(Vec::new()); }
            if let Some(run) = all.last_mut() && run.last().is_none_or(|p| crate::geom::dist(*p, at(d.x, d.y)) > 1.0) { run.push(at(d.x, d.y)); }
            tx.instant();
        }),
    }
}

/// The laser's light, drawn over a slide in the slide's own points.
fn light(t: &Talk, k: f32) -> El { el().absolute(0.0, 0.0).size(1.0, 1.0).inert().origin(0.0, 0.0).scale(k).child(t.laser.draw(SIZE)) }

pub fn view(s: &App, cx: &mut Cx<App>, l: &Look) -> El {
    let Some(t) = &s.talk else { return el() };
    let size = cx.layout_size("talk").unwrap_or_else(|| cx.window_size().into());
    if let Some(at) = t.grid { return overview(s, cx, l, at, size); }
    let k = (size[0] / SIZE[0]).min(size[1] / SIZE[1]).max(0.05);
    let (w, h) = (SIZE[0] * k, SIZE[1] * k);
    let slide = t.slide();
    let step = if s.bare { slide.steps } else { t.step };
    let own = dressed(s, t, t.at, &s.look()).0;
    let way = if t.back { -1.0 } else { 1.0 };
    let turn = match slide.turn {
        Turn::Slide => Transition::asymmetric(Transition::offset(way * 70.0 * k, 0.0).combined(Transition::opacity()), Transition::offset(way * -70.0 * k, 0.0).combined(Transition::opacity())),
        Turn::Up => Transition::asymmetric(Transition::offset(0.0, way * 70.0 * k).combined(Transition::opacity()), Transition::offset(0.0, way * -70.0 * k).combined(Transition::opacity())),
        Turn::Fade => Transition::opacity(),
        Turn::Zoom => Transition::scale(0.94).combined(Transition::opacity()),
        Turn::None => Transition::none(),
    };
    let near = t.near() && !s.bare;
    let mut screen = el().absolute((size[0] - w) / 2.0, (size[1] - h) / 2.0).size(w, h)
        .child(el().key(format!("slide-{}", t.at)).absolute(0.0, 0.0).size(w, h).transition(turn).child(stage(s, cx, t.at, step, k, !s.bare)));
    if !s.bare { screen = screen.child(hand(s, t, k, "hand")).child(light(t, k)); }
    let mut root = el().key("talk").role("application").label("Presentation").w_full().h_full().fill(own.sheet).clip_soft(0.0)
        .cursor(if near { Cursor::Default } else { Cursor::Hidden })
        .on_background_press(|s: &mut App| s.onward(false))
        // With the laser or the pen in hand the buttons only come up from the bottom edge.
        .on_pointer_move_local(move |s: &mut App, p, tx| if s.talk.as_ref().is_some_and(|t| t.hand != Hand::Free && p.y < size[1] - 110.0 || !t.stir()) { tx.live_only(); })
        .child(screen);
    if s.bare { return root; }
    // How far along it is.
    let all: usize = t.slides.iter().map(|s| s.steps + 1).sum();
    let done: usize = t.slides[..t.at].iter().map(|s| s.steps + 1).sum::<usize>() + t.step + 1;
    root = root.child(el().key("so-far").pin(Some(0.0), None, None, Some(0.0)).h(3.0).w(size[0] * done as f32 / all as f32).fill(own.accent).inert());
    if let Some(dark) = t.blank { root = root.child(el().key("blank").absolute(0.0, 0.0).w_full().h_full().fill(if dark { Color::BLACK } else { Color::WHITE }).transition(Transition::opacity()).cursor(Cursor::Hidden).on_press(|s: &mut App| s.onward(false))); }
    root = root.child(buttons(s, t, l, near));
    if !t.typed.is_empty() {
        root = root.child(row().absolute(0.0, 0.0).w_full().h_full().center().inert().child(l.float(row().key("going").role("status").px(26.0).h(72.0).items_center().radius(l.r(14.0))).child(text(format!("Slide {}, then Enter", t.typed)).font(TITLE).color(l.text))));
    }
    if t.help { root = root.child(help(l)); }
    root
}

fn small(key: &str, i: &'static Icon, name: &str, on: bool, l: &Look) -> El { crate::ui::tool_button(format!("talk-{key}"), i, name, on, l) }

fn buttons(s: &App, t: &Talk, l: &Look, near: bool) -> El {
    let line = || el().w(1.0).h(20.0).mx(4.0).self_center().fill(l.edge);
    let bar = l.float(row().key("talk-bar").role("toolbar").label("Presentation").padding(6.0).gap(2.0).items_center().radius(l.r(14.0))).on_background_press(|_: &mut App| {})
        .child(small("back", &BACK, "Back  Left", false, l).on_press(|s: &mut App| s.backward(false)))
        .child(el().w(76.0).center().child(text(format!("{} / {}", t.at + 1, t.slides.len())).font(UI).color(l.text)))
        .child(small("next", &RIGHT, "Next  Right", false, l).on_press(|s: &mut App| s.onward(false)))
        .child(line())
        .child(small("laser", &LASER, "Laser  L", t.hand == Hand::Laser, l).on_press(|s: &mut App| s.take_up(Hand::Laser)))
        .child(small("pen", &PEN, "Draw  D, clear  C", t.hand == Hand::Pen, l).on_press(|s: &mut App| s.take_up(Hand::Pen)))
        .child(small("grid", &GRID, "Every slide  O", false, l).on_press(|s: &mut App| if let Some(t) = &mut s.talk { t.grid = Some(t.at); }))
        .child(small("notes", &PRESENTER, "My window: notes, next slide, time  P", t.desk, l).on_press(|s: &mut App, tx: &mut Tx| s.open_desk(tx)))
        .child(small("dark", if l.dark() { &SUN } else { &MOON }, "Dark or light  T", false, l).on_press(crate::side::flip))
        .child(small("full", &FIT, "Full screen  F", s.filled.get(), l).on_press(|s: &mut App, tx: &mut Tx| { let on = s.filled.get(); tx.set_full_screen(!on); }))
        .child(small("keys", &KEYS, "Keys  ?", t.help, l).on_press(|s: &mut App| if let Some(t) = &mut s.talk { t.help = !t.help; }))
        .child(line())
        .child(small("end", &CLOSE, "End  Esc", false, l).on_press(|s: &mut App, tx: &mut Tx| s.end_talk(tx)));
    let bar = bar.opacity(if near { 1.0 } else { 0.0 }).offset(0.0, if near { 0.0 } else { 12.0 });
    row().absolute(0.0, 0.0).w_full().h_full().justify_center().items_end().pb(18.0).hover_passes_below().child(if near { bar } else { bar.inert() })
}

const WHILE: [(&str, &str); 12] = [
    ("Next, back", "Space, arrows"), ("Next slide, skipping clicks", "Shift Right"), ("Laser", "L"), ("Draw on the slide, undo, clear", "D, Z, C"), ("Every slide", "O"), ("Go to a slide", "Its number, Enter"),
    ("My window: notes, next slide, time", "P"), ("Black screen, white screen", "B, W"), ("Dark or light", "T"), ("Full screen", "F"), ("First, last", "Home, End"), ("End", "Esc"),
];

fn help(l: &Look) -> El {
    let mut c = l.float(col().key("talk-keys").role("dialog").label("Keys").w(440.0).padding(22.0).radius(l.r(14.0))).child(text("While presenting").font(TITLE).color(l.text).pb(8.0));
    for (n, k) in WHILE { c = c.child(row().w_full().h(32.0).items_center().child(text(n).font(UI).color(l.text).grow(1.0)).child(text(k).font(SMALL.mono()).color(l.muted))); }
    crate::ui::veil(l).key("talk-help").justify_center().child(c.modal(true, |s: &mut App| if let Some(t) = &mut s.talk { t.help = false; }))
}

const ACROSS: usize = 4;

/// Every slide, small.
fn overview(s: &App, cx: &mut Cx<App>, l: &Look, at: usize, size: P) -> El {
    let Some(t) = &s.talk else { return el() };
    let (gap, pad) = (22.0, 40.0);
    let k = ((size[0] - pad * 2.0 - gap * (ACROSS - 1) as f32) / ACROSS as f32 / SIZE[0]).max(0.05);
    let mut list = col().key("talk-grid").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).padding(pad).gap(gap);
    for (r, run) in t.slides.chunks(ACROSS).enumerate() {
        let mut line = row().w_full().gap(gap);
        for (n, slide) in run.iter().enumerate() {
            let i = r * ACROSS + n;
            let on = i == at;
            let mut e = col().key(format!("thumb-{i}")).role("button").label(format!("Slide {}: {}", i + 1, slide.title)).gap(8.0).press_scale(0.98).on_press(move |s: &mut App| s.show_slide(i, 0))
                .child(el().size(SIZE[0] * k, SIZE[1] * k).radius(l.r(8.0)).clip_rounded(l.r(8.0)).child(stage(s, cx, i, slide.steps, k, false))
                    .child(el().absolute(0.0, 0.0).w_full().h_full().radius(l.r(8.0)).border(if on { 2.5 } else { 1.0 }, if on { l.accent } else { l.edge }).inert()))
                .child(row().gap(8.0).w(SIZE[0] * k).child(text((i + 1).to_string()).font(SMALL).color(if on { l.accent } else { l.faint })).child(text(slide.title.clone()).font(SMALL).color(if on { l.text } else { l.muted }).truncate()));
            if on { e = e.a11y_selected(true); }
            line = line.child(e);
        }
        list = list.child(line);
    }
    el().key("talk").role("application").label("Every slide").w_full().h_full().fill(l.board).child(list)
}

fn clock(t: Duration) -> String {
    let t = t.as_secs();
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

/// My own window: the slide as they see it, what's next, my notes and the time.
fn desk(s: &App, cx: &mut Cx<App>) -> El {
    let l = &*s.look();
    cx.foreground(l.text);
    cx.press_cursor(Cursor::Pointer);
    let Some(t) = &s.talk else { return el().w_full().h_full().fill(l.board) };
    let size: P = cx.layout_size("desk").unwrap_or_else(|| cx.window_size().into());
    let (pad, gap) = (18.0, 18.0);
    let side = ((size[0] - pad * 2.0 - gap) * 0.36).max(220.0);
    let k = ((size[0] - pad * 2.0 - gap - side) / SIZE[0]).min((size[1] - 130.0) / SIZE[1]).max(0.05);
    let ring = |e: El, k: f32| el().size(SIZE[0] * k, SIZE[1] * k).radius(l.r(8.0)).clip_rounded(l.r(8.0)).child(e).child(el().absolute(0.0, 0.0).w_full().h_full().radius(l.r(8.0)).border(1.0, l.edge).inert());
    let slide = t.slide();
    let now = ring(stage(s, cx, t.at, t.step, k, false).child(hand(s, t, k, "desk-hand")).child(light(t, k)), k);
    let small_text = |t: String| text(t).font(SMALL).color(l.muted);
    // What the next press brings: more of this slide, or the one after.
    let coming = if t.step < slide.steps { Some((t.at, t.step + 1)) } else { (t.at + 1 < t.slides.len()).then_some((t.at + 1, 0)) };
    let k2 = side / SIZE[0];
    let next = match coming {
        // One slide can't be laid out twice in a window, so more of this one is said in words.
        Some((i, step)) if i != t.at => ring(stage(s, cx, i, step, k2, false), k2),
        c => el().size(side, SIZE[1] * k2).radius(l.r(8.0)).border(1.0, l.edge).center().child(small_text(if c.is_some() { format!("{} more on this slide", slide.steps - t.step) } else { "That's the last one".into() })),
    };
    let notes = if slide.notes.trim().is_empty() { small_text("No notes on this slide. Write them on the page as <!-- like this -->.".into()).wrap() } else { crate::board::md(l, &slide.notes, 19.0, l.text, 1.0).build(&l.k) };
    let b = |key: &str, i, name: &str, on| small(&format!("desk-{key}"), i, name, on, l);
    let top = row().w_full().h(56.0).items_center().gap(6.0)
        .child(text(clock(t.began.elapsed())).font(TextStyle::new(30.0, 640.0).lh(38.0)).color(l.text))
        .child(b("clock", &UNDO, "Start the clock again", false).on_press(|s: &mut App| if let Some(t) = &mut s.talk { t.began = Instant::now(); }))
        .child(el().grow(1.0))
        .child(text(format!("Slide {} of {}", t.at + 1, t.slides.len())).font(BODY).color(l.muted).pr(10.0))
        .child(b("laser", &LASER, "Laser: point at my slide, it shows on theirs  L", t.hand == Hand::Laser).on_press(|s: &mut App| s.take_up(Hand::Laser)))
        .child(b("pen", &PEN, "Draw  D", t.hand == Hand::Pen).on_press(|s: &mut App| s.take_up(Hand::Pen)))
        .child(b("back", &BACK, "Back", false).on_press(|s: &mut App| s.backward(false)))
        .child(b("next", &RIGHT, "Next", false).on_press(|s: &mut App| s.onward(false)));
    col().key("desk").w_full().h_full().fill(l.board).px(pad).pb(pad).child(top)
        .child(row().w_full().grow(1.0).min_h(0.0).gap(gap)
            .child(col().gap(10.0).child(now).child(small_text(if slide.steps > 0 { format!("Click {} of {}", t.step, slide.steps) } else { String::new() })))
            .child(col().w(side).h_full().gap(10.0).child(next).child(col().key("desk-notes").w_full().grow(1.0).min_h(0.0).pt(8.0).scroll(ScrollSpec { stick_bottom: false }).child(notes))))
}

/// What the app keeps for talks beside the talk itself.
pub type Sized = RefCell<HashMap<String, f32>>;
