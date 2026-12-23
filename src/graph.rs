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
