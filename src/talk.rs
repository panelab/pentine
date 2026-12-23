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
                Ok(o) => String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("canvas: ").to_owned(),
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
