//! What lists need to know about each page: its name, its icon, its cards, its boards and what it
//! links to. Worked out once for each version of a page, so years of notes cost a page being typed
//! in no more than one does.

use std::collections::HashMap;
use std::rc::Rc;

use rune::Icon;

use crate::app::{App, CardKey, CardRef};
use crate::model::*;
use crate::srs::Sched;

pub struct Glance {
    rev: u64,
    pub name: String,
    pub face: &'static Icon,
    pub cards: Vec<(CardRef, Sched)>,
    /// Whether it has kanban boards, and how many tasks on them are still to do.
    pub boards: bool,
    pub todo: usize,
    /// The pages it links to, by name in small letters.
    pub links: Vec<String>,
}

pub type Glances = HashMap<Id, Rc<Glance>>;

impl Glance {
    fn of(p: &Page) -> Glance {
        let (mut cards, mut boards, mut todo) = (Vec::new(), false, 0);
        for s in &p.shapes {
            match &s.kind {
                Kind::Card { front, sched, .. } if !front.trim().is_empty() => cards.push((CardRef { page: p.id, key: CardKey::Shape(s.id) }, *sched)),
                Kind::Hide { sched, .. } => cards.push((CardRef { page: p.id, key: CardKey::Shape(s.id) }, *sched)),
                Kind::Kanban { lanes, .. } => { boards = true; todo += lanes.iter().filter(|l| !l.done).map(|l| l.tasks.len()).sum::<usize>(); }
                _ => {}
            }
        }
        cards.extend(note_cards(&p.note).into_iter().map(|(f, _)| { let k = p.reviews.get(&f).copied().unwrap_or_default(); (CardRef { page: p.id, key: CardKey::Note(f) }, k) }));
        Glance { rev: p.rev, name: crate::side::called(p), face: crate::side::face(p), cards, boards, todo, links: crate::refs::links(p) }
    }
    /// Cards due that have been seen before, and those that never have.
    pub fn ready(&self, now: i64) -> [usize; 2] { self.cards.iter().filter(|c| c.1.due <= now).fold([0, 0], |[a, b], c| if c.1.due == 0 { [a, b + 1] } else { [a + 1, b] }) }
    pub fn due(&self, now: i64) -> usize { self.cards.iter().filter(|c| c.1.due <= now).count() }
}

impl App {
    pub fn glance(&self, p: &Page) -> Rc<Glance> {
        let mut all = self.glances.borrow_mut();
        if let Some(g) = all.get(&p.id) && g.rev == p.rev { return g.clone(); }
        if all.len() > self.pages.len() * 2 + 16 { all.retain(|id, _| self.pages.iter().any(|p| p.id == *id)); }
        let g = Rc::new(Glance::of(p));
        all.insert(p.id, g.clone());
        g
    }
}
