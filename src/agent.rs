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
    if plug::each(|p| p.id == id && !p.own).contains(&true) { return Err(format!("“{id}” came with Canvas. Turn it off in Settings, Plugins instead")); }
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
    Ok(json!({ "deleted": title, "kept_in": "the deleted folder in Canvas's data" }))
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
