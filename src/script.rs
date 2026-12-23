//! Turning picked handwriting into text or LaTeX on the page.

use std::collections::HashSet;
use std::rc::Rc;

use crate::app::App;
use crate::geom::Rect;
use crate::model::*;
use crate::web::News;

/// Handwriting that's been read, to put in the place of its strokes.
#[derive(Debug)]
pub struct Read { page: Id, ids: Vec<Id>, tex: bool, said: String, at: Rect, tall: f32 }

fn pen(s: &Shape) -> bool { matches!(s.kind, Kind::Draw { marker: false, .. }) }

impl App {
    pub fn has_ink(&self) -> bool { self.picked().iter().any(|s| pen(s)) }

    pub fn read_ink(&mut self, tex: bool) {
        let mut ink: Vec<Rc<Shape>> = self.picked().into_iter().filter(|s| pen(s)).collect();
        if ink.is_empty() { return self.tell_me("Pick the handwriting to read first"); }
        // Ids go up with time, and what a stroke belongs to is mostly what was drawn next to it.
        ink.sort_by_key(|s| s.id);
        let strokes: Vec<Vec<P>> = ink.iter().map(|s| match &s.kind { Kind::Draw { pts, .. } => pts.iter().map(|p| [s.x + p[0], s.y + p[1]]).collect(), _ => Vec::new() }).collect();
        let ids = ink.iter().map(|s| s.id).collect();
        // Words I've written before are likelier than ones I haven't.
        let mine: HashSet<String> = if tex { HashSet::new() } else { self.pages.iter().flat_map(|p| p.note.split(|c: char| !c.is_alphabetic()).chain(p.title.split(|c: char| !c.is_alphabetic()))).filter(|w| w.len() > 2).map(str::to_lowercase).collect() };
        let page = self.page().id;
        self.links.wire.aside(move |say| {
            let said = if tex { crate::hand::latex(&strokes) } else { crate::hand::words(&strokes, &mine) };
            let all: Vec<P> = strokes.iter().flatten().copied().collect();
            say(News::Read(Read { page, ids, tex, said, at: Rect::of(&all), tall: crate::hand::tall(&strokes) }));
        });
    }

    pub fn read_came(&mut self, r: Read) {
        let there: HashSet<Id> = self.page().shapes.iter().map(|s| s.id).collect();
        // The page was left, or the ink changed, before it was read.
        if r.page != self.page().id || !r.ids.iter().all(|i| there.contains(i)) { return; }
        if r.said.trim().is_empty() { return self.tell_me("Couldn't read that"); }
        let mut style = self.get(r.ids[0]).map_or(self.style, |s| s.style);
        // About as big as it was written.
        style.size = Size::ALL.into_iter().min_by(|a, b| (a.font() - r.tall * 1.35).abs().total_cmp(&(b.font() - r.tall * 1.35).abs())).unwrap_or_default();
        let kind = if r.tex { Kind::Math { src: r.said } } else { Kind::Text { src: r.said } };
        let s = Shape::new(kind, r.at.x, r.at.y, 0.0, 0.0, style);
        let (new, old): (Id, HashSet<Id>) = (s.id, r.ids.into_iter().collect());
        self.change(|a| {
            // What was being said as it was written stays with it.
            let sounds: Vec<Id> = a.page().shapes.iter().filter(|s| matches!(&s.kind, Kind::Sound { ink, .. } if ink.iter().any(|i| old.contains(&i.0)))).map(|s| s.id).collect();
            for id in sounds { a.modify(id, |s| if let Kind::Sound { ink, .. } = &mut s.kind { let t = ink.iter().filter(|i| old.contains(&i.0)).map(|i| i.1).fold(f32::MAX, f32::min); ink.retain(|i| !old.contains(&i.0)); ink.push((new, t)); }); }
            a.remove(&old);
            a.add(vec![Rc::new(s)]);
        });
        self.sel = vec![new];
        // Formulas come out as a first draft, so its source is opened to put right.
        if r.tex { self.edit(new); self.tell_me("Check it against what I wrote: it's a first draft. Undo brings the ink back"); } else { self.tell_me("Read. Double-click to fix a word, Ctrl Z brings the ink back"); }
    }
}
