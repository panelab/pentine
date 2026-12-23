//! A map of my pages: a dot for each and a line for each link. Pages that link to each other end up
//! close together. Where they go is worked out on a thread of its own.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use rune::{Cursor, Drag, El, LineCap, Live, Phase, ScrollSpec, Shape as Path, TextStyle, Transition, Tx, WheelEvent, col, el, memo, row, text};

use crate::app::App;
use crate::geom::{Rect, dist};
use crate::model::*;
use crate::theme::*;
use crate::ui::tool_button;
use crate::web::News;

pub struct Node { pub page: Id, pub name: String, folder: String, links: usize }

pub struct Map {
    /// Which map this is, so late news of an old one is let go.
    no: u64,
    stop: Arc<AtomicU64>,
    pub nodes: Vec<Node>,
    pub edges: Vec<(usize, usize)>,
    pub at: Vec<P>,
    /// Goes up each time the dots move.
    moved: u64,
    pub cam: Cam,
    /// Fitted to the window until I move it.
    held: bool,
    pub hover: Option<usize>,
    pane: P,
    /// Where a drag last was.
    from: P,
    pan: Live<[f32; 2]>,
    zoom: Live<f32>,
    level: u32,
    folders: Vec<String>,
}

impl Drop for Map { fn drop(&mut self) { self.stop.store(0, Ordering::Relaxed); } }

/// Every link between two pages once, by where they are in the list.
fn edges(names: &[String], links: &[Rc<crate::glance::Glance>]) -> Vec<(usize, usize)> {
    let by: HashMap<String, usize> = names.iter().enumerate().map(|(i, n)| (n.to_lowercase(), i)).collect();
    let mut all: Vec<(usize, usize)> = links.iter().enumerate().flat_map(|(i, g)| g.links.iter().filter_map(|l| by.get(l).copied()).filter(move |j| *j != i).map(move |j| (i.min(j), i.max(j))).collect::<Vec<_>>()).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Dots in a spiral, so none start on top of another.
fn spiral(n: usize) -> Vec<P> { (0..n).map(|i| { let (r, a) = (22.0 * (i as f32 + 0.5).sqrt(), i as f32 * 2.399_963); [r * a.cos(), r * a.sin()] }).collect() }

/// How far a dot is pushed by others. Past it they don't notice each other, so each only looks at
/// the squares round it.
const NEAR: f32 = 260.0;
const APART: f32 = 74.0;

/// One go at moving the dots to where the links and their own room pull them.
fn pull(at: &mut [P], edges: &[(usize, usize)], much: &[f32], heat: f32) {
    let mut by: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let cell = |p: P| ((p[0] / NEAR).floor() as i32, (p[1] / NEAR).floor() as i32);
    for (i, p) in at.iter().enumerate() { by.entry(cell(*p)).or_default().push(i); }
    let mut f: Vec<P> = at.iter().map(|p| [-p[0] * 0.012, -p[1] * 0.012]).collect();
    for (i, p) in at.iter().enumerate() {
        let (cx, cy) = cell(*p);
        for x in cx - 1..=cx + 1 { for y in cy - 1..=cy + 1 {
            for &j in by.get(&(x, y)).into_iter().flatten() {
                if j == i { continue; }
                let (dx, dy) = (p[0] - at[j][0], p[1] - at[j][1]);
                let d2 = (dx * dx + dy * dy).max(1.0);
                if d2 > NEAR * NEAR { continue; }
                // Fades out by the edge, so nothing jumps as it goes over it.
                let k = APART * APART / d2 * (1.0 - d2 / (NEAR * NEAR)) * 0.6;
                let (dx, dy) = if d2 <= 1.0 { ((i as f32 * 1.7).cos(), (i as f32 * 1.7).sin()) } else { (dx, dy) };
                f[i][0] += dx * k;
                f[i][1] += dy * k;
            }
        } }
    }
    for &(a, b) in edges {
        let (dx, dy) = (at[b][0] - at[a][0], at[b][1] - at[a][1]);
        let d = (dx * dx + dy * dy).sqrt().max(1.0);
        // A page everything links to isn't dragged about by each of them.
        let k = (d - APART) / d * 0.5;
        let (wa, wb) = (1.0 / much[a].max(1.0).sqrt(), 1.0 / much[b].max(1.0).sqrt());
        f[a][0] += dx * k * wa; f[a][1] += dy * k * wa;
        f[b][0] -= dx * k * wb; f[b][1] -= dy * k * wb;
    }
    for (p, f) in at.iter_mut().zip(&f) {
        let d = (f[0] * f[0] + f[1] * f[1]).sqrt().max(1e-6);
        let k = d.min(heat) / d;
        p[0] += f[0] * k;
        p[1] += f[1] * k;
    }
}

/// Settles the dots, showing how it's going now and then. `on` says whether anyone's still looking.
fn settle(n: usize, edges: &[(usize, usize)], on: &dyn Fn() -> bool, show: &mut dyn FnMut(Vec<P>)) {
    let mut much = vec![0.0f32; n];
    for &(a, b) in edges { much[a] += 1.0; much[b] += 1.0; }
    let mut at = spiral(n);
    const ROUNDS: usize = 320;
    let mut last = Instant::now();
    for i in 0..ROUNDS {
        if !on() { return; }
        let t = 1.0 - i as f32 / ROUNDS as f32;
        pull(&mut at, edges, &much, 2.0 + 38.0 * t * t);
        if last.elapsed().as_millis() > 90 { show(at.clone()); last = Instant::now(); }
    }
    show(at);
}

fn size(n: &Node) -> f32 { (4.0 + (n.links as f32).sqrt() * 2.4).min(20.0) }

impl App {
    pub fn show_map(&mut self) {
        self.finish_edit();
        static NO: AtomicU64 = AtomicU64::new(1);
        let no = NO.fetch_add(1, Ordering::Relaxed);
        let glances: Vec<_> = self.pages.iter().map(|p| self.glance(p)).collect();
        let names: Vec<String> = glances.iter().map(|g| g.name.clone()).collect();
        let edges = edges(&names, &glances);
        let mut much = vec![0; names.len()];
        for (a, b) in &edges { much[*a] += 1; much[*b] += 1; }
        let nodes: Vec<Node> = self.pages.iter().zip(names).zip(much).map(|((p, name), links)| Node { page: p.id, name, folder: p.folder.clone(), links }).collect();
        let (n, stop) = (nodes.len(), Arc::new(AtomicU64::new(no)));
        let (links, on) = (edges.clone(), stop.clone());
        self.links.wire.aside(move |say| settle(n, &links, &|| on.load(Ordering::Relaxed) == no, &mut |at| say(News::Map(no, at))));
        (self.study, self.tasks, self.settings) = (None, None, None);
        self.map = Some(Map { no, stop, nodes, edges, at: spiral(n), moved: 0, cam: Cam::default(), held: false, hover: None, pane: [0.0; 2], from: [0.0; 2], pan: Live::new([0.0; 2]), zoom: Live::new(1.0), level: 0, folders: self.folders() });
    }

    pub fn map_came(&mut self, no: u64, at: Vec<P>) {
        if let Some(m) = self.map.as_mut().filter(|m| m.no == no) { m.at = at; m.moved += 1; if !m.held { m.fit(); } }
    }

    fn open_from_map(&mut self, i: usize) {
        let Some(id) = self.map.as_ref().and_then(|m| m.nodes.get(i)).map(|n| n.page) else { return };
        let was = self.page().id;
        if was != id { self.back.push(was); self.open_id(id); }
        self.map = None;
    }
}

impl Map {
    fn fit(&mut self) {
        let [w, h] = self.pane;
        if w < 1.0 || self.at.is_empty() { return; }
        let r = Rect::of(&self.at).grow(70.0);
        let z = (w / r.w).min(h / r.h).clamp(0.05, 1.6);
        let c = r.center();
        self.look(Cam { x: w / 2.0 - c[0] * z, y: h / 2.0 - c[1] * z, z });
    }

    fn look(&mut self, cam: Cam) {
        self.cam = cam;
        self.pan.set([cam.x, cam.y]);
        self.zoom.set(cam.z);
    }

    /// Closer in, more names fit.
    fn level(&self) -> u32 { (self.cam.z.max(0.05).log2() * 2.0).floor() as i32 as u32 }

    /// The page nearest a point of the view, when it's on it or its name.
    fn near(&self, s: P) -> Option<usize> {
        let w = self.cam.world(s);
        let slack = 7.0 / self.cam.z;
        self.at.iter().enumerate().map(|(i, p)| (i, dist(*p, w) - size(&self.nodes[i]))).filter(|d| d.1 < slack).min_by(|a, b| a.1.total_cmp(&b.1)).map(|d| d.0)
    }

    /// Which names to show: those linked most, as many as there's room for.
    fn named(&self) -> Vec<usize> {
        let k = 1.0 / self.cam.z;
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(self.nodes[*i].links));
        let mut rows: HashMap<i32, Vec<(f32, f32)>> = HashMap::new();
        let mut out: Vec<usize> = Vec::new();
        for i in order {
            if out.len() >= 300 { break; }
            let (p, tall) = (self.at[i], 18.0 * k);
            let half = (self.nodes[i].name.chars().take(28).count() as f32 * 3.4 + 8.0) * k;
            let (row, span) = (((p[1] + size(&self.nodes[i])) / tall).floor() as i32, (p[0] - half, p[0] + half));
            let free = |r: i32| rows.get(&r).is_none_or(|v| v.iter().all(|s| s.1 <= span.0 || s.0 >= span.1));
            if !(row - 1..=row + 1).all(free) { continue; }
            rows.entry(row).or_default().push(span);
            out.push(i);
        }
        out
    }
}

fn paint(m: &Map, l: &Look, here: Id) -> El {
    let r = Rect::of(&m.at).grow(60.0);
    let by = |p: P| [p[0] - r.x, p[1] - r.y];
    let hue = |n: &Node| match m.folders.iter().position(|f| *f == n.folder) { Some(i) => l.ink([Ink::Blue, Ink::Green, Ink::Orange, Ink::Violet, Ink::Red, Ink::Yellow][i % 6]), None => l.text.alpha(0.62) };
    let with = |i: usize| m.hover.is_none_or(|h| h == i || m.edges.iter().any(|e| *e == (h.min(i), h.max(i))));
    let near: Vec<bool> = (0..m.nodes.len()).map(with).collect();
    let mut p = Path::new();
    let thin = 1.0 / m.cam.z.max(0.25);
    for &(a, b) in &m.edges {
        let on = m.hover.is_some_and(|h| h == a || h == b);
        p = p.line(by(m.at[a]), by(m.at[b]), thin * if on { 1.8 } else { 1.0 }, LineCap::Butt, if on { l.accent } else { l.text.alpha(if m.hover.is_some() { 0.07 } else { 0.17 }) });
    }
    for (i, n) in m.nodes.iter().enumerate() {
        let (c, s) = (by(m.at[i]), size(n));
        let ring = |g: f32| [c[0] - g, c[1] - g, g * 2.0, g * 2.0];
        if n.page == here { p = p.rounded_rect(ring(s + 4.0), s + 4.0, l.accent.alpha(0.45)); }
        p = p.rounded_rect(ring(s), s, if near[i] { hue(n) } else { hue(n).alpha(0.22) });
    }
    let mut e = el().key("map-dots").absolute(r.x, r.y).size(r.w, r.h).child(el().absolute(0.0, 0.0).size(r.w, r.h).shape(p));
    let k = 1.0 / m.cam.z;
    let mut names = m.named();
    if let Some(h) = m.hover { names.retain(|i| near[*i]); if !names.contains(&h) { names.push(h); } }
    for i in names {
        let (n, c) = (&m.nodes[i], by(m.at[i]));
        let on = m.hover == Some(i);
        let name: String = if n.name.chars().count() > 28 && !on { n.name.chars().take(27).chain(['.', '.']).collect() } else { n.name.clone() };
        let f = TextStyle::new(12.0 * k, if on || n.page == here { 650.0 } else { 480.0 }).lh(16.0 * k);
        e = e.child(row().absolute(c[0] - 150.0 * k, c[1] + size(n) + 2.0 * k).size(300.0 * k, 16.0 * k).justify_center().child(text(name).font(f).color(if on { l.text } else { l.text.alpha(0.78) })));
    }
    e
}

pub fn view(s: &App, l: &Look, insets: rune::ChromeInsets) -> El {
    let Some(m) = &s.map else { return el() };
    let n = m.nodes.len();
    let what = format!("{n} {}, {} {}", if n == 1 { "page" } else { "pages" }, m.edges.len(), if m.edges.len() == 1 { "link" } else { "links" });
    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 8.0 };
    let bar = row().w_full().h(BAR).fill(l.bar).pl(lead).pr(8.0 + insets.trailing).gap(8.0).items_center().window_drag()
        .child(tool_button("toggle-sidebar", &SIDEBAR, "Sidebar", false, l).on_press(|s: &mut App| s.prefer(|p| p.sidebar = !p.sidebar)))
        .child(text("Map").font(UI).color(l.text)).child(text(what).font(SMALL).color(l.muted).grow(1.0))
        .child(tool_button("map-fit", &FIT, "Show everything", false, l).on_press(|s: &mut App| if let Some(m) = &mut s.map { m.fit(); m.held = false; }))
        .child(tool_button("map-close", &CLOSE, "Close  Esc", false, l).on_press(|s: &mut App| s.map = None));
    let here = s.page().id;
    let dots = memo("map", (m.no, m.moved, m.hover, m.level, here, l.version), || paint(m, l, here)).transition(Transition::none());
    let world = el().absolute(0.0, 0.0).size(1.0, 1.0).origin(0.0, 0.0).live_offset(&m.pan).live_scale(&m.zoom).child(dots);
    let mut pane = el().key("map").role("application").label("Map of linked pages").w_full().grow(1.0).min_h(0.0).fill(l.board).clip_soft(0.0)
        .cursor(if m.hover.is_some() { Cursor::Pointer } else { Cursor::Grab })
        .on_layout(|s: &mut App, r: [f32; 4]| if let Some(m) = &mut s.map { m.pane = [r[2], r[3]]; if !m.held { m.fit(); m.level = m.level(); } })
        .on_pointer_move_local(|s: &mut App, p, tx| if let Some(m) = &mut s.map {
            let h = m.near([p.x, p.y]);
            if h == m.hover { tx.live_only(); }
            m.hover = h;
        })
        .on_hover_change(|s: &mut App, over, _| if !over && let Some(m) = &mut s.map { m.hover = None; })
        .on_wheel(|s: &mut App, e: WheelEvent, tx| {
            let Some(m) = &mut s.map else { return false };
            m.held = true;
            let c = m.cam;
            // The wheel zooms, as on any map. With Shift, or sideways on a touchpad, it pans.
            if e.mods.shift || e.dx != 0.0 { m.look(Cam { x: c.x + e.dx + if e.mods.shift { e.dy } else { 0.0 }, y: c.y + if e.mods.shift { 0.0 } else { e.dy }, z: c.z }); }
            else { let z = (c.z * (e.dy * 0.004).exp()).clamp(0.05, 4.0); let w = c.world([e.x, e.y]); m.look(Cam { x: e.x - w[0] * z, y: e.y - w[1] * z, z }); }
            tx.instant();
            let now = m.level();
            if now == m.level { tx.live_only(); }
            m.level = now;
            true
        })
        .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let Some(m) = &mut s.map else { return };
            match d.phase {
                Phase::Move => {
                    let c = m.cam;
                    m.held = true;
                    m.look(Cam { x: c.x + d.x - m.from[0], y: c.y + d.y - m.from[1], z: c.z });
                    m.from = [d.x, d.y];
                    tx.instant();
                    tx.live_only();
                }
                Phase::Down => { tx.blur(); m.from = [d.x, d.y]; }
                Phase::Up => if !d.cancelled() && dist([d.x, d.y], [d.start_x, d.start_y]) < 4.0 && let Some(i) = m.near([d.x, d.y]) { s.open_from_map(i); },
            }
        })
        .child(world);
    if m.edges.is_empty() {
        pane = pane.child(row().absolute(0.0, 0.0).w_full().h_full().justify_center().items_end().pb(40.0).inert().child(text("No links yet. Type [[ on a page to link to another.").font(BODY).color(l.muted)));
    }
    if !m.folders.is_empty() {
        let mut key = l.float(col().key("map-key").padding(12.0).gap(5.0).max_h(260.0).radius(l.r(10.0)).scroll(ScrollSpec { stick_bottom: false }));
        for (i, f) in m.folders.iter().enumerate() {
            let c = l.ink([Ink::Blue, Ink::Green, Ink::Orange, Ink::Violet, Ink::Red, Ink::Yellow][i % 6]);
            key = key.child(row().gap(8.0).items_center().child(el().size(9.0, 9.0).radius(4.5).fill(c)).child(text(f.clone()).font(SMALL).color(l.muted)));
        }
        pane = pane.child(key.pin(None, None, Some(14.0), Some(14.0)));
    }
    col().w_full().h_full().child(bar).child(pane)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_pages_end_up_together_and_none_on_top_of_another() {
        // Two rings of ten with nothing between them.
        let edges: Vec<(usize, usize)> = (0..20).map(|i| (i, i / 10 * 10 + (i + 1) % 10)).map(|(a, b)| (a.min(b), a.max(b))).collect();
        let mut at = Vec::new();
        settle(20, &edges, &|| true, &mut |p| at = p);
        let mean = |v: Vec<f32>| v.iter().sum::<f32>() / v.len() as f32;
        let linked = mean(edges.iter().map(|&(a, b)| dist(at[a], at[b])).collect());
        let apart = mean((0..10).flat_map(|a| (10..20).map(move |b| (a, b))).map(|(a, b)| dist(at[a], at[b])).collect());
        assert!(linked * 1.8 < apart, "{linked} {apart}");
        for a in 0..20 { for b in a + 1..20 { assert!(dist(at[a], at[b]) > 20.0, "{a} {b}"); } }
        settle(20, &edges, &|| false, &mut |_| panic!("nobody's looking"));
    }

    /// `cargo test --release map_time -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn map_time() {
        for n in [500, 2000, 5000] {
            let edges: Vec<(usize, usize)> = (1..n).flat_map(|i| [(i / 3, i), ((i * 7919) % i.max(1), i)]).filter(|e| e.0 != e.1).collect();
            let t = Instant::now();
            let mut first = None;
            settle(n, &edges, &|| true, &mut |_| { first.get_or_insert(t.elapsed()); });
            println!("  {n} pages, {} links: first look {:.0} ms, settled {:.0} ms", edges.len(), first.unwrap().as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}
