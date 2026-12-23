//! A laser pointer: a red dot with a tail that fades. Nothing of it is saved.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Color, El, LineCap, Shape as Path, el};

use crate::geom::{Rect, dist, outline, smooth};
use crate::model::{Geo, P};

/// How long the tail lasts behind a pointer that's only moving, and one that was held down.
const TAIL: f32 = 0.28;
const HELD: f32 = 1.1;
const RED: u32 = 0xff2d3f;

/// `None` is a point of a stroke still being drawn, which waits for the end of it to fade.
#[derive(Clone, Copy)]
struct Mark { at: P, gone: Option<(Instant, f32)> }

#[derive(Default)]
pub struct Laser {
    head: Cell<Option<P>>,
    tail: Rc<RefCell<Vec<Mark>>>,
    rev: Rc<Cell<u64>>,
    down: Cell<bool>,
}

fn left(m: &Mark, now: Instant) -> f32 { m.gone.map_or(1.0, |(end, life)| end.saturating_duration_since(now).as_secs_f32() / life) }

impl Laser {
    pub fn to(&self, at: P, down: bool) {
        let now = Instant::now();
        if self.down.get() && !down { self.let_go(); }
        self.down.set(down);
        let mut t = self.tail.borrow_mut();
        if t.last().is_none_or(|m| dist(m.at, at) > 1.5) { t.push(Mark { at, gone: (!down).then(|| (now + Duration::from_secs_f32(TAIL), TAIL)) }); }
        self.head.set(Some(at));
    }

    fn let_go(&self) {
        let end = Instant::now() + Duration::from_secs_f32(HELD);
        for m in self.tail.borrow_mut().iter_mut() { m.gone.get_or_insert((end, HELD)); }
    }

    /// The pointer left, or the laser was put away.
    pub fn off(&self) {
        if self.down.replace(false) { self.let_go(); }
        self.head.set(None);
    }

    /// Drops what has faded. True while there's a tail to fade.
    pub fn fade(&self) -> bool {
        let now = Instant::now();
        let mut t = self.tail.borrow_mut();
        if t.is_empty() { return false; }
        t.retain(|m| left(m, now) > 0.0);
        self.rev.set(self.rev.get() + 1);
        t.iter().any(|m| m.gone.is_some()) || t.is_empty()
    }

    #[cfg(test)]
    fn lit(&self) -> bool { self.head.get().is_some() || !self.tail.borrow().is_empty() }

    /// Over whatever it points at, `w` by `h`.
    pub fn draw(&self, [w, h]: P) -> El {
        self.rev.set(self.rev.get() + 1);
        let (tail, head) = (self.tail.clone(), self.head.get());
        el().key("laser").inert().absolute(0.0, 0.0).size(w, h).shape_with_rev(self.rev.clone(), move |_, _, mut p| {
            let (now, red) = (Instant::now(), Color::srgb(RED));
            let t = tail.borrow();
            // A stroke held down is apart from the moves before and after it.
            for run in t.chunk_by(|a, b| a.gone.map(|g| g.1) == b.gone.map(|g| g.1) && dist(a.at, b.at) < 240.0) {
                if run.len() < 2 { continue; }
                let pts = smooth(&run.iter().map(|m| m.at).collect::<Vec<_>>());
                let (from, to) = (left(&run[0], now), left(&run[run.len() - 1], now));
                let life = |i: usize| from + (to - from) * i as f32 / (pts.len() - 1) as f32;
                let glow = from.max(to);
                p = p.stroke(pts.clone(), 16.0 * glow, red.alpha(0.10 * glow)).stroke(pts.clone(), 9.0 * glow, red.alpha(0.20 * glow));
                for (wide, c) in [(4.6, red), (1.7, Color::srgb(0xffd9dc))] {
                    for (i, q) in pts.windows(2).enumerate() { p = p.line(q[0], q[1], (wide * life(i).sqrt()).max(0.1), LineCap::Round, c); }
                }
            }
            if let Some(at) = head {
                let dot = |p: Path, r: f32, c: Color| p.fill(outline(Geo::Ellipse, Rect::new(at[0] - r, at[1] - r, r * 2.0, r * 2.0)), c);
                for (r, a) in [(15.0, 0.07), (11.0, 0.12), (8.0, 0.20)] { p = dot(p, r, red.alpha(a)); }
                p = dot(dot(p, 5.0, red), 2.0, Color::srgb(0xffe6e8));
            }
            p
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_stroke_stays_until_it_is_let_go() {
        let l = Laser::default();
        for i in 0..5 { l.to([i as f32 * 10.0, 0.0], true); }
        assert!(!l.fade() && l.lit(), "nothing fades while it's down");
        l.off();
        assert!(l.fade() && l.head.get().is_none());
        for m in l.tail.borrow_mut().iter_mut() { m.gone = Some((Instant::now(), HELD)); }
        l.fade();
        assert!(!l.lit() && !l.fade());
    }
}
