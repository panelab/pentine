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
    for shape in &s.page().shapes {
        let editing = s.editing.as_ref().is_some_and(|e| e.id == shape.id);
        if far && !editing && plain(s, shape) { continue; }
        let known = !fits(&shape.kind) || s.measured.borrow().contains_key(&shape.id);
        if known && !editing && size[0] > 0.0 && !s.bounds(shape).meets(seen) { continue; }
        let mut e = placed(s, cx, l, shape, editing);
        if erased(shape.id) { e = e.opacity(0.25); }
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
