//! Tasks in lanes: a board that lies on the page like a graph does, and a view of every board's
//! tasks at once as lanes, a list or a calendar.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use jiff::ToSpan;
use jiff::civil::Date;
use rune::{Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, ScrollSpec, TextEdit, Tx, col, el, memo, row, text, text_input};
use rune_kit::{SegmentedControl, math};

use crate::app::{App, Snapshot, Tool};
use crate::board::{field, md};
use crate::model::*;
use crate::side::title_of;
use crate::theme::*;
use crate::ui::{Edges, tool_button};

pub const LANE: f32 = 236.0;
const GAP: f32 = 12.0;
/// The board's name, then each lane's.
const HEAD: f32 = 34.0;
const NAME: f32 = 34.0;
const SPACE: f32 = 6.0;
const ADD: f32 = 34.0;

/// A board by its page and shape.
pub type At = (Id, Id);

pub fn today() -> Date { jiff::ZonedDateTime::now().date() }

pub fn fresh(name: impl Into<String>) -> Kind {
    let lane = |n: &str, ink, done| Lane { name: n.into(), ink, done, tasks: Vec::new() };
    Kind::Kanban { name: name.into(), lanes: vec![lane("To do", Ink::Grey, false), lane("Doing", Ink::Blue, false), lane("Done", Ink::Green, true)] }
}

pub fn size(lanes: &[Lane]) -> [f32; 2] { [lanes.len() as f32 * (LANE + GAP) + ADD, 220.0] }

pub fn say(d: Date, now: Date) -> String {
    match (d - now).get_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => d.strftime("%A").to_string(),
        _ if d.year() == now.year() => d.strftime("%-d %b").to_string(),
        _ => d.strftime("%-d %b %Y").to_string(),
    }
}

/// A task held by the pointer: where it came from, how far it's moved, and where it would go.
pub struct Lift { at: At, id: Id, from: (usize, usize), by: P, to: (usize, usize) }

#[derive(Clone, Copy, PartialEq)]
enum Named { Task(Id), Lane(usize) }

pub struct Typing { at: At, of: Named, edit: TextEdit }

/// A task open in its panel.
pub struct Opened { at: At, id: Id, pub name: TextEdit, pub note: TextEdit, before: Option<Snapshot> }

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode { #[default] Lanes, List, Month }

pub struct Tasks { pub mode: Mode, pub board: Option<At>, pub month: Date }

#[derive(Default)]
pub struct Desk {
    pub lift: Option<Lift>,
    pub typing: Option<Typing>,
    pub opened: Option<Opened>,
    /// How tall each task was last drawn.
    tall: RefCell<HashMap<Id, f32>>,
}

/// A task with where it is.
pub struct Found<'a> { pub at: At, pub page: &'a Page, pub lane: &'a Lane, pub task: &'a Task }

impl App {
    pub fn lanes(&self, at: At) -> Option<(&Page, &Shape, &str, &[Lane])> {
        let p = self.pages.iter().find(|p| p.id == at.0)?;
        let s = if p.id == self.page().id { self.get(at.1)? } else { p.shapes.iter().find(|s| s.id == at.1)? };
        if let Kind::Kanban { name, lanes } = &s.kind { Some((p, s, name, lanes)) } else { None }
    }

    pub fn boards(&self) -> Vec<(At, &Page, &str, &[Lane])> {
        self.pages.iter().filter(|p| self.glance(p).boards).flat_map(|p| p.shapes.iter().filter_map(move |s| if let Kind::Kanban { name, lanes } = &s.kind { Some(((p.id, s.id), p, name.as_str(), lanes.as_slice())) } else { None })).collect()
    }

    pub fn tasks_found(&self) -> Vec<Found<'_>> {
        self.boards().into_iter().flat_map(|(at, page, _, lanes)| lanes.iter().flat_map(move |lane| lane.tasks.iter().map(move |task| Found { at, page, lane, task }))).collect()
    }

    /// Changes a board's lanes, on the open page or another.
    fn relane(&mut self, at: At, f: impl FnOnce(&mut Vec<Lane>)) {
        let change = |s: &mut Shape| if let Kind::Kanban { lanes, .. } = &mut s.kind { f(lanes); s.w = size(lanes)[0]; };
        if at.0 == self.page().id { self.modify(at.1, change); return; }
        let Some(p) = self.pages.iter_mut().find(|p| p.id == at.0) else { return };
        if let Some(s) = p.shapes.iter_mut().find(|s| s.id == at.1) {
            let s = Rc::make_mut(s);
            change(s);
            s.rev = next_rev();
        }
        (p.edited, p.rev) = (now_ms(), next_rev());
        self.dirty.insert(at.0);
    }

    /// The same as a step to undo, when it's the open page's.
    fn restep(&mut self, at: At, f: impl FnOnce(&mut Vec<Lane>)) {
        if at.0 == self.page().id { self.change(|a| a.relane(at, f)); } else { self.relane(at, f); }
    }

    fn retask(&mut self, at: At, id: Id, f: impl FnOnce(&mut Task)) {
        self.relane(at, |lanes| if let Some(t) = lanes.iter_mut().flat_map(|l| &mut l.tasks).find(|t| t.id == id) { f(t); });
    }

    pub fn add_task(&mut self, at: At, lane: usize, tx: &mut Tx) {
        self.finish_edit();
        let t = Task::new("");
        let id = t.id;
        self.restep(at, |l| if let Some(l) = l.get_mut(lane) { l.tasks.push(t); });
        self.desk.typing = Some(Typing { at, of: Named::Task(id), edit: TextEdit::default() });
        tx.focus("task-name", false);
    }

    fn name_lane(&mut self, at: At, i: usize, tx: &mut Tx) {
        self.finish_edit();
        let Some(name) = self.lanes(at).and_then(|b| b.3.get(i)).map(|l| l.name.clone()) else { return };
        let mut edit = TextEdit::new(name);
        edit.set_selection(0, edit.text.len());
        self.desk.typing = Some(Typing { at, of: Named::Lane(i), edit });
        tx.focus("task-name", false);
    }

    /// Keeps the name being typed. A task left without one goes.
    pub fn finish_task(&mut self) {
        self.shut_task();
        let Some(t) = self.desk.typing.take() else { return };
        let name = t.edit.text.trim().to_owned();
        match t.of {
            Named::Task(id) if name.is_empty() => self.relane(t.at, |l| for l in l { l.tasks.retain(|t| t.id != id); }),
            Named::Task(id) => self.retask(t.at, id, |t| t.text = name),
            Named::Lane(_) if name.is_empty() => {}
            Named::Lane(i) => self.restep(t.at, |l| if let Some(l) = l.get_mut(i) { l.name = name; }),
        }
    }

    pub fn open_task(&mut self, at: At, id: Id) {
        self.finish_edit();
        let Some(t) = self.lanes(at).and_then(|b| b.3.iter().flat_map(|l| &l.tasks).find(|t| t.id == id)).cloned() else { return };
        let before = (at.0 == self.page().id).then(|| self.snapshot());
        self.desk.opened = Some(Opened { at, id, name: TextEdit::new(t.text), note: TextEdit::new(t.note), before });
    }

    pub fn shut_task(&mut self) {
        let Some(o) = self.desk.opened.take() else { return };
        if let Some(b) = o.before.filter(|_| o.at.0 == self.page().id) { self.commit(b); }
    }

    fn typed_task(&mut self) {
        let Some(o) = &self.desk.opened else { return };
        let (at, id, name, note) = (o.at, o.id, o.name.text.clone(), o.note.text.clone());
        self.retask(at, id, |t| (t.text, t.note) = (name, note));
    }

    /// Puts a task at a place in a lane, counted without the task itself.
    pub fn move_task(&mut self, at: At, id: Id, (lane, i): (usize, usize)) {
        self.restep(at, |lanes| {
            let Some(from) = lanes.iter().position(|l| l.tasks.iter().any(|t| t.id == id)) else { return };
            let Some(k) = lanes[from].tasks.iter().position(|t| t.id == id) else { return };
            let t = lanes[from].tasks.remove(k);
            let to = &mut lanes[lane.min(from.max(lane))].tasks;
            to.insert(i.min(to.len()), t);
        });
    }

    fn drag_task(&mut self, at: At, from: (usize, usize), id: Id, d: &mut Drag, tx: &mut Tx) {
        // On a page the pointer moves in the window's points and the board in the page's.
        let z = if self.tasks.is_some() { 1.0 } else { self.cam().z };
        let (dx, dy) = (d.dx / z, d.dy / z);
        match d.phase {
            Phase::Down => { tx.blur(); self.finish_edit(); self.desk.lift = None; }
            Phase::Move => {
                if self.desk.lift.is_none() && d.dx.hypot(d.dy) < 4.0 { return; }
                let by = [dx, dy];
                let Some((.., lanes)) = self.lanes(at) else { return };
                let tall = self.desk.tall.borrow();
                let h = |t: &Task| tall.get(&t.id).copied().unwrap_or(40.0) + SPACE;
                // Measured from the top of the first task in the first lane.
                let y = lanes[from.0].tasks[..from.1].iter().map(h).sum::<f32>() + d.start_y + dy;
                let x = from.0 as f32 * (LANE + GAP) + d.start_x + dx;
                let lane = ((x / (LANE + GAP)).max(0.0) as usize).min(lanes.len() - 1);
                let (mut i, mut top) = (0, 0.0);
                for t in lanes[lane].tasks.iter().filter(|t| t.id != id) {
                    if y < top + h(t) / 2.0 { break; }
                    top += h(t);
                    i += 1;
                }
                drop(tall);
                self.desk.lift = Some(Lift { at, id, from, by, to: (lane, i) });
            }
            Phase::Up => match self.desk.lift.take() {
                Some(l) => if !d.cancelled() && l.to != l.from { self.move_task(at, id, l.to); },
                None => if !d.cancelled() { self.open_task(at, id); },
            },
        }
        tx.instant();
    }

    /// Opens the view of every task.
    pub fn show_tasks(&mut self, board: Option<At>) {
        self.finish_edit();
        self.study = None;
        self.settings = None;
        let was = self.tasks.take();
        let mode = if board.is_some() { Mode::Lanes } else { was.as_ref().map(|t| t.mode).unwrap_or_default() };
        self.tasks = Some(Tasks { mode, board: board.or(was.and_then(|t| t.board)), month: today().first_of_month() });
    }

    /// A page with a board on it, for when there's none yet.
    pub fn new_board(&mut self) {
        let (p, at) = task_page();
        self.add_page(p);
        self.show_tasks(Some(at));
    }
}
