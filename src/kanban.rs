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

/// A page with nothing on it but a board.
pub fn task_page() -> (Page, At) {
    let mut p = Page::new("Tasks");
    let kind = fresh("Tasks");
    let [w, h] = if let Kind::Kanban { lanes, .. } = &kind { size(lanes) } else { [0.0; 2] };
    p.column = Some(Column { w: w + 128.0, ..Column::default() });
    let s = Shape::new(kind, 64.0, 100.0, w, h, Style::default());
    let at = (p.id, s.id);
    p.note = format!("[[{}]]", s.id);
    p.shapes.push(Rc::new(s));
    (p, at)
}

/// A board's lanes with everything in them. The same on a page and on its own.
pub fn board(s: &App, cx: &mut Cx<App>, l: &Look, at: At) -> El {
    let Some((_, shape, name, lanes)) = s.lanes(at) else { return el() };
    let mut tall = s.desk.tall.borrow_mut();
    for t in lanes.iter().flat_map(|l| &l.tasks) { if let Some([_, h]) = cx.layout_size(&format!("task-{}", t.id)) { tall.insert(t.id, h); } }
    drop(tall);
    let now = today();
    let busy = s.desk.lift.as_ref().is_some_and(|x| x.at == at) || s.desk.typing.as_ref().is_some_and(|t| t.at == at);
    let key = format!("kanban-{}", at.1);
    // The same key either way, or the pointer would lose what it's holding.
    if busy { return built(s, l, at, name, lanes, now).key(key); }
    memo(key.clone(), (shape.rev, l.version, now, math::version(&key)), || math::collect(&key, || built(s, l, at, name, lanes, now)))
}

fn built(s: &App, l: &Look, at: At, name: &str, lanes: &[Lane], now: Date) -> El {
    let lift = s.desk.lift.as_ref().filter(|x| x.at == at);
    let typing = s.desk.typing.as_ref().filter(|t| t.at == at);
    let n: usize = lanes.iter().filter(|l| !l.done).map(|l| l.tasks.len()).sum();
    let head = row().w_full().h(HEAD).gap(8.0).items_center().hover_group()
        .child(text(if name.trim().is_empty() { "Board".into() } else { name.to_owned() }).font(HEADING).color(l.text))
        .child(text(if n == 0 { String::new() } else { format!("{n} open") }).font(SMALL).color(l.faint))
        .child(el().grow(1.0))
        .child(quiet("board-open", &OPEN, "Open on its own", l).group_opacity(0.0, 1.0).on_press(move |s: &mut App| s.show_tasks(Some(at))));
    let mut r = row().gap(GAP).items_start();
    for (i, lane) in lanes.iter().enumerate() {
        let c = l.ink(lane.ink);
        let title = match typing { Some(t) if t.of == Named::Lane(i) => naming(t, l), _ => text(lane.name.clone()).font(UI).color(l.text).truncate() };
        let mut v = col().key(format!("lane-{i}")).w(LANE).gap(SPACE).child(row().w_full().h(NAME - SPACE).px(4.0).gap(8.0).items_center().hover_group()
            .child(el().key(format!("lane-ink-{i}")).role("button").label("Change colour").size(18.0, 18.0).center().on_press(move |s: &mut App| s.restep(at, |l| if let Some(l) = l.get_mut(i) { l.ink = Ink::ALL[(l.ink as usize + 1) % 8]; }))
                .child(el().size(8.0, 8.0).radius(4.0).fill(c)))
            .child(row().key(format!("lane-name-{i}")).role("button").label(format!("Rename {}", lane.name)).min_w(0.0).cursor(Cursor::Text).on_press(move |s: &mut App, tx: &mut Tx| s.name_lane(at, i, tx)).child(title))
            .child(text(lane.tasks.len().to_string()).font(SMALL).color(l.faint)).child(el().grow(1.0))
            .child(quiet(format!("lane-cut-{i}"), &CLOSE, "Remove lane", l).group_opacity(0.0, if lane.tasks.is_empty() && lanes.len() > 1 { 1.0 } else { 0.0 })
                .on_press(move |s: &mut App| s.restep(at, |l| if l.len() > 1 && l.get(i).is_some_and(|l| l.tasks.is_empty()) { l.remove(i); })))
            .child(quiet(format!("lane-add-{i}"), &PLUS, "Add a task", l).on_press(move |s: &mut App, tx: &mut Tx| s.add_task(at, i, tx))));
        let gap = |id: Id| el().w_full().h(s.desk.tall.borrow().get(&id).copied().unwrap_or(40.0)).radius(l.r(8.0)).fill(l.accent.alpha(0.10)).border(1.0, l.accent.alpha(0.45));
        let mut k = 0;
        for (j, t) in lane.tasks.iter().enumerate() {
            let held = lift.filter(|x| x.id == t.id);
            if let Some(x) = lift && held.is_none() && x.to == (i, k) { v = v.child(gap(x.id)); }
            let mut e = task(l, t, lane, now, typing.filter(|x| x.of == Named::Task(t.id)));
            if let Some(x) = held {
                // It stays where it was in the tree, so the pointer keeps hold of it.
                let y: f32 = lane.tasks[..j].iter().map(|t| s.desk.tall.borrow().get(&t.id).copied().unwrap_or(40.0) + SPACE).sum();
                e = e.absolute(x.by[0], NAME + y + x.by[1]).w(LANE).raise().shadow(8.0, 24.0, Color::BLACK.alpha(0.35)).cursor(Cursor::Grabbing);
            } else { k += 1; }
            let id = t.id;
            v = v.child(e.on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| s.drag_task(at, (i, j), id, d, tx)));
        }
        if let Some(x) = lift && x.to == (i, k) { v = v.child(gap(x.id)); }
        if lane.tasks.is_empty() && lift.is_none_or(|x| x.to.0 != i) {
            v = v.child(row().key(format!("lane-empty-{i}")).role("button").label("Add a task").w_full().h(38.0).px(10.0).gap(8.0).items_center().radius(l.r(8.0)).border(1.0, l.edge).hover(l.text.alpha(0.04))
                .on_press(move |s: &mut App, tx: &mut Tx| s.add_task(at, i, tx)).child(glyph(&PLUS, 14.0, l.faint)).child(text("Add a task").font(UI).color(l.faint)));
        }
        r = r.child(v);
    }
    r = r.child(quiet("lane-new", &PLUS, "Add a lane", l).on_press(move |s: &mut App, tx: &mut Tx| {
        s.restep(at, |l| l.push(Lane { name: "New lane".into(), ..Lane::default() }));
        let n = s.lanes(at).map_or(0, |b| b.3.len());
        s.name_lane(at, n.saturating_sub(1), tx);
    }));
    col().w(size(lanes)[0]).pb(8.0).child(head).child(r)
}

fn quiet(key: impl Into<String>, i: &'static rune::Icon, name: &str, l: &Look) -> El {
    el().key(key.into()).role("button").label(name.to_owned()).help(name.to_owned()).size(24.0, 24.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).keyboard_focus_only().child(glyph(i, 14.0, l.muted))
}

fn naming(t: &Typing, l: &Look) -> El {
    text_input(&t.edit, UI).key("task-name").label("Name").w_full().min_w(120.0).color(l.text).caret(l.accent, l.accent.alpha(0.28)).no_focus_ring().placeholder("What needs doing?", l.faint)
        .on_edit_opt(|s: &mut App| s.desk.typing.as_mut().map(|t| &mut t.edit))
        .on_input_key(|s: &mut App, e: &KeyEvent, tx| {
            let Some(t) = &s.desk.typing else { return false };
            let (at, of, named) = (t.at, t.of, !t.edit.text.trim().is_empty());
            match e.key {
                Key::Enter if !e.mods.shift => {
                    s.finish_task();
                    tx.blur();
                    // One after another, until one's left empty.
                    if let Named::Task(id) = of && named && let Some(i) = s.lanes(at).and_then(|b| b.3.iter().position(|l| l.tasks.iter().any(|t| t.id == id))) { s.add_task(at, i, tx); }
                }
                Key::Escape => { s.finish_task(); tx.blur(); }
                _ => return false,
            }
            true
        })
}

fn chip(l: &Look, t: &Task, done: bool, now: Date) -> Option<El> {
    let d = t.due?;
    let c = if done { l.faint } else if d < now { l.ink(Ink::Red) } else if d == now { l.ink(Ink::Orange) } else { l.muted };
    Some(row().gap(4.0).items_center().child(glyph(&CALENDAR, 13.0, c)).child(text(say(d, now)).font(SMALL).color(c)))
}

fn task(l: &Look, t: &Task, lane: &Lane, now: Date, typing: Option<&Typing>) -> El {
    let ink = if lane.done { l.muted } else { l.text };
    let mut v = col().key(format!("task-{}", t.id)).role("button").label(t.text.clone()).w_full().px(11.0).py(9.0).gap(6.0).radius(l.r(8.0)).fill(l.panel).border(1.0, l.edge).hover(l.text.alpha(0.05)).cursor(Cursor::Pointer);
    v = v.child(match typing {
        Some(x) => naming(x, l),
        None if t.text.contains('$') => md(l, &t.text, 13.0, ink, 1.0).build(&l.k),
        None => text(t.text.clone()).font(UI).color(ink).wrap_anywhere(),
    });
    let mut foot = row().gap(10.0).items_center();
    let mut any = false;
    if t.ink != Ink::Ink { foot = foot.child(el().size(16.0, 4.0).radius(2.0).fill(l.ink(t.ink))); any = true; }
    if let Some(c) = chip(l, t, lane.done, now) { foot = foot.child(c); any = true; }
    if !t.note.trim().is_empty() { foot = foot.child(glyph(&TEXT, 13.0, l.faint)); any = true; }
    if any { v.child(foot) } else { v }
}

/// The panel of the task that's open, over everything.
pub fn panel(s: &App, l: &Look) -> Option<El> {
    let o = s.desk.opened.as_ref()?;
    let (page, _, board, lanes) = s.lanes(o.at)?;
    let (at, id) = (o.at, o.id);
    let (on, t) = lanes.iter().enumerate().find_map(|(i, l)| Some((i, l.tasks.iter().find(|t| t.id == id)?)))?;
    let now = today();
    let label = |t: &str| text(t.to_owned()).font(SMALL).color(l.muted).w(64.0);
    let pick = |key: String, name: String, on: bool, c: Option<Color>| {
        let mut r = row().key(key).role("radio").label(name.clone()).checked(on).h(26.0).px(9.0).gap(6.0).items_center().radius(l.r(7.0)).border(1.0, if on { l.text.alpha(0.28) } else { l.edge }).fill(if on { l.text.alpha(0.08) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06));
        if let Some(c) = c { r = r.child(el().size(7.0, 7.0).radius(3.5).fill(c)); }
        r.child(text(name).font(SMALL).color(if on { l.text } else { l.muted }))
    };
    let line = |t: &str, r: El| row().w_full().items_start().child(row().h(26.0).items_center().child(label(t))).child(r.grow(1.0).min_w(0.0));
    let mut state = row().flex_wrap().gap(5.0);
    for (i, lane) in lanes.iter().enumerate() {
        state = state.child(pick(format!("in-{i}"), lane.name.clone(), i == on, Some(l.ink(lane.ink))).on_press(move |s: &mut App| s.move_quietly(at, id, i)));
    }
    let mut when = row().flex_wrap().gap(5.0);
    let days = [("Today", now), ("Tomorrow", now.saturating_add(1.day())), ("Next week", now.saturating_add(1.week()))];
    for (name, d) in days { when = when.child(pick(format!("due-{name}"), name.into(), t.due == Some(d), None).on_press(move |s: &mut App| s.retask(at, id, |t| t.due = if t.due == Some(d) { None } else { Some(d) }))); }
    let step = |key: &str, i, name: &str, by: i64| quiet(key.to_owned(), i, name, l).on_press(move |s: &mut App| s.retask(at, id, |t| t.due = Some(t.due.unwrap_or(now).saturating_add(by.days()))));
    when = when.child(row().h(26.0).items_center().child(step("due-back", &BACK, "A day earlier", -1))
        .child(text(t.due.map_or("No date".into(), |d| d.strftime("%a %-d %b").to_string())).font(SMALL).color(l.text).w(76.0).align(rune::Align::Center)).child(step("due-on", &RIGHT, "A day later", 1)));
    let mut inks = row().h(26.0).items_center();
    for i in Ink::ALL {
        inks = inks.child(el().key(format!("task-ink-{}", i.name())).role("radio").label(i.name()).checked(t.ink == i).size(26.0, 26.0).center().radius(l.r(7.0)).fill(if t.ink == i { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06))
            .on_press(move |s: &mut App| s.retask(at, id, |t| t.ink = i))
            .child(if i == Ink::Ink { el().size(12.0, 12.0).radius(6.0).border(1.5, l.faint) } else { el().size(12.0, 12.0).radius(6.0).fill(l.ink(i)) }));
    }
    let text_box = |e: &TextEdit, key: &str, name: &str, hint: &str, font| field(e, font, l.text, l).key(key.to_owned()).label(name.to_owned()).w_full().wrap_anywhere().placeholder(hint.to_owned(), l.faint).on_input_change(|s: &mut App, tx: &mut Tx| { s.typed_task(); tx.instant(); });
    let where_ = format!("{} / {}", title_of(page), if board.trim().is_empty() { "Board" } else { board });
    let body = l.float(col().key("task-panel").role("dialog").label("Task").w(440.0).radius(l.r(14.0))).raise().modal(true, |s: &mut App| s.shut_task())
        .child(row().w_full().h(42.0).pl(16.0).pr(8.0).items_center().border_bottom(l.edge)
            .child(text(where_).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
            .child(quiet("task-page", &OPEN, "Show on its page", l).on_press(move |s: &mut App| { s.shut_task(); s.tasks = None; if s.page().id != at.0 { s.open_id(at.0); }
            if let Some(b) = s.get(at.1).cloned() { let r = s.bounds(&b); s.zoom_to(r, 1.0); } }))
            .child(quiet("task-cut", &TRASH, "Delete task", l).on_press(move |s: &mut App| { s.relane(at, |l| for l in l { l.tasks.retain(|t| t.id != id); }); s.shut_task(); }))
            .child(quiet("task-shut", &CLOSE, "Close  Esc", l).on_press(|s: &mut App| s.shut_task())))
        .child(col().w_full().padding(16.0).gap(12.0)
            .child(text_box(&o.name, "task-title", "Task", "What needs doing?", TITLE).on_edit_opt(|s: &mut App| s.desk.opened.as_mut().map(|o| &mut o.name)))
            .child(text_box(&o.note, "task-note", "Notes", "Notes, links, $math$", BODY).min_h(72.0).on_edit_opt(|s: &mut App| s.desk.opened.as_mut().map(|o| &mut o.note)))
            .child(el().w_full().h(1.0).fill(l.edge))
            .child(line("Status", state)).child(line("Due", when)).child(line("Colour", inks)));
    Some(el().key("task-veil").absolute(0.0, 0.0).w_full().h_full().raise().fill(Color::BLACK.alpha(if l.dark() { 0.45 } else { 0.2 })).child(col().w_full().h_full().items_center().pt(110.0).child(body)))
}

impl App {
    /// Moves an open task to the end of a lane as part of the panel's one step.
    fn move_quietly(&mut self, at: At, id: Id, to: usize) {
        self.relane(at, |lanes| {
            let Some((a, b)) = lanes.iter().enumerate().find_map(|(i, l)| Some((i, l.tasks.iter().position(|t| t.id == id)?))) else { return };
            if a == to || to >= lanes.len() { return; }
            let t = lanes[a].tasks.remove(b);
            lanes[to].tasks.push(t);
        });
    }
}

/// Every board's tasks, in place of the page.
pub fn view(s: &App, cx: &mut Cx<App>, l: &Look, insets: rune::ChromeInsets) -> El {
    let Some(v) = &s.tasks else { return el() };
    let boards = s.boards();
    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 12.0 };
    let mut bar = row().key("tasks-bar").w_full().h(BAR).pl(lead).pr(12.0 + insets.trailing).gap(8.0).items_center().fill(l.bar).border_bottom(l.edge).window_drag();
    if !s.prefs.sidebar { bar = bar.child(tool_button("show-sidebar", &SIDEBAR, "Show sidebar  Ctrl B", false, l).on_press(|s: &mut App| s.prefer(|p| p.sidebar = true))); }
    bar = bar.child(text("Tasks").font(UI).color(l.text)).child(el().grow(1.0))
        .child(SegmentedControl::new(&["Board", "List", "Calendar"], Some(v.mode as usize)).key("tasks-mode").label("Show as").fit()
            .on_pick(|s: &mut App, i, _| if let Some(t) = &mut s.tasks { t.mode = [Mode::Lanes, Mode::List, Mode::Month][i.min(2)]; }).build(&l.k))
        .child(tool_button("tasks-close", &CLOSE, "Back to the page  Esc", false, l).on_press(|s: &mut App| { s.finish_edit(); s.tasks = None; }));
    let all = col().w_full().h_full().fill(l.board).child(bar);
    if boards.is_empty() {
        return all.child(col().w_full().grow(1.0).center().gap(8.0).child(text("No boards yet").font(TITLE).color(l.text))
            .child(text("A board has lanes of tasks. It lies on a page, and everything due shows here.").font(BODY).color(l.muted))
            .child(rune_kit::Button::new("New board").variant(rune_kit::ButtonVariant::Contrast).on_press(|s: &mut App| s.new_board()).build(&l.k).key("board-new").mt(8.0)));
    }
    let body = match v.mode {
        Mode::Lanes => {
            let at = v.board.filter(|at| boards.iter().any(|b| b.0 == *at)).unwrap_or(boards[0].0);
            let mut tabs = row().key("boards").w_full().px(24.0).pt(16.0).gap(6.0).flex_wrap();
            if boards.len() > 1 { for (i, (b, p, name, _)) in boards.iter().enumerate() {
                let (b, on) = (*b, *b == at);
                let name = if name.trim().is_empty() || *name == title_of(p) { title_of(p).to_owned() } else { format!("{} / {name}", title_of(p)) };
                tabs = tabs.child(row().key(format!("board-{i}")).role("tab").label(name.clone()).h(28.0).px(11.0).items_center().radius(l.r(8.0)).fill(if on { l.text.alpha(0.08) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06))
                    .on_press(move |s: &mut App| { s.finish_edit(); if let Some(t) = &mut s.tasks { t.board = Some(b); } }).child(text(name).font(UI).color(if on { l.text } else { l.muted })));
            } }
            col().w_full().h_full().child(tabs).child(el().key("tasks-scroll").w_full().grow(1.0).min_h(0.0).scroll_xy().child(col().padding(24.0).child(board(s, cx, l, at))))
        }
        Mode::List => list(s, l),
        Mode::Month => month(s, l, v.month),
    };
    all.child(col().w_full().grow(1.0).min_h(0.0).child(body))
}

/// A task's words on one line, its math without the LaTeX.
fn bare(t: &str) -> String { t.replace(['$', '\\', '\n'], " ").split_whitespace().collect::<Vec<_>>().join(" ") }

fn list(s: &App, l: &Look) -> El {
    let now = today();
    let mut all = s.tasks_found();
    all.sort_by_key(|f| (f.task.due.is_none(), f.task.due));
    let mut out = col().w_full().max_w(760.0).px(24.0).py(20.0).gap(2.0);
    let week = now.saturating_add(7.days());
    let when = |f: &Found| if f.lane.done { 4 } else { match f.task.due { Some(d) if d < now => 0, Some(d) if d == now => 1, Some(d) if d <= week => 2, _ => 3 } };
    for (g, name) in ["Overdue", "Today", "This week", "Later", "Done"].into_iter().enumerate() {
        let these: Vec<_> = all.iter().filter(|f| when(f) == g).collect();
        if these.is_empty() { continue; }
        out = out.child(row().h(32.0).mt(if g == 0 { 0.0 } else { 12.0 }).gap(8.0).items_center().child(text(name).font(UI).color(if g == 0 { l.ink(Ink::Red) } else { l.text })).child(text(these.len().to_string()).font(SMALL).color(l.faint)));
        for f in these {
            let (at, id, done) = (f.at, f.task.id, f.lane.done);
            let c = l.ink(f.lane.ink);
            let mut r = row().key(format!("row-{id}")).role("button").label(f.task.text.clone()).w_full().min_h(36.0).px(8.0).gap(10.0).items_center().radius(l.r(8.0)).hover(l.text.alpha(0.05)).on_press(move |s: &mut App| s.open_task(at, id))
                .child(el().key(format!("tick-{id}")).role("checkbox").label("Done").checked(done).size(22.0, 22.0).center().on_press(move |s: &mut App| s.tick_task(at, id))
                    .child(if done { el().size(16.0, 16.0).radius(8.0).center().fill(c).child(glyph(&TICK, 12.0, l.sheet)) } else { el().size(16.0, 16.0).radius(8.0).border(1.5, c) }))
                .child(text(bare(&f.task.text)).font(UI).color(if done { l.muted } else { l.text }).grow(1.0).min_w(0.0).truncate())
                .child(text(title_of(f.page).to_owned()).font(SMALL).color(l.faint));
            if let Some(c) = chip(l, f.task, done, now) { r = r.child(c); }
            out = out.child(r);
        }
    }
    col().key("tasks-list").w_full().h_full().items_center().scroll(ScrollSpec { stick_bottom: false }).child(out)
}

impl App {
    /// Moves a task to the first lane that means done, or back to the first that doesn't.
    fn tick_task(&mut self, at: At, id: Id) {
        self.restep(at, |lanes| {
            let Some((a, b)) = lanes.iter().enumerate().find_map(|(i, l)| Some((i, l.tasks.iter().position(|t| t.id == id)?))) else { return };
            let was = lanes[a].done;
            let Some(to) = lanes.iter().position(|l| l.done != was) else { return };
            let t = lanes[a].tasks.remove(b);
            lanes[to].tasks.push(t);
        });
    }
}

fn month(s: &App, l: &Look, first: Date) -> El {
    let now = today();
    let start = first.saturating_sub(i64::from(first.weekday().to_monday_zero_offset()).days());
    let weeks = (i64::from((first.last_of_month() - start).get_days()) / 7 + 1) as usize;
    let mut by: HashMap<Date, Vec<Found>> = HashMap::new();
    for f in s.tasks_found() { if let Some(d) = f.task.due { by.entry(d).or_default().push(f); } }
    let turn = |key: &str, i, name: &str, by: i64| tool_button(key.to_owned(), i, name, false, l).size(28.0, 28.0).on_press(move |s: &mut App| if let Some(t) = &mut s.tasks { t.month = t.month.saturating_add(by.months()); });
    let top = row().w_full().h(56.0).gap(4.0).items_center().child(text(first.strftime("%B %Y").to_string()).font(TITLE).color(l.text).grow(1.0))
        .child(row().key("month-now").role("button").label("This month").h(28.0).px(10.0).items_center().radius(l.r(7.0)).hover(l.text.alpha(0.07)).on_press(|s: &mut App| if let Some(t) = &mut s.tasks { t.month = today().first_of_month(); }).child(text("Today").font(UI).color(l.text)))
        .child(turn("month-back", &BACK, "Month before", -1)).child(turn("month-on", &RIGHT, "Month after", 1));
    let mut names = row().w_full().h(26.0);
    for d in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] { names = names.child(text(d).font(SMALL).color(l.faint).grow(1.0).w(0.0).pl(8.0)); }
    let mut grid = col().w_full().grow(1.0).min_h(0.0).radius(l.r(10.0)).border(1.0, l.edge).clip_rounded(l.r(10.0)).fill(l.sheet);
    for w in 0..weeks {
        let mut r = row().w_full().grow(1.0).h(0.0);
        if w > 0 { r = r.border_top(l.edge); }
        for k in 0..7 {
            let d = start.saturating_add(((w * 7 + k) as i64).days());
            let inside = d.month() == first.month();
            let n = text(d.day().to_string()).font(SMALL).color(if d == now { l.on_accent } else if inside { l.text } else { l.faint });
            let mut c = col().key(format!("day-{d}")).grow(1.0).w(0.0).min_w(0.0).h_full().padding(5.0).gap(2.0).clip_soft(0.0)
                .child(row().h(20.0).min_w(20.0).px(4.0).center().self_start().radius(10.0).fill(if d == now { l.accent } else { Color::TRANSPARENT }).child(n));
            if k > 0 { c = c.border_left(l.edge); }
            let due = by.get(&d).map(Vec::as_slice).unwrap_or_default();
            for f in due.iter().take(4) {
                let (at, id) = (f.at, f.task.id);
                let ink = l.ink(if f.task.ink == Ink::Ink { f.lane.ink } else { f.task.ink });
                c = c.child(row().key(format!("due-{id}")).role("button").label(f.task.text.clone()).w_full().h(21.0).px(6.0).gap(6.0).items_center().radius(l.r(5.0)).fill(ink.alpha(if f.lane.done { 0.05 } else { 0.13 })).hover(ink.alpha(0.2)).on_press(move |s: &mut App| s.open_task(at, id))
                    .child(text(bare(&f.task.text)).font(SMALL).color(if f.lane.done { l.muted } else { l.text }).truncate()));
            }
            if due.len() > 4 { c = c.child(text(format!("{} more", due.len() - 4)).font(SMALL).color(l.muted).pl(6.0)); }
            r = r.child(c);
        }
        grid = grid.child(r);
    }
    col().w_full().h_full().px(24.0).pb(24.0).child(top).child(names).child(grid)
}

/// Whether tasks take the pointer: only with nothing else in hand.
pub fn live(s: &App) -> bool { s.tool == Tool::Select && !s.space }
