//! Rectangles, distances, and where a bound arrow meets a shape.

use crate::model::{Geo, P, Route};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
    pub fn between(a: P, b: P) -> Rect {
        Rect { x: a[0].min(b[0]), y: a[1].min(b[1]), w: (a[0] - b[0]).abs(), h: (a[1] - b[1]).abs() }
    }
    pub fn right(self) -> f32 { self.x + self.w }
    pub fn bottom(self) -> f32 { self.y + self.h }
    pub fn center(self) -> P { [self.x + self.w / 2.0, self.y + self.h / 2.0] }
    pub fn grow(self, d: f32) -> Rect { Rect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d } }
    pub fn contains(self, p: P) -> bool { p[0] >= self.x && p[0] <= self.right() && p[1] >= self.y && p[1] <= self.bottom() }
    /// All of `o` is in it.
    pub fn covers(self, o: Rect) -> bool { o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom() }
    pub fn meets(self, o: Rect) -> bool {
        self.x <= o.right() && o.x <= self.right() && self.y <= o.bottom() && o.y <= self.bottom()
    }
    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }
    pub fn of(pts: &[P]) -> Rect {
        let mut it = pts.iter();
        let Some(&[x, y]) = it.next() else { return Rect::default() };
        it.fold(Rect { x, y, w: 0.0, h: 0.0 }, |r, &[x, y]| r.union(Rect { x, y, w: 0.0, h: 0.0 }))
    }
}

pub fn dist(a: P, b: P) -> f32 { (a[0] - b[0]).hypot(a[1] - b[1]) }

pub fn seg_dist(p: P, a: P, b: P) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0] * d[0] + d[1] * d[1];
    let t = if len == 0.0 { 0.0 } else { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len).clamp(0.0, 1.0) };
    dist(p, [a[0] + d[0] * t, a[1] + d[1] * t])
}

pub fn path_dist(p: P, pts: &[P]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [a] => dist(p, *a),
        _ => pts.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f32::INFINITY, f32::min),
    }
}

/// The outline of a drawn shape filling `r`.
pub fn outline(geo: Geo, r: Rect) -> Vec<P> {
    let (c, x1, y1) = (r.center(), r.right(), r.bottom());
    match geo {
        Geo::Rect => vec![[r.x, r.y], [x1, r.y], [x1, y1], [r.x, y1], [r.x, r.y]],
        Geo::Diamond => vec![[c[0], r.y], [x1, c[1]], [c[0], y1], [r.x, c[1]], [c[0], r.y]],
        Geo::Triangle => vec![[c[0], r.y], [x1, y1], [r.x, y1], [c[0], r.y]],
        Geo::Pill => rounded(r, r.w.min(r.h) / 2.0),
        Geo::Hexagon => {
            let by = (r.h * 0.3).min(r.w / 3.0);
            vec![[r.x + by, r.y], [x1 - by, r.y], [x1, c[1]], [x1 - by, y1], [r.x + by, y1], [r.x, c[1]], [r.x + by, r.y]]
        }
        Geo::Cylinder => {
            let lid = lid(r);
            let arc = |from: f32, y: f32| (0..=24).map(move |i| {
                let a = from + i as f32 / 24.0 * std::f32::consts::PI;
                [c[0] + r.w / 2.0 * a.cos(), y + lid * a.sin()]
            });
            let mut out: Vec<P> = arc(std::f32::consts::PI, r.y + lid).chain(arc(0.0, y1 - lid)).collect();
            out.push(out[0]);
            out
        }
        Geo::Ellipse => (0..=72)
            .map(|i| {
                let a = i as f32 / 72.0 * std::f32::consts::TAU;
                [c[0] + r.w / 2.0 * a.cos(), c[1] + r.h / 2.0 * a.sin()]
            })
            .collect(),
    }
}

/// Half the height of a cylinder's lid.
pub fn lid(r: Rect) -> f32 { (r.h * 0.16).min(9.0) }

/// A box with its corners taken off by `by`.
pub fn rounded(r: Rect, by: f32) -> Vec<P> {
    if by < 0.5 { return outline(Geo::Rect, r); }
    let corners = [[r.right() - by, r.y + by], [r.right() - by, r.bottom() - by], [r.x + by, r.bottom() - by], [r.x + by, r.y + by]];
    let mut out: Vec<P> = corners.iter().enumerate().flat_map(|(i, c)| (0..=6).map(move |k| {
        let a = (i as f32 - 1.0 + k as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
        [c[0] + by * a.cos(), c[1] + by * a.sin()]
    })).collect();
    out.push(out[0]);
    out
}

/// Where the line from the centre of `r` to `toward` crosses the outline.
pub fn edge_point(geo: Geo, r: Rect, toward: P) -> P {
    let c = r.center();
    let far = [toward[0] - c[0], toward[1] - c[1]];
    let len = far[0].hypot(far[1]);
    if len < 0.01 { return c; }
    // Past the outline whatever the size, so the crossing exists.
    let reach = (r.w + r.h + len) / len;
    let end = [c[0] + far[0] * reach, c[1] + far[1] * reach];
    outline(geo, r).windows(2).find_map(|w| cross(c, end, w[0], w[1])).unwrap_or(c)
}

fn cross(a: P, b: P, c: P, d: P) -> Option<P> {
    let (r, s) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
    let den = r[0] * s[1] - r[1] * s[0];
    if den.abs() < 1e-6 { return None; }
    let q = [c[0] - a[0], c[1] - a[1]];
    let (t, u) = ((q[0] * s[1] - q[1] * s[0]) / den, (q[0] * r[1] - q[1] * r[0]) / den);
    ((0.0..=1.0).contains(&t) && (-1e-4..=1.0001).contains(&u)).then(|| [a[0] + r[0] * t, a[1] + r[1] * t])
}

/// `a` to `b`, bowed sideways by `bend` at the middle.
pub fn arc(a: P, b: P, bend: f32) -> Vec<P> {
    if bend.abs() < 0.5 { return vec![a, b]; }
    let m = arc_mid(a, b, bend * 2.0);
    // A long curve in too few pieces shows its corners.
    let n = if dist(a, b) + bend.abs() * 2.0 < 300.0 { 24 } else { 64 };
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            [0, 1].map(|k| u * u * a[k] + 2.0 * u * t * m[k] + t * t * b[k])
        })
        .collect()
}

pub fn arc_mid(a: P, b: P, bend: f32) -> P {
    let len = dist(a, b).max(0.01);
    [(a[0] + b[0]) / 2.0 - (b[1] - a[1]) / len * bend, (a[1] + b[1]) / 2.0 + (b[0] - a[0]) / len * bend]
}

/// How far from a box an arrow that runs beside others turns off.
pub const TURN: f32 = 32.0;

fn flip(r: Rect) -> Rect { Rect { x: r.y, y: r.x, w: r.h, h: r.w } }

/// The corners of a line in right angles from `a` to `b`, from one's edge to the other's.
pub fn steps(a: Rect, b: Rect, route: Route, lane: f32) -> Vec<P> {
    match route {
        Route::Across(at) => down(flip(a), flip(b), at, lane).into_iter().map(|p| [p[1], p[0]]).collect(),
        Route::Down(at) => down(a, b, at, lane),
        Route::Curve => vec![a.center(), b.center()],
    }
}

fn down(a: Rect, b: Rect, at: f32, lane: f32) -> Vec<P> {
    let (ca, cb) = (a.center(), b.center());
    let x = (ca[0] + cb[0]) / 2.0 + lane;
    // Out of one side, along, and back in at the same side.
    if lane != 0.0 && (x < a.x.min(b.x) || x > a.right().max(b.right())) {
        let side = |r: Rect| if x > r.right() { r.right() } else { r.x };
        return vec![[side(a), ca[1]], [x, ca[1]], [x, cb[1]], [side(b), cb[1]]];
    }
    let (y0, y1) = if b.y - a.bottom() >= 12.0 { (a.bottom(), b.y) } else if a.y - b.bottom() >= 12.0 { (a.y, b.bottom()) } else {
        // Side by side.
        let (x0, x1) = if b.x >= a.right() { (a.right(), b.x) } else if a.x >= b.right() { (a.x, b.right()) } else { return vec![ca, cb] };
        let m = (x0 + x1) / 2.0;
        return vec![[x0, ca[1]], [m, ca[1]], [m, cb[1]], [x1, cb[1]]];
    };
    if lane != 0.0 {
        let by = TURN.min((y1 - y0).abs() / 2.0) * (y1 - y0).signum();
        return vec![[ca[0], y0], [ca[0], y0 + by], [x, y0 + by], [x, y1 - by], [cb[0], y1 - by], [cb[0], y1]];
    }
    // Almost in line is in line.
    if (ca[0] - cb[0]).abs() < 12.0 { let m = (ca[0] + cb[0]) / 2.0; return vec![[m, y0], [m, y1]]; }
    let y = y0 + (y1 - y0) * at;
    vec![[ca[0], y0], [ca[0], y], [cb[0], y], [cb[0], y1]]
}

/// What `route` and its lane become when the line's middle is dragged to `p`.
pub fn reroute(a: Rect, b: Rect, route: Route, p: P) -> (Route, f32) {
    let across = matches!(route, Route::Across(_));
    let (a, b, p) = if across { (flip(a), flip(b), [p[1], p[0]]) } else { (a, b, p) };
    let (ca, cb) = (a.center(), b.center());
    let gap = if b.y > a.bottom() { Some((a.bottom(), b.y)) } else if a.y > b.bottom() { Some((a.y, b.bottom())) } else { None };
    let between = p[0] > ca[0].min(cb[0]) - 10.0 && p[0] < ca[0].max(cb[0]) + 10.0;
    let (at, lane) = match gap { Some((y0, y1)) if between => (((p[1] - y0) / (y1 - y0)).clamp(0.1, 0.9), 0.0), _ => (0.5, p[0] - (ca[0] + cb[0]) / 2.0) };
    (if across { Route::Across(at) } else { Route::Down(at) }, lane)
}

/// Right angles between two boxes, whichever way there's more room.
pub fn lean(a: Rect, b: Rect) -> Route {
    let x = (b.x - a.right()).max(a.x - b.right());
    let y = (b.y - a.bottom()).max(a.y - b.bottom());
    if x > y { Route::Across(0.5) } else { Route::Down(0.5) }
}

/// Takes the corners off a path.
pub fn soften(pts: &[P], by: f32) -> Vec<P> {
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (p, q, r) = (w[0], w[1], w[2]);
        let (d, e) = (dist(p, q), dist(q, r));
        let k = by.min(d / 2.0).min(e / 2.0);
        if k < 0.5 { out.push(q); continue; }
        let (s, t) = ([q[0] + (p[0] - q[0]) * k / d, q[1] + (p[1] - q[1]) * k / d], [q[0] + (r[0] - q[0]) * k / e, q[1] + (r[1] - q[1]) * k / e]);
        out.extend((0..=6).map(|i| { let v = i as f32 / 6.0; let u = 1.0 - v; [0, 1].map(|n| u * u * s[n] + 2.0 * u * v * q[n] + v * v * t[n]) }));
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// Where a path is after `far` of its length, or before its end when that's negative.
pub fn along(pts: &[P], far: f32) -> P {
    if far < 0.0 { let back: Vec<P> = pts.iter().rev().copied().collect(); return along(&back, -far); }
    let mut left = far;
    for w in pts.windows(2) {
        let d = dist(w[0], w[1]);
        if d >= left && d > 0.0 { let t = left / d; return [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]; }
        left -= d;
    }
    pts[pts.len() - 1]
}
pub fn length(pts: &[P]) -> f32 { pts.windows(2).map(|w| dist(w[0], w[1])).sum() }

/// Where the words on a line in right angles go: near its end when several may share its start.
pub fn label_spot(c: &[P]) -> P {
    if c.len() == 4 && dist(c[1], c[2]) > 24.0 {
        let z = (c[0][0] - c[3][0]).abs() > 1.0 && (c[0][1] - c[3][1]).abs() > 1.0 && (c[1][0] - c[0][0]) * (c[3][0] - c[2][0]) + (c[1][1] - c[0][1]) * (c[3][1] - c[2][1]) > 0.0;
        if z { let d = dist(c[1], c[2]); return along(&[c[2], c[1]], (d / 2.0).min(44.0)); }
        return along(&[c[1], c[2]], dist(c[1], c[2]) / 2.0);
    }
    let long = c.windows(2).max_by(|a, b| dist(a[0], a[1]).total_cmp(&dist(b[0], b[1]))).map_or(c[0], |w| [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]);
    if c.len() == 2 { along(c, length(c) * 0.44) } else { long }
}

/// How far `p` sits to the side of the line `a` to `b`: the inverse of [`arc_mid`].
pub fn bend_to(a: P, b: P, p: P) -> f32 {
    let len = dist(a, b).max(0.01);
    ((p[1] - (a[1] + b[1]) / 2.0) * (b[0] - a[0]) - (p[0] - (a[0] + b[0]) / 2.0) * (b[1] - a[1])) / len
}

/// Drops the points a line this close to straight doesn't need (Ramer-Douglas-Peucker).
pub fn simplify(pts: &[P], tol: f32) -> Vec<P> {
    if pts.len() < 3 { return pts.to_vec(); }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut todo = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let far = (a + 1..b).map(|i| (i, seg_dist(pts[i], pts[a], pts[b]))).max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, d)) = far && d > tol {
            keep[i] = true;
            todo.extend([(a, i), (i, b)]);
        }
    }
    pts.iter().zip(keep).filter_map(|(p, k)| k.then_some(*p)).collect()
}

/// A smooth curve through the middles of the hand's points.
pub fn smooth(pts: &[P]) -> Vec<P> {
    if pts.len() < 3 { return pts.to_vec(); }
    let mid = |a: P, b: P| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, c) = (mid(w[0], w[1]), mid(w[1], w[2]));
        let n = ((dist(a, w[1]) + dist(w[1], c)) / 3.0).clamp(2.0, 12.0) as usize;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            out.push([0, 1].map(|k| u * u * a[k] + 2.0 * u * t * w[1][k] + t * t * c[k]));
        }
    }
    out.push(mid(pts[pts.len() - 2], pts[pts.len() - 1]));
    out.push(pts[pts.len() - 1]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bound_end_lands_on_the_outline() {
        let r = Rect::new(0.0, 0.0, 100.0, 60.0);
        let near = |a: P, b: P| assert!(dist(a, b) < 0.5, "{a:?} vs {b:?}");
        near(edge_point(Geo::Rect, r, [300.0, 30.0]), [100.0, 30.0]);
        near(edge_point(Geo::Ellipse, r, [50.0, -90.0]), [50.0, 0.0]);
        near(edge_point(Geo::Diamond, r, [50.0, 400.0]), [50.0, 60.0]);
        near(edge_point(Geo::Rect, r, [55.0, 30.0]), [100.0, 30.0]);
    }

    #[test]
    fn bend_round_trips() {
        let (a, b) = ([10.0, 20.0], [110.0, 70.0]);
        assert!((bend_to(a, b, arc_mid(a, b, 33.0)) - 33.0).abs() < 1e-3);
        let pts = arc(a, b, 33.0);
        assert!((bend_to(a, b, pts[12]) - 33.0).abs() < 1e-2, "the curve passes through its handle");
    }

    #[test]
    fn simplify_keeps_corners() {
        let pts: Vec<P> = (0..50).map(|i| [i as f32, 0.0]).chain((0..50).map(|i| [49.0, i as f32])).collect();
        assert_eq!(simplify(&pts, 0.5), [[0.0, 0.0], [49.0, 0.0], [49.0, 49.0]]);
    }
}
