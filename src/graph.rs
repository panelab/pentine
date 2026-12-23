//! Graphs that answer back: drag to look around, wheel to zoom, hover to read a curve and its
//! slope, drag points and sliders, press play. Charts draw a sheet and read out what's hovered.

use rune::{Color, Cursor, El, LineCap, Shape as Path, TextStyle, el, row, text};

use crate::app::{App, Gesture, Tool};
use crate::calc::{Calc, Val, number};
use crate::geom::{Rect, dist, outline};
use crate::model::*;
use crate::plot::{Mark, Plot, set_param, tick};
use crate::theme::*;

pub const SIZE: P = [440.0, 340.0];
pub const HEAD: f32 = 34.0;
const SLIDE: f32 = 34.0;
const NUM: TextStyle = TextStyle::new(11.0, 450.0).lh(14.0);

pub enum Hold {
    Look { id: Id, view: [f64; 4], from: P },
    Point { id: Id, i: usize },
    Slide { id: Id, i: usize },
}

/// A parameter running back and forth on its own.
pub struct Play { pub id: Id, pub name: String, up: bool, last: Option<f64>, at: f64 }

pub fn fresh() -> Kind { Kind::Plot { src: "f(x) = a sin(b x)\ny = d(f(x))\n(c, f(c))\na = 2\nb = 1\nc = 1".into(), view: None } }

struct Parts { graph: Rect, slides: Vec<Rect> }

/// The graph itself and a strip for each slider, two to a row when there's room.
fn parts(w: f32, h: f32, p: &Plot) -> Parts {
    let across = if w >= 380.0 { 2 } else { 1 };
    let n = p.params.len().min(6);
    let rows = n.div_ceil(across);
    let foot = rows as f32 * SLIDE;
    let graph = Rect::new(0.0, HEAD, w, (h - HEAD - foot).max(60.0));
    let each = w / across as f32;
    let slides = (0..n).map(|i| Rect::new((i % across) as f32 * each, graph.bottom() + (i / across) as f32 * SLIDE, each, SLIDE)).collect();
    Parts { graph, slides }
}
/// The part of a slider's strip its knob runs along.
fn track(r: Rect) -> Rect { Rect::new(r.x + 74.0, r.y + SLIDE / 2.0 - 2.0, (r.w - 92.0).max(20.0), 4.0) }
/// How far a slider goes: doubling only when the value nears the end, so it holds still in use.
fn reach(v: f64) -> f64 { let m = v.abs(); if m <= 5.0 { 5.0 } else { (m * 1.2).log2().ceil().exp2() } }

struct Frame { r: Rect, win: [f64; 4] }
impl Frame {
    fn px(&self, x: f64) -> f32 { ((x - self.win[0]) / (self.win[1] - self.win[0]) * f64::from(self.r.w)) as f32 + self.r.x }
    fn py(&self, y: f64) -> f32 { ((self.win[3] - y) / (self.win[3] - self.win[2]) * f64::from(self.r.h)) as f32 + self.r.y }
    fn at(&self, p: P) -> [f64; 2] {
        [self.win[0] + f64::from((p[0] - self.r.x) / self.r.w) * (self.win[1] - self.win[0]), self.win[3] - f64::from((p[1] - self.r.y) / self.r.h) * (self.win[3] - self.win[2])]
    }
}

fn frame(s: &Shape, p: &Plot, view: Option<[f64; 4]>) -> Frame {
    let r = parts(s.w, s.h, p).graph;
    Frame { r, win: view.unwrap_or_else(|| p.window(r.w, r.h)) }
}

fn color(l: &Look, s: &Shape, i: usize) -> Color {
    let first = if s.style.ink == Ink::Ink { Ink::Blue } else { s.style.ink };
    let rest: Vec<Ink> = [Ink::Blue, Ink::Red, Ink::Green, Ink::Orange, Ink::Violet, Ink::Yellow].into_iter().filter(|c| *c != first).collect();
    l.ink(if i == 0 { first } else { rest[(i - 1) % rest.len()] })
}

impl App {
    fn plot(&self, id: Id) -> Option<(&Shape, Plot, Option<[f64; 4]>)> {
        let s = self.get(id)?;
        if let Kind::Plot { src, view } = &s.kind { Some((s, Plot::parse(src), *view)) } else { None }
    }

    /// The graph, chart or table under `w`, when nothing covers it and the pointer is free to read it.
    pub fn hot_at(&self, w: P) -> Option<Id> {
        if self.tool != Tool::Select || !matches!(self.gesture, Gesture::Idle | Gesture::Graph(_)) || self.editing.is_some() { return None; }
        let id = self.hit(w)?;
        self.get(id).filter(|s| matches!(s.kind, Kind::Plot { .. } | Kind::Chart { .. } | Kind::Sheet { .. })).map(|s| s.id)
    }

    pub fn graph_cursor(&self, s: &Shape, w: P) -> Option<Cursor> {
        let p = [w[0] - s.x, w[1] - s.y];
        if matches!(s.kind, Kind::Chart { .. }) { return (p[1] < HEAD && p[0] > s.w - 150.0).then_some(Cursor::Pointer).or((p[1] >= HEAD).then_some(Cursor::Default)); }
        let (_, plot, view) = self.plot(s.id)?;
        if p[1] < HEAD { return (p[0] > s.w - 64.0).then_some(Cursor::Pointer); }
        let f = frame(s, &plot, view);
        if grabbed(&plot, &f, p).is_some() { return Some(Cursor::Grab); }
        Some(if f.r.contains(p) { Cursor::Crosshair } else { Cursor::Pointer })
    }

    pub fn down_graph(&mut self, id: Id, w: P, clicks: u32) -> bool {
        let Some(s) = self.get(id).cloned() else { return false };
        let p = [w[0] - s.x, w[1] - s.y];
        if let Kind::Chart { .. } = s.kind {
            let i = ((p[0] - (s.w - 150.0)) / 48.0).floor();
            if p[1] > HEAD || !(0.0..3.0).contains(&i) { return false; }
            self.change(|a| a.modify(id, |s| if let Kind::Chart { look, .. } = &mut s.kind { *look = Bars::ALL[i as usize]; }));
            self.sel = vec![id];
            return true;
        }
        let Some((_, plot, view)) = self.plot(id) else { return false };
        if p[1] < HEAD {
            if p[0] > s.w - 34.0 { self.sel = vec![id]; self.edit(id); return true; }
            if p[0] > s.w - 64.0 && view.is_some() {
                self.change(|a| a.modify(id, |s| if let Kind::Plot { view, .. } = &mut s.kind { *view = None }));
                return true;
            }
            return false;
        }
        let f = frame(&s, &plot, view);
        self.sel = vec![id];
        if clicks == 2 && f.r.contains(p) { self.edit(id); return true; }
        self.gesture_before = Some(self.snapshot());
        let hold = if let Some(i) = grabbed(&plot, &f, p) {
            self.stop();
            Hold::Point { id, i }
        } else if let Some(i) = parts(s.w, s.h, &plot).slides.iter().position(|r| r.contains(p)) {
            if p[0] - parts(s.w, s.h, &plot).slides[i].x < 30.0 {
                let name = plot.params[i].name.clone();
                let same = self.playing.as_ref().is_some_and(|q| q.id == id && q.name == name);
                self.stop();
                if let Some(b) = self.gesture_before.take() && !same {
                    self.playing = Some(Play { id, at: plot.params[i].value, name, up: true, last: None });
                    self.play_from = Some(b);
                }
                return true;
            }
            self.stop();
            self.gesture = Gesture::Graph(Hold::Slide { id, i });
            let h = self.drag_graph(Hold::Slide { id, i }, w);
            self.gesture = Gesture::Graph(h);
            return true;
        } else {
            Hold::Look { id, view: f.win, from: p }
        };
        self.gesture = Gesture::Graph(hold);
        true
    }

    pub fn drag_graph(&mut self, h: Hold, w: P) -> Hold {
        let id = match h { Hold::Look { id, .. } | Hold::Point { id, .. } | Hold::Slide { id, .. } => id };
        let Some((s, plot, view)) = self.plot(id) else { return h };
        let p = [w[0] - s.x, w[1] - s.y];
        let f = frame(s, &plot, view);
        match h {
            Hold::Look { view: v, from, .. } => {
                if dist(p, from) < 3.0 / self.cam().z && view.is_none() { return h; }
                let dx = f64::from((p[0] - from[0]) / f.r.w) * (v[1] - v[0]);
                let dy = f64::from((p[1] - from[1]) / f.r.h) * (v[3] - v[2]);
                self.set_view(id, [v[0] - dx, v[1] - dx, v[2] + dy, v[3] + dy]);
            }
            Hold::Point { i, .. } => {
                let to = f.at(p);
                let sets: Vec<_> = plot.points.get(i).into_iter().flat_map(|q| q.moves.iter().zip(to)).filter_map(|(m, v)| m.clone().map(|m| (m, v))).collect();
                for (m, v) in sets { self.set_plot(id, m.line, &m.name, v); }
            }
            Hold::Slide { i, .. } => {
                let Some(q) = plot.params.get(i).cloned() else { return h };
                let t = track(parts(s.w, s.h, &plot).slides[i]);
                let most = reach(q.value);
                let v = (f64::from((p[0] - t.x) / t.w).clamp(0.0, 1.0) * 2.0 - 1.0) * most;
                self.set_plot(id, q.line, &q.name, (v * 20.0).round() / 20.0);
            }
        }
        h
    }

    fn set_view(&mut self, id: Id, v: [f64; 4]) { self.modify(id, |s| if let Kind::Plot { view, .. } = &mut s.kind { *view = Some(v) }); }
    fn set_plot(&mut self, id: Id, line: usize, name: &str, v: f64) {
        self.modify(id, |s| if let Kind::Plot { src, .. } = &mut s.kind { *src = set_param(src, line, name, v) });
    }

    /// Zooms the graph under the pointer. Only one that's picked, so the wheel still scrolls the
    /// page past the others.
    pub fn wheel_graph(&mut self, w: P, dy: f32, force: bool) -> bool {
        let Some(id) = self.hit(w).filter(|id| force || self.sel == [*id]) else { return false };
        let Some((s, plot, view)) = self.plot(id) else { return false };
        let (p, f) = ([w[0] - s.x, w[1] - s.y], frame(s, &plot, view));
        if !f.r.contains(p) || self.editing.is_some() { return false; }
        let k = f64::from((-dy * 0.004).exp()).clamp(0.5, 2.0);
        let span = (f.win[1] - f.win[0]) * k;
        if !(1e-6..1e9).contains(&span) { return true; }
        let [x, y] = f.at(p);
        self.set_view(id, [x + (f.win[0] - x) * k, x + (f.win[1] - x) * k, y + (f.win[2] - y) * k, y + (f.win[3] - y) * k]);
        true
    }

    /// Moves a playing parameter on. True while one is running.
    pub fn play(&mut self, now: f64) -> bool {
        let Some(mut q) = self.playing.take() else { return false };
        let Some((_, plot, _)) = self.plot(q.id) else { return false };
        let Some(m) = plot.params.iter().find(|m| m.name == q.name) else { return false };
        let (line, most) = (m.line, reach(q.at.abs().min(5.0)));
        let dt = q.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        q.last = Some(now);
        q.at += dt * 1.6 * if q.up { 1.0 } else { -1.0 };
        if q.at.abs() >= most { q.up = q.at < 0.0; q.at = q.at.clamp(-most, most); }
        let (id, name, at) = (q.id, q.name.clone(), q.at);
        self.playing = Some(q);
        self.set_plot(id, line, &name, at);
        true
    }

    /// Stops what's playing, as one step to undo.
    pub fn stop(&mut self) {
        if self.playing.take().is_some() && let Some(b) = self.play_from.take() { self.commit(b); }
    }
}

/// Whether a graph, chart or table shows its buttons. They keep out of the way until it's used.
pub fn live(s: &App, id: Id) -> bool { s.hot == Some(id) || s.sel == [id] || s.playing.as_ref().is_some_and(|p| p.id == id) }

/// The point under `p` that dragging would move.
fn grabbed(plot: &Plot, f: &Frame, p: P) -> Option<usize> {
    plot.points.iter().position(|q| q.moves.iter().any(Option::is_some) && dist([f.px(q.at[0]), f.py(q.at[1])], p) < 11.0)
}

fn round(v: f64, span: f64) -> String {
    let d = (2.0 - span.abs().max(1e-12).log10().floor()).clamp(0.0, 9.0) as usize;
    let s = format!("{v:.d$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.replace('-', "\u{2212}") }
}

fn dot(p: Path, at: P, r: f32, c: Color) -> Path { p.fill(outline(Geo::Ellipse, Rect::new(at[0] - r, at[1] - r, r * 2.0, r * 2.0)), c) }

/// Everything of a graph but what the pointer adds.
pub fn draw(l: &Look, s: &Shape) -> El {
    let Kind::Plot { src, view } = &s.kind else { return el() };
    let p = Plot::parse(src);
    let (w, h) = (s.w, s.h);
    let pt = parts(w, h, &p);
    let f = frame(s, &p, *view);
    let ([x0, x1, y0, y1], r) = (f.win, f.r);
    let pad = if l.shapes.boxed { 12.0 } else { 0.0 };
    let faint = l.text.alpha(0.03);
    let grid = l.text.alpha(0.08);
    let mut g = Path::new();
    let mut labels: Vec<El> = Vec::new();
    // A label keeps to its axis, or to the edge when the axis is out of view.
    let (ax, ay) = (f.px(0.0).clamp(4.0, w - 34.0), f.py(0.0).clamp(r.y, r.bottom() - 16.0));
    let step = tick(x1 - x0, f64::from(w) / 80.0);
    for i in (x0 / step * 5.0).ceil() as i64..=(x1 / step * 5.0).floor() as i64 {
        let x = f.px(i as f64 * step / 5.0);
        g = g.line([x, r.y], [x, r.bottom()], 1.0, LineCap::Butt, if i % 5 == 0 { grid } else { faint });
        if i % 5 == 0 && i != 0 && x > 12.0 && x < w - 22.0 { labels.push(text(round(i as f64 * step / 5.0, step)).font(NUM).color(l.muted).absolute(x + 3.0, ay + 1.0)); }
    }
    let step = tick(y1 - y0, f64::from(r.h) / 55.0);
    for i in (y0 / step * 5.0).ceil() as i64..=(y1 / step * 5.0).floor() as i64 {
        let y = f.py(i as f64 * step / 5.0);
        g = g.line([0.0, y], [w, y], 1.0, LineCap::Butt, if i % 5 == 0 { grid } else { faint });
        if i % 5 == 0 && i != 0 && y > r.y + 12.0 && y < r.bottom() - 8.0 { labels.push(text(round(i as f64 * step / 5.0, step)).font(NUM).color(l.muted).absolute(ax + 4.0, y - 14.0)); }
    }
    let axis = l.text.alpha(0.42);
    if (0.0..=w).contains(&f.px(0.0)) { g = g.line([f.px(0.0), r.y], [f.px(0.0), r.bottom()], 1.2, LineCap::Butt, axis); }
    if (r.y..=r.bottom()).contains(&f.py(0.0)) { g = g.line([0.0, f.py(0.0)], [w, f.py(0.0)], 1.2, LineCap::Butt, axis); }
    // Arrowheads on the ends that grow, as they're drawn by hand.
    if (4.0..=w - 4.0).contains(&f.px(0.0)) { let x = f.px(0.0); g = g.fill(vec![[x, r.y], [x + 3.5, r.y + 8.0], [x - 3.5, r.y + 8.0]], axis.alpha(0.8)); }
    if (r.y + 4.0..=r.bottom() - 4.0).contains(&f.py(0.0)) { let y = f.py(0.0); g = g.fill(vec![[w, y], [w - 8.0, y + 3.5], [w - 8.0, y - 3.5]], axis.alpha(0.8)); }

    let mut key = row().absolute(0.0, 0.0).size(w - 66.0, HEAD).px(pad).gap(14.0).items_center().clip_soft(0.0);
    let name = |t: String, c: Color| row().gap(6.0).items_center().child(el().size(8.0, 8.0).radius(4.0).fill(c)).child(text(t).font(SMALL.mono()).color(l.text));
    for (i, a) in p.areas.iter().enumerate() {
        let c = color(l, s, p.curves.len() + i);
        let (from, to) = (a.from.min(a.to).max(x0), a.from.max(a.to).min(x1));
        let base = f.py(0.0).clamp(r.y, r.bottom());
        // Cut where it crosses the axis, so each piece is a simple shape.
        let mut run: Vec<P> = Vec::new();
        let mut side = 0.0;
        const N: usize = 160;
        for k in 0..=N {
            let x = from + (to - from) * k as f64 / N as f64;
            let y = p.at(&a.curve, x);
            let sg = if y >= 0.0 { 1.0 } else { -1.0 };
            if !y.is_finite() || (side != 0.0 && sg != side) {
                if run.len() > 2 { let e = run[run.len() - 1][0]; run.push([e, base]); g = g.fill(std::mem::take(&mut run), c.alpha(0.24)); }
                run.clear();
            }
            if y.is_finite() {
                if run.is_empty() { run.push([f.px(x), base]); }
                run.push([f.px(x), f.py(y).clamp(r.y, r.bottom())]);
                side = sg;
            }
        }
        if run.len() > 2 { let e = run[run.len() - 1][0]; run.push([e, base]); g = g.fill(run, c.alpha(0.24)); }
        key = key.child(name(format!("{} = {}", a.curve.label, round(p.integral(a), 0.1)), c));
    }
    let shift = |run: Vec<P>| run.into_iter().map(|q| [q[0] + r.x, q[1] + r.y]).collect::<Vec<_>>();
    for (i, c) in p.curves.iter().enumerate() {
        for run in p.trace(c, f.win, r.w, r.h) { g = g.stroke(shift(run), 2.4, color(l, s, i)); }
        key = key.child(name(c.label.clone(), color(l, s, i)));
    }
    for q in &p.points {
        let at = [f.px(q.at[0]), f.py(q.at[1])];
        if q.moves.iter().any(Option::is_some) { g = dot(g, at, 10.0, l.accent.alpha(0.22)); }
        g = dot(dot(g, at, 6.0, l.under()), at, 4.5, l.accent);
    }
    for e in &p.errors { key = key.child(text(e.clone()).font(SMALL).color(l.ink(Ink::Red))); }

    let mut bars = Path::new();
    let mut e = l.block(el().size(w, h))
        .child(el().absolute(0.0, r.y).size(w, r.h).clip_soft(0.0).child(el().absolute(0.0, -r.y).size(w, h).shape(g)));
    for t in labels { e = e.child(t); }
    for (q, z) in p.params.iter().zip(&pt.slides) {
        let t = track(*z);
        let most = reach(q.value);
        let k = t.x + t.w * ((q.value / most + 1.0) / 2.0) as f32;
        let mid = t.x + t.w / 2.0;
        let y = t.y + t.h / 2.0;
        bars = bars.line([t.x, y], [t.right(), y], 2.0, LineCap::Round, l.text.alpha(0.13)).line([k, y], [mid, y], 2.0, LineCap::Round, l.accent);
        bars = dot(dot(bars, [k, y], 7.5, l.under()), [k, y], 5.5, l.accent);
        e = e.child(row().absolute(z.x + pad + 20.0, z.y).size(42.0, SLIDE).items_center().child(text(format!("{} {}", q.name, round(q.value, 1.0))).font(NUM.mono()).color(l.text)));
    }
    e.child(el().absolute(0.0, 0.0).size(w, h).shape(bars)).child(key)
}

/// What the pointer finds on a graph: the nearest curve's value and slope there, its tangent, and
/// the zeros, turns and crossings in view.
pub fn overlay(s: &App, shape: &Shape, l: &Look) -> Option<El> {
    let Kind::Plot { src, view } = &shape.kind else { return None };
    let p = Plot::parse(src);
    let mut o = el().absolute(0.0, 0.0).size(shape.w, shape.h).inert();
    let inset = if l.shapes.boxed { 7.0 } else { -5.0 };
    if live(s, shape.id) {
        let b = |x: f32, i| row().absolute(x, 0.0).size(30.0, HEAD).center().child(glyph(i, 15.0, l.muted));
        if s.talk.is_none() { o = o.child(b(shape.w - 34.0, &PEN)); }
        if view.is_some() { o = o.child(b(shape.w - 64.0, &FIT)); }
    }
    for (q, z) in p.params.iter().zip(&parts(shape.w, shape.h, &p).slides) {
        let on = s.playing.as_ref().is_some_and(|a| a.id == shape.id && a.name == q.name);
        o = o.child(row().absolute(z.x + inset, z.y).size(24.0, SLIDE).center().child(glyph(if on { &PAUSE } else { &PLAY }, 14.0, if on { l.accent } else { l.muted })));
    }
    let f = frame(shape, &p, *view);
    let at = [s.pointer[0] - shape.x, s.pointer[1] - shape.y];
    if s.hot != Some(shape.id) || !f.r.contains(at) || matches!(s.gesture, Gesture::Graph(Hold::Slide { .. })) { return Some(o); }
    let mut g = Path::new();
    let marks = p.landmarks(f.win[0], f.win[1]);
    for m in &marks {
        let q = [f.px(m.at[0]), f.py(m.at[1])];
        if f.r.contains(q) { g = dot(dot(g, q, 4.0, color(l, shape, m.curve)), q, 2.6, l.under()); }
    }
    let near: Option<&Mark> = marks.iter().map(|m| (dist([f.px(m.at[0]), f.py(m.at[1])], at), m)).filter(|(d, _)| *d < 12.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1);
    let x = near.map_or(f.at(at)[0], |m| m.at[0]);
    let hit = near.map(|m| (m.curve, m.at[1])).or_else(|| p.curves.iter().enumerate().map(|(i, c)| (i, p.at(c, x))).filter(|(_, y)| y.is_finite())
        .min_by(|a, b| (f.py(a.1) - at[1]).abs().total_cmp(&(f.py(b.1) - at[1]).abs())));
    let Some((i, y)) = hit else { return Some(o.child(el().absolute(0.0, 0.0).size(shape.w, shape.h).shape(g))) };
    let (c, q) = (color(l, shape, i), [f.px(x), f.py(y)]);
    g = g.line([q[0], f.r.y], [q[0], f.r.bottom()], 1.0, LineCap::Butt, l.text.alpha(0.18));
    let slope = p.slope(&p.curves[i], x);
    if f.r.contains(q) && slope.is_finite() {
        let v = [1.0 / (f.win[1] - f.win[0]) * f64::from(f.r.w), -slope / (f.win[3] - f.win[2]) * f64::from(f.r.h)];
        let n = v[0].hypot(v[1]).max(1e-9);
        let d = [(v[0] / n * 64.0) as f32, (v[1] / n * 64.0) as f32];
        g = g.line([q[0] - d[0], q[1] - d[1]], [q[0] + d[0], q[1] + d[1]], 1.4, LineCap::Round, c.alpha(0.6));
        g = dot(dot(g, q, 8.0, c.alpha(0.25)), q, 4.5, c);
    }
    let span = f.win[1] - f.win[0];
    let said = [near.map_or("", |m| m.what).to_owned(), format!("({}, {})", round(x, span), round(y, f.win[3] - f.win[2]))];
    let slope = if slope.is_finite() && near.is_none_or(|m| m.what != "Turn") { format!("slope {}", round(slope, 1.0)) } else { String::new() };
    let (tw, th) = (132.0, if slope.is_empty() { 40.0 } else { 44.0 });
    let left = if q[0] + tw + 14.0 > shape.w { q[0] - tw - 12.0 } else { q[0] + 12.0 };
    let top = (q[1] - th - 10.0).clamp(f.r.y + 4.0, (f.r.bottom() - th - 4.0).max(f.r.y + 4.0));
    let head = row().gap(6.0);
    let head = if said[0].is_empty() { head } else { head.child(text(said[0].clone()).font(NUM).color(c)) };
    let head = head.child(text(said[1].clone()).font(NUM.mono()).color(l.text));
    Some(o.child(el().absolute(0.0, 0.0).size(shape.w, shape.h).shape(g))
        .child(l.float(rune::col().absolute(left, top).min_w(tw).px(9.0).py(5.0).gap(2.0).radius(l.r(7.0))).child(head).child(text(slope).font(NUM.mono()).color(l.muted))))
}

/// A sheet's numbers as a chart reads them: a label a row, and a named run of values a column.
pub struct Table { pub labels: Vec<String>, pub runs: Vec<(String, Vec<f64>)> }

pub fn table(cells: &[Vec<String>]) -> Table {
    let calc = Calc::new(cells);
    let n = cells.first().map_or(0, Vec::len);
    let v: Vec<Vec<Val>> = (0..cells.len()).map(|r| (0..n).map(|c| calc.get((r, c))).collect()).collect();
    let used: Vec<usize> = (0..v.len()).filter(|&r| v[r].iter().any(|x| *x != Val::Empty)).collect();
    let first = used.first().copied().unwrap_or(0);
    let head = v.get(first).is_some_and(|r| r.iter().all(|x| !matches!(x, Val::Num(_))));
    let rows: Vec<usize> = used.into_iter().filter(|&r| !(head && r == first)).collect();
    let numeric = |c: usize| rows.iter().any(|&r| v[r][c].num().is_some());
    let words = |c: usize| rows.iter().any(|&r| matches!(v[r][c], Val::Text(_)));
    let name = |c: usize| if head { v[first][c].show() } else { String::new() };
    let nums: Vec<usize> = (0..n).filter(|&c| numeric(c)).collect();
    // The first column names the rows when it's words, or when it's only the first of several.
    let by = (0..n).find(|&c| words(c) || numeric(c)).filter(|&c| words(c) || nums.len() > 1);
    let labels = rows.iter().enumerate().map(|(i, &r)| by.map_or_else(|| (i + 1).to_string(), |c| v[r][c].show())).collect();
    let runs = nums.into_iter().filter(|c| Some(*c) != by).map(|c| (name(c), rows.iter().map(|&r| v[r][c].num().unwrap_or(0.0)).collect())).collect();
    Table { labels, runs }
}

/// Where a chart's readout goes, its heading, and a coloured line for each value.
type Tip = (P, String, Vec<(Color, String)>);

/// A chart, with what's under the pointer read out.
pub fn chart(s: &App, shape: &Shape, l: &Look) -> El {
    let Kind::Chart { sheet, look } = &shape.kind else { return el() };
    let (w, h) = (shape.w, shape.h);
    let mut e = l.block(el().size(w, h));
    let mut bar = row().absolute(0.0, 0.0).size(w, HEAD).pl(if l.shapes.boxed { 12.0 } else { 0.0 }).pr(6.0).items_center();
    let source = s.get(*sheet).and_then(|t| if let Kind::Sheet { name, cells, .. } = &t.kind { Some((name.clone(), table(cells))) } else { None });
    let Some((name, t)) = source else {
        return e.child(row().size(w, h).center().child(text("This chart's table is gone").font(UI).color(l.muted)));
    };
    bar = bar.gap(12.0).child(text(name).font(UI).color(l.text).truncate());
    if *look != Bars::Pie && t.runs.len() > 1 {
        for (i, (run, _)) in t.runs.iter().enumerate().filter(|(_, r)| !r.0.is_empty()) {
            bar = bar.child(row().gap(5.0).items_center().child(el().size(8.0, 8.0).radius(4.0).fill(color(l, shape, i))).child(text(run.clone()).font(SMALL).color(l.muted)));
        }
    }
    bar = bar.child(el().grow(1.0));
    let mut looks = row();
    for b in Bars::ALL {
        let on = b == *look;
        looks = looks.child(row().size(46.0, 22.0).mr(2.0).center().radius(l.r(5.0)).fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT })
            .child(text(b.name()).font(SMALL).color(if on { l.text } else { l.muted })));
    }
    e = e.child(if live(s, shape.id) { bar.child(looks) } else { bar });
    let n = t.labels.len();
    if n == 0 || t.runs.is_empty() { return e.child(row().absolute(0.0, HEAD).size(w, h - HEAD).center().child(text("Put some numbers in the table").font(UI).color(l.muted))); }
    let p = [s.pointer[0] - shape.x, s.pointer[1] - shape.y];
    let live = s.hot == Some(shape.id) && p[1] > HEAD;
    let mut g = Path::new();
    let mut tip: Option<Tip> = None;
    let named = |i: usize| if t.runs[i].0.is_empty() { String::new() } else { format!("{}  ", t.runs[i].0) };
    if *look == Bars::Pie {
        let vals: Vec<f64> = t.runs[0].1.iter().map(|v| v.max(0.0)).collect();
        let all: f64 = vals.iter().sum();
        let (c, most) = ([(h - HEAD) / 2.0 - 12.0, HEAD + (h - HEAD) / 2.0], (h - HEAD) / 2.0 - 18.0);
        let ang = (p[1] - c[1]).atan2(p[0] - c[0]).rem_euclid(std::f32::consts::TAU);
        let mut from = 0.0f32;
        let mut keys = rune::col().absolute(h + 16.0, HEAD).size((w - h - 24.0).max(0.0), h - HEAD).justify_center().gap(6.0).clip_soft(0.0);
        for (i, v) in vals.iter().enumerate() {
            let sweep = if all > 0.0 { (v / all) as f32 * std::f32::consts::TAU } else { 0.0 };
            let start = from - std::f32::consts::FRAC_PI_2;
            let rel = (ang - start).rem_euclid(std::f32::consts::TAU);
            let lit = live && dist(p, c) < most && rel < sweep;
            let r = if lit { most + 5.0 } else { most };
            let steps = (sweep * 16.0).ceil().max(2.0) as usize;
            let mut wedge = Vec::with_capacity(steps * 2 + 2);
            let hole = most * 0.55;
            for k in 0..=steps { let a = start + sweep * k as f32 / steps as f32; wedge.push([c[0] + r * a.cos(), c[1] + r * a.sin()]); }
            for k in (0..=steps).rev() { let a = start + sweep * k as f32 / steps as f32; wedge.push([c[0] + hole * a.cos(), c[1] + hole * a.sin()]); }
            let k = color(l, shape, i);
            if sweep > 0.0 { g = g.fill(wedge, k.alpha(if live && !lit { 0.75 } else { 1.0 })); }
            keys = keys.child(row().gap(7.0).items_center().child(el().size(8.0, 8.0).radius(4.0).fill(k)).child(text(t.labels[i].clone()).font(SMALL).color(l.text).truncate())
                .child(text(format!("{:.0}%", if all > 0.0 { v / all * 100.0 } else { 0.0 })).font(SMALL).color(l.muted)));
            if lit { tip = Some((p, t.labels[i].clone(), vec![(k, number(*v))])); }
            from += sweep;
        }
        e = e.child(keys);
    } else {
        let (lo, hi) = t.runs.iter().flat_map(|r| &r.1).fold((0.0f64, 0.0f64), |(a, b), v| (a.min(*v), b.max(*v)));
        let hi = if hi == lo { lo + 1.0 } else { hi };
        let r = Rect::new(38.0, HEAD + 14.0, w - 44.0, h - HEAD - 42.0);
        let step = tick(hi - lo, f64::from(r.h) / 40.0);
        let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
        let y = |v: f64| r.bottom() - ((v - lo) / (hi - lo)) as f32 * r.h;
        for i in 0..=((hi - lo) / step).round() as i64 {
            let v = lo + i as f64 * step;
            g = g.line([r.x, y(v)], [r.right(), y(v)], 1.0, LineCap::Butt, l.text.alpha(if v.abs() < step / 100.0 { 0.3 } else { 0.08 }));
            e = e.child(row().absolute(0.0, y(v) - 7.0).size(30.0, 14.0).justify_end().child(text(round(v, step)).font(NUM).color(l.muted)));
        }
        let each = r.w / n as f32;
        let over = (live && r.grow(12.0).contains(p)).then(|| (((p[0] - r.x) / each).max(0.0) as usize).min(n - 1));
        if let Some(i) = over {
            g = g.rounded_rect([r.x + each * i as f32, r.y, each, r.h], 4.0, l.text.alpha(0.05));
            tip = Some((p, t.labels[i].clone(), (0..t.runs.len()).map(|k| (color(l, shape, k), format!("{}{}", named(k), number(t.runs[k].1[i])))).collect()));
        }
        let m = t.runs.len() as f32;
        for (k, (_, v)) in t.runs.iter().enumerate() {
            let c = color(l, shape, k);
            if *look == Bars::Bar {
                let bw = (each * 0.72 / m).min(48.0);
                for (i, v) in v.iter().enumerate() {
                    let x = r.x + each * (i as f32 + 0.5) + bw * (k as f32 - m / 2.0);
                    let (a, b) = (y(v.max(0.0)), y(v.min(0.0)));
                    let c = if over.is_some_and(|o| o != i) { c.alpha(0.55) } else { c };
                    g = g.rounded_rect([x + 1.0, a, bw - 2.0, (b - a).max(1.0)], 3.0_f32.min((b - a) / 2.0), c);
                }
            } else {
                let pts: Vec<P> = v.iter().enumerate().map(|(i, v)| [r.x + each * (i as f32 + 0.5), y(*v)]).collect();
                for (i, q) in pts.iter().enumerate() { g = dot(g, *q, if over == Some(i) { 5.5 } else { 3.2 }, c); }
                if pts.len() > 1 { g = g.stroke(pts, 2.4, c); }
            }
        }
        let every = (46.0 / each).ceil().max(1.0) as usize;
        for (i, t) in t.labels.iter().enumerate().step_by(every) {
            let wide = each * every as f32;
            e = e.child(row().absolute(r.x + each * (i as f32 + 0.5) - wide / 2.0, r.bottom() + 6.0).size(wide, 14.0).justify_center().child(text(t.clone()).font(NUM).color(l.muted).truncate()));
        }
    }
    e = e.child(el().absolute(0.0, 0.0).size(w, h).shape(g));
    if let Some((p, head, lines)) = tip {
        let left = if p[0] > w - 140.0 { p[0] - 136.0 } else { p[0] + 14.0 };
        let mut b = l.float(rune::col().absolute(left, (p[1] - 20.0).clamp(HEAD, (h - 60.0).max(HEAD))).min_w(120.0).px(9.0).py(6.0).gap(3.0).radius(l.r(7.0))).child(text(head).font(SMALL).color(l.muted));
        for (c, t) in lines { b = b.child(row().gap(6.0).items_center().child(el().size(7.0, 7.0).radius(3.5).fill(c)).child(text(t).font(SMALL.mono()).color(l.text))); }
        e = e.child(b);
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_read_with_its_headings() {
        let rows: Vec<Vec<String>> = [["Day", "Hours", "Pages"], ["Mon", "2", "=B2*10"], ["Tue", "3", "=B3*10"], ["", "", ""]].iter().map(|r| r.iter().map(|c| (*c).to_owned()).collect()).collect();
        let t = table(&rows);
        assert_eq!(t.labels, ["Mon", "Tue"]);
        assert_eq!(t.runs, [("Hours".to_owned(), vec![2.0, 3.0]), ("Pages".to_owned(), vec![20.0, 30.0])]);
    }

    #[test]
    fn landmarks_and_areas_come_out_right() {
        let p = Plot::parse("y = x^2 - 1\ny = x - 1\narea(x^2, 0, a)\na = 3\n(a, a^2)");
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert!((p.integral(&p.areas[0]) - 9.0).abs() < 1e-6);
        let m = p.landmarks(-5.0, 5.0);
        let has = |what, x: f64, y: f64| m.iter().any(|m| m.what == what && (m.at[0] - x).abs() < 1e-4 && (m.at[1] - y).abs() < 1e-4);
        assert!(has("Zero", -1.0, 0.0) && has("Turn", 0.0, -1.0) && has("Meet", 1.0, 0.0) && has("Meet", 0.0, -1.0), "{m:?}");
        assert_eq!((p.points[0].at, p.points[0].moves[0].as_ref().map(|m| m.line)), ([3.0, 9.0], Some(3)));
        let p = Plot::parse("1/x");
        assert!(p.landmarks(-5.0, 5.0).iter().all(|m| m.what != "Zero"), "a pole is no zero");
    }
}
