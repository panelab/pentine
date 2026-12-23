//! Picture cards: boxes over the labels of a picture or a PDF page. In a review one of them is
//! asked, the others stay covered, and the answer is what's under it.

use std::rc::Rc;

use rune::{El, SurfaceFit, col, el, row, text};

use crate::app::{App, CardKey, CardRef, Tool};
use crate::geom::Rect;
use crate::model::*;
use crate::pdf;
use crate::theme::*;

/// What labels can be hidden on.
pub fn holds(k: &Kind) -> bool { matches!(k, Kind::Image { .. } | Kind::Pdf { .. }) }

fn rect(s: &Shape) -> Rect { Rect::new(s.x, s.y, s.w, s.h) }

impl App {
    pub fn start_hiding(&mut self) {
        let any = self.page().shapes.iter().any(|s| holds(&s.kind));
        self.set_tool(Tool::Hide);
        self.tell_me(if any { "Draw a box over each label to recall. Esc when done" } else { "Add a picture first, then draw a box over each label to recall" });
    }

    /// A box was drawn: it belongs to the picture under its middle, or goes.
    pub fn hidden(&mut self, id: Id) -> bool {
        let Some(r) = self.get(id).map(|s| rect(s)) else { return false };
        let on = self.page().shapes.iter().rev().find(|s| holds(&s.kind) && rect(s).contains(r.center())).map(|s| (s.id, rect(s)));
        let small = 6.0 / self.cam().z;
        let Some((on, p)) = on.filter(|_| r.w > small && r.h > small) else { return false };
        self.modify(id, |s| {
            let (x, y) = (s.x.max(p.x), s.y.max(p.y));
            [s.x, s.y, s.w, s.h] = [x, y, (s.x + s.w).min(p.right()) - x, (s.y + s.h).min(p.bottom()) - y];
            if let Kind::Hide { on: o, .. } = &mut s.kind { *o = on; }
        });
        true
    }

    /// Labels and highlights on a picture.
    pub fn labels(&self, on: Id) -> Vec<Rc<Shape>> { self.page().shapes.iter().filter(|s| s.on() == Some(on)).cloned().collect() }

    /// Moves what's on a picture that's been moved or resized. Ones that are picked too are
    /// moved by whatever moves the picture.
    pub fn relabel(&mut self, on: Id, was: [f32; 4]) {
        let Some(now) = self.get(on).map(|s| [s.x, s.y, s.w, s.h]) else { return };
        if now == was || was[2] <= 0.0 || was[3] <= 0.0 { return; }
        let k = [now[2] / was[2], now[3] / was[3]];
        for s in self.labels(on) {
            if self.sel.contains(&s.id) { continue; }
            self.modify(s.id, |s| {
                [s.x, s.y, s.w, s.h] = [now[0] + (s.x - was[0]) * k[0], now[1] + (s.y - was[1]) * k[1], s.w * k[0], s.h * k[1]];
                if let Kind::Mark { rects, .. } = &mut s.kind { for r in rects { *r = [r[0] * k[0], r[1] * k[1], r[2] * k[0], r[3] * k[1]]; } }
            });
        }
    }

    /// The page and shapes of a picture card: the picture and the label asked for.
    fn asked(&self, c: &CardRef) -> Option<(&Page, &Rc<Shape>, &Rc<Shape>)> {
        let CardKey::Shape(id) = &c.key else { return None };
        let page = self.pages.iter().find(|p| p.id == c.page)?;
        let ask = page.shapes.iter().find(|s| s.id == *id)?;
        let Kind::Hide { on, .. } = &ask.kind else { return None };
        Some((page, page.shapes.iter().find(|s| s.id == *on)?, ask))
    }
}

/// What part of the picture to show: all of a drawing, or a strip of a page of a PDF.
fn part(on: &Shape, ask: &Shape) -> Rect {
    let all = rect(on);
    if !matches!(on.kind, Kind::Pdf { .. }) || all.h <= all.w * 0.75 { return all; }
    let h = (all.w * 0.7).max(ask.h + 120.0).min(all.h);
    let y = (ask.y + ask.h / 2.0 - h / 2.0).clamp(all.y, all.bottom() - h);
    Rect { y, h, ..all }
}

/// The picture in a review, no bigger than `most`.
pub fn face(s: &App, l: &Look, c: &CardRef, shown: bool, most: [f32; 2]) -> Option<El> {
    let (page, on, ask) = s.asked(c)?;
    let v = part(on, ask);
    let k = (most[0] / v.w).min(most[1] / v.h);
    let size = [on.w * k, on.h * k];
    let base = match &on.kind {
        Kind::Pdf { file, n, .. } => pdf::picture(s, file, *n, size),
        Kind::Image { file, .. } => { let e = el().size(size[0], size[1]); match s.image(file) { Some(i) => e.pixels_fit(i.pixels(), SurfaceFit::Fit), None => e.fill(l.text.alpha(0.05)) } }
        _ => return None,
    };
    let mut e = el().key("study-picture").role("img").label("A picture with a hidden label").size(v.w * k, v.h * k).radius(l.r(8.0)).clip_rounded(l.r(8.0))
        .child(base.absolute((on.x - v.x) * k, (on.y - v.y) * k));
    for x in page.shapes.iter().filter(|x| matches!(x.kind, Kind::Hide { on: o, .. } if o == on.id)) {
        let mine = x.id == ask.id;
        let b = el().absolute((x.x - v.x) * k, (x.y - v.y) * k).size(x.w * k, x.h * k).radius(l.r(4.0));
        e = e.child(match (mine, shown) {
            (true, true) => b.border(2.0, l.accent),
            (true, false) => b.key("study-asked").fill(l.accent).center().child(text("?").font(HEADING).color(l.on_accent)),
            _ => b.fill(blend(l.sheet, l.text, 0.42)),
        });
    }
    Some(e)
}

/// A label's box on the board. A click shows what's under it, and another hides it again.
pub fn draw(l: &Look, s: &Shape, hint: &str, open: bool) -> El {
    let e = el().size(s.w, s.h).radius(l.r(4.0));
    if open { return e.border(1.5, l.accent.alpha(0.8)); }
    let e = e.fill(l.accent).center().clip_rounded(l.r(4.0));
    let t = if hint.trim().is_empty() { "?" } else { hint };
    if s.h < 14.0 { return e; }
    e.child(text(t.to_owned()).font(SMALL).color(l.on_accent).truncate())
}

/// Bars over a picture while labels are being drawn on it, so it's plain what the tool is doing.
pub fn tip(s: &App, l: &Look) -> Option<El> {
    if s.tool != Tool::Hide { return None; }
    let n: usize = s.page().shapes.iter().filter(|s| matches!(s.kind, Kind::Hide { .. })).count();
    Some(l.float(row().key("hiding").role("status").h(40.0).pl(14.0).pr(6.0).gap(12.0).items_center().radius(l.r(10.0))).on_background_press(|_: &mut App| {})
        .child(col().child(text(match n { 0 => "Draw a box over each label to recall".to_owned(), 1 => "1 label to recall on this page".to_owned(), n => format!("{n} labels to recall on this page") }).font(UI).color(l.text)))
        .child(el().key("hiding-done").role("button").label("Done").h(28.0).px(12.0).center().radius(l.r(7.0)).fill(l.accent).keyboard_focus_only().child(text("Done").font(UI).color(l.on_accent)).on_press(|s: &mut App| s.set_tool(Tool::Select))))
}
