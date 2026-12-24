//! Pentine: pages where text, ink, graphs, tables and flashcards share one board, for learning
//! things. See the README for what it does and how to run it headlessly.

#![forbid(unsafe_code)]

mod agent;
mod anki;
mod app;
#[cfg(test)]
mod bench;
mod block;
mod board;
mod calc;
mod cli;
mod deck;
mod eye;
mod film;
mod find;
mod flow;
mod focus;
mod fonts;
mod gallery;
mod geom;
mod glance;
mod graph;
mod grid;
mod hand;
mod hide;
mod kanban;
mod laser;
mod lens;
mod link;
mod map;
mod mcp;
mod media;
mod model;
mod paper;
mod part;
mod past;
mod pics;
mod pdf;
mod plot;
mod plug;
mod port;
mod progress;
mod refs;
mod script;
mod seed;
mod select;
mod settings;
mod side;
mod sound;
mod srs;
mod store;
mod studio;
mod study;
mod symbols;
mod sync;
mod talk;
#[cfg(test)]
mod tests;
mod theme;
mod ui;
mod web;
mod within;
mod write;

use rune::{AppSpec, Tx, Waker};

use app::App;
use model::Kind;
use store::Store;

/// My settings and themes, and a line for each theme that can't be used.
fn dress(app: &mut App, store: &Store) -> Vec<String> {
    let (themes, odd) = store.themes();
    (app.prefs, app.themes) = (store.prefs(), themes);
    plug::set_up(Some(store.plugins()), &app.prefs.off);
    app.read_desktop();
    app.reviews = store.reviews();
    app.focus.log = store.focus();
    odd
}

/// The saved pages, or the starter ones the first time.
fn open(store: Store) -> App {
    let (mut pages, bad) = store.load();
    let kept = store.clone();
    let first = pages.is_empty() && bad.is_empty();
    if first { pages = seed::pages(); }
    let mut app = App::new(pages, Some(store));
    let odd = dress(&mut app, &kept);
    app.fit_soon = first;
    if first { app.touch_all(); }
    app.problem = bad.into_iter().chain(odd).next();
    app
}

/// Everything as it's saved, for changing or drawing without a window.
fn app_from(store: &Store) -> Result<App, String> { Ok(open(store.clone())) }

fn init() -> App {
    // Rune's headless flags draw the first-run pages, or those in $PENTINE_HOME, and save nothing.
    let headless = std::env::args().skip(1).any(|a| a.starts_with("--"));
    if headless {
        let store = crate::store::home_override().and_then(|_| Store::open().ok());
        let kept = store.as_ref().map(|s| s.load().0);
        let mut app = App::new(kept.filter(|p| !p.is_empty()).unwrap_or_else(seed::pages), None);
        if let Some(s) = store { dress(&mut app, &s); }
        app.fit_soon = true;
        return app;
    }
    match Store::open() {
        Ok(store) => {
            let mut app = open(store);
            // From `pentine open`.
            let from = |k: &str| std::env::var(k).ok();
            if let Some(id) = from("PENTINE_OPEN").and_then(|v| v.parse().ok()) { app.open_id(id); }
            let mode = match from("PENTINE_VIEW").as_deref() { Some("tasks") => Some(kanban::Mode::Lanes), Some("list") => Some(kanban::Mode::List), Some("calendar") => Some(kanban::Mode::Month), _ => None };
            if let Some(m) = mode { app.show_tasks(None); if let Some(t) = &mut app.tasks { t.mode = m; } }
            if from("PENTINE_VIEW").as_deref() == Some("slides") { app.talk_soon = Some(from("PENTINE_SLIDE").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1) - 1); }
            app
        }
        Err(e) => {
            let mut app = App::new(seed::pages(), None);
            app.problem = Some(format!("Nothing will be saved: {e}"));
            app
        }
    }
}

fn setup(s: &mut App, wake: Waker) { s.setup(wake); }

const FRAME: std::time::Duration = std::time::Duration::from_millis(8);

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    if let Some(wait) = s.autosave(now) {
        tx.wake_after(std::time::Duration::from_secs_f64(wait));
    }
    s.tell(tx);
    let mut changed = s.math.changed();
    let shown = s.unveil(changed, tx);
    // Formulas out of view may have grown too.
    if changed { s.whole.set(2); s.settling.set(s.settling.get().max(1)); }
    if s.pics.came() { s.settling.set(3); changed = true; }
    if s.settle() {
        // Sizes measured by one frame place things in the next.
        tx.instant();
        tx.wake_after(FRAME);
        changed = true;
    }
    if let Some((_, until)) = &mut s.said {
        let end = *until.get_or_insert(now + 4.0);
        if now >= end { s.said = None; changed = true; } else { tx.wake_after(std::time::Duration::from_secs_f64(end - now)); }
    }
    changed |= s.redraw_typed(changed, tx) | shown;
    changed |= s.roll_on(tx);
    changed |= focus::poll(s, tx);
    changed |= sound::poll(s, tx);
    sync::poll(s, now, tx);
    changed |= s.talk_on(tx);
    if s.edge != 0.0 {
        let mut cam = s.cam();
        cam.y += s.edge * 0.4;
        s.set_cam(cam);
        tx.instant();
        tx.wake_after(FRAME);
        changed = true;
    }
    if s.play(now) {
        tx.instant();
        tx.wake_after(FRAME);
        changed = true;
    }
    if s.fit_soon && s.pane.get()[0] > 0.0 && s.tops().is_some() {
        s.fit_soon = false;
        s.frame_page();
        if let Some(i) = s.show.take() { s.show_block(i); }
        tx.instant();
        changed = true;
    }
    changed
}

fn save(s: &mut App, _: &mut Tx) {
    s.finish_edit();
    focus::leave(s);
    s.finish_take();
    s.save();
}

/// The first shape of a kind on the open page.
fn first(s: &App, f: fn(&Kind) -> bool) -> Option<model::Id> { s.page().shapes.iter().find(|x| f(&x.kind)).map(|x| x.id) }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::main(&args) { std::process::exit(code); }
    let app = rune::App::new(spec());
    let _ = link::APP.set(app.handle());
    app.app_id("pentine").titlebar(rune::Titlebar::new(theme::BAR))
        .on_key_capture(ui::on_key).on_key_up_capture(ui::on_key_up)
        .on_focus(|s, on, _| if on { s.read_desktop(); if plug::refresh() { s.settling.set(3); } })
        .on_close(save).on_quit(save).run();
}

/// Opens the first block that starts like this, for a picture of it being typed in.
fn type_in(s: &mut App, start: &str, at: usize) {
    if let Some(i) = s.blocks.iter().position(|b| b.text.starts_with(start)) { s.write(i, at); s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some(); s.show = Some(i.saturating_sub(2)); }
}

fn spec() -> AppSpec<App> {
    AppSpec {
        min_size: Some((760.0, 480.0)),
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[
            ("start", |s| s.open(0)),
            ("board", |s| s.open(1)),
            ("light", |s| { s.open(1); s.prefs.light = true; }),
            ("sheet", |s| {
                s.open(0);
                s.grid = first(s, |k| matches!(k, Kind::Sheet { .. })).map(|id| grid::Grid::at(id, (6, 3)));
                if let Some(i) = s.outline().get(1).map(|h| h.0) { s.show = Some(i); }
            }),
            ("read", |s| {
                s.open(1);
                s.hot = first(s, |k| matches!(k, Kind::Plot { .. }));
                s.pointer = [520.0, 500.0];
            }),
            ("chart", |s| { s.open(0); s.show = s.blocks.iter().rposition(|b| write::embed(&b.text).is_some()); }),
            ("text", |s| { s.open(0); s.show = s.outline().get(2).map(|h| h.0); }),
            ("slash", |s| { s.open(1); s.write_end(); s.slash_start(); s.show = Some(s.blocks.len().saturating_sub(4)); }),
            ("settings", |s| { s.open(1); s.settings = Some(settings::Settings::default()); }),
            ("keys", |s| { s.open(1); s.settings = Some(settings::Settings { tab: settings::Tab::Keys, ..Default::default() }); }),
            ("pages", |s| { s.open(1); s.settings = Some(settings::Settings { tab: settings::Tab::Pages, ..Default::default() }); }),
            ("theme", |s| { s.open(1); s.draft(s.theme().clone()); s.shuffle(Some(11)); }),
            ("theme-light", |s| { s.open(1); s.prefs.light = true; s.draft(s.theme().clone()); s.shuffle(Some(5)); }),
            ("ember", |s| { s.open(0); s.prefs.night = ".ember".into(); }),
            ("sage", |s| { s.open(1); s.prefs.light = true; s.prefs.day = ".sage".into(); }),
            ("setup", |s| { s.open(1); s.setup_open = true; }),
            ("new", |s| { s.open(1); s.new_menu = true; }),
            ("far", |s| { s.open(1); s.show = None; let c = s.page().column(); s.set_cam(model::Cam { x: 200.0 - c.x * 0.2, y: 60.0 - c.y * 0.2, z: 0.2 }); s.fit_soon = false; }),
            ("plan", |s| s.add_page(seed::TEMPLATES[5].2())),
            ("tasks", |s| { s.add_page(seed::TEMPLATES[5].2()); s.show_tasks(None); }),
            ("list", |s| { s.add_page(seed::TEMPLATES[5].2()); s.show_tasks(None); if let Some(t) = &mut s.tasks { t.mode = kanban::Mode::List; } }),
            ("month", |s| { s.add_page(seed::TEMPLATES[5].2()); s.show_tasks(None); if let Some(t) = &mut s.tasks { t.mode = kanban::Mode::Month; } }),
            ("task", |s| { s.add_page(seed::TEMPLATES[5].2()); let f = s.tasks_found().first().map(|f| (f.at, f.task.id)); if let Some((at, id)) = f { s.open_task(at, id); } }),
            ("cornell", |s| s.add_page(seed::TEMPLATES[2].2())),
            ("grid", |s| s.add_page(seed::TEMPLATES[3].2())),
            ("slides", |s| { s.add_page(seed::TEMPLATES[7].2()); s.talk_soon = Some(std::env::var("PENTINE_SLIDE").ok().and_then(|n| n.parse().ok()).unwrap_or(1)); }),
            ("presenter", |s| { s.add_page(seed::TEMPLATES[7].2()); s.talk_soon = Some(2); rune::scene_window(talk::window()); }),
            ("progress", |s| {
                // A made-up half year, so there's something to draw.
                let day = 86_400_000;
                s.reviews = (0..170i64).filter(|d| d % 9 != 4).flat_map(|d| (0..(d * 7 % 23)).map(move |n| store::Review { at: model::now_ms() - d * day, page: 1, grade: if n % 9 == 0 { 1 } else { 3 }, days: 4.0, card: 0, since: 0.0 })).collect();
                s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some();
                s.show_progress();
            }),
            ("map", |s| {
                let n: usize = std::env::var("PENTINE_PAGES").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
                let name = |i: usize| ["Limits", "Cells", "Rome", "Verbs", "Waves", "Acids", "Trees", "Markets"][i % 8].to_owned() + &if i < 8 { String::new() } else { format!(" {}", i / 8) };
                let all = (0..n).map(|i| model::Page { note: if i == 0 { String::new() } else { format!("[[{}]] [[{}]]", name(i / 4), name((i * 7 + 3) % i.max(1))) }, folder: ["", "Maths", "Biology", "History"][i % 4].into(), ..model::Page::new(name(i)) });
                s.pages.extend(all);
                s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some();
                s.show_map();
            }),
            ("focus", |s| { s.open(1); s.start_focus(model::now_ms() - 400_000); s.focus.open = true; }),
            ("review-settings", |s| { s.open(1); s.settings = Some(settings::Settings { tab: settings::Tab::Review, ..Default::default() }); }),
            ("sound", |app| {
                let hand: serde_json::Value = serde_json::from_str(include_str!("../tests/hand/two.json")).unwrap_or_default();
                let mut p = model::Page { note: "Mitosis has four phases.\n\nThe spindle pulls the copies apart.".into(), ..model::Page::new("Lecture 4") };
                let c = p.column();
                for (k, y) in [(0, 330.0), (1, 470.0)] {
                    let strokes: Vec<Vec<model::P>> = serde_json::from_value(hand[k]["strokes"].clone()).unwrap_or_default();
                    for pts in strokes { p.shapes.push(std::rc::Rc::new(model::Shape::new(model::Kind::Draw { pts, marker: false }, c.text_x() + 20.0, y, 0.0, 0.0, model::Style::default()))); }
                }
                let ink = p.shapes.iter().enumerate().map(|(i, s)| (s.id, 40.0 + i as f32 * 5.0)).collect();
                let s = model::Shape::new(model::Kind::Sound { file: "none.webm".into(), name: "Lecture 4, first half".into(), secs: 312.0, ink, lines: vec![("Mitosis has four phases.".into(), 12.0)] }, 0.0, 0.0, c.text_w(), sound::TALL, model::Style::default());
                p.note = format!("[[{}]]\n\n{}", s.id, p.note);
                p.shapes.push(std::rc::Rc::new(s));
                app.add_page(p);
                app.run_take(rune::Recorder::to_file(std::env::temp_dir().join("pentine-scene.wav")).format(rune::RecordFormat::Wav));
            }),
            ("find", |s| { s.open(1); s.within = Some(within::Within { query: rune::TextEdit::new("the"), changing: true, ..Default::default() }); }),
            ("links", |s| {
                s.add_page(model::Page { note: "Uses the [[Chain rule]].".into(), ..model::Page::new("Integration") });
                s.add_page(model::Page { note: "See [[Integration]] and [[Derivatives|slopes]].\n\n- The {{mitochondria}} makes {{ATP}}".into(), ..model::Page::new("Chain rule") });
                s.write_new(1, "Then [[Int".into(), 10);
                s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some();
            }),
            ("study", |s| { s.start_study(None, false); if let Some(st) = &mut s.study { st.shown = true; } }),
            // Typing in a block of each kind.
            ("cell", |s| { s.open(1); type_in(s, "| Rule", 90); }),
            ("math", |s| { s.open(1); type_in(s, "$$", 12); }),
            ("diagram", |s| { s.open(0); type_in(s, "```mermaid", 30); }),
            ("alerts", |s| { s.add_page(seed::kinds()); type_in(s, "> [!WARNING", 99); }),
            ("fonts", |s| { s.open(1); s.settings = Some(settings::Settings::default()); s.picking = Some(fonts::Picker::new(fonts::Slot::Words)); }),
            ("alert-slide", |s| { s.prefs.words = "Lora".into(); s.add_page(seed::kinds()); s.talk_soon = Some(1); }),
            ("serif", |s| { s.open(1); s.prefs.words = "Source Serif 4".into(); }),
            // Blocks from plugins: some on a page ($PENTINE_BLOCKS), one in its form, all of them, and one being written.
            ("blocks", |s| {
                let t: Vec<String> = std::env::var("PENTINE_BLOCKS").unwrap_or_else(|_| "unit-circle chart".into()).split(' ').filter_map(|n| plug::blocks().into_iter().find(|m| m.name == n)).map(|m| m.fresh()).collect();
                s.add_page(model::Page { note: t.join("\n\n"), ..model::Page::new("Blocks") });
                s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some();
            }),
            ("form", |s| {
                let name = std::env::var("PENTINE_BLOCKS").unwrap_or_else(|_| "chart".into());
                if let Some(m) = plug::blocks().into_iter().find(|m| m.name == name) { s.add_page(model::Page { note: m.fresh(), ..model::Page::new("Blocks") }); type_in(s, "```", 0); s.show = None; }
            }),
            ("gallery", |s| { s.open(1); s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some(); s.gallery = Some(gallery::Gallery { pick: std::env::var("PENTINE_BLOCKS").unwrap_or_else(|_| "unit-circle".into()), ..Default::default() }); }),
            ("plugins", |s| { s.open(1); s.settings = Some(settings::Settings { tab: settings::Tab::Plugins, ..Default::default() }); }),
            ("studio", |s| { s.open(1); s.prefs.light = std::env::var_os("PENTINE_LIGHT").is_some(); studio::start(s, std::env::var("PENTINE_SLIDE").ok().and_then(|n| n.parse().ok()).unwrap_or(1)); }),
            ("edit", |s| { s.open(0); if let Some(id) = first(s, |k| matches!(k, Kind::Math { .. })) { s.edit(id); } }),
        ],
        ..AppSpec::new("Pentine", (1280.0, 820.0), init, ui::view)
    }
}
