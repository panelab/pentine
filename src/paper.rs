//! The page as paper: what's printed on it, the rulers along its edges with margins to drag, and
//! guides pulled out of them.

use rune::{Color, Cursor, Drag, El, LineCap, Phase, Pixels, Shape as Path, TextStyle, Tx, col, el, row, text};
use serde::{Deserialize, Serialize};

use crate::app::{App, Gesture};
use crate::geom::{Rect, outline};
use crate::lens::Num;
use crate::model::*;
use crate::theme::*;

/// How thick a ruler is.
pub const RULE: f32 = 22.0;
const STEP: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge { Left, LeftMargin, RightMargin, Right }

impl Edge {
    const ALL: [Edge; 4] = [Edge::Left, Edge::LeftMargin, Edge::RightMargin, Edge::Right];
    fn name(self) -> &'static str { ["Page edge", "Left margin", "Right margin", "Page edge"][self as usize] }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Unit { #[default] Cm, In, Px }

impl Unit {
    pub fn name(self) -> &'static str { ["cm", "in", "px"][self as usize] }
    fn next(self) -> Unit { [Unit::In, Unit::Px, Unit::Cm][self as usize] }
    /// Board points in one of these, at the 96 to an inch that print uses.
    fn points(self) -> f32 { [96.0 / 2.54, 96.0, 1.0][self as usize] }
    pub fn show(self, v: f32) -> String {
        let v = v / self.points();
        if self == Unit::Px { format!("{v:.0} px") } else { format!("{v:.1} {}", self.name()) }
    }
}

pub fn edge_x(c: &Column, e: Edge) -> f32 {
    match e { Edge::Left => c.x, Edge::LeftMargin => c.text_x(), Edge::RightMargin => c.x + c.w - c.right, Edge::Right => c.x + c.w }
}

impl App {
    pub fn guide_at(&self, w: P) -> Option<usize> {
        let tol = 4.0 / self.cam().z;
        self.page().guides.iter().position(|g| (g.at - if g.down { w[0] } else { w[1] }).abs() <= tol)
    }

    /// A guide let go over the ruler it came from is gone.
    pub fn drop_guide(&mut self, i: usize) {
        let Some(g) = self.page().guides.get(i).copied() else { return };
        let s = self.cam().screen(self.pointer);
        if s[usize::from(!g.down)] < RULE { self.page_mut().guides.remove(i); }
    }

    pub fn drag_edge(&mut self, e: Edge, x: f32) {
        let mut c = self.page().column();
        let x = (x / 4.0).round() * 4.0;
        let least = c.left + c.right + Column::LEAST;
        match e {
            Edge::Left => { let r = c.x + c.w; c.x = x.min(r - least); c.w = r - c.x; }
            Edge::Right => c.w = (x - c.x).max(least),
            Edge::LeftMargin => c.left = (x - c.x).clamp(16.0, (c.w - c.right - Column::LEAST).max(16.0)),
            Edge::RightMargin => c.right = (c.x + c.w - x).clamp(16.0, (c.w - c.left - Column::LEAST).max(16.0)),
        }
        self.set_column(c);
    }

    fn set_column(&mut self, c: Column) {
        self.page_mut().column = Some(c);
        self.fit_widths();
        self.settling.set(3);
        self.touch();
    }

    fn press_ruler(&mut self, at: P, top: bool) {
        self.finish_edit();
        self.menu = None;
        self.gesture_before = Some(self.snapshot());
        let w = self.cam().world(at);
        self.pointer = w;
        let c = self.page().column();
        let near = |e: &Edge| (self.cam().screen([edge_x(&c, *e), 0.0])[0] - at[0]).abs();
        let edge = Edge::ALL.into_iter().filter(|e| near(e) < 7.0).min_by(|a, b| near(a).total_cmp(&near(b)));
        if let Some(e) = edge.filter(|_| top) { self.gesture = Gesture::Margin(e); return; }
        self.page_mut().guides.push(Guide { down: !top, at: w[usize::from(top)] });
        self.gesture = Gesture::Guide(self.page().guides.len() - 1);
    }
}

fn dragged(top: bool) -> impl Fn(&mut App, &mut Drag, &mut Tx) + 'static {
    move |s, d, tx| {
        let at = [d.x, d.y];
        match d.phase {
            Phase::Down => { tx.blur(); s.press_ruler(at, top); }
            Phase::Move => s.drag(at, [d.start_x, d.start_y], false, false),
            Phase::Up => if d.cancelled() { s.cancel_gesture() } else { s.up() },
        }
        tx.instant();
    }
}

/// The gap between dots or lines at this zoom, doubling so they never crowd.
fn step(z: f32) -> f32 {
    let mut step = STEP * z;
    while step < 16.0 { step *= 2.0; }
    step
}

/// Lines come round every five, so moving them by less than that covers any distance.
const ROUND: f32 = 5.0;

/// The zoom a pattern was made for and the gap it was given. It scales a little either way before
/// it has to be made again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Grain { pub z: f32, step: f32 }

impl Default for Grain { fn default() -> Grain { Grain { z: 1.0, step: STEP } } }

impl Grain {
    pub fn at(z: f32) -> Grain { Grain { z, step: step(z) } }
    pub fn suits(self, z: f32) -> bool { (0.75..1.34).contains(&(z / self.z)) }
}

pub fn slide(cam: Cam, c: &Column, g: Grain) -> P {
    let round = g.step * cam.z / g.z * ROUND;
    cam.screen([c.x, c.y]).map(|v| v.rem_euclid(round) - round)
}

/// Dots are drawn this much bigger than they show, for screens with finer pixels.
const SHARP: f32 = 2.0;

/// One dot in the corner of a square, to be laid like tiles. Drawing thousands one at a time took
/// longer than everything else on the board together.
fn dot(px: usize, r: f32) -> Pixels {
    let mut out = vec![255u8; px * px * 4];
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let d = |v: usize| { let v = v as f32 + 0.5; v.min(px as f32 - v) };
        p[3] = ((r + 0.5 - d(i % px).hypot(d(i / px))).clamp(0.0, 1.0) * 255.0) as u8;
    }
    Pixels::from_rgba(px as u32, px as u32, out)
}

/// The page itself and what's printed on it and round it. Lines stay a pixel wide at any zoom.
pub fn back(s: &App, l: &Look, sheet: Rect, [w, h]: P) -> El {
    let (lens, c, paper) = (&s.lens, s.page().column(), s.page().paper);
    let full = |key: &str| el().key(key.to_owned()).inert().absolute(0.0, 0.0).size(w, h);
    let mut all = full("print").child(el().absolute(0.0, 0.0).size(1.0, 1.0).origin(0.0, 0.0).live_offset(&lens.pan).live_scale(&lens.zoom)
        .child(el().absolute(sheet.x, sheet.y).size(sheet.w, sheet.h).radius(l.r(8.0)).fill(l.sheet)));
    let over = full("page-edge");
    let g = lens.grain.get();
    // As wide as the pattern can need to be at its smallest.
    let (w, h) = ((w + g.step * ROUND * 1.34) / 0.75, (h + g.step * ROUND * 1.34) / 0.75);
    let laid = || el().absolute(0.0, 0.0).size(w, h).origin(0.0, 0.0).live_offset(&lens.slide).live_scale(&lens.stretch);
    match paper {
        Paper::Dots => {
            let key = (g.step * SHARP).round().max(8.0) as usize;
            let mut tile = lens.tile.borrow_mut();
            if tile.as_ref().is_none_or(|t| t.0 != key) { *tile = Some((key, dot(key, 0.85 * SHARP))); }
            if let Some((_, t)) = &*tile { all = all.child(laid().pixels_tile(t, [g.step, g.step]).pixels_tint(l.rule)); }
        }
        Paper::Grid => {
            let mut p = Path::new();
            for (axis, len, other) in [(0, w, h), (1, h, w)] {
                for i in 0..=(len / g.step) as usize {
                    let at = i as f32 * g.step;
                    let (a, b) = if axis == 0 { ([at, 0.0], [at, other]) } else { ([0.0, at], [other, at]) };
                    p = p.line(a, b, 1.0, LineCap::Butt, l.rule.alpha(l.rule.a * if i.is_multiple_of(5) { 0.75 } else { 0.38 }));
                }
            }
            all = all.child(laid().shape(p));
        }
        _ => {}
    }
    let (eye, rule, red, edge) = (lens.eye.clone(), l.rule.alpha(l.rule.a * 0.7), l.ink(Ink::Red).alpha(0.45), l.edge);
    all.child(over.shape_with_rev(lens.marks.clone(), move |[_, h], _, mut p| {
        let cam = eye.get();
        let r = Rect::between(cam.screen([sheet.x, sheet.y]), cam.screen([sheet.right(), sheet.bottom()]));
        if paper == Paper::Ruled {
            let step = step(cam.z);
            let from = cam.screen([0.0, c.y])[1];
            let mut y = from + (((r.y + 40.0 * cam.z).max(0.0) - from) / step).ceil() * step;
            while y < r.bottom().min(h) { p = p.line([r.x, y], [r.right(), y], 1.0, LineCap::Butt, rule); y += step; }
            let x = cam.screen([c.text_x() - 14.0, 0.0])[0];
            p = p.line([x, r.y], [x, r.bottom()], 1.0, LineCap::Butt, red);
        }
        p.stroke(outline(Geo::Rect, r), 1.0, edge)
    }))
}

/// Guides, and the edge being dragged, across the pane.
pub fn lines(s: &App, l: &Look) -> Vec<(bool, f32, Color)> {
    let held = if let Gesture::Guide(i) = s.gesture { Some(i) } else { None };
    let mut out: Vec<_> = s.page().guides.iter().enumerate().map(|(i, g)| (g.down, g.at, l.guide.alpha(if held == Some(i) { 1.0 } else { 0.6 }))).collect();
    if let Gesture::Margin(e) = s.gesture { out.push((true, edge_x(&s.page().column(), e), l.accent)); }
    out
}

const TICK: TextStyle = TextStyle::new(9.0, 450.0).lh(11.0);

/// How far apart a ruler's numbers are, in its unit and in points, and the parts between them.
fn ticks(unit: Unit, z: f32) -> (f32, f32, i64) {
    let mut each = if unit == Unit::Px { 10.0 } else { 0.5 };
    // The finest step whose labels don't run into each other.
    for k in (if unit == Unit::Px { [2.0, 2.5, 2.0] } else { [2.0, 2.0, 2.5] }).into_iter().cycle() { if each * unit.points() * z >= 52.0 { break; } each *= k; }
    (each, each * unit.points() * z, if unit == Unit::In { 8 } else { 10 })
}

impl App {
    /// Moves the rulers' numbers, and the page's edges on them, to where the camera has them.
    pub fn number(&self) {
        let (cam, c, pane) = (self.cam(), self.page().column(), self.pane.get());
        let (each, gap, _) = ticks(self.unit(), cam.z);
        let zero = cam.screen([c.x, c.y]);
        for (axis, nums) in self.lens.nums.borrow_mut().iter_mut().enumerate() {
            nums.resize_with((pane[axis] / 52.0) as usize + 2, Num::default);
            let first = ((RULE - zero[axis]) / gap).ceil() as i64;
            for (i, n) in (first..).zip(nums.iter()) {
                let at = zero[axis] + i as f32 * gap;
                if at > pane[axis] { n.text.set(""); continue; }
                let v = i as f32 * each;
                let v = if v.fract().abs() < 0.01 { format!("{v:.0}") } else { format!("{v:.1}") };
                n.text.set(v.replace('-', "\u{2212}"));
                n.at.set(if axis == 0 { [at + 3.0, 2.0] } else { [2.0, at + 2.0] });
            }
        }
        for (e, live) in Edge::ALL.into_iter().zip(&self.lens.edges) {
            let x = cam.screen([edge_x(&c, e), 0.0])[0];
            live.set([if x > RULE && x < pane[0] { x - 6.0 } else { -100.0 }, 0.0]);
        }
    }
}

pub fn rulers(s: &App, l: &Look) -> El {
    s.number();
    let (cam, c, unit) = (s.cam(), s.page().column(), s.unit());
    let picked = s.bounds_of(&s.picked());
    let held = if let Gesture::Margin(e) = s.gesture { Some(e) } else { None };
    let build = |top: bool| {
        let axis = usize::from(!top);
        let (eye, guides) = (s.lens.eye.clone(), s.page().guides.iter().filter(|g| g.down == top).map(|g| g.at).collect::<Vec<_>>());
        let (ink, accent, muted, guide) = (l.text, l.accent, l.muted, l.guide);
        let mut e = if top { el().w_full().h(RULE) } else { el().h_full().w(RULE) }.fill(l.bar).clip_soft(0.0);
        e = e.child(el().absolute(0.0, 0.0).w_full().h_full().inert().shape_with_rev(s.lens.marks.clone(), move |size, _, mut p| {
            let (cam, len) = (eye.get(), size[axis]);
            let (_, gap, parts) = ticks(unit, cam.z);
            let gap = gap / parts as f32;
            let zero = cam.screen([c.x, c.y])[axis];
            let band = |p: Path, a: f32, b: f32, k: Color| if top { p.rect([a, 0.0, (b - a).max(0.0), RULE], k) } else { p.rect([0.0, a, RULE, (b - a).max(0.0)], k) };
            let x = |e| cam.screen([edge_x(&c, e), 0.0])[0];
            if top {
                p = band(p, x(Edge::Left), x(Edge::Right), ink.alpha(0.035));
                p = band(p, x(Edge::LeftMargin), x(Edge::RightMargin), ink.alpha(0.06));
            }
            if let Some(r) = picked { p = band(p, cam.screen([r.x, r.y])[axis], cam.screen([r.right(), r.bottom()])[axis], accent.alpha(0.22)); }
            for i in (-zero / gap).ceil() as i64..=((len - zero) / gap).floor() as i64 {
                let at = zero + i as f32 * gap;
                let big = i.rem_euclid(parts) == 0;
                let t = if big { RULE } else if i.rem_euclid(parts) == parts / 2 { 7.0 } else { 4.0 };
                let (a, b) = if top { ([at, RULE - t], [at, RULE]) } else { ([RULE - t, at], [RULE, at]) };
                p = p.line(a, b, 1.0, LineCap::Butt, ink.alpha(if big { 0.16 } else { 0.22 }));
            }
            if top {
                for q in Edge::ALL {
                    let (x, inner) = (x(q), matches!(q, Edge::LeftMargin | Edge::RightMargin));
                    let k = if held == Some(q) || inner { accent } else { muted };
                    p = if inner { p.fill(vec![[x - 5.0, 9.0], [x + 5.0, 9.0], [x + 5.0, 14.0], [x, 20.0], [x - 5.0, 14.0]], k) } else { p.rounded_rect([x - 1.5, 5.0, 3.0, RULE - 9.0], 1.5, k) };
                }
            }
            for g in &guides { let at = cam.screen([*g, *g])[axis]; p = band(p, at - 1.0, at + 1.0, guide); }
            p
        }));
        for n in &s.lens.nums.borrow()[axis] {
            e = e.child(text("").font(TICK).color(l.faint).absolute(0.0, 0.0).size(46.0, 11.0).inert().live_offset(&n.at).live_text(&n.text));
        }
        e.on_drag(dragged(top))
    };
    let mut o = el().key("rulers").absolute(0.0, 0.0).w_full().h_full().hover_passes_below()
        .child(build(false).key("ruler-left").label("Left ruler").absolute(0.0, 0.0).cursor(Cursor::ResizeEw)
            .child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(1.0).fill(l.edge)))
        .child(build(true).key("ruler-top").label("Top ruler").absolute(0.0, 0.0).cursor(Cursor::ResizeNs)
            .child(el().absolute(0.0, RULE - 1.0).w_full().h(1.0).fill(l.edge)));
    for (q, at) in Edge::ALL.into_iter().zip(&s.lens.edges) {
        // Only a cursor and a tooltip: the press goes on to the ruler under it.
        o = o.child(el().key(format!("edge-{q:?}")).absolute(0.0, 0.0).live_offset(at).size(12.0, RULE).cursor(Cursor::ResizeEw).help(q.name())
            .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
                match d.phase {
                    Phase::Down => {
                        d.data = s.cam().screen([edge_x(&s.page().column(), q), 0.0])[0] - 6.0 + d.x;
                        tx.blur();
                        s.press_ruler([d.data, d.y], true);
                        s.gesture = Gesture::Margin(q);
                    }
                    Phase::Move => s.drag([d.data + d.dx, d.y], [d.data, 0.0], false, false),
                    Phase::Up => if d.cancelled() { s.cancel_gesture() } else { s.up() },
                }
                tx.instant();
            }));
    }
    o = o.child(el().key("unit").role("button").label("Ruler unit").help("Ruler unit").absolute(0.0, 0.0).size(RULE, RULE).center().fill(l.bar).hover(l.text.alpha(0.07))
        .child(text(unit.name()).font(TICK).color(l.muted)).on_press(|s: &mut App| s.prefer(|p| p.unit = p.unit.next())));
    let measure = match s.gesture {
        Gesture::Margin(e) => Some((match e { Edge::LeftMargin => c.left, Edge::RightMargin => c.right, _ => c.w }, edge_x(&c, e), true)),
        Gesture::Guide(i) => s.page().guides.get(i).map(|g| (g.at - if g.down { c.x } else { c.y }, g.at, g.down)),
        _ => None,
    };
    if let Some((v, at, down)) = measure {
        let at = cam.screen([at, at])[usize::from(!down)];
        let tag = row().px(7.0).py(3.0).radius(l.r(5.0)).fill(l.accent).child(text(unit.show(v)).font(SMALL).color(l.on_accent));
        o = o.child(if down { tag.absolute(at + 8.0, RULE + 8.0) } else { tag.absolute(RULE + 8.0, at + 8.0) });
    }
    o
}

/// Page widths with the margins that suit them.
pub const WIDTHS: [(&str, f32, f32); 4] = [("Narrow", 620.0, 48.0), ("Normal", 760.0, 64.0), ("A4", 794.0, 96.0), ("Wide", 1040.0, 72.0)];

/// Paper, width and rulers, under the header's page button.
pub fn setup(s: &App, l: &Look) -> El {
    let c = s.page().column();
    let head = |t: &str| text(t.to_owned()).font(SMALL).color(l.muted);
    let chip = |key: String, name: &str, on: bool| el().key(key).role("radio").label(name.to_owned()).checked(on).grow(1.0).h(28.0).center().radius(l.r(6.0))
        .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07)).child(text(name.to_owned()).font(UI).color(if on { l.text } else { l.muted }));
    let mut papers = row().w_full().gap(8.0);
    for p in Paper::ALL {
        let on = s.page().paper == p;
        papers = papers.child(col().key(format!("paper-{}", p.name())).role("radio").label(p.name()).checked(on).grow(1.0).gap(5.0).items_center()
            .on_press(move |s: &mut App| { s.page_mut().paper = p; s.touch(); })
            .child(el().w_full().h(52.0).radius(l.r(6.0)).fill(l.sheet).border(if on { 1.5 } else { 1.0 }, if on { l.accent } else { l.edge }).clip_rounded(l.r(6.0)).shape(swatch(p, l)))
            .child(text(p.name()).font(SMALL).color(if on { l.text } else { l.muted })));
    }
    let mut widths = row().w_full().gap(2.0);
    for (name, w, m) in WIDTHS {
        widths = widths.child(chip(format!("width-{name}"), name, c.w == w && c.left == m && c.right == m)
            .on_press(move |s: &mut App| s.change(|s| { let c = s.page().column(); s.set_column(Column { w, left: m, right: m, ..c }); })));
    }
    let mut units = row().w_full().gap(2.0);
    for u in [Unit::Cm, Unit::In, Unit::Px] { units = units.child(chip(format!("unit-{}", u.name()), u.name(), s.unit() == u).on_press(move |s: &mut App| s.prefer(|p| p.unit = u))); }
    let line = |key: &str, name: &str, hint: &str| row().key(key.to_owned()).role("button").label(name.to_owned()).w_full().h(30.0).px(8.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.07))
        .child(text(name.to_owned()).font(UI).color(l.text).grow(1.0)).child(text(hint.to_owned()).font(SMALL).color(l.muted));
    let mut m = l.float(col().key("setup").role("dialog").label("Page setup").w(300.0).padding(12.0).gap(8.0).radius(l.r(12.0))).raise()
        .modal(true, |s: &mut App| s.setup_open = false)
        .child(head("Paper")).child(papers).child(head("Width and margins").pt(4.0)).child(widths).child(head("Measure in").pt(4.0)).child(units)
        .child(el().w_full().h(1.0).fill(l.edge))
        .child(line("rulers-toggle", if s.prefs.rulers { "Hide rulers" } else { "Show rulers" }, "Shift R").on_press(|s: &mut App| s.prefer(|p| p.rulers = !p.rulers)));
    let n = s.page().guides.len();
    if n > 0 { m = m.child(line("clear-guides", "Clear guides", &n.to_string()).on_press(|s: &mut App| s.change(|s| s.page_mut().guides.clear()))); }
    m
}

pub fn swatch(p: Paper, l: &Look) -> Path {
    let mut s = Path::new();
    let k = l.text.alpha(0.22);
    let across = |mut s: Path, k: Color| { for i in 1..6 { s = s.line([0.0, i as f32 * 9.0], [80.0, i as f32 * 9.0], 1.0, LineCap::Butt, k); } s };
    match p {
        Paper::Plain => {}
        Paper::Dots => for y in 1..6 { for x in 1..8 { s = s.rounded_rect([x as f32 * 9.0, y as f32 * 9.0, 1.5, 1.5], 0.75, l.text.alpha(0.45)); } },
        Paper::Grid => { s = across(s, k.alpha(0.13)); for i in 1..8 { s = s.line([i as f32 * 9.0, 0.0], [i as f32 * 9.0, 52.0], 1.0, LineCap::Butt, k.alpha(0.13)); } }
        Paper::Ruled => { s = across(s, k); s = s.line([14.0, 0.0], [14.0, 52.0], 1.0, LineCap::Butt, l.ink(Ink::Red).alpha(0.6)); }
    }
    s
}
