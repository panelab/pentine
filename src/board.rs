//! The board: the page and its text, shapes over and around it, selection, and the pointer wired
//! to [`App`].

use rune::{
    Align, Color, Cursor, Cx, Drag, El, LineCap, Phase, PointerButton, Shape as Path, SurfaceFit, TextEdit,
    TextStyle, Transition, Tx, WheelEvent, col, el, memo, row, text, text_input,
};
use rune_kit::markdown::MarkdownStyle;
use rune_kit::{Markdown, MissingImage, math};

use crate::app::{App, Gesture, HANDLES, Tool, resizable};
use crate::geom::{Rect, along, dist, length, lid, outline, rounded, smooth};
use crate::media::{self, Place};
use crate::model::*;
use crate::theme::*;
use crate::paper::Grain;
use crate::{graph, grid, hide, paper, pdf, write};

pub const PAD: f32 = 14.0;

pub fn pane(s: &App, cx: &mut Cx<App>, l: &Look) -> El {
    let size = cx.layout_size("canvas").unwrap_or([0.0, 0.0]);
    s.pane.set(size);
    // Half a screen more than shows, so there's something to pan onto.
    let seen = s.visible();
    let seen = Rect { x: seen.x - seen.w * 0.5, y: seen.y - seen.h * 0.5, w: seen.w * 2.0, h: seen.h * 2.0 };
    s.lens.built.set((if size[0] > 0.0 { seen } else { Rect::default() }, s.detail(s.cam().z)));
    s.lens.grain.set(Grain::at(s.cam().z));
    s.present();
    pdf::turn(s);
    let sheet = s.sheet_rect();
    let mut world = el().key("world").size(1.0, 1.0).absolute(0.0, 0.0).origin(0.0, 0.0)
        .live_offset(&s.lens.pan).live_scale(&s.lens.zoom)
        .child(write::sheet(s, cx, l, seen).transition(Transition::none()));
    let far = s.far(s.cam().z);
    if far { world = world.child(distant(s, l)); }
    let erased = |id: Id| matches!(&s.gesture, Gesture::Erase { hit, .. } if hit.contains(&id));
    let zen = s.zen.is_some();
    for shape in &s.page().shapes {
        let editing = s.editing.as_ref().is_some_and(|e| e.id == shape.id);
        if far && !editing && plain(s, shape) { continue; }
        let known = !fits(&shape.kind) || s.measured.borrow().contains_key(&shape.id);
        if known && !editing && size[0] > 0.0 && !s.bounds(shape).meets(seen) { continue; }
        let mut e = placed(s, cx, l, shape, editing);
        if erased(shape.id) { e = e.opacity(0.25); }
        else if zen && s.embedded(shape.id).is_none() && !s.anchors.contains_key(&shape.id) { e = e.opacity(0.16); }
        if s.veiled() { e = e.opacity(0.0); }
        world = world.child(e.transition(Transition::none()));
    }

    let full = [size[0].max(1.0), size[1].max(1.0)];
    el().key("canvas").role("application").label("Board").w_full().h_full().fill(l.board).clip_soft(0.0)
        .cursor(if matches!(s.gesture, Gesture::Pan { .. }) { Cursor::Grabbing } else { s.cursor })
        .on_layout_tx(|s: &mut App, _, tx| s.dots.set(tx.scale()))
        .pointer_buttons([PointerButton::Middle, PointerButton::Secondary])
        .on_drag(pointer)
        .on_secondary_press_local(|s: &mut App, p, tx| { tx.blur(); s.menu_at([p.x, p.y]); })
        .on_pointer_move_local(|s: &mut App, p, tx| {
            s.pointer = s.cam().world([p.x, p.y]);
            let (c, hot) = (s.cursor_at(s.pointer), s.hot_at(s.pointer));
            let reads = c == Cursor::Text && s.over_words(s.pointer);
            if s.tool == Tool::Laser { s.laser.to([p.x, p.y], p.pressing); s.cursor = Cursor::Hidden; tx.instant(); return; }
            if s.sweep(p.pressing, p.y, tx) { return; }
            // Only a graph being read redraws for the pointer alone.
            if c == s.cursor && hot.is_none() && s.hot.is_none() && reads == s.reading.get() { tx.live_only(); }
            s.reading.set(reads);
            (s.cursor, s.hot) = (c, hot);
        })
        .on_hover_change(|s: &mut App, over, _| if !over { s.hot = None; s.laser.off(); })
        .on_wheel(|s: &mut App, e: WheelEvent, tx| {
            let mut cam = s.cam();
            if s.menu.is_none() && s.wheel_graph(cam.world([e.x, e.y]), e.dy, e.mods.ctrl || e.mods.cmd) { tx.instant(); return true; }
            if e.mods.ctrl || e.mods.cmd {
                s.glide(cam.zoom_at([e.x, e.y], cam.z * (e.dy * 0.004).exp()), tx);
                return true;
            }
            let (dx, dy) = if e.mods.shift && e.dx == 0.0 { (e.dy, 0.0) } else { (e.dx, e.dy) };
            cam.x += dx;
            cam.y += dy;
            s.glide(cam, tx);
            true
        })
        .on_magnify(|s: &mut App, e, tx| {
            let cam = s.cam();
            s.glide(cam.zoom_at([e.x, e.y], cam.z * (1.0 + e.delta).max(0.2)), tx);
            true
        })
        .on_drop_files(|s: &mut App, paths, tx| {
            let at = tx.drop_point().map_or_else(|| s.spot_for(), |p| s.cam().world([p.x, p.y]));
            s.add_files(paths, Place::At(at));
        })
        .on_drop_text(|s: &mut App, t, tx| if let Some(u) = crate::web::link(t, false) {
            let at = tx.drop_point().map_or_else(|| s.spot_for(), |p| s.cam().world([p.x, p.y]));
            s.add_link(u, Place::At(at));
        })
        .child(paper::back(s, l, sheet, full))
        .child(world)
        .child(marks(s, l, full))
        .child(s.laser.draw(full))
}

fn pointer(s: &mut App, d: &mut Drag, tx: &mut Tx) {
    let (at, mods) = ([d.x, d.y], tx.mods());
    // Right-drag pans too; a right-click that stays put opens the menu instead.
    let pan = tx.button() != PointerButton::Primary;
    match d.phase {
        Phase::Down => {
            tx.blur();
            if s.tool == Tool::Laser && !pan && !s.space { s.finish_edit(); s.laser.to(at, true); return tx.instant(); }
            s.down(at, d.clicks, mods.shift, pan);
            if let Some(id) = s.wanted.take() { s.roll(id, tx); return; }
            focus_open(s, tx);
        }
        Phase::Move => {
            if let Gesture::Pan { cam } = s.gesture { s.glide(Cam { x: cam.x + d.dx, y: cam.y + d.dy, z: cam.z }, tx); return; }
            if s.tool == Tool::Laser { s.laser.to(at, true); return tx.instant(); }
            s.drag(at, [d.start_x, d.start_y], mods.shift, mods.alt);
        }
        Phase::Up => {
            if s.tool == Tool::Laser && matches!(s.gesture, Gesture::Idle) { s.laser.to(at, false); return tx.instant(); }
            if d.cancelled() { s.cancel_gesture(); } else { s.up(); }
            focus_open(s, tx);
        }
    }
    tx.instant();
}

/// Gives the keyboard to whatever is open for typing.
pub fn focus_open(s: &App, tx: &mut Tx) {
    if let Some(e) = &s.editing { focus_editor(s, e.id, tx); }
    else if s.writing.is_some() { tx.focus(s.write_focus(), false); }
    else if s.grid.as_ref().is_some_and(|g| g.edit.is_some()) { tx.focus("cell-edit", false); }
}

/// Text typed in place, or the source panel for what draws differently from its source.
pub fn in_place(k: &Kind) -> bool { matches!(k, Kind::Text { .. } | Kind::Note { .. } | Kind::Geo { .. }) }

pub fn focus_editor(s: &App, id: Id, tx: &mut Tx) {
    let Some(shape) = s.get(id) else { return };
    tx.focus(if in_place(&shape.kind) { "edit-inline" } else { "edit-source" }, false);
}

fn fits(k: &Kind) -> bool { matches!(k, Kind::Text { .. } | Kind::Math { .. } | Kind::Note { .. } | Kind::Card { .. } | Kind::Kanban { .. }) }

/// Something drawn over the board where the camera has it, but always as big.
enum Mark { Frame(Rect, f32, f32, Color), Fill(Rect, Color), Dot(P, f32), Grip(Rect, f32, f32), Sprout(P, bool), Line(P, P, f32, Color), Across(bool, f32, Color) }

/// Selection boxes, handles, guides and the marquee, in the pane's own points so they keep their
/// weight at any zoom.
fn marks(s: &App, l: &Look, full: P) -> El {
    let mut m = Vec::new();
    if let Some((_, y)) = s.landing() {
        // Where in the text the shape in hand would go.
        let c = s.page().column();
        m.push(Mark::Line([c.text_x(), y - 5.0], [c.text_x() + c.text_w(), y - 5.0], 3.0, l.accent));
    }
    if let Some(t) = s.target().and_then(|t| s.get(t)) { m.push(Mark::Frame(s.bounds(t), 4.0, 2.0, l.accent)); }
    if s.frame_sel { m.push(Mark::Frame(s.sheet_rect(), 3.0, 1.8, l.accent)); }
    if let Some(r) = s.hearing() { m.extend([Mark::Fill(r.grow(5.0), l.ink(Ink::Red).alpha(0.09)), Mark::Line([r.x - 9.0, r.y], [r.x - 9.0, r.bottom()], 3.0, l.ink(Ink::Red))]); }
    let picked = s.picked();
    let moving = matches!(s.gesture, Gesture::Move { .. });
    if let [one] = picked.as_slice() && let Kind::Line { .. } = one.kind {
        let (a, b, _) = s.ends(one);
        m.extend([Mark::Dot(a, 5.0), Mark::Dot(b, 5.0)]);
        if !moving { m.push(Mark::Dot(s.middle(one).0, 4.0)); }
    } else if let Some(all) = s.bounds_of(&picked) {
        if picked.len() > 1 { m.extend(picked.iter().map(|p| Mark::Frame(s.bounds(p), 0.0, 1.0, l.accent.alpha(0.5)))); }
        m.push(Mark::Frame(all, 4.0, 1.5, l.accent));
        if s.editing.is_none() && !moving && picked.iter().any(|s| resizable(s)) {
            m.extend(HANDLES.into_iter().filter(|h| h.0 != 0 && h.1 != 0).map(|(x, y)| Mark::Grip(all, f32::from(x), f32::from(y))));
        }
    }
    if let Some((_, dots)) = s.sprouts() {
        let near = s.sprout_at(s.pointer);
        m.extend(dots.iter().enumerate().map(|(i, d)| Mark::Sprout(*d, near == Some(i))));
    }
    m.extend(s.guides.iter().map(|(a, b)| Mark::Line(*a, *b, 1.0, l.ink(Ink::Red))));
    if let Gesture::Marquee { at, to, .. } = s.gesture {
        let r = Rect::between(at, to);
        m.extend([Mark::Fill(r, l.accent.alpha(0.08)), Mark::Frame(r, 0.0, 1.0, l.accent)]);
    }
    m.extend(paper::lines(s, l).into_iter().map(|(down, at, c)| Mark::Across(down, at, c)));
    let (eye, accent, panel) = (s.lens.eye.clone(), l.accent, l.panel);
    el().key("marks").inert().absolute(0.0, 0.0).size(full[0], full[1]).shape_with_rev(s.lens.marks.clone(), move |[w, h], _, mut p| {
        let cam = eye.get();
        let on = |r: Rect| Rect::between(cam.screen([r.x, r.y]), cam.screen([r.right(), r.bottom()]));
        for m in &m {
            p = match *m {
                Mark::Frame(r, grow, w, c) => p.stroke(outline(Geo::Rect, on(r).grow(grow)), w, c),
                Mark::Fill(r, c) => { let r = on(r); p.rect([r.x, r.y, r.w, r.h], c) }
                Mark::Dot(at, r) => {
                    let at = cam.screen(at);
                    let circle = |r: f32| outline(Geo::Ellipse, Rect::new(at[0] - r, at[1] - r, r * 2.0, r * 2.0));
                    p.fill(circle(r), accent).fill(circle(r - 1.5), panel)
                }
                Mark::Grip(r, x, y) => {
                    let r = on(r).grow(4.0);
                    let at = [r.center()[0] + r.w / 2.0 * x, r.center()[1] + r.h / 2.0 * y];
                    let b = |g: f32| [at[0] - g, at[1] - g, g * 2.0, g * 2.0];
                    p.rounded_rect(b(4.5), 2.0, accent).rounded_rect(b(3.0), 1.0, panel)
                }
                Mark::Sprout(at, on) => {
                    let at = cam.screen(at);
                    let circle = |r: f32| outline(Geo::Ellipse, Rect::new(at[0] - r, at[1] - r, r * 2.0, r * 2.0));
                    if !on { p.fill(circle(3.5), accent.alpha(0.55)) } else {
                        p.fill(circle(8.0), accent).line([at[0] - 3.5, at[1]], [at[0] + 3.5, at[1]], 1.5, LineCap::Round, panel).line([at[0], at[1] - 3.5], [at[0], at[1] + 3.5], 1.5, LineCap::Round, panel)
                    }
                }
                Mark::Line(a, b, w, c) => p.line(cam.screen(a), cam.screen(b), w, LineCap::Round, c),
                Mark::Across(down, at, c) => {
                    let at = cam.screen([at, at])[usize::from(!down)];
                    let (a, b) = if down { ([at, 0.0], [at, h]) } else { ([0.0, at], [w, at]) };
                    p.line(a, b, 1.0, LineCap::Butt, c)
                }
            };
        }
        p
    })
}

pub fn placed(s: &App, cx: &mut Cx<App>, l: &Look, shape: &Shape, editing: bool) -> El {
    let key = format!("s{}", shape.id);
    if fits(&shape.kind) {
        let k = if matches!(shape.kind, Kind::Math { .. }) { math_zoom(s.sharp()) } else { 1.0 };
        if let Some([w, h]) = cx.layout_size(&key) { s.measured.borrow_mut().insert(shape.id, [w / k, h / k]); }
    }
    let z = math_zoom(s.sharp());
    let body = match &shape.kind {
        // An end may be tied to a shape that moved, so where it runs is part of its version.
        Kind::Line { arrow, label, .. } => {
            let way = s.way(shape);
            let r = Rect::of(&way).grow(ink_pad(shape));
            let by = |p: P| [p[0] - r.x, p[1] - r.y];
            let e = el().key(key).absolute(r.x, r.y).size(r.w, r.h).shape(line(l, shape, *arrow, way.iter().map(|p| by(*p)).collect()));
            if label.trim().is_empty() { return e; }
            // On the line's middle, over a patch of whatever the line lies on.
            let mid = s.middle(shape).1;
            let at = by(mid);
            let under = blend(if s.sheet_rect().contains(mid) { l.sheet } else { l.board }, l.text, if l.dark() { 0.16 } else { 0.09 });
            let size = shape.style.size.font().min(18.0) * 0.8;
            return e.child(row().absolute(at[0] - 150.0, at[1] - 30.0).size(300.0, 60.0).center()
                .child(el().px(6.0).py(2.0).radius(l.r(4.0)).fill(under).child(words(l, label, size, l.on_fill(Fill::Tint, shape.style.ink), z, true, false))));
        }
        _ if editing && in_place(&shape.kind) => inline_editor(s, l, shape),
        Kind::Image { file, .. } => {
            let e = el().size(shape.w, shape.h).radius(l.r(4.0)).clip_rounded(l.r(4.0));
            match s.image(file) {
                Some(i) => e.pixels_fit(i.pixels(), SurfaceFit::Fit),
                None => e.fill(l.tint(Ink::Grey)).center().child(text("Image not found").font(SMALL).color(l.muted)),
            }
        }
        Kind::Pdf { .. } => pdf::draw(s, l, shape),
        Kind::Sound { .. } => { let e = crate::sound::draw(s, l, shape); if crate::kanban::live(s) { e } else { e.inert() } }
        Kind::Mark { rects, .. } => pdf::mark(l, shape, rects),
        Kind::Video { .. } | Kind::Web { .. } => { let e = media::draw(s, l, shape); if crate::kanban::live(s) { e } else { e.inert() } }
        Kind::Chart { .. } => graph::chart(s, shape, l),
        Kind::Kanban { .. } => {
            let b = crate::kanban::board(s, cx, l, (s.page().id, shape.id));
            if crate::kanban::live(s) { b } else { b.inert() }
        }
        _ => {
            let row = format!("m{}", shape.id);
            let pics = match &shape.kind { Kind::Card { front, back, .. } => l.pics.version(front) + l.pics.version(back), Kind::Text { src } | Kind::Note { src } => l.pics.version(src), _ => 0 };
            let version = (shape.rev, l.version, z.to_bits(), math::version(&row), pics);
            let body = memo(format!("b{}", shape.id), version, || math::collect(&row, || draw(l, shape, z)));
            let over = match &shape.kind { Kind::Plot { .. } => graph::overlay(s, shape, l), Kind::Sheet { .. } => Some(grid::overlay(s, shape, l)), _ => None };
            match over { Some(o) => el().size(shape.w, shape.h).child(body).child(o), None => body }
        }
    };
    let r = s.bounds(shape);
    // On the page, plain paper shows behind a graph or table instead of its dots or lines.
    let body = if matches!(shape.kind, Kind::Plot { .. } | Kind::Chart { .. } | Kind::Sheet { .. }) && !l.shapes.boxed && s.sheet_rect().contains(r.center()) { body.fill(l.sheet) } else { body };
    let r = if matches!(shape.kind, Kind::Draw { .. }) { r.grow(ink_pad(shape)) } else { r };
    let at = if fits(&shape.kind) { [shape.x, shape.y] } else { [r.x, r.y] };
    let wrap = el().key(key).absolute(at[0], at[1]).child(body);
    if matches!(shape.kind, Kind::Math { .. }) {
        wrap.origin(0.0, 0.0).scale(1.0 / math_zoom(s.sharp()))
    } else {
        wrap
    }
}

/// Room round a stroke for its width and arrowhead. Rune skips a box that's out of view, so the
/// box has to cover all the ink.
fn ink_pad(s: &Shape) -> f32 { s.style.size.stroke() * 5.0 + 6.0 }

/// Zoomed out so far that words are a few pixels tall.
pub fn far(z: f32) -> bool { z < 0.25 }

/// Shapes on a page before it counts as crowded.
const CROWD: usize = 400;

impl App {
    /// Whether shapes show as outlines. A crowded page does it sooner: hundreds of them fit on
    /// the screen by then, each with words of seven points or less.
    pub fn far(&self, z: f32) -> bool { far(z) || z < 0.4 && self.page().shapes.len() > CROWD }

    /// What a view is built for: the same detail needs no new one.
    pub fn detail(&self, z: f32) -> f32 { if self.far(z) { 0.5 } else { zoom_step(z) } }
}

/// What shows as no more than its outline from far away.
fn plain(s: &App, shape: &Shape) -> bool {
    match &shape.kind {
        Kind::Text { .. } | Kind::Note { .. } | Kind::Card { .. } => shape.style.size <= Size::M && s.measured.borrow().contains_key(&shape.id),
        Kind::Geo { label, .. } => label.is_empty() || shape.style.size <= Size::M,
        Kind::Draw { .. } | Kind::Line { .. } => true,
        _ => false,
    }
}

/// Every plain shape in one drawing, with bars for words. A board of thousands moves as quickly
/// this way as an empty one.
fn distant(s: &App, l: &Look) -> El {
    memo("distant", (s.page().id, s.page().rev, l.version, s.measured.borrow().len()), || {
        let shapes: Vec<_> = s.page().shapes.iter().filter(|x| plain(s, x)).map(|x| (x, s.bounds(x))).collect();
        let Some(all) = shapes.iter().map(|x| x.1.grow(ink_pad(x.0))).reduce(Rect::union) else { return el() };
        let by = |p: P| [p[0] - all.x, p[1] - all.y];
        let mut p = Path::new();
        for (x, r) in shapes {
            let c = l.ink(x.style.ink);
            let w = x.style.size.stroke().max(4.0);
            let at = Rect { x: r.x - all.x, y: r.y - all.y, ..r };
            let bars = |mut p: Path, src: &str, r: Rect, c: Color| {
                let lh = x.style.size.font() * 1.4;
                for i in 0..((r.h / lh).round().max(1.0) as usize).min(src.len().div_ceil(8)) { p = p.rect([r.x, r.y + lh * (i as f32 + 0.3), r.w * if i % 3 == 2 { 0.7 } else { 0.95 }, lh * 0.35], c); }
                p
            };
            p = match &x.kind {
                Kind::Draw { pts, marker } => {
                    let pts: Vec<P> = crate::geom::simplify(pts, 3.0).iter().map(|q| by([q[0] + x.x, q[1] + x.y])).collect();
                    if *marker { p.stroke(pts, w * 4.0, c.alpha(0.35)) } else { p.stroke(pts, w, c) }
                }
                Kind::Line { .. } => p.stroke(s.way(x).into_iter().map(by).collect::<Vec<_>>(), w, c),
                Kind::Geo { geo, label } => {
                    let out = outline(*geo, at);
                    if let Some(f) = l.fill(x.style.fill, x.style.ink) { p = p.fill(out[..out.len() - 1].to_vec(), f); }
                    p = p.stroke(out, w, c);
                    if label.is_empty() { p } else { bars(p, label, Rect::new(at.x + at.w * 0.25, at.center()[1] - 12.0, at.w * 0.5, 24.0), l.on_fill(x.style.fill, x.style.ink).alpha(0.5)) }
                }
                Kind::Note { src } => bars(p.rect([at.x, at.y, at.w, at.h], l.tint(x.style.ink)), src, at.grow(-PAD), l.text.alpha(0.35)),
                Kind::Card { front, .. } => bars(p.rect([at.x, at.y, 4.0, at.h], l.accent), front, Rect { x: at.x + PAD, ..at }.grow(-4.0), l.text.alpha(0.35)),
                Kind::Text { src } => bars(p, src, at, c.alpha(0.45)),
                _ => p,
            };
        }
        el().key("distant").absolute(all.x, all.y).size(all.w, all.h).inert().shape(p)
    }).transition(Transition::none())
}

/// Math is a bitmap, so it's rendered at the next step up from the zoom and scaled down to fit.
fn zoom_step(z: f32) -> f32 {
    if z <= 1.5 { 1.0 } else if z <= 3.0 { 2.0 } else { 4.0 }
}
fn math_zoom(z: f32) -> f32 { zoom_step(z) }

/// The room round code in its block, and round words in a table's cells.
pub const CODE: [f32; 2] = [13.0, 11.0];
pub const TABLE: f32 = 10.0;
pub const TABLE_Y: f32 = 6.0;
pub fn plate(l: &Look) -> Color { blend(l.sheet, l.text, if l.dark() { 0.055 } else { 0.035 }) }

pub fn md(l: &Look, src: &str, size: f32, ink: Color, z: f32) -> Markdown {
    let at = crate::theme::Shapes { size, ..l.shapes };
    let style = MarkdownStyle::from_kit(&l.k).body_font(at.body()).text(ink).heading_color(ink)
        .heading_font(1, at.head(1)).heading_font(2, at.head(2)).heading_font(3, at.head(3))
        .code_block(plate(l), Color::TRANSPARENT).code_block_font(MONO).code_block_padding(CODE[0], CODE[1])
        .table_cell_padding(TABLE, TABLE_Y).math_scale(2.0 * z.min(1.5));
    let style = if l.shapes.boxed { style } else {
        style.table_outline(None).table_header_fill(Color::TRANSPARENT).table_header_rule(l.text.alpha(0.34)).table_rules(l.text.alpha(0.11)).table_flush_left(true)
            .diagram_surface(l.sheet, Color::TRANSPARENT, l.text.alpha(0.05))
    };
    let m = Markdown::new(crate::refs::drawn(src).into_owned());
    // Only for words with a picture in them: without one, Rune keeps what it worked out.
    let m = if src.contains("![") { let p = l.pics.clone(); m.images(move |f| p.inline(f)).missing_image(MissingImage::AltText) } else { m };
    m.style(style).tasks_read_only().on_link_tx(|s: &mut App, to: &str, tx: &mut Tx| s.follow(to, tx))
}

fn draw(l: &Look, s: &Shape, z: f32) -> El {
    let ink = l.ink(s.style.ink);
    let font = s.style.size.font();
    match &s.kind {
        Kind::Draw { pts, marker } => {
            let w = s.style.size.stroke();
            let r = Rect::of(pts).grow(ink_pad(s));
            let pts: Vec<P> = pts.iter().map(|p| [p[0] - r.x, p[1] - r.y]).collect();
            let e = el().size(r.w, r.h);
            if *marker {
                e.shape(Path::new().stroke(smooth(&pts), w * 5.0, ink)).opacity(0.35)
            } else if let [p] = pts.as_slice() {
                e.shape(Path::new().line(*p, *p, w, LineCap::Round, ink))
            } else {
                e.shape(stroked(Path::new(), smooth(&pts), w, s.style.dashed, ink))
            }
        }
        Kind::Geo { geo, label } => {
            let r = Rect::new(0.0, 0.0, s.w, s.h);
            // A tinted shape is a surface, so its edge is light.
            let tinted = s.style.fill == Fill::Tint;
            let (w, solid) = (s.style.size.stroke() * if tinted { 0.7 } else { 1.0 }, !s.style.dashed);
            let ink = l.rim(s.style.fill, s.style.ink);
            let mut p = Path::new();
            let out = if *geo == Geo::Rect { rounded(r, l.r(8.0).min(s.w / 2.0).min(s.h / 2.0)) } else if matches!(geo, Geo::Diamond | Geo::Hexagon | Geo::Triangle) { cornered(&outline(*geo, r), l.r(5.0)) } else { outline(*geo, r) };
            if let Some(f) = l.fill(s.style.fill, s.style.ink) { p = p.fill(out[..out.len() - 1].to_vec(), f); }
            let on = l.on_fill(s.style.fill, s.style.ink);
            let body = el().size(s.w, s.h).center().padding(8.0);
            // A line made of short pieces shows its joints, so what's round is drawn whole.
            let body = match geo {
                Geo::Rect | Geo::Pill if solid => {
                    let b = body.radius(if *geo == Geo::Pill { s.w.min(s.h) / 2.0 } else { l.r(8.0) }).border(w, ink);
                    match l.fill(s.style.fill, s.style.ink) { Some(f) => b.fill(f), None => b }
                }
                Geo::Ellipse if solid => {
                    let ring = |r: Rect| format!("M{} {}A{a} {b} 0 1 1 {} {}A{a} {b} 0 1 1 {} {}Z", r.x, r.center()[1], r.right(), r.center()[1], r.x, r.center()[1], a = r.w / 2.0, b = r.h / 2.0);
                    let (outer, inner) = (r.grow(w / 2.0), r.grow(-(w / 2.0).min(r.w.min(r.h) / 2.0)));
                    body.shape(p.fill_svg_with(&format!("{}{}", ring(outer), ring(inner)), rune::FillRule::EvenOdd, ink))
                }
                Geo::Cylinder => {
                    let (lid, n) = (lid(r), out.len() / 2);
                    // The near edge of the lid mirrors the far one.
                    let near: Vec<P> = out[..n].iter().map(|q| [q[0], 2.0 * lid - q[1]]).collect();
                    let top: Vec<P> = out[..n].iter().copied().chain(near.iter().rev().copied()).collect();
                    let p = if s.style.fill == Fill::None { p } else { p.fill(top, l.text.alpha(0.07)) };
                    body.shape(stroked(stroked(p, out, w, s.style.dashed, ink), near, w, s.style.dashed, ink))
                }
                _ => body.shape(stroked(p, out, w, s.style.dashed, ink)),
            };
            let down = match geo { Geo::Triangle => s.h * 0.3, Geo::Cylinder => lid(r) * 1.4, _ => 0.0 };
            if label.is_empty() { body } else { body.child(el().max_w_full().pt(down).child(words(l, label, font.min(26.0), on, z, true, false))) }
        }
        Kind::Text { src } => {
            let e = words(l, src, font, ink, z, false, s.w > 0.0);
            if s.w > 0.0 { e.w(s.w) } else { e }
        }
        Kind::Note { src } => col().w(s.w).min_h(s.h).padding(PAD).radius(l.r(6.0)).fill(l.tint(s.style.ink))
            .child(md(l, src, font * 0.84, l.text, z).build(&l.k)),
        Kind::Math { src } => {
            if src.trim().is_empty() { return text("LaTeX").font(TextStyle::new(font * z, 400.0).italic()).color(l.muted); }
            // One paragraph of display math, whatever blank lines are in the source.
            let tex: Vec<&str> = src.lines().map(str::trim).filter(|t| !t.is_empty()).collect();
            let raw = format!("$${}{}$$", tex_ink(ink), tex.join(" "));
            el().w_fit().child(steady_md(l, &format!("shape-{}", s.id), &raw, font * 1.15 * z, ink, false).w_fit())
        }
        Kind::Plot { .. } => graph::draw(l, s),
        Kind::Sheet { .. } => grid::draw(l, s),
        Kind::Cover { open } => cover(l, s, *open),
        Kind::Card { front, back, .. } => {
            let part = |t: &str, hint: &str, c: Color| if t.trim().is_empty() {
                text(hint).font(BODY).color(l.muted)
            } else {
                md(l, &inked(t, c), font * 0.84, c, z).build(&l.k)
            };
            // A line down the side marks one, as it does for a card written in the text.
            let c = if s.style.ink == Ink::Ink { l.accent } else { ink };
            let side = |e: El| row().w_full().px(PAD).py(7.0).child(e);
            row().w(s.w).min_h(s.h).child(el().w(2.0).h_full().radius(1.0).fill(c))
                .child(col().grow(1.0).min_w(0.0).justify_center().child(side(part(front, "Front", l.text))).child(side(part(back, "Back", l.muted))))
        }
        Kind::Hide { hint, open, .. } => hide::draw(l, s, hint, *open),
        Kind::Line { .. } | Kind::Mark { .. } | Kind::Pdf { .. } | Kind::Sound { .. } | Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. } | Kind::Chart { .. } | Kind::Kanban { .. } => el(),
    }
}

/// A strip of tape: solid until it's clicked, then only its outline.
fn cover(l: &Look, s: &Shape, open: bool) -> El {
    let r = Rect::new(0.0, 0.0, s.w, s.h);
    let c = if s.style.ink == Ink::Ink { l.accent } else { l.ink(s.style.ink) };
    if open { return el().size(s.w, s.h).shape(stroked(Path::new(), outline(Geo::Rect, r), 1.0, true, c.alpha(0.5))); }
    let mut p = Path::new();
    let mut x = -s.h;
    while x < s.w {
        // Hatching, cut off at the strip's ends.
        let (a, b) = (x.max(0.0), (x + s.h).min(s.w));
        p = p.line([a, s.h - (a - x)], [b, s.h - (b - x)], 1.0, LineCap::Butt, c.alpha(0.22));
        x += 10.0;
    }
    let e = el().size(s.w, s.h).radius(l.r(4.0)).fill(l.sheet.mix(c, 0.10)).clip_rounded(l.r(4.0)).shape(p);
    if s.w < 110.0 || s.h < 18.0 { return e; }
    e.child(row().size(s.w, s.h).center().child(text("Click to reveal").font(SMALL).color(c)))
}

/// True if `e` (or a child) contains a rendered RaTeX math bitmap rather than a code fallback.
fn has_math_bitmap(e: &El) -> bool {
    if e.key.as_deref() == Some("math") { return true; }
    e.children.iter().any(has_math_bitmap)
}

/// Renders Markdown/LaTeX without flashing a raw-LaTeX fallback while RaTeX rasterizes a new formula.
/// Still builds `src` inside the active `math::collect` scope so the background worker renders it
/// immediately, but displays the last rendered formula for `slot` until the new bitmap is ready.
pub fn steady_md(l: &Look, slot: &str, src: &str, size: f32, c: Color, hard_breaks: bool) -> El {
    thread_local! {
        static LAST_MATH: std::cell::RefCell<std::collections::HashMap<String, (u64, String)>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let out = md(l, src, size, c, 1.0).hard_breaks(hard_breaks).build(&l.k);
    if !src.contains("$$") { return out; }
    if has_math_bitmap(&out) {
        LAST_MATH.with_borrow_mut(|map| {
            if map.len() > 512 && !map.contains_key(slot) { map.clear(); }
            map.insert(slot.to_owned(), (l.version, src.to_owned()));
        });
        return out;
    }
    let prev = LAST_MATH.with_borrow(|map| map.get(slot).filter(|(v, s)| *v == l.version && s != src).map(|(_, s)| s.clone()));
    match prev {
        Some(old) => md(l, &old, size, c, 1.0).hard_breaks(hard_breaks).build(&l.k),
        None => out,
    }
}

/// Rune hands linear channels to its math raster as if they were sRGB, which darkens every colour.
/// One named in the source comes through as written.
fn tex_ink(c: Color) -> String { format!("\\color{{{}}} ", &c.hex()[..7]) }

/// `src` with each `$` or `$$` formula in it set in `c`.
pub fn inked(src: &str, c: Color) -> String {
    let (mut out, mut open, mut rest) = (String::with_capacity(src.len() + 32), false, src);
    while let Some(i) = rest.find('$') {
        let escaped = rest[..i].ends_with('\\');
        let n = if rest[i..].starts_with("$$") { 2 } else { 1 };
        out.push_str(&rest[..i + n]);
        rest = &rest[i + n..];
        if escaped { continue; }
        open = !open;
        if open && rest.contains('$') { out.push_str(&tex_ink(c)); }
    }
    out + rest
}

/// Text on its own, or through Markdown when it has math in it.
pub fn words(l: &Look, src: &str, size: f32, c: Color, z: f32, center: bool, wrap: bool) -> El {
    if src.contains('$') { return md(l, &inked(src, c), size, c, z).build(&l.k).w_fit(); }
    let t = text(src.to_owned()).font(TextStyle::new(size, 450.0).lh((size * 1.35).round())).color(c);
    let t = if center { t.align(Align::Center).wrap().max_w_full() } else { t };
    if wrap { t.wrap_anywhere() } else { t }
}

fn stroked(p: Path, pts: Vec<P>, w: f32, dashed: bool, c: Color) -> Path {
    if !dashed { return p.stroke(pts, w, c); }
    let style = rune::shape::StrokeStyle::new().with_cap(LineCap::Round).with_dash_array([w * 3.0, w * 2.8]);
    p.stroke_styled(pts, false, w, style, c)
}

/// A closed outline of straight sides with its corners rounded.
fn cornered(out: &[P], by: f32) -> Vec<P> {
    // Started from the middle of a side, every corner is inside the path.
    let mid = [(out[0][0] + out[1][0]) / 2.0, (out[0][1] + out[1][1]) / 2.0];
    let round: Vec<P> = std::iter::once(mid).chain(out[1..].iter().copied()).chain([mid]).collect();
    crate::geom::soften(&round, by)
}

fn line(l: &Look, s: &Shape, arrow: bool, mut pts: Vec<P>) -> Path {
    let (c, w) = (l.ink(s.style.ink), s.style.size.stroke());
    let c = if s.style.ink == Ink::Grey { blend(l.sheet, l.text, 0.62) } else { c };
    if !arrow { return stroked(Path::new(), pts, w, s.style.dashed, c); }
    let tip = pts[pts.len() - 1];
    let len = (5.0 + w * 2.6).min(length(&pts) * 0.6);
    let base = along(&pts, -len);
    let d = dist(tip, base).max(0.01);
    let (x, y) = ((tip[0] - base[0]) / d, (tip[1] - base[1]) / d);
    let half = len * 0.42;
    // The line ends inside the head, which has a point of its own.
    while pts.len() > 1 && dist(pts[pts.len() - 1], tip) < len * 0.7 { pts.pop(); }
    pts.push([tip[0] - x * len * 0.7, tip[1] - y * len * 0.7]);
    stroked(Path::new(), pts, w, s.style.dashed, c)
        .fill(vec![tip, [base[0] - y * half, base[1] + x * half], [base[0] + y * half, base[1] - x * half]], c)
}

/// The field typed into on the board itself, in the shape's own type.
fn inline_editor(s: &App, l: &Look, shape: &Shape) -> El {
    let Some(e) = &s.editing else { return el() };
    let font = shape.style.size.font();
    let c = l.ink(shape.style.ink);
    let field = |size: f32, lh: f32, c: Color| field(&e.main, TextStyle::new(size, 450.0).lh((size * lh).round()), c, l)
        .key("edit-inline").label("Shape text")
        .on_edit_opt(|s: &mut App| s.editing.as_mut().map(|e| &mut e.main))
        .on_input_change(|s: &mut App, tx: &mut Tx| { s.edited(); tx.instant(); });
    match &shape.kind {
        Kind::Geo { .. } => {
            let bare = Shape { kind: match &shape.kind { Kind::Geo { geo, .. } => Kind::Geo { geo: *geo, label: String::new() }, k => k.clone() }, ..shape.clone() };
            let on = l.on_fill(shape.style.fill, shape.style.ink);
            draw(l, &bare, 1.0).child(field(font.min(26.0), 1.35, on).w((shape.w - 16.0).max(24.0)).align(Align::Center).wrap())
        }
        Kind::Note { .. } => col().w(shape.w).min_h(shape.h).padding(PAD).radius(l.r(6.0)).fill(l.tint(shape.style.ink))
            .child(field(font * 0.84, 1.5, l.text).w_full().min_h(font * 1.3).wrap_anywhere()),
        _ => {
            let f = field(font, 1.35, c);
            if shape.w > 0.0 { f.w(shape.w).wrap_anywhere() } else { f.min_w(font * 6.0).w_fit() }
        }
    }
}

pub fn field(edit: &TextEdit, style: TextStyle, c: Color, l: &Look) -> El {
    text_input(edit, style).color(c).caret(l.accent, l.accent.alpha(0.28)).return_inserts_newline(true)
        .no_focus_ring().cursor(Cursor::Text)
}

pub fn code_field(edit: &TextEdit, l: &Look) -> El { field(edit, MONO, l.text, l) }

pub fn draws(t: Tool) -> bool { matches!(t, Tool::Draw | Tool::Marker | Tool::Geo | Tool::Arrow | Tool::Line | Tool::Text | Tool::Note | Tool::Math | Tool::Plot | Tool::Card) }
