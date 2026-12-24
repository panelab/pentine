//! What an agent, or I in a terminal, can do to my pages: one list of operations, each taking and
//! giving JSON. The command line, the MCP server and the running app all go through [`run`].

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use serde_json::{Map, Value, json};

use crate::app::App;
use crate::find::Only;
use crate::flow::{self, Flow, box_size};
use crate::geom::{Rect, lean};
use crate::media;
use crate::model::*;
use crate::side::title_of;
use crate::store::Store;
use crate::write::{docks, embed};
use crate::{graph, grid, kanban, plug, seed, web};

pub type Res = Result<Value, String>;

/// Runs one operation. `live` is whether this is the app on screen.
pub fn run(app: &mut App, op: &str, a: &Value) -> Res {
    match op {
        "list_pages" => Ok(list_pages(app, a)),
        "read_page" => read_page(app, a),
        "create_page" => create_page(app, a),
        "write_text" => write_text(app, a),
        "draw" => draw(app, a),
        "build_flow" => build_flow(app, a),
        "tidy" => tidy(app, a),
        "remove" => remove(app, a),
        "delete_page" => delete_page(app, a),
        "list_tasks" => list_tasks(app, a),
        "add_task" => add_task(app, a),
        "update_task" => update_task(app, a),
        "search" => search(app, a),
        "read_json" => read_json(app, a),
        "open_page" => open_page(app, a),
        "list_plugins" => list_plugins(a),
        "save_plugin" => save_plugin(app, a),
        "remove_plugin" => remove_plugin(app, a),
        "bring_in" => bring_in(app, a),
        "save_cards" => save_cards(app, a),
        "sync" => { match a.get("to").filter(|t| !t.is_null()) { Some(t) => app.sync_with(serde_json::from_value(t.clone()).ok()), None => app.sync_now() } Ok(json!({ "started": true })) }
        "status" => Ok(status(app)),
        "save" => { app.finish_edit(); app.save(); Ok(json!({})) }
        _ => Err(format!("There's no “{op}” to run")),
    }
}

/// Brings files in. The app on screen does it on the side, so nothing waits for a long PDF.
fn bring_in(app: &mut App, a: &Value) -> Res {
    let f = std::path::PathBuf::from(words(a, "file")?);
    if !f.is_file() { return Err(format!("There's no file {}", f.display())); }
    let ext = f.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let store = app.store.clone().ok_or("Nothing is being saved in this run")?;
    let live = app.links.wire.waker().is_some();
    let was: HashSet<Id> = app.pages.iter().map(|p| p.id).collect();
    let mut said = None;
    match ext.as_str() {
        "md" | "markdown" | "txt" => app.bring_pages(&[f]),
        "pdf" | "apkg" | "colpkg" if live => {
            if ext == "pdf" { app.bring_papers(vec![f]); } else { app.bring_anki(vec![f]); }
            return Ok(json!({ "started": true }));
        }
        "pdf" => app.paper_came(crate::pdf::bring(&store, &f)),
        "apkg" | "colpkg" => said = app.cards_came(crate::anki::read(&store, &f)),
        _ => return Err("That can be a PDF, a Markdown file or an .apkg or .colpkg from Anki".into()),
    }
    if let Some(e) = app.problem.take() { return Err(e); }
    let new: Vec<Value> = app.pages.iter().filter(|p| !was.contains(&p.id)).map(|p| json!({ "id": p.id.to_string(), "title": title_of(p) })).collect();
    Ok(json!({ "pages": new, "said": said }))
}

fn save_cards(app: &mut App, a: &Value) -> Res {
    let to = std::path::PathBuf::from(words(a, "file")?);
    if to.extension().is_none_or(|e| e != "apkg") { return Err("The file's name should end in .apkg".into()); }
    let only = match a.get("page").filter(|p| !p.is_null()) { Some(p) => Some(app.pages[page_at(app, Some(p))?].id), None => None };
    app.finish_edit();
    let store = app.store.clone().ok_or("Nothing is being saved in this run")?;
    let all = app.going(only);
    if all.is_empty() { return Err("There are no flashcards to save".into()); }
    let n = crate::anki::write(&store, all, &app.reviews, &to)?;
    Ok(json!({ "cards": n, "file": to.display().to_string() }))
}

// Reading what was asked.

fn str_of<'a>(a: &'a Value, k: &str) -> Option<&'a str> { a.get(k).and_then(Value::as_str) }
fn num(a: &Value, k: &str) -> Result<Option<f32>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite() && n.abs() < 1e7).map(|n| Some(n as f32)).ok_or_else(|| format!("“{k}” should be a number, not {v}")),
    }
}
fn flag(a: &Value, k: &str) -> Option<bool> {
    let v = a.get(k)?;
    v.as_bool().or_else(|| match v.as_str()? { "true" | "yes" | "1" | "on" => Some(true), "false" | "no" | "0" | "off" => Some(false), _ => None })
}
fn words(a: &Value, k: &str) -> Result<String, String> { str_of(a, k).map(str::to_owned).filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("“{k}” is missing")) }
fn id_in(v: &Value) -> Option<Id> { v.as_u64().or_else(|| v.as_str()?.trim().trim_start_matches("[[").trim_end_matches("]]").parse().ok()) }
fn list<'a>(a: &'a Value, k: &str) -> &'a [Value] { a.get(k).and_then(Value::as_array).map_or(&[], Vec::as_slice) }

/// One of a list of names, or what they were.
fn named<T: Copy>(a: &Value, k: &str, of: &[(&str, T)]) -> Result<Option<T>, String> {
    let Some(v) = a.get(k).filter(|v| !v.is_null()) else { return Ok(None) };
    let s = v.as_str().unwrap_or_default();
    of.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)).map(|(_, t)| Some(*t)).ok_or_else(|| format!("“{k}” can be {}, not {v}", of.iter().map(|o| o.0).collect::<Vec<_>>().join(", ")))
}

fn color(a: &Value) -> Result<Option<Ink>, String> {
    let all: Vec<(&str, Ink)> = Ink::ALL.iter().map(|i| (i.name(), *i)).collect();
    named(a, "color", &all)
}

/// A page by its id, or its title or the start or middle of it. The open one when none is asked for.
pub fn page_at(app: &App, v: Option<&Value>) -> Result<usize, String> {
    let Some(v) = v.filter(|v| !v.is_null() && v.as_str() != Some("")) else { return Ok(app.cur) };
    if let Some(i) = id_in(v).and_then(|id| app.pages.iter().position(|p| p.id == id)) { return Ok(i); }
    let want = v.as_str().unwrap_or_default().trim().to_lowercase();
    let title = |p: &Page| title_of(p).to_lowercase();
    for is in [|t: &str, w: &str| t == w, |t: &str, w: &str| t.starts_with(w), |t: &str, w: &str| t.contains(w)] {
        let hits: Vec<usize> = (0..app.pages.len()).filter(|&i| is(&title(&app.pages[i]), &want)).collect();
        match hits[..] {
            [i] => return Ok(i),
            [] => {}
            _ => return Err(format!("More than one page is called that: {}", hits.iter().map(|&i| format!("“{}” ({})", title_of(&app.pages[i]), app.pages[i].id)).collect::<Vec<_>>().join(", "))),
        }
    }
    Err(format!("No page is called {v}. There's {}", app.pages.iter().map(|p| format!("“{}”", title_of(p))).collect::<Vec<_>>().join(", ")))
}

/// `2026-05-01`, `today`, `tomorrow`, a day of the week, or `+3` days.
pub fn day(s: &str, now: Date) -> Result<Date, String> {
    let t = s.trim().to_lowercase();
    if let Ok(d) = t.parse::<Date>() { return Ok(d); }
    let on = |n: i64| now.checked_add(n.days()).map_err(|e| e.to_string());
    match t.as_str() {
        "today" => return Ok(now),
        "tomorrow" => return on(1),
        "yesterday" => return on(-1),
        _ => {}
    }
    if let Some(n) = t.strip_prefix('+').and_then(|n| n.trim_end_matches(['d', ' ']).parse().ok()) { return on(n); }
    const DAYS: [(&str, Weekday); 7] = [("mon", Weekday::Monday), ("tue", Weekday::Tuesday), ("wed", Weekday::Wednesday), ("thu", Weekday::Thursday), ("fri", Weekday::Friday), ("sat", Weekday::Saturday), ("sun", Weekday::Sunday)];
    if let Some((_, w)) = DAYS.iter().find(|d| t.starts_with(d.0)) { return now.nth_weekday(1, *w).map_err(|e| e.to_string()); }
    Err(format!("“{s}” isn't a day. Use 2026-05-01, today, tomorrow, friday or +3"))
}

// Changing a page.

/// Works on a copy of a page, then puts it in place of the old one: a step to undo when it's open.
fn change<T>(app: &mut App, i: usize, f: impl FnOnce(&mut Page, &dyn Fn(&Shape) -> Rect) -> Result<T, String>) -> Result<T, String> {
    let mut p = app.pages[i].clone();
    // The open page's shapes have been measured. Others are guessed at from what they hold.
    let seen: HashMap<Id, Rect> = if i == app.cur { p.shapes.iter().map(|s| (s.id, if app.measured.borrow().contains_key(&s.id) { app.bounds(s) } else { extent(s) })).collect() } else { HashMap::new() };
    let out = f(&mut p, &|s| seen.get(&s.id).filter(|r| (r.x - s.x).abs() < 1.0 || matches!(s.kind, Kind::Draw { .. })).copied().unwrap_or_else(|| extent(s)))?;
    if i == app.cur { app.take_in(p); } else {
        (p.edited, p.rev) = (now_ms(), next_rev());
        app.dirty.insert(p.id);
        app.pages[i] = p;
    }
    Ok(out)
}

/// About how much room a shape takes, without drawing it.
fn extent(s: &Shape) -> Rect {
    let f = s.style.size.font();
    let rows = |src: &str, w: f32, f: f32| src.lines().map(|l| (l.chars().count() as f32 * f * 0.52 / w).ceil().max(1.0)).sum::<f32>().max(1.0);
    let longest = |src: &str| src.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32;
    let [w, h] = match &s.kind {
        Kind::Text { src } => { let w = if s.w > 0.0 { s.w } else { longest(src) * f * 0.55 }; [w, rows(src, w.max(1.0), f) * f * 1.35] }
        Kind::Note { src } => [s.w, s.h.max(rows(src, (s.w - 28.0).max(20.0), f * 0.84) * f * 1.27 + 28.0)],
        Kind::Math { src } => [longest(src) * f * 0.4 + f, f * 2.4],
        Kind::Draw { pts, .. } => { let r = Rect::of(pts); return Rect { x: r.x + s.x, y: r.y + s.y, ..r }; }
        Kind::Kanban { lanes, .. } => [s.w, s.h.max(120.0 + lanes.iter().map(|l| l.tasks.len()).max().unwrap_or(0) as f32 * 48.0)],
        _ => [s.w, s.h],
    };
    Rect::new(s.x, s.y, w, h)
}

fn hex(id: Id) -> Value { json!(id.to_string()) }

// Plugins.

/// The plugin called this, by its id or its name.
fn plugin_at(a: &Value) -> Result<String, String> {
    let want = words(a, "plugin")?;
    let all = plug::each(|p| (p.id.clone(), p.info.name.clone()));
    all.iter().find(|p| p.0 == want).or_else(|| all.iter().find(|p| p.1.eq_ignore_ascii_case(want.trim()))).map(|p| p.0.clone()).ok_or_else(|| format!("No plugin is called “{want}”. There's {}", all.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ")))
}

fn list_plugins(a: &Value) -> Res {
    let only = if str_of(a, "plugin").is_some() { Some(plugin_at(a)?) } else { None };
    let all: Vec<Value> = plug::each(|p| {
        if only.as_ref().is_some_and(|o| *o != p.id) { return None; }
        let blocks: Vec<Value> = p.blocks.iter().map(|b| json!({ "name": b.name, "title": b.title, "about": b.about, "example": b.fresh(),
            "options": b.fields.iter().filter(|f| !f.options.is_empty()).map(|f| (f.key.clone(), json!(f.options))).collect::<Map<_, _>>() })).collect();
        let mut v = json!({ "id": p.id, "name": p.info.name, "about": p.info.about, "on": p.on, "mine": p.own, "blocks": blocks, "functions": p.funcs.iter().map(|f| json!({ "call": f.sig, "about": f.about })).collect::<Vec<_>>() });
        if let Some(e) = &p.error { v["error"] = json!(e); }
        if only.is_some() { v["code"] = json!(*p.code); }
        Some(v)
    }).into_iter().flatten().collect();
    let mut out = json!({ "plugins": all });
    if flag(a, "guide") == Some(true) { out["guide"] = json!(plug::GUIDE); }
    Ok(out)
}

fn save_plugin(app: &mut App, a: &Value) -> Res {
    let code = words(a, "code")?;
    let mut v = plug::check(&code)?;
    if flag(a, "try") == Some(true) { v["saved"] = json!(false); return Ok(v); }
    let at = app.store.as_ref().map(|s| s.plugins()).ok_or("Nothing is being saved in this run")?;
    // One of mine with the same name is the one being changed.
    let id = plug::slug(&match str_of(a, "plugin") { Some(p) => p.to_owned(), None => plug::named(&code).ok_or("It has no name. Start it with plugin({ name: '...' })")? });
    v["id"] = json!(plug::keep(&at, Some(&id), &code).map_err(|e| format!("Couldn't save it: {e}"))?);
    v["saved"] = json!(true);
    if let Some(e) = plug::each(|p| p.error.clone().filter(|_| p.id == id)).into_iter().flatten().next() { v["warning"] = json!(e); }
    app.settling.set(3);
    Ok(v)
}

fn remove_plugin(app: &mut App, a: &Value) -> Res {
    let id = plugin_at(a)?;
    if plug::each(|p| p.id == id && !p.own).contains(&true) { return Err(format!("“{id}” came with Pentine. Turn it off in Settings, Plugins instead")); }
    app.drop_plugin(&id)?;
    Ok(json!({ "removed": id }))
}

// Pages.

fn view_of(app: &App) -> &'static str {
    if app.talk.is_some() { "slides" } else if app.settings.is_some() { "settings" } else if app.study.is_some() { "flashcards" } else if let Some(t) = &app.tasks {
        match t.mode { kanban::Mode::Lanes => "tasks", kanban::Mode::List => "list", kanban::Mode::Month => "calendar" }
    } else { "page" }
}

fn status(app: &App) -> Value {
    let v = app.visible();
    let slide = app.talk.as_ref().map(|t| t.at + 1);
    json!({ "view": view_of(app), "slide": slide, "page": brief(app, app.cur), "selected": app.sel.iter().map(|i| hex(*i)).collect::<Vec<_>>(),
        "in_view": { "x": v.x.round(), "y": v.y.round(), "w": v.w.round(), "h": v.h.round() } })
}

fn brief(app: &App, i: usize) -> Value {
    let p = &app.pages[i];
    let tasks: usize = p.shapes.iter().map(|s| if let Kind::Kanban { lanes, .. } = &s.kind { lanes.iter().filter(|l| !l.done).map(|l| l.tasks.len()).sum() } else { 0 }).sum();
    let mut v = json!({ "id": hex(p.id), "title": title_of(p), "shapes": p.shapes.len(), "words": p.note.split_whitespace().count() });
    let o = v.as_object_mut().expect("an object");
    if !p.folder.is_empty() { o.insert("folder".into(), json!(p.folder)); }
    if tasks > 0 { o.insert("open_tasks".into(), json!(tasks)); }
    if i == app.cur { o.insert("open".into(), json!(true)); }
    v
}

fn list_pages(app: &App, a: &Value) -> Value {
    let q = str_of(a, "query").unwrap_or_default().to_lowercase();
    let mut at: Vec<usize> = (0..app.pages.len()).filter(|&i| app.pages[i].title.to_lowercase().contains(&q) || app.pages[i].folder.to_lowercase().contains(&q)).collect();
    at.sort_by_key(|&i| std::cmp::Reverse(app.pages[i].edited));
    json!({ "pages": at.into_iter().map(|i| brief(app, i)).collect::<Vec<_>>() })
}

fn read_page(app: &App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let p = &app.pages[i];
    let pinned: HashSet<Id> = p.note.lines().filter_map(embed).collect();
    let at = |s: &Shape| if i == app.cur && app.measured.borrow().contains_key(&s.id) || matches!(s.kind, Kind::Line { .. }) && i == app.cur { app.bounds(s) } else { extent(s) };
    let shapes: Vec<Value> = p.shapes.iter().map(|s| told(s, at(s), pinned.contains(&s.id))).collect();
    let c = p.column();
    let mut v = brief(app, i);
    let o = v.as_object_mut().expect("an object");
    o.insert("text".into(), json!(p.note));
    o.insert("shapes".into(), json!(shapes));
    o.insert("linked_from".into(), json!(app.linked_from(p.id).into_iter().map(|l| l.1).collect::<Vec<_>>()));
    o.insert("text_column".into(), json!({ "x": c.x, "y": c.y, "w": c.w }));
    let free = flow::free_spot(p, |s| at(s));
    o.insert("free_spot".into(), json!({ "x": free[0].round(), "y": free[1].round() }));
    Ok(v)
}

/// A shape as an agent sees it.
fn told(s: &Shape, r: Rect, in_text: bool) -> Value {
    let mut o = Map::new();
    let mut put = |k: &str, v: Value| { o.insert(k.into(), v); };
    put("id", hex(s.id));
    put("kind", json!(s.kind.name()));
    match &s.kind {
        Kind::Geo { label: t, .. } | Kind::Text { src: t } | Kind::Note { src: t } | Kind::Math { src: t } | Kind::Plot { src: t, .. } => if !t.is_empty() { put("text", json!(t)); },
        Kind::Card { front, back, .. } => { put("text", json!(front)); put("back", json!(back)); }
        Kind::Line { from, to, label, .. } => {
            if let Some(f) = from { put("from", hex(*f)); }
            if let Some(t) = to { put("to", hex(*t)); }
            if !label.is_empty() { put("text", json!(label)); }
        }
        Kind::Sheet { name, cells, .. } => {
            put("text", json!(name));
            let last = cells.iter().rposition(|r| r.iter().any(|c| !c.is_empty())).map_or(0, |n| n + 1);
            put("rows", json!(cells[..last]));
        }
        Kind::Chart { sheet, look } => { put("of", hex(*sheet)); put("look", json!(look.name().to_lowercase())); }
        Kind::Kanban { name, lanes } => {
            put("text", json!(name));
            put("lanes", json!(lanes.iter().map(|l| json!({ "name": l.name, "done": l.done, "tasks": l.tasks.iter().map(task_told).collect::<Vec<_>>() })).collect::<Vec<_>>()));
        }
        Kind::Image { file, name } => { put("file", json!(file)); if !name.is_empty() { put("text", json!(name)); } }
        Kind::Video { file, name, .. } => { put("file", json!(file)); put("text", json!(name)); }
        Kind::Web { url, title, about, site, by, known, .. } => {
            put("text", json!(title));
            for (k, v) in [("url", url), ("about", about), ("site", site), ("by", by)] { if !v.is_empty() { put(k, json!(v)); } }
            if !known { put("loading", json!(true)); }
        }
        Kind::Draw { pts, .. } => put("points", json!(pts.len())),
        Kind::Hide { on, hint, .. } => { put("of", hex(*on)); if !hint.is_empty() { put("text", json!(hint)); } }
        Kind::Mark { on, words, .. } => { put("of", hex(*on)); put("text", json!(words)); }
        Kind::Pdf { file, n, words } => { put("file", json!(file)); put("page_number", json!(n + 1)); put("text", json!(words)); }
        Kind::Sound { name, secs, .. } => { put("text", json!(name)); put("seconds", json!(secs.round())); }
        Kind::Cover { .. } => {}
    }
    if s.style.ink != Ink::Ink { put("color", json!(s.style.ink.name().to_lowercase())); }
    if in_text { put("in_text", json!(true)); }
    for (k, v) in [("x", r.x), ("y", r.y), ("w", r.w), ("h", r.h)] { put(k, json!(v.round())); }
    Value::Object(o)
}

fn create_page(app: &mut App, a: &Value) -> Res {
    let title = words(a, "title")?;
    let mut p = match str_of(a, "template") {
        Some(t) => {
            let make = seed::TEMPLATES.iter().find(|x| x.0.eq_ignore_ascii_case(t)).ok_or_else(|| format!("No template is called “{t}”. There's {}", seed::TEMPLATES.map(|t| t.0).join(", ")))?;
            (make.2)()
        }
        None => {
            let [w, side] = app.prefs.page;
            Page { paper: app.prefs.paper, column: Some(Column { w, left: side, right: side, ..Column::default() }), ..Page::new("") }
        }
    };
    p.title = title;
    p.folder = str_of(a, "folder").unwrap_or_default().trim().to_owned();
    if let Some(t) = str_of(a, "text") { if !p.note.is_empty() && !t.is_empty() { p.note.push_str("\n\n"); } p.note.push_str(t.trim()); }
    // Not framed until it's first opened.
    p.cam = Cam { x: 0.0, y: 0.0, z: 0.0 };
    let id = p.id;
    app.dirty.insert(id);
    app.pages.push(p);
    Ok(brief(app, app.pages.len() - 1))
}

fn write_text(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let text = a.get("text").and_then(Value::as_str).ok_or("“text” is missing")?.trim_end().to_owned();
    let how = named(a, "how", &[("append", 0), ("replace", 1), ("prepend", 2), ("edit", 3)])?.unwrap_or(0);
    let kept = change(app, i, |p, _| {
        let was = p.note.clone();
        let join = |a: &str, b: &str| if a.trim().is_empty() { b.trim_start_matches('\n').to_owned() } else if b.trim().is_empty() { a.to_owned() } else { format!("{}\n\n{}", a.trim_end(), b.trim_start_matches('\n')) };
        p.note = match how {
            1 => text.clone(),
            2 => join(&text, &was),
            3 => {
                let find = str_of(a, "find").filter(|f| !f.is_empty()).ok_or("“find” is missing: the words to change")?;
                match was.matches(find).count() {
                    1 => was.replacen(find, &text, 1),
                    0 => return Err(format!("The page doesn't say “{find}”")),
                    n => return Err(format!("“{find}” is there {n} times. Give more of the words round it")),
                }
            }
            _ => join(&was, &text),
        };
        // A shape set in the text stays in it, wherever the words went.
        let have: HashSet<Id> = p.note.lines().filter_map(embed).collect();
        let lost: Vec<Id> = was.lines().filter_map(embed).filter(|id| !have.contains(id) && p.shapes.iter().any(|s| s.id == *id)).collect();
        for id in &lost { p.note = join(&p.note, &format!("[[{id}]]")); }
        Ok(lost.len())
    })?;
    let mut v = brief(app, i);
    if kept > 0 { v["note"] = json!(format!("{kept} shape(s) set in the old text went to the end. Use remove to delete one, or put its [[id]] on a line of its own to place it")); }
    Ok(v)
}

fn delete_page(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, Some(a.get("page").filter(|v| !v.is_null()).ok_or("“page” is missing")?))?;
    let (id, title) = (app.pages[i].id, title_of(&app.pages[i]).to_owned());
    app.settle_files();
    if i == app.cur { app.delete_page(); } else {
        if let Some(Err(e)) = app.store.as_ref().map(|s| s.delete(id)) { return Err(format!("Couldn't delete it: {e}")); }
        app.dirty.remove(&id);
        app.pages.remove(i);
        if i < app.cur { app.cur -= 1; }
    }
    Ok(json!({ "deleted": title, "kept_in": "the deleted folder in Pentine's data" }))
}

fn open_page(app: &mut App, a: &Value) -> Res {
    match named(a, "view", &[("page", None), ("slides", None), ("tasks", Some(kanban::Mode::Lanes)), ("list", Some(kanban::Mode::List)), ("calendar", Some(kanban::Mode::Month))])?.flatten() {
        Some(mode) => { app.show_tasks(None); if let Some(t) = &mut app.tasks { t.mode = mode; } }
        None => {
            let i = page_at(app, a.get("page"))?;
            (app.study, app.tasks, app.settings) = (None, None, None);
            if i != app.cur { app.open(i); }
            if str_of(a, "view") == Some("slides") {
                match (&app.talk, num(a, "slide")?) {
                    (Some(_), n) => app.show_slide((n.unwrap_or(1.0) as usize).max(1) - 1, 0),
                    (None, n) => app.talk_soon = Some((n.unwrap_or(1.0) as usize).max(1) - 1),
                }
            }
            if let Some(id) = a.get("shape").and_then(id_in) {
                let s = app.get(id).cloned().ok_or("That shape isn't on the page")?;
                app.sel = vec![id];
                app.zoom_to(app.bounds(&s).grow(60.0), 1.2);
            }
        }
    }
    Ok(status(app))
}

fn search(app: &App, a: &Value) -> Res {
    let q = words(a, "query")?;
    let page = match a.get("page") { Some(v) if !v.is_null() && v != "" => Some(app.pages[page_at(app, Some(v))?].id), _ => None };
    let kind = str_of(a, "kind").map(str::to_lowercase);
    let most = num(a, "limit")?.map_or(40, |n| (n as usize).clamp(1, 500));
    let hits: Vec<Value> = app.seek(&q, &Only { page, kind: kind.as_deref() }, 3, most).into_iter().map(|h| {
        let mut v = json!({ "page": hex(h.page), "title": h.title, "kind": h.kind });
        if h.kind != "page" { v["line"] = json!(h.line); }
        if h.kind == "text" { v["line_number"] = json!(h.at + 1); }
        let p = app.pages.iter().find(|p| p.id == h.page);
        if let Some(id) = h.shape && let Some(s) = p.and_then(|p| p.shapes.iter().find(|s| s.id == id)) {
            let r = if h.page == app.page().id { app.bounds(s) } else { extent(s) };
            v["shape"] = hex(id);
            for (k, n) in [("x", r.x), ("y", r.y), ("w", r.w), ("h", r.h)] { v[k] = json!(n.round()); }
        }
        v
    }).collect();
    Ok(json!({ "found": hits }))
}

/// A page, some shapes of it, or one value inside, exactly as it's saved.
fn read_json(app: &App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let p = &app.pages[i];
    // Through text, so 0.1 stays 0.1 and isn't widened to 0.10000000149.
    let raw = |r: serde_json::Result<String>| r.and_then(|t| serde_json::from_str::<Value>(&t)).map_err(|e| e.to_string());
    let want: Vec<Id> = a.get("shape").into_iter().chain(list(a, "shapes")).filter_map(id_in).collect();
    let mut v = if want.is_empty() { raw(serde_json::to_string(p))? } else {
        let got: Vec<Value> = want.iter().map(|id| raw(serde_json::to_string(&**p.shapes.iter().find(|s| s.id == *id).ok_or_else(|| format!("There's no shape {id} on “{}”", title_of(p)))?))).collect::<Result<_, _>>()?;
        if a.get("shape").is_some() && got.len() == 1 { got.into_iter().next().unwrap_or_default() } else { json!(got) }
    };
    let Some(at) = str_of(a, "at").filter(|t| !t.is_empty()) else { return Ok(v) };
    let at = if at.starts_with('/') { at.to_owned() } else { format!("/{at}") };
    if let Some(found) = v.pointer_mut(&at) { return Ok(found.take()); }
    // As far as it does go, and what there is from there.
    let mut good = at.as_str();
    while !good.is_empty() && v.pointer(good).is_none() { good = &good[..good.rfind('/').unwrap_or(0)]; }
    let has = match v.pointer(good) {
        Some(Value::Object(o)) => o.keys().cloned().collect::<Vec<_>>().join(", "),
        Some(Value::Array(l)) => format!("0 to {}", l.len().saturating_sub(1)),
        _ => "nothing further".into(),
    };
    Err(format!("There's nothing at {at}. {} has {has}", if good.is_empty() { "The top" } else { good }))
}

// Shapes.

const KINDS: [&str; 20] = ["box", "ellipse", "diamond", "triangle", "text", "note", "math", "graph", "table", "chart", "card", "board", "arrow", "line", "pen", "marker", "cover", "web", "video", "image"];

fn style(a: &Value, mut s: Style) -> Result<Style, String> {
    if let Some(i) = color(a)? { s.ink = i; }
    if let Some(f) = named(a, "fill", &[("none", Fill::None), ("tint", Fill::Tint), ("solid", Fill::Solid)])? { s.fill = f; }
    if let Some(z) = named(a, "size", &[("S", Size::S), ("M", Size::M), ("L", Size::L), ("XL", Size::XL)])? { s.size = z; }
    if let Some(d) = flag(a, "dashed") { s.dashed = d; }
    Ok(s)
}

fn rows(a: &Value) -> Option<Vec<Vec<String>>> {
    let say = |c: &Value| c.as_str().map_or_else(|| if c.is_null() { String::new() } else { c.to_string() }, str::to_owned);
    let r: Vec<Vec<String>> = list(a, "rows").iter().take(200).map(|r| r.as_array().map_or_else(|| vec![say(r)], |r| r.iter().take(52).map(say).collect())).collect();
    let n = r.iter().map(Vec::len).max().filter(|n| *n > 0)?;
    Some(r.into_iter().map(|mut r| { r.resize(n, String::new()); r }).collect())
}

fn task_in(v: &Value) -> Result<Task, String> {
    let mut t = Task::new(v.as_str().or_else(|| str_of(v, "text")).unwrap_or_default().trim());
    if t.text.is_empty() { return Err("A task needs “text”".into()); }
    set_task(&mut t, v, true)?;
    Ok(t)
}

fn set_task(t: &mut Task, v: &Value, new: bool) -> Result<(), String> {
    if !new && let Some(s) = str_of(v, "text") { t.text = s.trim().to_owned(); }
    if let Some(s) = str_of(v, "note") { t.note = s.to_owned(); }
    if let Some(s) = str_of(v, "due") { t.due = if s.trim().is_empty() || s == "none" { None } else { Some(day(s, kanban::today())?) }; }
    if let Some(i) = color(v)? { t.ink = i; }
    Ok(())
}

fn lanes_in(a: &Value) -> Result<Option<Vec<Lane>>, String> {
    let ls = list(a, "lanes");
    if ls.is_empty() { return Ok(None); }
    let n = ls.len();
    ls.iter().enumerate().map(|(i, l)| {
        let name = l.as_str().or_else(|| str_of(l, "name")).unwrap_or("Lane").to_owned();
        let done = flag(l, "done").unwrap_or_else(|| i + 1 == n && name.to_lowercase().contains("done"));
        let ink = color(l)?.unwrap_or(if done { Ink::Green } else { [Ink::Grey, Ink::Blue, Ink::Violet, Ink::Orange][i.min(3)] });
        Ok(Lane { name, ink, done, tasks: list(l, "tasks").iter().map(task_in).collect::<Result<_, String>>()? })
    }).collect::<Result<_, String>>().map(Some)
}

/// Writes what's given into a shape. What isn't stays as it is.
fn fill_in(s: &mut Shape, a: &Value) -> Result<(), String> {
    let text = str_of(a, "text").map(str::to_owned);
    match &mut s.kind {
        Kind::Geo { label: t, .. } | Kind::Text { src: t } | Kind::Note { src: t } | Kind::Plot { src: t, .. } | Kind::Line { label: t, .. } => if let Some(new) = text { *t = new; },
        Kind::Math { src } => if let Some(new) = text { *src = new.trim().trim_matches('$').trim().to_owned(); },
        Kind::Card { front, back, .. } => {
            if let Some(new) = text { *front = new; }
            if let Some(b) = str_of(a, "back") { *back = b.to_owned(); }
        }
        Kind::Sheet { name, cols, cells } => {
            if let Some(new) = text { *name = new; }
            if let Some(r) = rows(a) {
                // Wide enough for the longest thing in each column.
                *cols = (0..r[0].len()).map(|c| r.iter().map(|r| r[c].chars().count()).max().map_or(80.0, |n| (n as f32 * 7.4 + 24.0).clamp(72.0, 260.0))).collect();
                *cells = r;
            }
            [s.w, s.h] = grid::size(cols, cells);
        }
        Kind::Kanban { name, lanes } => {
            if let Some(new) = text { *name = new; }
            if let Some(l) = lanes_in(a)? { *lanes = l; }
            s.w = kanban::size(lanes)[0];
        }
        Kind::Chart { look, .. } => if let Some(l) = named(a, "look", &[("bars", Bars::Bar), ("lines", Bars::Line), ("pie", Bars::Pie)])? { *look = l; },
        Kind::Image { name, .. } | Kind::Video { name, .. } | Kind::Sound { name, .. } => if let Some(new) = text { *name = new; },
        Kind::Hide { hint, .. } => if let Some(new) = text { *hint = new; },
        Kind::Web { title, .. } => {
            if let Some(u) = str_of(a, "url").map(str::to_owned) { s.kind = media::link_kind(web::link(&u, true).ok_or_else(|| format!("“{u}” isn't a link"))?); }
            else if let Some(new) = text { *title = new; }
        }
        Kind::Draw { .. } | Kind::Cover { .. } | Kind::Mark { .. } | Kind::Pdf { .. } => {}
    }
    s.style = style(a, s.style)?;
    if let Some(x) = num(a, "x")? { s.x = x; }
    if let Some(y) = num(a, "y")? { s.y = y; }
    let least = match s.kind { Kind::Plot { .. } | Kind::Chart { .. } => [240.0, 200.0], Kind::Note { .. } | Kind::Card { .. } => [80.0, 48.0], _ => [12.0, 12.0] };
    if !matches!(s.kind, Kind::Sheet { .. } | Kind::Kanban { .. } | Kind::Math { .. } | Kind::Draw { .. }) {
        if let Some(w) = num(a, "w")? { s.w = w.max(least[0]); }
        if let Some(h) = num(a, "h")? { s.h = h.max(least[1]); }
    }
    Ok(())
}

/// A picture, video or website, from a link or a file on this machine.
fn media(a: &Value, store: Option<&Store>) -> Result<Shape, String> {
    let from = ["url", "path", "text"].iter().find_map(|k| str_of(a, k)).map(str::trim).filter(|s| !s.is_empty()).ok_or("“url” is missing: a link, or a file's full path")?;
    if from.starts_with('/') {
        let store = store.ok_or("There's nowhere to keep a file")?;
        let mut fail = None;
        let s = media::from_file(store, std::path::Path::new(from), &mut |from, file| fail = store.copy_film(&from, &file).err())?;
        return fail.map_or(Ok(s), |e| Err(format!("Couldn't copy {from}: {e}")));
    }
    let k = media::link_kind(web::link(from, true).ok_or_else(|| format!("“{from}” isn't a link or a file's full path"))?);
    let [w, h] = media::first_size(&k);
    Ok(Shape::new(k, 0.0, 0.0, w, h, Style::default()))
}

fn make(a: &Value, column: f32, store: Option<&Store>) -> Result<Shape, String> {
    let kind = str_of(a, "kind").unwrap_or("box");
    if matches!(kind, "web" | "website" | "link" | "youtube" | "film" | "video" | "image" | "picture") {
        let mut s = media(a, store)?;
        let ratio = s.h / s.w;
        let mut a = a.clone();
        if let Some(o) = a.as_object_mut() { for k in ["url", "text"] { o.remove(k); } }
        fill_in(&mut s, &a)?;
        if a.get("h").is_none_or(Value::is_null) { s.h = s.w * ratio; }
        return Ok(s);
    }
    let e = String::new;
    let plain = Style::default();
    let small = |ink, fill| Style { ink, fill, dashed: false, size: Size::S };
    let geo = |g| (Kind::Geo { geo: g, label: e() }, [0.0, 0.0], small(Ink::Ink, Fill::Tint));
    let (kind, [w, h], st) = match kind {
        "box" | "rect" | "rectangle" => geo(Geo::Rect),
        "ellipse" | "circle" => geo(Geo::Ellipse),
        "diamond" => geo(Geo::Diamond),
        "triangle" => geo(Geo::Triangle),
        "pill" => geo(Geo::Pill),
        "cylinder" | "database" => geo(Geo::Cylinder),
        "hexagon" => geo(Geo::Hexagon),
        "text" => (Kind::Text { src: e() }, [0.0, 0.0], plain),
        "note" => (Kind::Note { src: e() }, [240.0, 80.0], Style { ink: Ink::Yellow, ..plain }),
        "math" => (Kind::Math { src: e() }, [0.0, 0.0], plain),
        "graph" | "plot" => (Kind::Plot { src: e(), view: None }, graph::SIZE, plain),
        "table" | "sheet" => (grid::fresh("Table".into()), [0.0, 0.0], plain),
        "chart" => (Kind::Chart { sheet: a.get("of").and_then(id_in).ok_or("A chart needs “of”: the table it draws")?, look: Bars::Bar }, graph::SIZE, plain),
        "card" => (Kind::Card { front: e(), back: e(), sched: Default::default() }, [280.0, 110.0], plain),
        "board" | "kanban" => (kanban::fresh("Board"), kanban::size(&[Lane::default(), Lane::default(), Lane::default()]), plain),
        "cover" => (Kind::Cover { open: false }, [200.0, 40.0], plain),
        "pen" | "marker" => {
            let pts: Vec<P> = list(a, "points").iter().filter_map(|p| { let p = p.as_array()?; Some([p.first()?.as_f64()? as f32, p.get(1)?.as_f64()? as f32]) }).filter(|p| p[0].is_finite() && p[1].is_finite()).take(5000).collect();
            if pts.len() < 2 { return Err("Ink needs “points”: at least two [x, y]".into()); }
            (Kind::Draw { pts, marker: kind == "marker" }, [0.0, 0.0], plain)
        }
        k => return Err(format!("“kind” can be {}, not “{k}”", KINDS.join(", "))),
    };
    let mut s = Shape::new(kind, 0.0, 0.0, w, h, st);
    fill_in(&mut s, a)?;
    if let Kind::Geo { geo, label } = &s.kind {
        let [w, h] = box_size(label, *geo);
        if s.w < 13.0 { s.w = w; }
        if s.h < 13.0 { s.h = h; }
    }
    if let Kind::Text { src } = &s.kind && s.w == 0.0 && src.chars().count() > 60 { s.w = 420.0; }
    if flag(a, "in_text") == Some(true) && matches!(s.kind, Kind::Plot { .. } | Kind::Chart { .. }) { s.w = column; }
    Ok(s)
}

/// Adds shapes and changes ones there already. Boxes without a place that arrows join are laid out
/// as a flow, and anything else goes in the free space beside the page.
fn draw(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let want: Vec<Value> = if a.get("shapes").is_some() { list(a, "shapes").to_vec() } else { vec![a.clone()] };
    if want.is_empty() { return Err("“shapes” is empty".into()); }
    let across = named(a, "direction", &[("down", false), ("right", true)])?;
    let store = app.store.clone();
    let (out, n) = change(app, i, |p, size| {
        let mut refs: HashMap<String, Id> = HashMap::new();
        let (mut out, mut loose, mut set) = (Vec::new(), Vec::new(), Vec::new());
        let (lines, rest): (Vec<_>, Vec<_>) = want.iter().partition(|v| {
            let old = v.get("id").and_then(id_in).and_then(|id| p.shapes.iter().find(|s| s.id == id)).is_some_and(|s| matches!(s.kind, Kind::Line { .. }));
            old || matches!(str_of(v, "kind"), Some("arrow" | "line"))
        });
        let known = |p: &Page, v: &Value, refs: &HashMap<String, Id>, k: &str| -> Result<Option<Id>, String> {
            let Some(e) = v.get(k).filter(|e| !e.is_null()) else { return Ok(None) };
            if let Some(id) = e.as_str().and_then(|r| refs.get(r)) { return Ok(Some(*id)); }
            if let Some(s) = id_in(e).and_then(|id| p.shapes.iter().find(|s| s.id == id)) { return Ok(Some(s.id)); }
            // Or by what it says, when only one thing says it.
            let t = e.as_str().unwrap_or_default().trim().to_lowercase();
            let says: Vec<Id> = p.shapes.iter().filter(|s| !matches!(s.kind, Kind::Line { .. }) && s.text().trim().to_lowercase() == t).map(|s| s.id).collect();
            if let [id] = says[..] { Ok(Some(id)) } else { Err(format!("“{k}”: there's no shape {e}")) }
        };
        for v in rest {
            if let Some(id) = v.get("id").and_then(id_in) {
                let s = p.shapes.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("There's no shape {id} on “{}”", p.title))?;
                let s = Rc::make_mut(s);
                fill_in(s, v)?;
                s.rev = next_rev();
                out.push(json!({ "id": hex(id), "changed": true }));
                if let Some(r) = str_of(v, "ref") { refs.insert(r.into(), id); }
                continue;
            }
            // A chart may be of a table made in the same breath.
            let mut v = v.clone();
            if let Some(of) = str_of(&v, "of").and_then(|r| refs.get(r)) { v["of"] = hex(*of); }
            let mut s = make(&v, p.column().text_w(), store.as_ref())?;
            let id = s.id;
            if let Kind::Chart { sheet, .. } = s.kind && !p.shapes.iter().any(|s| s.id == sheet && matches!(s.kind, Kind::Sheet { .. })) { return Err("“of” isn't a table on this page".into()); }
            let name = str_of(&v, "ref").map(str::to_owned);
            if flag(&v, "in_text") == Some(true) {
                if s.w > p.column().text_w() && media::keeps(&s).is_some() { s.h *= p.column().text_w() / s.w; s.w = p.column().text_w(); }
                if !docks(&s.kind) { return Err("Only a graph, table, chart, board, picture, video or website can be set in the text. Leave out “in_text”".into()); }
                set.push(id);
            } else if v.get("x").is_none() && v.get("y").is_none() && !matches!(s.kind, Kind::Draw { .. }) { loose.push(id); }
            let mut told = json!({ "id": hex(id) });
            if let Some(r) = name { told["ref"] = json!(r); refs.insert(r, id); }
            out.push(told);
            p.shapes.push(Rc::new(s));
        }
        let mut turned = Vec::new();
        for v in lines {
            let (from, to) = (known(p, v, &refs, "from")?, known(p, v, &refs, "to")?);
            if from.is_some() && from == to { return Err("An arrow can't go from a shape to itself".into()); }
            if let Some(id) = v.get("id").and_then(id_in) {
                let s = p.shapes.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("There's no shape {id}"))?;
                let s = Rc::make_mut(s);
                fill_in(s, v)?;
                if let Kind::Line { from: f, to: t, bend, route, .. } = &mut s.kind {
                    if from.is_some() { *f = from; }
                    if to.is_some() { *t = to; }
                    if let Some(b) = num(v, "bend")? { (*route, *bend) = (Route::Curve, b); }
                    match str_of(v, "path") { Some("straight") => (*route, *bend) = (Route::Curve, 0.0), Some("elbow") => turned.push(id), _ => {} }
                }
                s.rev = next_rev();
                out.push(json!({ "id": hex(id), "changed": true }));
                continue;
            }
            let arrow = str_of(v, "kind") == Some("arrow");
            let ends = [num(v, "x")?, num(v, "y")?, num(v, "x2")?, num(v, "y2")?];
            if (from.is_none() && ends[..2].contains(&None)) || (to.is_none() && ends[2..].contains(&None)) { return Err("An arrow needs “from” and “to”, or “x”, “y”, “x2” and “y2”".into()); }
            let [x, y, x2, y2] = ends.map(|e| e.unwrap_or(0.0));
            let bend = num(v, "bend")?.unwrap_or(0.0);
            let elbow = bend == 0.0 && from.is_some() && to.is_some() && str_of(v, "path") != Some("straight");
            let kind = Kind::Line { arrow, from, to, bend, route: if elbow { Route::Down(0.5) } else { Route::Curve }, label: str_of(v, "text").or_else(|| str_of(v, "label")).unwrap_or_default().to_owned() };
            let s = Shape::new(kind, x, y, x2 - x, y2 - y, style(v, Style { ink: Ink::Grey, size: Size::S, ..Style::default() })?);
            out.push(json!({ "id": hex(s.id) }));
            if elbow { turned.push(s.id); }
            p.shapes.push(Rc::new(s));
        }
        arrange(p, &loose, across, size);
        // Laid out together, arrows know their way. The rest go whichever way has more room.
        for id in turned {
            let Some(Kind::Line { from: Some(a), to: Some(b), .. }) = p.shapes.iter().find(|s| s.id == id).map(|s| s.kind.clone()) else { continue };
            if loose.contains(&a) && loose.contains(&b) { continue; }
            let at = |id| p.shapes.iter().find(|s| s.id == id).map_or_else(Rect::default, |s| size(s));
            let to = lean(at(a), at(b));
            if let Some(s) = p.shapes.iter_mut().find(|s| s.id == id) && let Kind::Line { route, .. } = &mut Rc::make_mut(s).kind { *route = to; }
        }
        for id in set {
            if !p.note.is_empty() { p.note.push_str("\n\n"); }
            p.note.push_str(&format!("[[{id}]]"));
        }
        let n = out.len();
        Ok((out, n))
    })?;
    app.tell_agent(i, &format!("{n} shape{}", if n == 1 { "" } else { "s" }));
    Ok(json!({ "page": hex(app.pages[i].id), "shapes": out }))
}

/// Finds room for shapes that weren't given a place.
fn arrange(p: &mut Page, loose: &[Id], across: Option<bool>, size: &dyn Fn(&Shape) -> Rect) {
    if loose.is_empty() { return; }
    let is_new: HashSet<Id> = loose.iter().copied().collect();
    let placed = Page { shapes: p.shapes.iter().filter(|s| !is_new.contains(&s.id)).cloned().collect(), ..p.clone() };
    let mut at = flow::free_spot(&placed, size);
    let index: HashMap<Id, usize> = loose.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let ties: Vec<(Id, usize, usize)> = p.shapes.iter().filter_map(|s| if let Kind::Line { from: Some(a), to: Some(b), .. } = s.kind { Some((s.id, *index.get(&a)?, *index.get(&b)?)) } else { None }).collect();
    let mut put: HashMap<Id, P> = HashMap::new();
    let mut bow: HashMap<Id, (Route, f32)> = HashMap::new();
    let boxes: Vec<Rect> = loose.iter().map(|id| p.shapes.iter().find(|s| s.id == *id).map_or_else(Rect::default, |s| extent(s))).collect();
    let tied: Vec<usize> = (0..loose.len()).filter(|i| ties.iter().any(|t| t.1 == *i || t.2 == *i)).collect();
    if !tied.is_empty() {
        let back: HashMap<usize, usize> = tied.iter().enumerate().map(|(k, i)| (*i, k)).collect();
        let links: Vec<(usize, usize)> = ties.iter().map(|t| (back[&t.1], back[&t.2])).collect();
        let (spots, bends) = flow::layout(&tied.iter().map(|&i| [boxes[i].w, boxes[i].h]).collect::<Vec<_>>(), &links, across.unwrap_or(false), 0.0);
        let mut low = 0.0f32;
        for (&i, s) in tied.iter().zip(&spots) { put.insert(loose[i], [at[0] + s[0], at[1] + s[1]]); low = low.max(s[1] + boxes[i].h); }
        for (t, b) in ties.iter().zip(bends) { bow.insert(t.0, b); }
        at[1] += low + 56.0;
    }
    for (i, id) in loose.iter().enumerate().filter(|(i, _)| !tied.contains(i)) { put.insert(*id, at); at[1] += boxes[i].h + 28.0; }
    for s in &mut p.shapes {
        if let Some(at) = put.get(&s.id) { let s = Rc::make_mut(s); [s.x, s.y] = *at; }
        if let Some(b) = bow.get(&s.id) && let Kind::Line { bend, route, .. } = &mut Rc::make_mut(s).kind && *bend == 0.0 && !route.is_curve() { (*route, *bend) = *b; }
    }
}

fn build_flow(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let src = words(a, "flow")?;
    if let Some(kind) = flow::other_kind(&src) {
        // Sequences, mind maps and the rest are drawn in the text, where every kind of Mermaid is.
        let block = format!("```mermaid\n{}\n```", src.trim().trim_start_matches("```mermaid").trim_end_matches("```").trim());
        let v = change(app, i, |p, _| { if !p.note.is_empty() { p.note.push_str("\n\n"); } p.note.push_str(&block); Ok(json!({ "page": hex(p.id), "in_text": true, "diagram": kind, "boxes": [], "arrows": [] })) })?;
        app.tell_agent(i, &format!("a {kind}"));
        return Ok(v);
    }
    let mut f = Flow::read(&src)?;
    if let Some(r) = named(a, "direction", &[("down", false), ("right", true)])? { f.across = r; }
    let (x, y) = (num(a, "x")?, num(a, "y")?);
    let v = change(app, i, |p, size| {
        let free = flow::free_spot(p, size);
        let new = f.shapes([x.unwrap_or(free[0]), y.unwrap_or(free[1])]);
        let boxes: Vec<Value> = new[..f.nodes.len()].iter().zip(&f.nodes).map(|(s, n)| json!({ "id": hex(s.id), "ref": n.key, "text": n.label })).collect();
        let arrows: Vec<Value> = new[f.nodes.len()..].iter().map(|s| hex(s.id)).collect();
        p.shapes.extend(new.into_iter().map(Rc::new));
        Ok(json!({ "page": hex(p.id), "boxes": boxes, "arrows": arrows }))
    })?;
    app.tell_agent(i, &format!("a flow of {} boxes", f.nodes.len()));
    Ok(v)
}

fn ids(a: &Value) -> Vec<Id> { list(a, "ids").iter().filter_map(id_in).collect() }

fn tidy(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let ids = ids(a);
    let n = change(app, i, |p, size| Ok(flow::tidy(p, &ids, size)))?;
    Ok(json!({ "moved": n }))
}

fn remove(app: &mut App, a: &Value) -> Res {
    let i = page_at(app, a.get("page"))?;
    let gone: HashSet<Id> = ids(a).into_iter().collect();
    if gone.is_empty() { return Err("“ids” is missing: the shapes to take away".into()); }
    let n = change(app, i, |p, _| {
        let was = p.shapes.len();
        // An arrow with nothing left at one end goes with it.
        p.shapes.retain(|s| !gone.contains(&s.id) && !matches!(s.kind, Kind::Line { from, to, .. } if [from, to].into_iter().flatten().any(|e| gone.contains(&e))));
        if p.shapes.len() == was { return Err(format!("None of those are on “{}”", title_of(p))); }
        p.note = p.note.lines().filter(|l| embed(l).is_none_or(|id| !gone.contains(&id))).collect::<Vec<_>>().join("\n");
        Ok(was - p.shapes.len())
    })?;
    Ok(json!({ "removed": n }))
}

// Tasks.

fn task_told(t: &Task) -> Value {
    let mut v = json!({ "id": hex(t.id), "text": t.text });
    if !t.note.is_empty() { v["note"] = json!(t.note); }
    if let Some(d) = t.due { v["due"] = json!(d.to_string()); }
    if t.ink != Ink::Ink { v["color"] = json!(t.ink.name().to_lowercase()); }
    v
}

fn list_tasks(app: &App, a: &Value) -> Res {
    let only = match a.get("page") { Some(v) if !v.is_null() => Some(app.pages[page_at(app, Some(v))?].id), _ => None };
    let (all, lane) = (flag(a, "done").unwrap_or(false), str_of(a, "lane").map(str::to_lowercase));
    let found: Vec<Value> = app.tasks_found().into_iter()
        .filter(|f| only.is_none_or(|p| p == f.at.0) && (all || lane.is_some() || !f.lane.done) && lane.as_ref().is_none_or(|l| f.lane.name.to_lowercase() == *l))
        .map(|f| { let mut v = task_told(f.task); v["lane"] = json!(f.lane.name); v["page"] = json!(title_of(f.page)); v["board"] = hex(f.at.1); if f.lane.done { v["done"] = json!(true); } v }).collect();
    let boards: Vec<Value> = app.boards().into_iter().filter(|b| only.is_none_or(|p| p == b.0.0))
        .map(|(at, p, name, lanes)| json!({ "id": hex(at.1), "name": name, "page": title_of(p), "lanes": lanes.iter().map(|l| &l.name).collect::<Vec<_>>() })).collect();
    Ok(json!({ "today": kanban::today().to_string(), "tasks": found, "boards": boards }))
}

fn lane_at(lanes: &[Lane], v: Option<&Value>) -> Result<Option<usize>, String> {
    let Some(want) = v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let w = want.to_lowercase();
    lanes.iter().position(|l| l.name.to_lowercase() == w).or_else(|| lanes.iter().position(|l| l.name.to_lowercase().starts_with(&w)))
        .map(Some).ok_or_else(|| format!("There's no lane “{want}”. There's {}", lanes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", ")))
}

fn lanes_mut(p: &mut Page, id: Id) -> Option<&mut Vec<Lane>> {
    let s = Rc::make_mut(p.shapes.iter_mut().find(|s| s.id == id)?);
    s.rev = next_rev();
    if let Kind::Kanban { lanes, .. } = &mut s.kind { Some(lanes) } else { None }
}

fn add_task(app: &mut App, a: &Value) -> Res {
    let task = task_in(a)?;
    let boards = app.boards();
    let want = a.get("board").filter(|v| !v.is_null());
    let on = match a.get("page") { Some(v) if !v.is_null() => Some(app.pages[page_at(app, Some(v))?].id), _ => None };
    let at = match want {
        Some(v) => {
            let name = v.as_str().unwrap_or_default().trim().to_lowercase();
            Some(boards.iter().find(|b| id_in(v) == Some(b.0.1) || b.2.to_lowercase() == name).map(|b| b.0).ok_or_else(|| format!("There's no board {v}. There's {}", boards.iter().map(|b| format!("“{}”", b.2)).collect::<Vec<_>>().join(", ")))?)
        }
        None => match on {
            Some(p) => Some(boards.iter().find(|b| b.0.0 == p).map(|b| b.0).ok_or("That page has no board. Draw one first with kind board")?),
            // The open page's, or else whichever there is.
            None => boards.iter().find(|b| b.0.0 == app.page().id).or(boards.first()).map(|b| b.0),
        },
    };
    let at = at.unwrap_or_else(|| {
        let (p, at) = kanban::task_page();
        app.dirty.insert(p.id);
        app.pages.push(p);
        at
    });
    let i = app.pages.iter().position(|p| p.id == at.0).ok_or("That page is gone")?;
    let (id, text) = (task.id, task.text.clone());
    let lane = change(app, i, |p, _| {
        let lanes = lanes_mut(p, at.1).ok_or("That board is gone")?;
        let k = lane_at(lanes, a.get("lane"))?.unwrap_or(0);
        let l = lanes.get_mut(k).ok_or("That board has no lanes")?;
        l.tasks.push(task);
        Ok(l.name.clone())
    })?;
    app.tell_agent(i, &format!("“{text}” to {lane}"));
    Ok(json!({ "id": hex(id), "lane": lane, "page": title_of(&app.pages[i]), "board": hex(at.1) }))
}

fn update_task(app: &mut App, a: &Value) -> Res {
    let v = a.get("task").filter(|v| !v.is_null()).ok_or("“task” is missing: its id, or its text")?;
    let name = v.as_str().unwrap_or_default().trim().to_lowercase();
    let found = app.tasks_found();
    let hits: Vec<_> = match found.iter().find(|f| Some(f.task.id) == id_in(v)) {
        Some(f) => vec![f],
        None => { let same: Vec<_> = found.iter().filter(|f| f.task.text.to_lowercase() == name).collect(); if same.is_empty() && !name.is_empty() { found.iter().filter(|f| f.task.text.to_lowercase().contains(&name)).collect() } else { same } }
    };
    let [f] = hits[..] else { return Err(if hits.is_empty() { format!("There's no task {v}") } else { format!("More than one task says that: {}", hits.iter().map(|f| format!("“{}” ({})", f.task.text, f.task.id)).collect::<Vec<_>>().join(", ")) }) };
    let (at, id) = (f.at, f.task.id);
    let i = app.pages.iter().position(|p| p.id == at.0).ok_or("That page is gone")?;
    let gone = flag(a, "delete") == Some(true);
    let said = change(app, i, |p, _| {
        let lanes = lanes_mut(p, at.1).ok_or("That board is gone")?;
        let to = match flag(a, "done") {
            Some(d) => Some(lanes.iter().position(|l| l.done == d).ok_or("That board has no lane for that")?),
            None => lane_at(lanes, a.get("lane"))?,
        };
        let (from, k) = lanes.iter().enumerate().find_map(|(i, l)| Some((i, l.tasks.iter().position(|t| t.id == id)?))).ok_or("That task is gone")?;
        if gone { lanes[from].tasks.remove(k); return Ok(json!({ "deleted": true })); }
        set_task(&mut lanes[from].tasks[k], a, false)?;
        if lanes[from].tasks[k].text.is_empty() { return Err("A task needs some words".into()); }
        let lane = to.unwrap_or(from);
        if lane != from { let t = lanes[from].tasks.remove(k); lanes[lane].tasks.push(t); }
        let mut v = task_told(lanes[lane].tasks.iter().find(|t| t.id == id).ok_or("That task is gone")?);
        v["lane"] = json!(lanes[lane].name);
        Ok(v)
    })?;
    Ok(said)
}

// The same operations, described for whoever calls them.

pub struct Op { pub name: &'static str, pub about: &'static str, pub reads: bool, pub takes: fn() -> Value }

fn takes(must: &[&str], props: Value) -> Value { json!({ "type": "object", "properties": props, "required": must, "additionalProperties": false }) }
fn page_prop() -> Value { json!({ "type": "string", "description": "Page id or title. Leave out for the page that's open." }) }
fn colors() -> Value { json!({ "type": "string", "enum": ["ink", "grey", "blue", "green", "red", "orange", "violet", "yellow"] }) }

fn task_props() -> Value {
    json!({
        "text": { "type": "string" }, "note": { "type": "string", "description": "More about it. Markdown and LaTeX." },
        "due": { "type": "string", "description": "2026-05-01, today, tomorrow, friday, +3 (days), or none" }, "color": colors(),
        "lane": { "type": "string", "description": "Lane name, such as To do, Doing or Done" },
    })
}

fn shape_props() -> Value {
    json!({
        "id": { "type": "string", "description": "Change this shape instead of adding one. Only what's given changes." },
        "ref": { "type": "string", "description": "A name of my choosing, for from, to and of in this same call" },
        "kind": { "type": "string", "enum": KINDS },
        "text": { "type": "string", "description": "What it says. Text with $LaTeX$ in it works in box, text, note, card. math is LaTeX alone. graph is one curve, slider or point a line, such as y = a sin(x), a = 2, (1, a). For a table, board or arrow it's the name or label." },
        "url": { "type": "string", "description": "For web, video and image: a link (YouTube and Vimeo play on the page, other sites show their title and picture), or the full path of a file on this machine, which is copied in" },
        "back": { "type": "string", "description": "The other side of a card" },
        "from": { "type": "string", "description": "Where an arrow or line starts: a ref, an id, or the words in a box" },
        "to": { "type": "string", "description": "Where it ends" },
        "x": { "type": "number", "description": "Leave x and y out to have shapes placed: joined boxes are laid out as a flow" }, "y": { "type": "number" },
        "x2": { "type": "number", "description": "End of an arrow that isn't tied to a shape" }, "y2": { "type": "number" },
        "w": { "type": "number" }, "h": { "type": "number" },
        "color": colors(), "fill": { "type": "string", "enum": ["none", "tint", "solid"] }, "size": { "type": "string", "enum": ["S", "M", "L", "XL"], "description": "Stroke and type size" },
        "dashed": { "type": "boolean" }, "bend": { "type": "number", "description": "Makes an arrow a curve that bows sideways this far" },
        "path": { "type": "string", "enum": ["elbow", "straight"], "description": "Arrows between shapes run in right angles unless this is straight" },
        "rows": { "type": "array", "items": { "type": "array", "items": {} }, "description": "A table's cells, headings first. =SUM(B2:B4) and the like work." },
        "of": { "type": "string", "description": "The table a chart draws" }, "look": { "type": "string", "enum": ["bars", "lines", "pie"] },
        "lanes": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "done": { "type": "boolean" }, "tasks": { "type": "array", "items": { "type": "object", "properties": task_props(), "required": ["text"] } } }, "required": ["name"] }, "description": "A board's lanes, left to right" },
        "points": { "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": "Ink, as [x, y] points" },
        "in_text": { "type": "boolean", "description": "Set a graph, table, chart, board, picture, video or website at the end of the page's text instead of beside it" },
    })
}

pub const OPS: [Op; 20] = [
    Op { name: "list_pages", about: "List my Pentine pages, latest first, with ids, folders and open task counts.", reads: true, takes: || takes(&[], json!({ "query": { "type": "string", "description": "Only titles or folders with this in them" } })) },
    Op { name: "read_page", about: "Read a page: its text as Markdown, and every shape on it with id, kind, words, position, and what each arrow joins. Use see to look at it.", reads: true, takes: || takes(&[], json!({ "page": page_prop() })) },
    Op { name: "create_page", about: "Make a new page. Doesn't open it on screen: use open_page for that.", reads: false, takes: || takes(&["title"], json!({ "title": { "type": "string" }, "text": { "type": "string", "description": "Markdown with $LaTeX$, $$ blocks, ```mermaid```, `question :: answer` flashcards, `[[Page name]]` links to other pages and `{{words}}` to recall" }, "folder": { "type": "string" }, "template": { "type": "string", "enum": seed::TEMPLATES.map(|t| t.0) } })) },
    Op { name: "write_text", about: "Write in a page's text column. A line with only [[shape id]] sets that graph, table, chart or board in the text there.", reads: false, takes: || takes(&["text"], json!({ "page": page_prop(), "text": { "type": "string" }, "how": { "type": "string", "enum": ["append", "replace", "prepend", "edit"], "description": "append unless given. edit swaps the words in find for text." }, "find": { "type": "string" } })) },
    Op { name: "build_flow", about: "Draw a workflow from text and lay it out: boxes, decisions and arrows. The quickest way to draw a diagram. One chain a line: `Start([Start]) -> Read -> ok?{Understood?}` then `ok? -> Done([Done]): yes` and `ok? -> Read: no`. Mermaid flowcharts work too. [box], {decision}, ([rounded]), :::green colours a box.", reads: false, takes: || takes(&["flow"], json!({ "page": page_prop(), "flow": { "type": "string" }, "direction": { "type": "string", "enum": ["down", "right"] }, "x": { "type": "number", "description": "Leave out to put it in free space beside the page" }, "y": { "type": "number" } })) },
    Op { name: "draw", about: "Add shapes, arrows, graphs, tables, charts, flashcards, kanban boards, pictures, videos and websites to a page, or change ones by id. Arrows follow the shapes they join. All of a call is one step to undo.", reads: false, takes: || takes(&["shapes"], json!({ "page": page_prop(), "shapes": { "type": "array", "items": { "type": "object", "properties": shape_props(), "additionalProperties": false } }, "direction": { "type": "string", "enum": ["down", "right"], "description": "Which way boxes without a place run" } })) },
    Op { name: "tidy", about: "Lay a workflow out again so nothing overlaps and arrows cross as little as they can.", reads: false, takes: || takes(&[], json!({ "page": page_prop(), "ids": { "type": "array", "items": { "type": "string" }, "description": "Only these. Everything joined by arrows otherwise." } })) },
    Op { name: "remove", about: "Take shapes off a page by id. Arrows to them go too.", reads: false, takes: || takes(&["ids"], json!({ "page": page_prop(), "ids": { "type": "array", "items": { "type": "string" } } })) },
    Op { name: "delete_page", about: "Delete a whole page. Its file moves to Pentine's deleted folder. Only when I ask for it.", reads: false, takes: || takes(&["page"], json!({ "page": { "type": "string" } })) },
    Op { name: "list_tasks", about: "Every open task on every kanban board, with its lane, due date and page, and the boards there are.", reads: true, takes: || takes(&[], json!({ "page": { "type": "string", "description": "Only this page's" }, "lane": { "type": "string" }, "done": { "type": "boolean", "description": "Finished ones too" } })) },
    Op { name: "add_task", about: "Add a task to a kanban board. Without a board or page it goes on the open page's board, or the first there is, and makes one if there's none.", reads: false, takes: || { let mut p = task_props(); p["board"] = json!({ "type": "string", "description": "Board id or name" }); p["page"] = json!({ "type": "string" }); takes(&["text"], p) } },
    Op { name: "update_task", about: "Move a task to another lane, finish it, change its words, note, due date or colour, or delete it.", reads: false, takes: || { let mut p = task_props(); p["task"] = json!({ "type": "string", "description": "Task id, or its text" }); p["done"] = json!({ "type": "boolean", "description": "Move it to the finished lane, or back" }); p["delete"] = json!({ "type": "boolean" }); takes(&["task"], p) } },
    Op { name: "search", about: "Find words anywhere in my pages, best answers first: titles, text, shapes, tables, tasks, links and files. Gives page and shape ids and where each is. The quickest way to get to something: use it before reading whole pages.", reads: true, takes: || takes(&["query"], json!({ "query": { "type": "string", "description": "Every word has to be there. \"In quotes\" is a phrase." }, "page": { "type": "string", "description": "Only this page" }, "kind": { "type": "string", "description": "Only page (titles), text, or a kind of shape such as note, table, board or video" }, "limit": { "type": "integer", "description": "40 unless given" } })) },
    Op { name: "read_json", about: "A page's JSON exactly as it's saved, or only some shapes, or one value inside by JSON pointer. For everything read_page leaves out: points of ink, styles, camera, review dates.", reads: true, takes: || takes(&[], json!({ "page": page_prop(), "shape": { "type": "string", "description": "Only this shape" }, "shapes": { "type": "array", "items": { "type": "string" } }, "at": { "type": "string", "description": "A JSON pointer, such as /shapes/0/kind or /note" } })) },
    Op { name: "open_page", about: "Show a page, a shape on it, the tasks view, or the page as slides in the Pentine window I'm looking at.", reads: false, takes: || takes(&[], json!({ "page": page_prop(), "shape": { "type": "string", "description": "Go to this shape and pick it" }, "view": { "type": "string", "enum": ["page", "slides", "tasks", "list", "calendar"], "description": "slides presents the page full screen" }, "slide": { "type": "integer", "description": "Which slide to go to, from 1" } })) },
    Op { name: "bring_in", about: "Bring a file on this computer into Pentine: a PDF to read, highlight and make cards from, a Markdown file, or a deck from Anki (.apkg, .colpkg) with its pictures and schedule. Bringing a deck in again changes its cards and adds new ones.", reads: false, takes: || takes(&["file"], json!({ "file": { "type": "string", "description": "Its whole path" } })) },
    Op { name: "save_cards", about: "Save flashcards as a deck for Anki, with their pictures, schedule and past answers.", reads: true, takes: || takes(&["file"], json!({ "file": { "type": "string", "description": "Where to, ending in .apkg" }, "page": { "type": "string", "description": "Only this page's cards. Every page's otherwise." } })) },
    Op { name: "list_plugins", about: "The blocks plugins add to a page's text (equations solved in steps, unit circle, charts, tables, timelines, flow charts and so on), each with an example to change and put in with write_text, and the functions they add to graphs and tables. Ask for one plugin to get its code, or for the guide to write a new one.", reads: true, takes: || takes(&[], json!({ "plugin": { "type": "string", "description": "Only this one, with its code" }, "guide": { "type": "boolean", "description": "How plugins are written, in full" } })) },
    Op { name: "save_plugin", about: "Write a plugin: one JavaScript file that adds blocks, functions or symbols. It's run and everything in it drawn once first, and it isn't kept if that fails. Saving one with the same name changes it. Read the guide from list_plugins before writing one.", reads: false, takes: || takes(&["code"], json!({ "code": { "type": "string" }, "plugin": { "type": "string", "description": "The id to keep it as. Its name otherwise." }, "try": { "type": "boolean", "description": "Only check it" } })) },
    Op { name: "remove_plugin", about: "Take away a plugin of mine. Its file moves to Pentine's deleted folder. Only when I ask for it.", reads: false, takes: || takes(&["plugin"], json!({ "plugin": { "type": "string", "description": "Id or name" } })) },
];
