//! The sidebar: every page by folder with when it was last touched, what's due, the headings of the
//! open page, and the menus that keep it all in order.

use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Align, Color, Cursor, Drag, El, Icon, Phase, PointerPress, ScrollSpec, TextEdit, Tx, col, el, memo, row, text, text_input};

use crate::app::App;
use crate::model::*;
use crate::seed;
use crate::theme::*;
use crate::ui::{Edges, open_search};

#[derive(Clone, PartialEq, Debug)]
pub enum Named { Page(Id), Folder(String) }

/// A page or folder whose name is being typed.
pub struct Naming { pub of: Named, pub edit: TextEdit }

/// The menu of a page or folder, in window points.
pub struct PageMenu { pub of: Named, pub at: P }

pub fn title_of(p: &Page) -> &str { if p.title.trim().is_empty() { "Untitled" } else { p.title.trim() } }

/// What to call a page in a list: its title, or the first words on it.
pub fn called(p: &Page) -> String {
    if !p.title.trim().is_empty() { return p.title.trim().to_owned(); }
    let said = |t: &str| t.lines().map(|l| l.trim().trim_start_matches(['#', '>', '-', '*', '|', '$', ' ']).replace(['*', '`', '$', '|'], "")).find(|l| l.chars().any(char::is_alphanumeric) && !l.starts_with("[["));
    said(&p.note).or_else(|| p.shapes.iter().find_map(|s| said(&s.text()))).map_or_else(|| "Untitled".into(), |t| t.trim().chars().take(60).collect())
}

/// Which stretch of time a page was last touched in, newest first.
fn when(then: i64, today: jiff::civil::Date) -> &'static str {
    let Ok(t) = jiff::Timestamp::from_millisecond(then) else { return "Earlier" };
    let days = today.duration_since(t.to_zoned_datetime(jiff::tz::TimeZone::system()).date()).as_secs() / 86_400;
    match days { ..1 => "Today", 1 => "Yesterday", 2..7 => "This week", 7..31 => "This month", _ => "Earlier" }
}

/// How long ago, as a count of minutes, hours, days, months or years.
fn since(then: i64, now: i64) -> (i64, &'static str) {
    // Pages from before edits were timed have nothing to say.
    if then < 1_000_000_000 { return (0, ""); }
    let m = (now - then).max(0) / 60_000;
    match m {
        0 => (0, "now"),
        1..60 => (m, "m"),
        60..1440 => (m / 60, "h"),
        1440..43_200 => (m / 1440, "d"),
        43_200..525_600 => (m / 43_200, "mo"),
        _ => (m / 525_600, "y"),
    }
}
pub fn ago(then: i64, now: i64) -> String { match since(then, now) { (0, u) => u.into(), (n, u) => format!("{n}{u}") } }

impl App {
    /// Folder names, in order.
    pub fn folders(&self) -> Vec<String> {
        let mut v: Vec<String> = self.pages.iter().map(|p| p.folder.clone()).filter(|f| !f.is_empty()).collect();
        v.sort_by_key(|f| f.to_lowercase());
        v.dedup();
        v
    }

    pub fn page_by(&mut self, id: Id, f: impl FnOnce(&mut Page)) {
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == id) { f(p); p.rev = next_rev(); self.dirty.insert(id); }
    }

    pub fn rename(&mut self, of: Named, tx: &mut Tx) {
        let name = match &of { Named::Page(id) => self.pages.iter().find(|p| p.id == *id).map(|p| p.title.clone()).unwrap_or_default(), Named::Folder(f) => f.clone() };
        let mut edit = TextEdit::new(name);
        edit.set_selection(0, edit.text.len());
        self.naming = Some(Naming { of, edit });
        tx.focus("naming", false);
    }

    pub fn finish_naming(&mut self) {
        let Some(n) = self.naming.take() else { return };
        let to = n.edit.text.trim().to_owned();
        match n.of {
            Named::Page(id) => {
                self.retitled();
                self.titled = self.pages.iter().find(|p| p.id == id).map(|p| (id, p.title.clone()));
                self.page_by(id, |p| p.title = to.clone());
                self.retitled();
                if self.page().id == id { self.title = TextEdit::new(to); }
            }
            Named::Folder(from) if !to.is_empty() => {
                let ids: Vec<Id> = self.pages.iter().filter(|p| p.folder == from).map(|p| p.id).collect();
                for id in ids { self.page_by(id, |p| p.folder = to.clone()); }
                self.prefer(|p| for f in &mut p.shut { if *f == from { f.clone_from(&to); } });
            }
            Named::Folder(_) => {}
        }
    }

    pub fn file_page(&mut self, id: Id, folder: String) { self.page_by(id, |p| p.folder = folder); }

    pub fn copy_page(&mut self, id: Id) {
        self.finish_edit();
        let Some(mut p) = self.pages.iter().find(|p| p.id == id).cloned() else { return };
        p.id = new_id();
        p.title = format!("{} copy", title_of(&p));
        (p.created, p.edited, p.pinned) = (now_ms(), now_ms(), false);
        self.add_page(p);
    }
}

/// How tall a line of the sidebar is.
const LINE: f32 = 32.0;

fn line(key: String, i: &'static Icon, name: &str, on: bool, l: &Look) -> El {
    row().key(key).role("button").label(name.to_owned()).w_full().h(LINE).pl(9.0).pr(8.0).gap(9.0).items_center().radius(l.r(7.0)).keyboard_focus_only().hover_group()
        .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(if on { 0.10 } else { 0.055 }))
        .child(glyph(i, 16.0, if on { l.text } else { l.muted }))
        .child(text(name.to_owned()).font(SIDE).color(if on { l.text } else { l.text.alpha(0.84) }).grow(1.0).min_w(0.0).truncate())
}

/// A small name over a run of pages.
fn section(name: &str, l: &Look) -> El {
    row().w_full().h(30.0).pl(9.0).pb(4.0).items_end().child(text(name.to_owned()).font(SMALL).color(l.faint))
}

/// How many are waiting.
fn count(n: usize, l: &Look) -> El {
    el().h(18.0).min_w(18.0).px(5.0).center().radius(l.r(6.0)).fill(l.text.alpha(0.09)).child(text(n.to_string()).font(rune::TextStyle { weight: 600.0, ..SMALL }).color(l.text.alpha(0.8)))
}

fn small(key: impl Into<String>, i: &'static Icon, name: &str, l: &Look) -> El {
    el().key(key.into()).role("button").label(name.to_owned()).help(name.to_owned()).size(22.0, 22.0).center().radius(l.r(5.0)).hover(l.text.alpha(0.10)).keyboard_focus_only()
        .child(glyph(i, 15.0, l.muted))
}

fn name_field(n: &Naming, l: &Look) -> El {
    row().w_full().h(LINE).px(8.0).items_center().radius(l.r(7.0)).fill(l.text.alpha(0.06)).border(1.0, l.accent.alpha(0.7))
        .child(text_input(&n.edit, SIDE).key("naming").label("Name").single_line().w_full().color(l.text).caret(l.accent, l.accent.alpha(0.28)).no_focus_ring()
            .on_edit_opt(|s: &mut App| s.naming.as_mut().map(|n| &mut n.edit))
            .on_submit(|s: &mut App, tx| { s.finish_naming(); tx.blur(); }))
}

/// What a page mostly is, as an icon.
pub fn face(p: &Page) -> &'static Icon {
    let has = |f: fn(&Kind) -> bool| p.shapes.iter().any(|s| f(&s.kind));
    if has(|k| matches!(k, Kind::Kanban { .. })) { &KANBAN } else if has(|k| matches!(k, Kind::Plot { .. })) { &PLOT }
        else if has(|k| matches!(k, Kind::Sheet { .. })) { &SHEET } else if has(|k| matches!(k, Kind::Line { from: Some(_), to: Some(_), .. })) { &FLOW }
        else if p.note.trim().is_empty() && has(|k| matches!(k, Kind::Draw { .. })) { &PEN } else { &PAGE }
}

fn page_row(s: &App, p: &Page, deep: bool, l: &Look, now: i64) -> El {
    if let Some(n) = s.naming.as_ref().filter(|n| n.of == Named::Page(p.id)) { return name_field(n, l); }
    let id = p.id;
    let on = id == s.page().id && s.study.is_none() && s.tasks.is_none() && s.map.is_none();
    let g = s.glance(p);
    let (due, name) = (g.due(now), &g.name);
    let mut about = row().gap(7.0).items_center();
    if due > 0 { about = about.child(count(due, l).help(format!("{due} to review"))); }
    about = about.child(text(ago(p.edited, now)).font(SMALL).color(l.faint));
    // The menu takes the time's place under the pointer.
    let r = line(format!("page-{id}"), g.face, name, on, l)
        .on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); s.finish_naming(); s.study = None; s.tasks = None; if s.page().id != id { s.open_id(id); } })
        .on_secondary_press(move |s: &mut App, p: PointerPress, _: &mut Tx| s.page_menu = Some(PageMenu { of: Named::Page(id), at: [p.x, p.y] }))
        .child(el().h_full().min_w(24.0).child(about.h_full().justify_end().w_full().group_opacity(1.0, 0.0))
            .child(small(format!("more-{id}"), &MORE, "Page menu", l).pin(None, Some(5.0), Some(-3.0), None).group_opacity(0.0, 1.0)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    let at = tx.press_point().map_or([200.0, 200.0], |p| [p.window_x, p.window_y]);
                    s.page_menu = Some(PageMenu { of: Named::Page(id), at });
                })));
    // In a folder, a line runs down from its name.
    if !deep { return r; }
    row().w_full().h(LINE).child(el().w(17.0).h_full().child(el().absolute(16.0, 0.0).size(1.0, LINE + 1.0).fill(l.edge))).child(r.grow(1.0).min_w(0.0).ml(5.0))
}

/// The sidebar, built again only when something in it changes.
pub fn view(s: &App, l: &Look, now: i64, insets: rune::ChromeInsets) -> El {
    if s.naming.is_some() { return build(s, l, now, insets); }
    let mut h = DefaultHasher::new();
    let mut todo = 0;
    for p in &s.pages {
        let g = s.glance(p);
        todo += g.todo;
        (p.id, &g.name, std::ptr::from_ref(g.face) as usize, since(p.edited, now), &p.folder, p.pinned, g.due(now)).hash(&mut h);
    }
    todo.hash(&mut h);
    let mut order: Vec<_> = s.pages.iter().map(|p| (p.edited, p.created, p.id)).collect();
    order.sort_unstable();
    for o in &order { o.2.hash(&mut h); }
    crate::kanban::today().hash(&mut h);
    let p = &s.prefs;
    (l.version, s.page().id, s.study.is_some(), s.tasks.is_some(), s.map.is_some(), p.width.to_bits(), p.outline, &p.shut, insets.leading.to_bits()).hash(&mut h);
    (s.outline(), s.linked_from(s.page().id), s.fresh_left()).hash(&mut h);
    memo("sidebar", h.finish(), || build(s, l, now, insets))
}

fn build(s: &App, l: &Look, now: i64, insets: rune::ChromeInsets) -> El {
    let due = s.due_count(now);
    let mut pages: Vec<&Page> = s.pages.iter().collect();
    pages.sort_by_key(|p| std::cmp::Reverse((p.edited, p.created)));
    let mut list = col().key("pages").w_full().px(8.0).pb(16.0).gap(1.0);
    let pinned: Vec<_> = pages.iter().filter(|p| p.pinned).collect();
    if !pinned.is_empty() { list = list.child(section("Pinned", l)); }
    for p in pinned { list = list.child(page_row(s, p, false, l, now)); }
    let folders = s.folders();
    if !folders.is_empty() { list = list.child(section("Folders", l)); }
    for f in folders {
        if let Some(n) = s.naming.as_ref().filter(|n| n.of == Named::Folder(f.clone())) {
            list = list.child(name_field(n, l));
        } else {
            let open = !s.prefs.shut.contains(&f);
            let (a, b, c) = (f.clone(), f.clone(), f.clone());
            let n = pages.iter().filter(|p| p.folder == f && !p.pinned).count();
            list = list.child(line(format!("folder-{f}"), if open { &DOWN } else { &RIGHT }, &f, false, l)
                .on_press(move |s: &mut App| { let f = a.clone(); s.prefer(|p| if p.shut.contains(&f) { p.shut.retain(|x| *x != f) } else { p.shut.push(f) }) })
                .on_secondary_press(move |s: &mut App, p: PointerPress, _: &mut Tx| s.page_menu = Some(PageMenu { of: Named::Folder(b.clone()), at: [p.x, p.y] }))
                .child(el().h_full().min_w(24.0).child(row().w_full().h_full().justify_end().items_center().group_opacity(1.0, 0.0).child(text(n.to_string()).font(SMALL).color(l.faint)))
                    .child(small(format!("add-{f}"), &PLUS, "New page in this folder", l).pin(None, Some(5.0), Some(-3.0), None).group_opacity(0.0, 1.0)
                        .on_press(move |s: &mut App, tx: &mut Tx| { crate::ui::new_page(s, tx); let id = s.page().id; s.file_page(id, c.clone()); }))));
            if !open { continue; }
        }
        for p in pages.iter().filter(|p| p.folder == f && !p.pinned) { list = list.child(page_row(s, p, true, l, now)); }
    }
    let (today, mut last) = (crate::kanban::today(), "");
    for p in pages.iter().filter(|p| p.folder.is_empty() && !p.pinned) {
        let w = when(p.edited, today);
        if w != last { list = list.child(section(w, l)); last = w; }
        list = list.child(page_row(s, p, false, l, now));
    }

    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 17.0 };
    let top = row().w_full().h(BAR).pl(lead).pr(9.0).gap(6.0).items_center().window_drag()
        .child(text("Pentine").font(rune::TextStyle::new(15.0, 650.0).lh(20.0).tracking(-0.2)).color(l.text).grow(1.0).min_w(0.0).truncate())
        .child(small("hide-sidebar", &SIDEBAR, "Hide sidebar  Ctrl B", l).size(28.0, 28.0).on_press(|s: &mut App| s.prefer(|p| p.sidebar = false)));
    let open: usize = s.pages.iter().map(|p| s.glance(p).todo).sum();
    let hint = |t: &str| text(t.to_owned()).font(SMALL).color(l.faint);
    let tally = |e: El, n: usize| if n > 0 { e.child(count(n, l)) } else { e };
    let ways = col().w_full().px(8.0).gap(1.0)
        .child(row().w_full().gap(1.0)
            .child(line("new-page".into(), &EDIT, "New page", false, l).grow(1.0).min_w(0.0).child(hint("Ctrl N")).on_press(|s: &mut App, tx: &mut Tx| crate::ui::new_page(s, tx)))
            .child(small("templates", &DOWN, "Start from a template", l).size(28.0, LINE).on_press(|s: &mut App| s.new_menu = !s.new_menu)))
        .child(line("search".into(), &SEARCH, "Search", false, l).child(hint("Ctrl K")).help("Search and commands").on_press(|s: &mut App, tx: &mut Tx| open_search(s, tx)))
        .child(tally(line("tasks".into(), &KANBAN, "Tasks", s.tasks.is_some(), l), open).on_press(|s: &mut App, tx: &mut Tx| { tx.blur(); s.show_tasks(None); }))
        .child(tally(line("study-all".into(), &CARD, "Review", s.study.is_some(), l), due).on_press(|s: &mut App, tx: &mut Tx| { tx.blur(); s.start_study(None, false); }))
        .child(line("map-open".into(), &MAP, "Map", s.map.is_some(), l).child(hint("G")).on_press(|s: &mut App, tx: &mut Tx| { tx.blur(); s.show_map(); }));

    let mut bar = col().key("sidebar").w(s.prefs.width).h_full().fill(l.bar).border_right(l.edge).child(top).child(ways)
        .child(col().w_full().grow(1.0).min_h(0.0).mt(6.0).key("page-scroll").scroll(ScrollSpec { stick_bottom: false }).child(list));
    let from = s.linked_from(s.page().id);
    if !from.is_empty() && s.study.is_none() && s.tasks.is_none() && s.map.is_none() {
        let mut v = col().key("linked-list").w_full().px(8.0).pb(6.0).max_h(190.0).scroll(ScrollSpec { stick_bottom: false }).child(section("Linked from", l));
        for (id, name) in from { v = v.child(line(format!("from-{id}"), &LINK, &name, false, l).h(28.0).on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); let was = s.page().id; s.back.push(was); s.open_id(id); })); }
        bar = bar.child(el().w_full().h(1.0).fill(l.edge)).child(v);
    }
    let heads = s.outline();
    if !heads.is_empty() && s.study.is_none() && s.tasks.is_none() && s.map.is_none() {
        let open = s.prefs.outline;
        let mut o = col().w_full().px(8.0).pb(8.0).child(line("outline".into(), if open { &DOWN } else { &RIGHT }, "On this page", false, l).on_press(|s: &mut App| s.prefer(|p| p.outline = !p.outline)));
        if open {
            let mut v = col().key("outline-list").w_full().max_h(220.0).scroll(ScrollSpec { stick_bottom: false });
            for (i, n, t) in heads {
                v = v.child(row().key(format!("head-{i}")).role("link").label(t.clone()).w_full().h(26.0).pl(34.0 + (n as f32 - 1.0) * 12.0).pr(8.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.05))
                    .on_press(move |s: &mut App| { s.finish_edit(); s.show_block(i); })
                    .child(text(t).font(SMALL).color(if n == 1 { l.text.alpha(0.82) } else { l.muted }).truncate()));
            }
            o = o.child(v);
        }
        bar = bar.child(el().w_full().h(1.0).fill(l.edge)).child(o.pt(6.0));
    }
    let dark = l.dark();
    let foot = |key: &str, i, name: &str| small(key.to_owned(), i, name, l).size(30.0, 30.0);
    bar = bar.child(el().w_full().h(1.0).fill(l.edge)).child(row().w_full().h(44.0).px(8.0).gap(4.0).items_center()
        .child(foot("settings", &GEAR, "Settings  Ctrl ,").on_press(|s: &mut App, tx: &mut Tx| crate::settings::open(s, tx)))
        .child(foot("theme", if dark { &SUN } else { &MOON }, if dark { "Switch to light" } else { "Switch to dark" }).on_press(|s: &mut App, tx: &mut Tx| flip(s, tx)))
        .child(foot("shortcuts", &KEYS, "Shortcuts").on_press(|s: &mut App, tx: &mut Tx| { crate::settings::open(s, tx); if let Some(t) = &mut s.settings { t.tab = crate::settings::Tab::Keys; } })));
    // The edge drags to make it wider.
    bar.child(el().key("side-edge").pin(None, Some(0.0), Some(-3.0), Some(0.0)).w(6.0).cursor(Cursor::ResizeEw).on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
        if d.phase == Phase::Down { d.data = s.prefs.width; }
        let w = (d.data + d.dx).clamp(200.0, 420.0);
        s.prefer(|p| p.width = w);
        tx.instant();
    }))
}

pub fn flip(s: &mut App, tx: &mut Tx) {
    let dark = s.dark();
    s.prefer(|p| (p.light, p.system) = (dark, false));
    s.tell(tx);
}

fn item(key: String, i: &'static Icon, name: &str, red: bool, l: &Look) -> El {
    row().key(key).role("menuitem").label(name.to_owned()).w_full().h(30.0).px(8.0).gap(8.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.07))
        .child(glyph(i, 15.0, if red { l.ink(Ink::Red) } else { l.muted })).child(text(name.to_owned()).font(UI).color(if red { l.ink(Ink::Red) } else { l.text }).truncate())
}

/// The open menu, over everything.
pub fn menus(s: &App, l: &Look, size: [f32; 2]) -> Option<El> {
    let rule = || el().w_full().h(1.0).my(4.0).fill(l.edge);
    if s.new_menu {
        let mut m = l.float(col().key("template-menu").role("menu").absolute(8.0, 84.0).w(286.0).padding(5.0).radius(l.r(10.0))).raise().modal(true, |s: &mut App| s.new_menu = false);
        for (name, about, make) in seed::TEMPLATES {
            m = m.child(row().key(format!("template-{name}")).role("menuitem").label(name).w_full().px(9.0).py(7.0).gap(10.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.07))
                .on_press(move |s: &mut App, tx: &mut Tx| { s.new_menu = false; tx.blur(); s.add_page(make()); s.fit_soon = true; })
                .child(glyph(&PAGE, 17.0, l.muted))
                .child(col().grow(1.0).min_w(0.0).child(text(name).font(UI).color(l.text)).child(text(about).font(SMALL).color(l.muted).align(Align::Start).wrap())));
        }
        return Some(m);
    }
    let pm = s.page_menu.as_ref()?;
    let mut m = l.float(col().key("page-menu").role("menu").w(210.0).padding(5.0).radius(l.r(10.0))).raise().modal(true, |s: &mut App| s.page_menu = None);
    let mut n = 6.0;
    match &pm.of {
        Named::Page(id) => {
            let id = *id;
            let p = s.pages.iter().find(|p| p.id == id)?;
            m = m.child(item("pm-rename".into(), &EDIT, "Rename", false, l).on_press(move |s: &mut App, tx: &mut Tx| { s.page_menu = None; s.rename(Named::Page(id), tx); }))
                .child(item("pm-pin".into(), &PIN, if p.pinned { "Unpin" } else { "Pin" }, false, l).on_press(move |s: &mut App| { s.page_menu = None; s.page_by(id, |p| p.pinned = !p.pinned); }))
                .child(item("pm-copy".into(), &PAGE, "Duplicate", false, l).on_press(move |s: &mut App| { s.page_menu = None; s.copy_page(id); }))
                .child(item("pm-past".into(), &CLOCK, "Older versions", false, l).on_press(move |s: &mut App, tx: &mut Tx| { s.page_menu = None; if s.page().id != id { s.open_id(id); } s.open_past(tx); }))
                .child(item("pm-md".into(), &DOWN, "Save as Markdown", false, l).on_press(move |s: &mut App| { s.page_menu = None; if s.page().id != id { s.open_id(id); } s.save_markdown(false); })).child(rule());
            for f in s.folders().into_iter().filter(|f| *f != p.folder).take(8) {
                n += 1.0;
                m = m.child(item(format!("pm-to-{f}"), &FOLDER, &format!("Move to {f}"), false, l).on_press(move |s: &mut App| { s.page_menu = None; s.file_page(id, f.clone()); }));
            }
            m = m.child(item("pm-folder".into(), &FOLDER, "Move to new folder", false, l).on_press(move |s: &mut App, tx: &mut Tx| {
                s.page_menu = None;
                let have = s.folders();
                let name = (1..).map(|i| if i == 1 { "New folder".to_owned() } else { format!("New folder {i}") }).find(|n| !have.contains(n)).unwrap_or_default();
                s.file_page(id, name.clone());
                s.page_by(id, |p| p.pinned = false);
                s.rename(Named::Folder(name), tx);
            }));
            if !p.folder.is_empty() { n += 1.0; m = m.child(item("pm-out".into(), &CLOSE, "Take out of folder", false, l).on_press(move |s: &mut App| { s.page_menu = None; s.file_page(id, String::new()); })); }
            m = m.child(rule()).child(item("pm-delete".into(), &TRASH, "Delete", true, l).on_press(move |s: &mut App| { s.page_menu = None; if s.page().id != id { s.open_id(id); } s.confirm_delete = true; }));
            n += 1.5;
        }
        Named::Folder(f) => {
            let (a, b) = (f.clone(), f.clone());
            n = 2.0;
            m = m.child(item("pm-rename".into(), &EDIT, "Rename folder", false, l).on_press(move |s: &mut App, tx: &mut Tx| { s.page_menu = None; s.rename(Named::Folder(a.clone()), tx); }))
                .child(item("pm-ungroup".into(), &CLOSE, "Remove folder, keep pages", false, l).on_press(move |s: &mut App| {
                    s.page_menu = None;
                    let ids: Vec<Id> = s.pages.iter().filter(|p| p.folder == b).map(|p| p.id).collect();
                    for id in ids { s.file_page(id, String::new()); }
                }));
        }
    }
    let h = n * 30.0 + 10.0;
    Some(m.absolute(pm.at[0].min(size[0] - 220.0).max(4.0), pm.at[1].min(size[1] - h - 8.0).max(4.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_without_a_title_goes_by_its_first_words() {
        let mut p = Page::new(" ");
        assert_eq!(called(&p), "Untitled");
        p.note = "[[12]]\n\n## The **chain** rule\nmore".into();
        assert_eq!(called(&p), "The chain rule");
        p.title = "Mine".into();
        assert_eq!(called(&p), "Mine");
        let today = jiff::civil::date(2026, 5, 20);
        let at = |d: i8, m: i8| jiff::civil::date(2026, m, d).at(12, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().as_millisecond();
        assert_eq!([at(20, 5), at(19, 5), at(15, 5), at(1, 5), at(1, 1), 0].map(|t| when(t, today)), ["Today", "Yesterday", "This week", "This month", "Earlier", "Earlier"]);
    }

    #[test]
    fn times_read_short() {
        let (m, t0) = (60_000, 1_700_000_000_000);
        assert_eq!([0, 5 * m, 61 * m, 50 * 60 * m, 40 * 1440 * m].map(|t| ago(t0, t0 + t)), ["now", "5m", "1h", "2d", "1mo"]);
    }
}
