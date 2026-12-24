//! The whole view under a real pointer and keyboard, without a window.

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{App, Tool};
use crate::model::*;
use crate::part::Part;
use crate::{seed, ui};

const STAGE: P = [500.0, 200.0];

/// The bare board beside the page.
const SIDE: P = [1110.0, 260.0];

fn runtime(pages: Vec<Page>) -> Runtime<App> {
    let mut rt = Runtime::new(App::new(pages, None), ui::view, (1280.0, 820.0), Env { system_dark: false, scale: 2.0 });
    settle(&mut rt);
    rt
}
/// Frames until everything has the place its size gives it, as the app's poll does.
fn settle(rt: &mut Runtime<App>) {
    for _ in 0..12 {
        rt.frame(0.05);
        rt.update(|s, _| { s.settle(); });
    }
    rt.frame(0.05);
}
fn blank() -> Runtime<App> { runtime(vec![Page::new("Test")]) }
fn page(note: &str) -> Runtime<App> { let mut p = Page::new("Test"); p.note = note.into(); runtime(vec![p]) }
fn sheet_cells(rt: &Runtime<App>) -> Vec<Vec<String>> {
    shapes(rt).iter().find_map(|s| if let Kind::Sheet { cells, .. } = &s.kind { Some(cells.clone()) } else { None }).expect("a sheet")
}
/// Where a point of the board is in the window.
fn on(rt: &Runtime<App>, w: P) -> P {
    let c = rt.find("canvas").unwrap();
    let [pw, ph] = rt.state.pane.get();
    let s = rt.state.cam().screen(w);
    [c.0 - pw / 2.0 + s[0], c.1 - ph / 2.0 + s[1]]
}

/// Keys go the way the app sends them: the capture hook first, then whatever has focus.
fn press(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    let ev = KeyEvent { key, mods };
    let mut taken = false;
    let e = ev.clone();
    rt.update(|s, tx| taken = ui::on_key(s, &e, tx));
    if !taken { rt.key(ev); }
    rt.frame(0.1);
}
fn key(rt: &mut Runtime<App>, k: &str) { press(rt, Key::Text(k.into()), Mods::default()); }
// Rune reports the primary shortcut plus the physical key that triggered it.
const PRIMARY: Mods = Mods::CMD.union(if cfg!(target_os = "macos") { Mods::LOGO } else { Mods::CTRL });
fn cmd(rt: &mut Runtime<App>, c: char) { press(rt, Key::Command(c), PRIMARY); }
fn types(rt: &mut Runtime<App>, t: &str) { for c in t.chars() { key(rt, &c.to_string()); } }

fn drag(rt: &mut Runtime<App>, from: P, to: P) {
    rt.frame(1.0);
    rt.pointer_move(from[0], from[1]);
    rt.pointer_down(from[0], from[1]);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        rt.pointer_move(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t);
        rt.frame(0.016);
    }
    rt.pointer_up(to[0], to[1]);
    rt.frame(0.1);
}
fn click(rt: &mut Runtime<App>, at: P) { drag(rt, at, at); }
fn double(rt: &mut Runtime<App>, at: P) {
    rt.frame(1.0);
    for _ in 0..2 {
        rt.pointer_down(at[0], at[1]);
        rt.pointer_up(at[0], at[1]);
        rt.frame(0.05);
    }
}
fn tap(rt: &mut Runtime<App>, k: &str) {
    let (x, y) = rt.find(k).unwrap_or_else(|| panic!("no {k} on screen"));
    click(rt, [x, y]);
}
fn off(d: P) -> P { [STAGE[0] + d[0], STAGE[1] + d[1]] }
fn shapes(rt: &Runtime<App>) -> &[std::rc::Rc<Shape>] { &rt.state.page().shapes }

#[test]
fn a_shape_is_drawn_labelled_moved_resized_and_undone() {
    let mut rt = blank();
    key(&mut rt, "r");
    drag(&mut rt, STAGE, off([200.0, 120.0]));
    if rt.state.editing.is_some() { press(&mut rt, Key::Escape, Mods::default()); }
    let at = |rt: &Runtime<App>| { let s = &shapes(rt)[0]; [s.x, s.y, s.w, s.h] };
    let made = at(&rt);
    assert_eq!([made[2], made[3]], [200.0, 120.0]);

    double(&mut rt, off([100.0, 60.0]));
    types(&mut rt, "hello d");
    press(&mut rt, Key::Escape, Mods::default());
    assert!(matches!(&shapes(&rt)[0].kind, Kind::Geo { label, .. } if label == "hello d"), "{:?}", shapes(&rt)[0].kind);
    assert_eq!(rt.state.tool, Tool::Select, "typing a tool's letter is only typing");

    drag(&mut rt, off([100.0, 60.0]), off([150.0, 260.0]));
    let moved = at(&rt);
    assert_eq!([moved[0] - made[0], moved[1] - made[1]], [50.0, 200.0]);

    drag(&mut rt, off([254.0, 324.0]), off([304.0, 364.0]));
    let sized = at(&rt);
    assert!(sized[2] > 235.0 && sized[3] > 145.0, "{sized:?}");

    cmd(&mut rt, 'z');
    assert_eq!(at(&rt), moved);
    cmd(&mut rt, 'z');
    assert_eq!(at(&rt), made);
}

#[test]
fn an_arrow_follows_what_it_points_at() {
    let mut rt = blank();
    for x in [0.0, 400.0] {
        key(&mut rt, "o");
        drag(&mut rt, off([x, 0.0]), off([x + 120.0, 100.0]));
        press(&mut rt, Key::Escape, Mods::default());
    }
    key(&mut rt, "a");
    drag(&mut rt, off([60.0, 50.0]), off([460.0, 50.0]));
    let line = shapes(&rt)[2].clone();
    let ids = [shapes(&rt)[0].id, shapes(&rt)[1].id];
    assert!(matches!(line.kind, Kind::Line { from, to, .. } if [from, to] == ids.map(Some)), "{:?}", line.kind);
    let before = rt.state.ends(&line).1;
    press(&mut rt, Key::Escape, Mods::default());
    drag(&mut rt, off([460.0, 3.0]), off([460.0, 303.0]));
    let after = rt.state.ends(&line).1;
    assert!(after[1] - before[1] > 150.0, "{before:?} {after:?}");
}

#[test]
fn ink_is_drawn_and_rubbed_out() {
    let mut rt = blank();
    key(&mut rt, "d");
    drag(&mut rt, STAGE, off([200.0, 80.0]));
    drag(&mut rt, off([0.0, 200.0]), off([200.0, 200.0]));
    assert_eq!(shapes(&rt).len(), 2);
    key(&mut rt, "e");
    drag(&mut rt, off([100.0, 160.0]), off([100.0, 240.0]));
    assert_eq!(shapes(&rt).len(), 1);
    cmd(&mut rt, 'z');
    assert_eq!(shapes(&rt).len(), 2);
}

#[test]
fn math_is_typed_and_helped_by_the_palette() {
    let mut rt = blank();
    key(&mut rt, "m");
    click(&mut rt, STAGE);
    types(&mut rt, "x=");
    settle(&mut rt);
    tap(&mut rt, "tex-0-Fraction");
    types(&mut rt, "1");
    press(&mut rt, Key::Escape, Mods::default());
    assert!(matches!(&shapes(&rt)[0].kind, Kind::Math { src } if src == r"x=\frac{1}{}"), "{:?}", shapes(&rt)[0].kind);
}

#[test]
fn an_abandoned_text_leaves_nothing_behind() {
    let mut rt = blank();
    double(&mut rt, SIDE);
    assert!(rt.state.editing.is_some());
    press(&mut rt, Key::Escape, Mods::default());
    assert!(shapes(&rt).is_empty());
    assert!(!rt.state.can_undo());
}

#[test]
fn a_copy_pastes_beside_the_original_with_its_arrow() {
    let mut rt = runtime(seed::pages());
    let n = shapes(&rt).len();
    cmd(&mut rt, 'a');
    let clip = rt.state.copy().expect("something is selected");
    rt.update(|s, _| { s.paste(&clip); });
    rt.frame(0.1);
    let all = shapes(&rt);
    assert_eq!(all.len(), n * 2);
    let new: Vec<Id> = all[n..].iter().map(|s| s.id).collect();
    for s in &all[n..] {
        if let Kind::Line { from, to, .. } = s.kind {
            assert!([from, to].into_iter().flatten().all(|e| new.contains(&e)), "a pasted arrow holds on to the pasted shapes");
        }
    }
}

#[test]
fn a_line_of_a_note_is_reviewed_and_comes_back_later() {
    let mut rt = runtime(vec![Page::new("Test")]);
    click(&mut rt, [500.0, 400.0]);
    types(&mut rt, "2+2 :: 4");
    assert_eq!(rt.state.page().note, "2+2 :: 4");
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.due(None, now_ms()).len(), 1);
    tap(&mut rt, "study-all");
    assert!(rt.state.study.is_some());
    key(&mut rt, "3");
    assert_eq!(rt.state.study.as_ref().unwrap().done, 0, "no grade before the answer shows");
    key(&mut rt, " ");
    key(&mut rt, "3");
    assert_eq!(rt.state.study.as_ref().unwrap().done, 1);
    assert!(rt.state.due(None, now_ms()).is_empty());
    assert_eq!(rt.state.due(None, now_ms() + 10 * 86_400_000).len(), 1);
}

#[test]
fn search_opens_the_page_it_finds() {
    let mut rt = runtime(seed::pages());
    cmd(&mut rt, 'k');
    types(&mut rt, "product rule");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.page().title, "Derivatives");
    assert!(rt.state.search.is_none());
}

#[test]
fn every_kind_of_shape_still_draws_when_only_its_far_end_is_in_view() {
    // Rune skips a box that's out of view, so a line's box has to reach as far as its ink.
    let mut rt = blank();
    key(&mut rt, "l");
    drag(&mut rt, STAGE, off([600.0, 300.0]));
    let id = shapes(&rt)[0].id;
    let (x, y) = rt.find(&format!("s{id}")).expect("on screen");
    assert!((x - (STAGE[0] + 300.0)).abs() < 2.0 && (y - (STAGE[1] + 150.0)).abs() < 2.0, "{x} {y}");
}

#[test]
fn every_starter_page_is_there_on_the_second_run() {
    let root = std::env::temp_dir().join(format!("canvas-first-{}", new_id()));
    let store = || crate::store::Store::at(&root).unwrap();
    let titles = |a: &App| a.pages.iter().map(|p| p.title.clone()).collect::<Vec<_>>();
    let mut first = crate::open(store());
    first.save();
    let second = crate::open(store());
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(titles(&second), titles(&first));
    assert_eq!(second.pages.len(), 2);
}

fn graph(rt: &mut Runtime<App>, src: &str) -> Id {
    let s = Shape::new(Kind::Plot { src: src.into(), view: None }, 60.0, 200.0, 440.0, 340.0, Style::default());
    let id = s.id;
    rt.update(|a, _| a.change(|a| a.add(vec![s.into()])));
    settle(rt);
    id
}
fn plot_of(rt: &Runtime<App>, id: Id) -> (String, Option<[f64; 4]>) {
    match &rt.state.get(id).unwrap().kind { Kind::Plot { src, view } => (src.clone(), *view), k => panic!("{k:?}") }
}

#[test]
fn the_page_is_written_a_block_at_a_time() {
    let mut rt = blank();
    click(&mut rt, [500.0, 400.0]);
    types(&mut rt, "# One");
    press(&mut rt, Key::Enter, Mods::default());
    types(&mut rt, "- a");
    press(&mut rt, Key::Enter, Mods::default());
    types(&mut rt, "b");
    press(&mut rt, Key::Enter, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    types(&mut rt, "end d");
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.page().note, "# One\n\n- a\n- b\n\nend d");
    assert_eq!(rt.state.tool, Tool::Select);
    assert_eq!(rt.state.outline(), [(0, 1, "One".to_owned())]);
    press(&mut rt, Key::Escape, Mods::default());
    cmd(&mut rt, 'z');
    assert_ne!(rt.state.page().note, "# One\n\n- a\n- b\n\nend d");
}

#[test]
fn a_slash_puts_a_table_in_the_text_and_formulas_work_in_it() {
    let mut rt = page("before\n\nafter");
    key(&mut rt, "/");
    types(&mut rt, "excel");
    press(&mut rt, Key::Enter, Mods::default());
    settle(&mut rt);
    let id = shapes(&rt)[0].id;
    assert_eq!(rt.state.page().note, format!("before\n\nafter\n\n[[{id}]]"));
    for t in ["2", "3", "=A1*A2"] { types(&mut rt, t); press(&mut rt, Key::Enter, Mods::default()); }
    let cells = sheet_cells(&rt);
    assert_eq!([&cells[0][0], &cells[1][0], &cells[2][0]], ["2", "3", "=A1*A2"]);
    assert_eq!(crate::calc::Calc::new(&cells).get((2, 0)).num(), Some(6.0));
    // Pointing at a cell while typing a formula puts it in.
    let s = shapes(&rt)[0].clone();
    let cell = |rt: &Runtime<App>, r: f32, c: f32| on(rt, [s.x + 36.0 + 104.0 * c + 40.0, s.y + 54.0 + 26.0 * r + 13.0]);
    let at = cell(&rt, 0.0, 1.0);
    click(&mut rt, at);
    types(&mut rt, "=10+");
    let at = cell(&rt, 1.0, 0.0);
    click(&mut rt, at);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(sheet_cells(&rt)[0][1], "=10+A2");
    // The corner of the pick drags down to fill.
    let at = cell(&rt, 0.0, 0.0);
    click(&mut rt, at);
    let from = on(&rt, [s.x + 140.0, s.y + 80.0]);
    drag(&mut rt, from, [from[0], from[1] + 26.0]);
    assert_eq!(sheet_cells(&rt)[1][0], "2");
    // The whole table goes, and comes back, in one step each.
    press(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, Key::Delete, Mods::default());
    assert_eq!(rt.state.page().note, "before\n\nafter");
    cmd(&mut rt, 'z');
    assert_eq!(shapes(&rt).len(), 1);
    assert!(rt.state.page().note.contains("[["));
}

#[test]
fn cells_from_excel_become_a_table() {
    let mut rt = blank();
    rt.update(|s, _| s.paste("Name\tScore\nAda\t9\n"));
    settle(&mut rt);
    assert_eq!(sheet_cells(&rt), [["Name", "Score"], ["Ada", "9"]]);
}

#[test]
fn a_graph_is_dragged_zoomed_and_slid() {
    let mut rt = blank();
    let id = graph(&mut rt, "y = a x\n(a, 1)\na = 1\nx = -5..5\ny = -5..5");
    // The graph is under a 34 point head and over one 34 point row of sliders.
    let at = |rt: &Runtime<App>, x: f32, y: f32| on(rt, [60.0 + (x + 5.0) / 10.0 * 440.0, 234.0 + (5.0 - y) / 10.0 * 272.0]);
    let (from, to) = (at(&rt, 1.0, 1.0), at(&rt, 3.0, 1.0));
    drag(&mut rt, from, to);
    assert!(plot_of(&rt, id).0.contains("a = 3"), "{:?}", plot_of(&rt, id));
    cmd(&mut rt, 'z');
    assert!(plot_of(&rt, id).0.contains("a = 1"), "one drag is one step to undo");
    let (from, to) = (at(&rt, -3.0, 3.0), at(&rt, -1.0, 3.0));
    drag(&mut rt, from, to);
    let v = plot_of(&rt, id).1.expect("looked round");
    assert!((v[0] + 7.0).abs() < 0.05 && (v[1] - 3.0).abs() < 0.05, "{v:?}");
    let w = rt.state.cam().world(rt.state.cam().screen([280.0, 370.0]));
    rt.update(|s, _| assert!(s.wheel_graph(w, 100.0, true)));
    let z = plot_of(&rt, id).1.unwrap();
    assert!(z[1] - z[0] < v[1] - v[0]);
    // The play button moves the slider by itself, and stopping it is one step to undo.
    let play = on(&rt, [78.0, 523.0]);
    click(&mut rt, play);
    assert!(rt.state.playing.is_some());
    rt.update(|s, _| { s.play(1.0); s.play(1.1); });
    assert!(!plot_of(&rt, id).0.contains("a = 1\n"));
    click(&mut rt, play);
    assert!(rt.state.playing.is_none());
    cmd(&mut rt, 'z');
    assert!(plot_of(&rt, id).0.contains("a = 1\n"));
}

#[test]
fn ink_over_words_follows_them_when_text_above_grows() {
    let mut rt = page("one\n\ntwo\n\nthree");
    let y = rt.state.tops().unwrap()[2];
    key(&mut rt, "d");
    let (a, b) = (on(&rt, [70.0, y + 10.0]), on(&rt, [200.0, y + 14.0]));
    drag(&mut rt, a, b);
    settle(&mut rt);
    let was = shapes(&rt)[0].y;
    rt.update(|s, _| { s.write(0, 3); if let Some(w) = &mut s.writing { w.edit.insert(&" more words".repeat(40)); } s.wrote(); });
    settle(&mut rt);
    let grown = rt.state.tops().unwrap()[2] - y;
    assert!(grown > 40.0, "{grown}");
    assert!((shapes(&rt)[0].y - was - grown).abs() < 0.5);
}

#[test]
fn a_graph_let_go_over_the_text_docks_and_dragged_away_comes_out() {
    let mut rt = page("one\n\ntwo");
    let id = graph(&mut rt, "y = x");
    let top = rt.state.tops().unwrap()[1];
    let y = rt.state.get(id).unwrap().y;
    let from = on(&rt, [200.0, y + 15.0]);
    drag(&mut rt, from, [from[0] + 4.0, from[1] + top - y]);
    settle(&mut rt);
    assert_eq!(rt.state.page().note, format!("one\n\n[[{id}]]\n\ntwo"));
    let s = rt.state.get(id).unwrap().clone();
    assert_eq!((s.x, s.w), (64.0, 632.0), "it takes the width between the margins");
    assert!(rt.state.tops().unwrap()[2] - s.y > s.h, "the text makes room");
    let from = on(&rt, [200.0, s.y + 15.0]);
    drag(&mut rt, from, [from[0] + 900.0, from[1]]);
    settle(&mut rt);
    assert_eq!(rt.state.page().note, "one\n\ntwo");
}

#[test]
fn margins_and_guides_come_off_the_rulers() {
    let mut rt = blank();
    let x = |rt: &Runtime<App>, w: f32| on(rt, [w, 0.0])[0];
    let y = 44.0 + 8.0;
    let (a, b) = (x(&rt, 64.0), x(&rt, 120.0));
    drag(&mut rt, [a, y], [b, y]);
    assert_eq!(rt.state.page().column().left, 120.0);
    cmd(&mut rt, 'z');
    assert_eq!(rt.state.page().column().left, 64.0);
    drag(&mut rt, [700.0, y], [700.0, 300.0]);
    let g = rt.state.page().guides.clone();
    assert!(g.len() == 1 && !g[0].down, "{g:?}");
    drag(&mut rt, [1200.0, 300.0], [1200.0, y]);
    assert!(rt.state.page().guides.is_empty(), "let go over its ruler it's gone");
}

#[test]
fn a_cover_hides_and_shows() {
    let mut rt = blank();
    key(&mut rt, "c");
    drag(&mut rt, STAGE, off([200.0, 60.0]));
    let open = |rt: &Runtime<App>| matches!(shapes(rt)[0].kind, Kind::Cover { open: true });
    press(&mut rt, Key::Escape, Mods::default());
    assert!(!open(&rt));
    click(&mut rt, off([100.0, 30.0]));
    assert!(open(&rt));
}

#[test]
fn pages_are_filed_named_and_copied_from_the_sidebar() {
    let mut rt = runtime(seed::pages());
    let id = rt.state.page().id;
    rt.update(|s, _| s.file_page(id, "Work".into()));
    rt.frame(0.1);
    assert_eq!(rt.state.folders(), ["Calculus", "Work"]);
    rt.update(|s, tx| s.rename(crate::side::Named::Folder("Work".into()), tx));
    rt.frame(0.1);
    types(&mut rt, "Maths");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.folders(), ["Calculus", "Maths"]);
    rt.update(|s, _| s.copy_page(id));
    settle(&mut rt);
    assert_eq!((rt.state.pages.len(), rt.state.page().title.as_str()), (3, "Start here copy"));
}

#[test]
fn a_page_saved_before_text_and_board_were_one_opens_with_both() {
    let old = r##"{"id":7,"title":"Old","note":"# Hi\n\nwords","shapes":[{"id":8,"x":40.0,"y":30.0,"w":400.0,"h":270.0,"kind":{"Plot":{"src":"y = x"}}}],"cam":{"x":-300.0,"y":9.0,"z":0.5},"created":5}"##;
    let mut rt = runtime(vec![serde_json::from_str(old).unwrap()]);
    let r = rt.state.sheet_rect();
    assert!(r.right() < 40.0, "the text goes beside what was drawn: {r:?}");
    assert_eq!((shapes(&rt)[0].x, shapes(&rt)[0].y), (40.0, 30.0));
    settle(&mut rt);
    assert_eq!(rt.state.page().note, "# Hi\n\nwords");
}

#[test]
fn every_template_opens() {
    for (name, _, make) in seed::TEMPLATES {
        let mut rt = runtime(vec![make()]);
        settle(&mut rt);
        assert!(rt.state.tops().is_some(), "{name}");
    }
}

#[test]
fn a_theme_is_picked_made_kept_and_thrown_away() {
    let root = std::env::temp_dir().join(format!("canvas-themes-{}", new_id()));
    let store = crate::store::Store::at(&root).unwrap();
    // Settings from before themes: they stay light, and get the usual theme.
    std::fs::write(root.join("prefs.json"), r#"{"light":true,"unit":"Cm","rulers":true,"sidebar":true,"width":248.0,"outline":false,"shut":[]}"#).unwrap();
    let mut rt = blank();
    rt.update(|s, _| { s.prefs = store.prefs(); s.store = Some(store.clone()); });
    assert_eq!((rt.state.dark(), rt.state.theme().id.as_str()), (false, crate::theme::LIGHT));

    cmd(&mut rt, ',');
    tap(&mut rt, "theme-.ember");
    assert_eq!((rt.state.dark(), rt.state.theme().name.as_str()), (true, "Ember"));
    assert_eq!(rt.state.prefs.day, crate::theme::LIGHT, "the light side keeps its own");

    tap(&mut rt, "make-theme");
    let was = rt.state.theme().clone();
    tap(&mut rt, "shuffle");
    assert_ne!(rt.state.theme().accent, was.accent);
    tap(&mut rt, "shuffle-back");
    assert_eq!(rt.state.theme().accent, was.accent);
    let (x, y) = rt.find("hue").unwrap();
    drag(&mut rt, [x, y], [x + 90.0, y]);
    let tuned = rt.state.theme().clone();
    assert_ne!(tuned.accent, was.accent);
    tap(&mut rt, "theme-name");
    cmd(&mut rt, 'a');
    types(&mut rt, "My one");
    tap(&mut rt, "draft-save");
    assert_eq!((rt.state.theme().id.as_str(), &rt.state.theme().accent), ("my-one", &tuned.accent));
    assert_eq!(store.themes().0, rt.state.themes, "and it's on disk");

    rt.update(|s, _| s.bring_in(r##"{"name":"My one","canvas":"#fafafa","accent":"#204080"}"##, "x"));
    assert_eq!((rt.state.theme().id.as_str(), rt.state.dark()), ("my-one-2", false), "a second of the same name gets a file of its own");
    rt.update(|s, _| s.bring_in("nonsense", "x"));
    assert!(rt.state.settings.as_ref().unwrap().said.as_deref().unwrap().starts_with("That isn't a theme"));

    rt.frame(0.1);
    let (x, y) = rt.find("theme-my-one").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.3);
    tap(&mut rt, "drop-my-one");
    assert_eq!((rt.state.themes.len(), rt.state.prefs.night.as_str()), (1, crate::theme::DARK));
    assert!(root.join("deleted/theme-my-one.json").exists());

    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.settings.is_none() && rt.find("canvas").is_some());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_settings_page_opens_and_changes_what_it_says() {
    let mut rt = blank();
    cmd(&mut rt, ',');
    for t in ["Pages", "Shortcuts", "Data", "Appearance"] { tap(&mut rt, &format!("tab-{t}")); }
    tap(&mut rt, "tab-Pages");
    tap(&mut rt, "new-Ruled");
    rt.update(|s, _| s.prefer(|p| p.page = [1040.0, 72.0]));
    cmd(&mut rt, 'n');
    settle(&mut rt);
    assert!(rt.state.settings.is_none(), "a new page is what's shown next");
    assert_eq!((rt.state.page().paper, rt.state.page().column().w), (Paper::Ruled, 1040.0));
}

fn lanes_of(rt: &Runtime<App>) -> Vec<Vec<String>> {
    shapes(rt).iter().find_map(|s| if let Kind::Kanban { lanes, .. } = &s.kind { Some(lanes.iter().map(|l| l.tasks.iter().map(|t| t.text.clone()).collect()).collect()) } else { None }).expect("a board")
}

#[test]
fn tasks_are_added_dragged_opened_and_undone() {
    for z in [1.0, 0.6] {
        let mut p = Page::new("Plan");
        let Kind::Kanban { name, mut lanes } = crate::kanban::fresh("Board") else { panic!() };
        lanes[0].tasks = vec![Task::new("a"), Task::new("b")];
        lanes[1].tasks = vec![Task::new("c")];
        let id = |t: &Task| format!("task-{}", t.id);
        let (a, b, c) = (id(&lanes[0].tasks[0]), id(&lanes[0].tasks[1]), id(&lanes[1].tasks[0]));
        p.shapes.push(std::rc::Rc::new(Shape::new(Kind::Kanban { name, lanes }, 80.0, 120.0, 780.0, 200.0, Style::default())));
        let mut rt = runtime(vec![p]);
        rt.update(|s, _| s.set_cam(Cam { x: 60.0, y: 40.0, z }));
        settle(&mut rt);
        let at = |rt: &Runtime<App>, k: &str| { let p = rt.find(k).unwrap(); [p.0, p.1] };
        let (from, to) = (at(&rt, &a), at(&rt, &c));
        drag(&mut rt, from, [to[0], to[1] + 12.0]);
        assert_eq!(lanes_of(&rt), [vec!["b"], vec!["c", "a"], vec![]], "zoom {z}");
        cmd(&mut rt, 'z');
        assert_eq!(lanes_of(&rt), [vec!["a", "b"], vec!["c"], vec![]]);
        settle(&mut rt);
        let (from, to) = (at(&rt, &b), at(&rt, &a));
        drag(&mut rt, from, [to[0], to[1] - 10.0]);
        assert_eq!(lanes_of(&rt)[0], ["b", "a"]);

        tap(&mut rt, "lane-add-2");
        types(&mut rt, "new");
        press(&mut rt, Key::Enter, Mods::default());
        press(&mut rt, Key::Escape, Mods::default());
        assert_eq!(lanes_of(&rt)[2], ["new"]);

        settle(&mut rt);
        tap(&mut rt, &c);
        assert!(rt.state.desk.opened.is_some());
        tap(&mut rt, "due-Today");
        tap(&mut rt, "in-2");
        press(&mut rt, Key::Escape, Mods::default());
        assert_eq!(lanes_of(&rt), [vec!["b", "a"], vec![], vec!["new", "c"]]);
        cmd(&mut rt, 'z');
        assert_eq!(lanes_of(&rt)[1], ["c"], "the panel is one step");
    }
}

#[test]
fn every_task_shows_as_a_board_a_list_and_a_calendar() {
    let mut rt = runtime(vec![seed::TEMPLATES[5].2(), Page::new("Other")]);
    rt.update(|s, _| { s.open(1); s.show_tasks(None); });
    settle(&mut rt);
    assert!(rt.find("lane-0").is_some());
    let id = rt.state.tasks_found()[0].task.id;
    for (i, k) in [(1, format!("tick-{id}")), (2, format!("due-{id}"))] {
        rt.update(|s, _| if let Some(t) = &mut s.tasks { t.mode = [crate::kanban::Mode::List, crate::kanban::Mode::Month][i - 1]; });
        settle(&mut rt);
        tap(&mut rt, &k);
        if i == 1 { assert!(rt.state.tasks_found().iter().find(|f| f.task.id == id).unwrap().lane.done); } else { assert!(rt.state.desk.opened.is_some()); }
    }
}

fn boxes(rt: &Runtime<App>) -> Vec<(Id, String)> {
    shapes(rt).iter().filter_map(|s| if let Kind::Geo { label, .. } = &s.kind { Some((s.id, label.clone())) } else { None }).collect()
}
fn ties(rt: &Runtime<App>) -> Vec<(Option<Id>, Option<Id>)> {
    shapes(rt).iter().filter_map(|s| if let Kind::Line { from, to, .. } = s.kind { Some((from, to)) } else { None }).collect()
}

#[test]
fn a_workflow_grows_from_the_dots_round_a_box() {
    let mut p = Page::new("Flow");
    let geo = |t: &str, x: f32, y: f32| std::rc::Rc::new(Shape::new(Kind::Geo { geo: Geo::Rect, label: t.into() }, x, y, 140.0, 60.0, Style::default()));
    p.column = Some(Column { w: 300.0, x: -2000.0, ..Column::default() });
    p.shapes = vec![geo("a", 300.0, 100.0), geo("b", 700.0, 300.0)];
    let (a, b) = (p.shapes[0].id, p.shapes[1].id);
    let mut rt = runtime(vec![p]);
    rt.update(|s, _| { s.set_cam(Cam { x: 0.0, y: 0.0, z: 1.0 }); s.sel = vec![a]; });
    rt.frame(0.1);

    // A click on the dot below makes the next box, ready for its words.
    let at = on(&rt, [370.0, 180.0]);
    click(&mut rt, at);
    types(&mut rt, "next");
    press(&mut rt, Key::Escape, Mods::default());
    let made = boxes(&rt)[2].clone();
    assert_eq!((made.1.as_str(), ties(&rt)), ("next", vec![(Some(a), Some(made.0))]));
    cmd(&mut rt, 'z');
    assert_eq!((boxes(&rt).len(), ties(&rt).len()), (2, 0), "it's all one step");

    // Dragged onto another shape, it joins the two.
    rt.update(|s, _| s.sel = vec![a]);
    let (from, to) = (on(&rt, [460.0, 130.0]), on(&rt, [760.0, 330.0]));
    drag(&mut rt, from, to);
    assert_eq!((boxes(&rt).len(), ties(&rt)), (2, vec![(Some(a), Some(b))]));

    // And over nothing, makes a box where it was let go.
    rt.update(|s, _| s.sel = vec![b]);
    let (from, to) = (on(&rt, [770.0, 380.0]), on(&rt, [640.0, 500.0]));
    drag(&mut rt, from, to);
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!((boxes(&rt).len(), ties(&rt).len()), (3, 2));
    press(&mut rt, Key::Escape, Mods::default());
    key(&mut rt, "T");
    let at: Vec<f32> = shapes(&rt).iter().filter(|s| matches!(s.kind, Kind::Geo { .. })).map(|s| s.y).collect();
    assert!(at[0] <= at[1] && at[1] <= at[2], "{at:?}");
}

#[test]
fn an_agent_changes_the_open_page_without_getting_in_the_way() {
    use crate::agent::run;
    use serde_json::json;
    let mut rt = page("First line.");
    click(&mut rt, [500.0, 196.0]);
    rt.update(|s, _| s.write_end());
    rt.frame(0.1);
    rt.update(|s, tx| crate::board::focus_open(s, tx));
    rt.frame(0.1);
    types(&mut rt, "typing");
    assert!(rt.state.writing.is_some());
    let ask = |rt: &mut Runtime<App>, op: &str, a: serde_json::Value| { let mut r = None; rt.update(|s, _| r = Some(run(s, op, &a))); settle(rt); r.unwrap() };
    let made = ask(&mut rt, "draw", json!({ "shapes": [
        { "ref": "a", "kind": "box", "text": "One" }, { "ref": "b", "kind": "diamond", "text": "Two?" }, { "kind": "arrow", "from": "a", "to": "b", "text": "then" },
        { "ref": "t", "kind": "table", "text": "Marks", "rows": [["x", "y"], [1, 2]], "in_text": false }, { "kind": "chart", "of": "t" },
        { "kind": "board", "text": "Work", "lanes": [{ "name": "Next", "tasks": [{ "text": "Read" }] }, { "name": "Done", "done": true }] },
    ] })).unwrap();
    assert_eq!(made["shapes"].as_array().unwrap().len(), 6);
    assert!(rt.state.writing.is_some(), "what I was typing carries on");
    types(&mut rt, " on");
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.page().note.contains("typing on"));
    // Nothing given a place lands on anything else.
    let all: Vec<crate::geom::Rect> = shapes(&rt).iter().filter(|s| !matches!(s.kind, Kind::Line { .. })).map(|s| rt.state.bounds(s)).collect();
    for (i, a) in all.iter().enumerate() { for b in &all[i + 1..] { assert!(!a.meets(*b), "{a:?} {b:?}"); } }

    let n = shapes(&rt).len();
    let id = made["shapes"][0]["id"].clone();
    ask(&mut rt, "draw", json!({ "shapes": [{ "id": id, "text": "Uno", "color": "red" }] })).unwrap();
    assert_eq!((shapes(&rt).len(), boxes(&rt)[0].1.as_str()), (n, "Uno"));
    ask(&mut rt, "update_task", json!({ "task": "read", "done": true, "due": "tomorrow" })).unwrap();
    assert!(ask(&mut rt, "list_tasks", json!({})).unwrap()["tasks"].as_array().unwrap().is_empty());
    ask(&mut rt, "write_text", json!({ "how": "edit", "find": "First line.", "text": "## Now a heading" })).unwrap();
    assert!(rt.state.page().note.starts_with("## Now a heading"));
    assert!(ask(&mut rt, "write_text", json!({ "how": "edit", "find": "nowhere", "text": "x" })).is_err());
    ask(&mut rt, "remove", json!({ "ids": [id] })).unwrap();
    assert!(ties(&rt).is_empty(), "its arrow went with it");
    for _ in 0..5 { rt.update(|s, _| s.undo()); }
    assert_eq!(rt.state.page().note.lines().next(), Some("First line."), "each is a step to undo");
}

const WORDS: &str = "# Head one\n\nThe quick brown fox **jumps** over the dog.\n\n- first item\n- second item\n\nLast words here.";

/// A point of the window so far along a block of the text.
fn in_block(rt: &Runtime<App>, i: usize, dx: f32) -> P {
    let t = rt.state.tops().unwrap();
    on(rt, [rt.state.page().column().text_x() + dx, t[i] + (t[i + 1] - t[i] - 10.0) / 2.0])
}
/// Moves there first and lets a frame see it, as a hand does.
fn swipe(rt: &mut Runtime<App>, from: P, to: P) {
    rt.pointer_move(from[0], from[1]);
    drag(rt, from, to);
}
fn text(rt: &Runtime<App>) -> &str { &rt.state.page().note }

#[test]
fn dragging_over_words_picks_them_across_paragraphs() {
    let mut rt = page(WORDS);
    let (a, b) = (in_block(&rt, 1, 34.0), in_block(&rt, 3, 34.0));
    swipe(&mut rt, a, b);
    let got = rt.state.span_text().expect("some text picked");
    assert!(got.starts_with("quick brown fox **jumps**") && got.contains("\n\n- first item\n- second item\n\nLast"), "{got:?}");
    assert!(rt.state.sel.is_empty() && rt.state.writing.is_none());

    key(&mut rt, "X");
    assert_eq!(text(&rt), "# Head one\n\nThe Xwords here.");
    types(&mut rt, "yz");
    assert_eq!(text(&rt), "# Head one\n\nThe Xyzwords here.", "typing carries on from there");
    press(&mut rt, Key::Escape, Mods::default());
    cmd(&mut rt, 'z');
    assert_eq!(text(&rt), WORDS, "one step back");
}

#[test]
fn a_click_puts_the_caret_on_the_letter_and_a_second_takes_the_word() {
    let mut rt = page(WORDS);
    let at = in_block(&rt, 1, 34.0);
    rt.pointer_move(at[0], at[1]);
    click(&mut rt, at);
    assert_eq!(rt.state.writing.as_ref().unwrap().edit.range(), (4, 4));
    press(&mut rt, Key::Escape, Mods::default());
    rt.frame(1.0);
    rt.pointer_move(at[0], at[1]);
    double(&mut rt, at);
    assert_eq!(rt.state.writing.as_ref().map(|w| w.edit.range()).or(rt.state.span.as_ref().map(|s| (s.from.1, s.to.1))), Some((4, 9)));
}

#[test]
fn a_drag_out_of_the_block_being_typed_in_picks_blocks() {
    let mut rt = page(WORDS);
    rt.update(|s, tx| { s.write(1, 0); tx.focus("write", false); });
    settle(&mut rt);
    let (a, b) = (in_block(&rt, 1, 60.0), in_block(&rt, 2, 60.0));
    swipe(&mut rt, a, b);
    assert_eq!(rt.state.span_text().as_deref(), Some("The quick brown fox **jumps** over the dog.\n\n- first item\n- second item"));
    press(&mut rt, Key::Down, Mods { shift: true, ..Mods::default() });
    assert_eq!(rt.state.span_blocks(), Some((1, 3)));
    press(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(text(&rt), "# Head one");
    press(&mut rt, Key::Escape, Mods::default());
    cmd(&mut rt, 'z');
    assert_eq!(text(&rt), WORDS);
}

#[test]
fn select_all_takes_the_block_and_then_the_page() {
    let mut rt = page(WORDS);
    rt.update(|s, tx| { s.write(1, 3); tx.focus("write", false); });
    settle(&mut rt);
    cmd(&mut rt, 'a');
    let n = rt.state.blocks[1].text.len();
    assert_eq!(rt.state.writing.as_ref().map(|w| w.edit.range()), Some((0, n)));
    cmd(&mut rt, 'a');
    assert_eq!(rt.state.span_text().as_deref(), Some(WORDS));
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.span.is_none());
    cmd(&mut rt, 'a');
    assert_eq!(rt.state.span_text().as_deref(), Some(WORDS), "with nothing being typed too");
    press(&mut rt, Key::Delete, Mods::default());
    assert_eq!(text(&rt), "");
    types(&mut rt, "new");
    assert_eq!(text(&rt), "new");
}

#[test]
fn bold_goes_round_what_is_picked_and_off_again() {
    let mut rt = page("one two three");
    rt.update(|s, tx| { s.write(0, 0); s.writing.as_mut().unwrap().edit.set_selection(4, 7); tx.focus("write", false); });
    settle(&mut rt);
    cmd(&mut rt, 'b');
    assert_eq!(text(&rt), "one **two** three");
    cmd(&mut rt, 'b');
    assert_eq!(text(&rt), "one two three");
}

#[test]
fn zoom_keys_work_while_typing_and_the_window_has_its_own() {
    let mut rt = page(WORDS);
    rt.update(|s, tx| { s.write(1, 3); tx.focus("write", false); });
    settle(&mut rt);
    let z = rt.state.cam().z;
    cmd(&mut rt, '=');
    assert!((rt.state.cam().z / z - 1.25).abs() < 0.01 && rt.state.writing.is_some());
    cmd(&mut rt, '0');
    assert_eq!(rt.state.cam().z, 1.0);
    press(&mut rt, Key::Command('='), PRIMARY.union(Mods::ALT));
    settle(&mut rt);
    assert_eq!((rt.state.prefs.scale, rt.state.cam().z), (1.1, 1.0));
    // Presses still land where they look like they do.
    press(&mut rt, Key::Escape, Mods::default());
    let at = in_block(&rt, 1, 34.0);
    rt.pointer_move(at[0], at[1]);
    click(&mut rt, at);
    assert_eq!(rt.state.writing.as_ref().map(|w| w.edit.range()), Some((4, 4)));
}

fn pastes(rt: &mut Runtime<App>, c: &rune::ClipboardContent, plain: bool) {
    rt.update(|s, tx| s.paste_in(c, plain, tx));
    settle(rt);
}
fn links(rt: &Runtime<App>) -> Vec<String> { shapes(rt).iter().filter_map(|s| if let Kind::Web { url, .. } = &s.kind { Some(url.clone()) } else { None }).collect() }

#[test]
fn a_pasted_link_becomes_the_thing_it_links_to_or_goes_in_the_line() {
    let film = rune::ClipboardContent::new("https://youtu.be/aircAruvnKk");
    // On the board, and undone.
    let mut rt = blank();
    pastes(&mut rt, &film, false);
    assert_eq!(links(&rt), ["https://youtu.be/aircAruvnKk"]);
    assert!(matches!(shapes(&rt)[0].kind, Kind::Web { film: true, .. }));
    cmd(&mut rt, 'z');
    assert!(shapes(&rt).is_empty());
    // On an empty line it sits in the text, as wide as the column.
    let mut rt = page("First line.");
    rt.update(|s, _| s.write_end());
    settle(&mut rt);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.writing.as_ref().is_some_and(|w| w.edit.text.is_empty()));
    pastes(&mut rt, &film, false);
    let s = shapes(&rt)[0].clone();
    assert_eq!(text(&rt).trim_end(), format!("First line.\n\n[[{}]]", s.id));
    assert!((s.w - rt.state.page().column().text_w()).abs() < 1.0);
    // Inside a line it's words.
    let mut rt = page("Watch");
    let at = in_block(&rt, 0, 20.0);
    click(&mut rt, at);
    pastes(&mut rt, &rune::ClipboardContent::new(" https://a.b/c "), false);
    assert!(links(&rt).is_empty());
    assert!(text(&rt).starts_with("W") && text(&rt).contains("https://a.b/c"), "{}", text(&rt));
    // Over a picked word it's what the word points at, and plain it's only the address.
    for (plain, want) in [(false, "[Watch](https://a.b/c)"), (true, "https://a.b/c")] {
        let mut rt = page("Watch");
        let at = in_block(&rt, 0, 20.0);
        click(&mut rt, at);
        rt.update(|s, _| s.writing.as_mut().unwrap().edit.set_selection(0, 5));
        pastes(&mut rt, &rune::ClipboardContent::new("https://a.b/c"), plain);
        assert_eq!(text(&rt).trim_end(), want);
    }
}

#[test]
fn a_link_read_after_it_was_added_fills_in_without_a_step_to_undo() {
    use crate::web::{Found, News, Picture};
    let mut rt = blank();
    pastes(&mut rt, &rune::ClipboardContent::new("https://a.b/c"), false);
    let f = Found { title: "A page".into(), site: "a.b".into(), picture: Some(Picture { file: "x.png".into(), size: [1200.0, 600.0] }), done: true, ..Found::default() };
    rt.state.links.wire.aside(move |say| say(News::Link("https://a.b/c".into(), f)));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !matches!(&shapes(&rt)[0].kind, Kind::Web { known: true, .. }) {
        assert!(std::time::Instant::now() < end);
        rt.update(|s, tx| { s.roll_on(tx); });
    }
    let s = shapes(&rt)[0].clone();
    assert!(matches!(&s.kind, Kind::Web { title, .. } if title == "A page"));
    assert!((s.h - (s.w / 2.0 + crate::media::CAPTION)).abs() < 1.0);
    // Made wider by a corner, the picture keeps its shape and the words their height.
    settle(&mut rt);
    let r = rt.state.bounds(&s).grow(4.0);
    let from = on(&rt, [r.right(), r.bottom()]);
    drag(&mut rt, from, [from[0] - 120.0, from[1] - 60.0]);
    let n = shapes(&rt)[0].clone();
    assert!(n.w < s.w - 40.0, "{} {}", n.w, s.w);
    assert!(((n.h - crate::media::CAPTION) / n.w - 0.5).abs() < 0.01);
    cmd(&mut rt, 'z');
    cmd(&mut rt, 'z');
    assert!(shapes(&rt).is_empty(), "one step for the resize, one for the paste");
}

#[test]
fn pictures_and_videos_are_dropped_and_added_from_the_box() {
    let dir = std::env::temp_dir().join(format!("canvas-media-{}", std::process::id()));
    let store = crate::store::Store::at(&dir).unwrap();
    let png = rune::ClipboardImage::from_rgba(40, 20, &[200; 40 * 20 * 4]).unwrap();
    std::fs::write(dir.join("a.png"), png.png()).unwrap();
    std::fs::write(dir.join("b.mp4"), b"not much of a film").unwrap();
    std::fs::write(dir.join("c.txt"), b"words").unwrap();
    let mut rt = Runtime::new(App::new(vec![Page::new("Test")], Some(store.clone())), ui::view, (1280.0, 820.0), Env { system_dark: false, scale: 2.0 });
    settle(&mut rt);
    rt.update(|s, _| s.add_files(&[dir.join("a.png"), dir.join("b.mp4"), dir.join("c.txt")], crate::media::Place::At([1200.0, 100.0])));
    settle(&mut rt);
    let kinds: Vec<&str> = shapes(&rt).iter().map(|s| s.kind.name()).collect();
    assert_eq!(kinds, ["image", "video"]);
    assert!(rt.state.problem.as_ref().is_some_and(|p| p.contains("c.txt")));
    rt.state.problem = None;
    let Kind::Video { file, .. } = &shapes(&rt)[1].kind else { panic!() };
    assert_eq!(std::fs::read(store.media_path(file)).unwrap(), b"not much of a film");
    // A copied picture, with nothing else beside it.
    pastes(&mut rt, &rune::ClipboardContent::default().with_image(png), false);
    assert_eq!(shapes(&rt).len(), 3);
    // The box takes a link without its https, or a path.
    for (t, name) in [("example.com".to_owned(), "website"), (dir.join("a.png").display().to_string(), "image")] {
        rt.update(|s, _| s.sel.clear());
        key(&mut rt, "u");
        assert!(rt.state.asking.is_some());
        rt.frame(0.1);
        types(&mut rt, &t);
        press(&mut rt, Key::Enter, Mods::default());
        assert!(rt.state.asking.is_none());
        assert_eq!(shapes(&rt).last().unwrap().kind.name(), name);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_agent_finds_things_fast_and_reads_the_json() {
    use crate::agent::run;
    use serde_json::json;
    let mut rt = runtime(vec![Page::new("Biology"), { let mut p = Page::new("Maths"); p.note = "# Limits\n\nThe derivative is a limit.".into(); p }]);
    let mut ask = |op: &str, a: serde_json::Value| { let mut r = None; rt.update(|s, _| r = Some(run(s, op, &a))); r.unwrap() };
    let made = ask("draw", json!({ "page": "Biology", "shapes": [{ "kind": "note", "text": "Mitochondria make ATP" }, { "kind": "web", "url": "https://a.b/cells" }] })).unwrap();
    let id = made["shapes"][0]["id"].clone();
    let hits = ask("search", json!({ "query": "atp mito" })).unwrap();
    assert!(hits.to_string().contains(&id.to_string().replace('"', "")), "{hits}");
    assert!(ask("search", json!({ "query": "derivative limit" })).unwrap().to_string().contains("Maths"));
    let one = ask("read_json", json!({ "page": "Biology", "shape": id })).unwrap();
    assert!(one.to_string().contains("Mitochondria make ATP"));
    let note = ask("read_json", json!({ "page": "Maths", "at": "/note" })).unwrap();
    assert!(note.to_string().contains("The derivative is a limit."));
    assert!(ask("read_json", json!({ "page": "Maths", "at": "/nope" })).is_err());
}

fn talk(note: &str) -> Runtime<App> {
    let mut rt = page(note);
    press(&mut rt, Key::Function(5), Mods::default());
    settle(&mut rt);
    rt
}
fn at(rt: &Runtime<App>) -> (usize, usize) { let t = rt.state.talk.as_ref().expect("presenting"); (t.at, t.step) }

#[test]
fn a_page_is_presented_a_click_at_a_time() {
    let mut rt = talk("---\n\n# One\n\n* a\n* b\n\n---\n\n## Two\n\nWords\n\n---\n\n## Three\n\nMore");
    assert_eq!(at(&rt), (0, 0));
    for want in [(0, 1), (0, 2), (1, 0)] { key(&mut rt, " "); assert_eq!(at(&rt), want); }
    press(&mut rt, Key::Left, Mods::default());
    assert_eq!(at(&rt), (0, 2), "a slide gone back to is as it was left");
    press(&mut rt, Key::Right, Mods { shift: true, ..Mods::default() });
    assert_eq!(at(&rt), (1, 0));
    key(&mut rt, "3");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(at(&rt), (2, 0));
    press(&mut rt, Key::Right, Mods::default());
    assert_eq!(at(&rt), (2, 0), "it stops at the last");
    press(&mut rt, Key::Home, Mods::default());
    click(&mut rt, [900.0, 500.0]);
    assert_eq!(at(&rt), (0, 1), "a click goes on too");
    key(&mut rt, "b");
    key(&mut rt, " ");
    assert_eq!(at(&rt), (0, 1), "the first press only brings the slide back");
    let note = rt.state.page().note.clone();
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.talk.is_none() && rt.state.page().note == note);
}

#[test]
fn every_slide_can_be_seen_and_gone_to() {
    let mut rt = talk("# One\n\n## Two\n\nx\n\n## Three\n\ny\n\n## Four\n\nz");
    key(&mut rt, "o");
    settle(&mut rt);
    assert!(rt.find("thumb-3").is_some());
    press(&mut rt, Key::Right, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(at(&rt), (1, 0));
    key(&mut rt, "o");
    settle(&mut rt);
    tap(&mut rt, "thumb-2");
    assert_eq!(at(&rt), (2, 0));
}

#[test]
fn a_graph_on_a_slide_still_drags_and_the_laser_leaves_nothing() {
    let mut rt = runtime(vec![seed::TEMPLATES[7].2()]);
    press(&mut rt, Key::Function(5), Mods::default());
    key(&mut rt, "3");
    press(&mut rt, Key::Enter, Mods::default());
    settle(&mut rt);
    let id = shapes(&rt).iter().find(|s| matches!(s.kind, Kind::Plot { .. })).unwrap().id;
    let src = |rt: &Runtime<App>| match &rt.state.get(id).unwrap().kind { Kind::Plot { src, .. } => src.clone(), _ => String::new() };
    let was = src(&rt);
    // Somewhere along the bottom of the graph is the row of sliders.
    let name = format!("touch-{id}");
    let [x, y, w, h] = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.ends_with(&name))).unwrap().rect;
    let mut moved = false;
    for up in 1..12 {
        let to = [x + w * 0.35, y + h - up as f32 * 6.0];
        drag(&mut rt, to, [to[0] - 40.0, to[1]]);
        assert_eq!(at(&rt), (2, 0), "dragging a graph doesn't turn the slide");
        if src(&rt) != was { moved = true; break; }
    }
    assert!(moved, "a slider moved");
    let after = src(&rt);
    key(&mut rt, "l");
    drag(&mut rt, [300.0, 300.0], [800.0, 500.0]);
    assert_eq!((at(&rt), src(&rt)), ((2, 0), after));
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.talk.is_some(), "the first Escape puts the laser away");
    key(&mut rt, "d");
    drag(&mut rt, [300.0, 300.0], [800.0, 500.0]);
    key(&mut rt, "c");
    press(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.talk.is_none());
}

#[test]
fn the_laser_on_the_board_changes_nothing() {
    let mut rt = page("Some words here");
    key(&mut rt, "x");
    assert_eq!(rt.state.tool, Tool::Laser);
    let rev = rt.state.page().rev;
    drag(&mut rt, STAGE, SIDE);
    click(&mut rt, STAGE);
    assert_eq!((rt.state.page().rev, shapes(&rt).len(), rt.state.can_undo()), (rev, 0, false));
    assert!(rt.state.writing.is_none());
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.tool, Tool::Select);
}

#[test]
fn what_lies_beside_the_text_goes_with_its_slide() {
    let mut p = seed::TEMPLATES[5].2();
    p.title = "Plan".into();
    let rt = runtime(vec![p]);
    let deck = rt.state.deck();
    let beside = deck.iter().flat_map(|s| s.cols.iter().flatten()).filter(|b| matches!(&b.what, crate::deck::What::Shapes(ids) if ids.len() == 5)).count();
    assert_eq!(beside, 1, "three boxes and the two arrows between them: {deck:?}");
    // A board with no text on it is a slide for each group of shapes.
    let mut p = Page::new("");
    for x in [0.0, 100.0, 900.0] { p.shapes.push(std::rc::Rc::new(Shape::new(Kind::Geo { geo: Geo::Rect, label: "x".into() }, x, 0.0, 80.0, 80.0, Style::default()))); }
    assert_eq!(runtime(vec![p]).state.deck().len(), 2);
}

#[test]
fn too_much_for_a_slide_is_shrunk_to_fit() {
    let lines: String = (0..30).map(|i| format!("- line {i} of a list that goes on\n")).collect();
    let mut rt = talk(&format!("---\n\n# Long\n\n{lines}"));
    for _ in 0..4 { settle(&mut rt); }
    let shown = rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("bit-"))).map(|e| e.rect[1] + e.rect[3]).fold(0.0, f32::max);
    // The slide is 50 down in this window, and its words end 660 down in it.
    assert!(shown > 600.0 && shown < 711.5, "{shown}");
}

#[test]
fn a_box_drawn_from_anywhere_picks_the_text_it_covers() {
    let note = "testing\n\nasdf\n\nasd\n\nfas\n\ndfa";
    let picked = |from: P, to: P| {
        let mut rt = page(note);
        let (a, b) = (on(&rt, from), on(&rt, to));
        drag(&mut rt, a, b);
        (rt.state.span_text(), rt)
    };
    let rt = page(note);
    let t = rt.state.tops().unwrap();
    let c = rt.state.page().column();
    let (left, right, end) = (c.x - 12.0, c.x + c.w + 40.0, t[t.len() - 1]);
    // From the side of the page, from its margin, from above the words, from below, and from the right.
    for (from, to) in [([left, t[0] - 6.0], [c.text_x() + 200.0, end + 30.0]), ([c.x + 10.0, t[0] - 6.0], [c.text_x() + 200.0, end + 30.0]), ([right, end + 60.0], [c.text_x() + 20.0, t[0] - 6.0]), ([c.text_x() + 300.0, end + 60.0], [c.text_x() + 1.0, t[0] + 1.0])] {
        let (got, _) = picked(from, to);
        assert_eq!(got.as_deref(), Some(note), "{from:?} to {to:?}");
    }
    let (some, mut rt) = picked([left, t[1] + 4.0], [c.text_x() + 60.0, t[3] - 14.0]);
    assert_eq!(some.as_deref(), Some("asdf\n\nasd"));
    press(&mut rt, Key::Delete, Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.page().note, "testing\n\nfas\n\ndfa");
    cmd(&mut rt, 'z');
    assert_eq!(rt.state.page().note, note);
    // Typed over: the typing goes first, then the words come back.
    let (_, mut rt) = picked([left, t[1] + 4.0], [c.text_x() + 60.0, t[3] - 14.0]);
    types(&mut rt, "new");
    assert_eq!(rt.state.page().note, "testing\n\nnew\n\nfas\n\ndfa");
    for _ in 0..4 { if rt.state.page().note != note { cmd(&mut rt, 'z'); } }
    assert_eq!(rt.state.page().note, note);
    let (none, _) = picked([left, t[0]], [c.x + 20.0, end]);
    assert_eq!(none, None, "a box that stays in the margin reaches no words");
}

/// Draws until math that renders on another thread is in.
fn render(rt: &mut Runtime<App>) {
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(8));
        rt.update(|s, tx| { let new = s.math.changed(); if new { s.whole.set(2); s.settling.set(2); } s.redraw_typed(new, tx); });
        settle(rt);
    }
}

const KINDS: &str = "# Rules\n\nplain words\nover two lines\n\n| Rule | Derivative |\n|---|---|\n| Power | $\\frac{d}{dx} x^n = n x^{n-1}$ |\n| Product | b |\n\n> [!NOTE]\n> hello there\n> and more\n\n> a quote\n> of two lines\n\n```mermaid\nflowchart LR\nA --> B\n```\n\n```rust\nfn a() {}\nfn b() {}\n```\n\n$$\n\\frac{x^2}{2}\n$$\n\ntext with $\\frac{a}{b}$ in it\n\n- one\n- two\n  - three\n\n1. a\n2. b\n\n## Two\n\n### Three\n\n- [ ] box\n- [x] done";

#[test]
fn nothing_moves_when_a_block_is_typed_in() {
    let mut rt = page(KINDS);
    render(&mut rt);
    let tall = |rt: &Runtime<App>| rt.state.blocks.iter().map(|b| rt.state.heights.borrow()[&b.id]).collect::<Vec<_>>();
    let read = tall(&rt);
    let mut odd = Vec::new();
    for i in 0..read.len() {
        rt.update(|s, tx| { s.write(i, usize::MAX); tx.focus("write", false); });
        settle(&mut rt);
        assert!(rt.find("write").is_some(), "no field for {:?}", rt.state.blocks[i].text);
        for (j, (a, b)) in read.iter().zip(tall(&rt)).enumerate() { if (a - b).abs() > 0.6 { odd.push(format!("typing in {:?} moved {j} from {a} to {b}", rt.state.blocks[i].text)); } }
        assert_eq!(rt.state.page().note, KINDS);
    }
    press(&mut rt, Key::Escape, Mods::default());
    settle(&mut rt);
    assert!(odd.is_empty(), "{odd:#?}");
    assert_eq!(tall(&rt), read);
}

#[test]
fn a_table_is_typed_in_a_cell_at_a_time() {
    let mut rt = page("| a | b |\n|---|---|\n| c | |\n\nafter");
    rt.update(|s, tx| { s.write(0, 2); tx.focus("write", false); });
    settle(&mut rt);
    let typed = |rt: &Runtime<App>| rt.state.writing.as_ref().map(|w| (w.cut.part, w.edit.text.clone()));
    assert_eq!(typed(&rt), Some((Part::Cell(0, 0), "a".into())));
    press(&mut rt, Key::Tab, Mods::default());
    types(&mut rt, "new");
    press(&mut rt, Key::Tab, Mods::default());
    press(&mut rt, Key::Tab, Mods::default());
    types(&mut rt, "d");
    assert_eq!(rt.state.page().note, "| a | new |\n|---|---|\n| c | d|\n\nafter");
    press(&mut rt, Key::Tab, Mods::default());
    assert_eq!(typed(&rt), Some((Part::Cell(3, 0), String::new())), "Tab past the end adds a row");
    types(&mut rt, "e");
    press(&mut rt, Key::Enter, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.page().note, "| a | new |\n| --- | --- |\n| c | d |\n| e |  |\n\nafter", "Enter on an empty row takes it out and leaves");
    assert_eq!(typed(&rt), Some((Part::All, String::new())));
    rt.update(|s, tx| { s.write(0, 2); tx.focus("write", false); });
    settle(&mut rt);
    tap(&mut rt, "col-more");
    types(&mut rt, "z");
    assert!(rt.state.page().note.starts_with("| a | z | new |\n| --- | --- | --- |\n| c |  | d |"), "{}", rt.state.page().note);
    press(&mut rt, Key::Escape, Mods::default());
    cmd(&mut rt, 'z');
    assert!(rt.state.page().note.starts_with("| a | new |"), "{}", rt.state.page().note);
}

#[test]
fn a_page_waits_for_its_math_before_it_shows() {
    let mut rt = page("words and $\\frac{a}{b}$\n\nmore");
    rt.update(|s, _| { s.opened.clear(); s.load_text(); });
    assert!(rt.state.veiled(), "the source would show first");
    settle(&mut rt);
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(8));
        rt.update(|s, tx| { let new = s.math.changed(); s.unveil(new, tx); });
        settle(&mut rt);
    }
    assert!(!rt.state.veiled(), "it shows again, math or not");
    rt.update(|s, _| s.load_text());
    assert!(!rt.state.veiled(), "only the first time it's opened");
}

#[test]
fn a_guess_at_a_table_counts_the_rows_drawn() {
    let mut rt = page("| a | b |\n|---|---|\n| one | x |\n| two | y |\n| three | z |");
    settle(&mut rt);
    for (n, word) in ["a", "one", "two", "three"].into_iter().enumerate() {
        let (tops, c) = (rt.state.tops().expect("laid out"), rt.state.page().column());
        let y = tops[0] + (n as f32 + 0.5) * (tops[1] - tops[0]) / 4.3;
        rt.update(|s, _| s.guess_caret([c.text_x() + 8.0, y]));
        assert_eq!(rt.state.writing.as_ref().map(|w| w.edit.text.as_str()), Some(word));
    }
}

#[test]
fn a_press_on_an_untidy_table_types_in_the_cell_it_was_on() {
    let t = "|Rule|Derivative|\n|-|-|\n|Power|a|\n|Product|b|\n|Quotient|c|";
    for (word, line, col) in [("Power", 2, 0), ("Product", 3, 0), ("Quotient", 4, 0), ("b|", 3, 1)] {
        let mut rt = page(t);
        rt.update(|s, _| s.write(0, t.find(word).unwrap() + 1));
        let w = rt.state.writing.as_ref().expect("typing");
        assert_eq!((w.cut.part, w.edit.text.as_str()), (Part::Cell(line, col), word.trim_end_matches('|')));
        assert_eq!(w.edit.range(), (1, 1));
    }
}

/// The block's fence, and the page as it is now.
fn note(rt: &Runtime<App>) -> String { rt.state.page().note.clone() }

#[test]
fn a_block_from_a_plugin_is_put_in_by_name_and_filled_in() {
    let mut rt = page("words");
    rt.update(|s, tx| { s.write(0, 5); tx.focus("write", false); });
    settle(&mut rt);
    press(&mut rt, Key::Enter, Mods::default());
    types(&mut rt, "/truth");
    press(&mut rt, Key::Enter, Mods::default());
    settle(&mut rt);
    assert_eq!(note(&rt), "words\n\n```truth-table\nas: T F\np -> q\nnot p or q\n```");
    // It opens in its form, ready to type in, and each pick is written into the page.
    assert!(rt.find("block-body").is_some(), "no form");
    tap(&mut rt, "pick-0-1 0");
    assert!(note(&rt).contains("as: 1 0\n"), "{}", note(&rt));
    tap(&mut rt, "form-raw");
    settle(&mut rt);
    assert!(rt.find("block-body").is_none() && rt.find("write").is_some(), "its source");
    tap(&mut rt, "form-raw");
    settle(&mut rt);
    cmd(&mut rt, 'z');
    assert!(note(&rt).contains("as: T F\n"), "{}", note(&rt));
    cmd(&mut rt, 'y');
    assert!(note(&rt).contains("as: 1 0\n"), "{}", note(&rt));
    tap(&mut rt, "form-done");
    assert!(rt.state.writing.is_none());
    // All of what was done in the form is one step for the page.
    cmd(&mut rt, 'z');
    assert!(!note(&rt).contains("1 0"), "{}", note(&rt));
}

#[test]
fn cells_in_a_form_are_typed_in_like_a_spreadsheet() {
    let mut rt = page("```chart\nkind: bars\nDay, Read\nMon, 3\n```");
    let i = rt.state.page().column();
    let tops = rt.state.tops().unwrap();
    let at = on(&rt, [i.text_x() + 200.0, tops[0] + 100.0]);
    click(&mut rt, at);
    settle(&mut rt);
    tap(&mut rt, "cell-1-1");
    types(&mut rt, "0");
    assert!(note(&rt).contains("Mon, 30") || note(&rt).contains("Mon, 03"), "{}", note(&rt));
    press(&mut rt, Key::Tab, Mods::default());
    types(&mut rt, "Tue");
    press(&mut rt, Key::Tab, Mods::default());
    types(&mut rt, "7");
    assert!(note(&rt).ends_with("Tue, 7\n```"), "{}", note(&rt));
    tap(&mut rt, "grid-col");
    tap(&mut rt, "cell-0-2");
    types(&mut rt, "Done, twice");
    assert!(note(&rt).contains("Day, Read, \"Done, twice\"\n"), "{}", note(&rt));
}

#[test]
fn a_handle_and_a_slider_in_a_block_are_one_step_each() {
    let mut rt = page("```unit-circle\nangle: 45\nwave: false\n```");
    let was = note(&rt);
    let id = rt.state.blocks[0].id;
    let handle = format!("m{id}-hp");
    let p = rt.find(&handle).expect("the point on the circle");
    drag(&mut rt, [p.0, p.1], [p.0 - 79.0, p.1 - 33.0]);
    assert!(note(&rt).contains("angle: 90"), "{}", note(&rt));
    assert!(rt.state.writing.is_none(), "dragging it doesn't open the form");
    cmd(&mut rt, 'z');
    assert_eq!(note(&rt), was);
    cmd(&mut rt, 'z');
    assert_eq!(note(&rt), was, "nothing else was left to undo");
}

#[test]
fn the_gallery_finds_a_block_and_adds_it_as_it_was_left() {
    let mut rt = page("words");
    key(&mut rt, "b");
    settle(&mut rt);
    types(&mut rt, "pyramid");
    press(&mut rt, Key::Enter, Mods::default());
    settle(&mut rt);
    assert!(rt.state.gallery.is_none());
    assert!(note(&rt).starts_with("words\n\n```layers\n"), "{}", note(&rt));
}

#[test]
fn a_plugin_is_written_tried_and_kept() {
    let root = std::env::temp_dir().join(format!("canvas-plugins-{}", new_id()));
    let store = crate::store::Store::at(&root).unwrap();
    crate::plug::set_up(Some(store.plugins()), &[]);
    let mut rt = Runtime::new(App::new(vec![Page::new("Test")], Some(store)), ui::view, (1280.0, 820.0), Env { system_dark: false, scale: 2.0 });
    settle(&mut rt);
    rt.update(|s, tx| crate::studio::new(s, 0, tx));
    settle(&mut rt);
    cmd(&mut rt, 'a');
    types(&mut rt, "plugin({ name: 'Greeting' }); block({ name: 'greet', draw: () => 'hello' }); oops(");
    tap(&mut rt, "studio-save");
    assert!(std::fs::read_dir(root.join("plugins")).unwrap().next().is_none(), "one that's broken isn't kept");
    let (x, y) = rt.find("plugin-code").unwrap();
    click(&mut rt, [x, y]);
    cmd(&mut rt, 'a');
    types(&mut rt, "plugin({ name: 'Greeting' }); block({ name: 'greet', draw: () => 'hello' });");
    tap(&mut rt, "studio-save");
    assert!(root.join("plugins/greeting.js").exists());
    assert!(crate::plug::blocks().iter().any(|m| m.name == "greet"));
    // An agent has the same plugins.
    let v = crate::agent::run(&mut rt.state, "list_plugins", &serde_json::json!({ "plugin": "Greeting" })).unwrap();
    assert_eq!((v["plugins"][0]["blocks"][0]["example"].as_str(), v["plugins"][0]["mine"].as_bool()), (Some("```greet\n```"), Some(true)));
    assert!(crate::agent::run(&mut rt.state, "save_plugin", &serde_json::json!({ "code": "nope()" })).unwrap_err().contains("Line 1"));
    assert!(crate::agent::run(&mut rt.state, "save_plugin", &serde_json::json!({ "code": "plugin({ name: 'X' }); func('one(x)', '1')", "plugin": "../../up" })).unwrap()["id"] == "up");
    crate::agent::run(&mut rt.state, "remove_plugin", &serde_json::json!({ "plugin": "greeting" })).unwrap();
    assert!(!crate::plug::blocks().iter().any(|m| m.name == "greet") && root.join("deleted/plugin-greeting.js").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn turning_a_block_doesnt_move_what_is_under_it() {
    let mut at = Vec::new();
    for angle in [45, 113, 90, 330] {
        let mut rt = page(&format!("```unit-circle\nangle: {angle}\n```\n\nafter"));
        for _ in 0..40 { std::thread::sleep(std::time::Duration::from_millis(8)); rt.update(|s, _| { s.math.changed(); }); settle(&mut rt); }
        at.push(rt.state.tops().unwrap()[1]);
    }
    assert!(at.iter().all(|y| (y - at[0]).abs() < 0.5), "{at:?}");
}

#[test]
fn a_link_is_picked_followed_and_kept_when_its_page_is_renamed() {
    let mut a = Page::new("Integration");
    a.note = "Uses the [[chain rule]].".into();
    let mut rt = runtime(vec![a, Page::new("Chain rule"), Page::new("Limits")]);
    let i = rt.state.pages.iter().position(|p| p.title == "Limits").unwrap();
    rt.update(|s, _| s.open(i));
    settle(&mut rt);
    tap(&mut rt, "sheet");
    types(&mut rt, "See [[cha");
    assert_eq!(rt.state.slashes().len(), 2, "the page, and one by just that name");
    press(&mut rt, Key::Enter, Mods::default());
    types(&mut rt, " first");
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(text(&rt), "See [[Chain rule]] first");
    settle(&mut rt);

    // The words go where they say, and a click beside them still types.
    let at = in_block(&rt, 0, 50.0);
    rt.pointer_move(at[0], at[1]);
    click(&mut rt, at);
    settle(&mut rt);
    assert_eq!((rt.state.page().title.as_str(), rt.state.pages.len()), ("Chain rule", 3));
    assert_eq!(rt.state.linked_from(rt.state.page().id).iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["Integration", "Limits"]);

    tap(&mut rt, "title");
    cmd(&mut rt, 'a');
    types(&mut rt, "Chains");
    press(&mut rt, Key::Escape, Mods::default());
    let id = rt.state.page().id;
    rt.update(|s, _| s.finish_edit());
    assert_eq!(rt.state.linked_from(id).len(), 2, "the links followed the name");
    press(&mut rt, Key::Left, Mods { alt: true, ..Mods::default() });
    settle(&mut rt);
    assert_eq!(text(&rt), "See [[Chains]] first");
    let at = in_block(&rt, 0, 8.0);
    rt.pointer_move(at[0], at[1]);
    click(&mut rt, at);
    assert!(rt.state.writing.is_some());

    rt.update(|s, tx| s.follow("https://page.canvas/New%20one", tx));
    assert_eq!((rt.state.page().title.as_str(), rt.state.pages.len()), ("New one", 4), "a page that isn't there is started");
}

#[test]
fn words_are_found_and_changed_in_the_text_and_on_the_board() {
    let mut p = Page::new("Test");
    p.note = "A sin here, Sin there.\n\nNothing.\n\nOne more sin.".into();
    p.shapes.push(std::rc::Rc::new(Shape::new(Kind::Note { src: "sin and sin".into() }, 900.0, 60.0, 160.0, 120.0, Style::default())));
    let was = p.note.clone();
    let mut rt = runtime(vec![p]);
    cmd(&mut rt, 'h');
    rt.frame(0.05);
    types(&mut rt, "sin");
    assert_eq!(rt.state.found_within().len(), 4, "a shape counts once");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.within.as_ref().unwrap().at, 1);
    tap(&mut rt, "within-with");
    types(&mut rt, "cos");
    tap(&mut rt, "within-one");
    assert_eq!(text(&rt), "A sin here, cos there.\n\nNothing.\n\nOne more sin.");
    tap(&mut rt, "within-all");
    assert_eq!(text(&rt), "A cos here, cos there.\n\nNothing.\n\nOne more cos.");
    assert!(matches!(&shapes(&rt)[0].kind, Kind::Note { src } if src == "cos and cos"));
    tap(&mut rt, "within-close");
    assert!(rt.state.within.is_none());
    cmd(&mut rt, 'z');
    cmd(&mut rt, 'z');
    assert_eq!(text(&rt), was, "a step each");
}

#[test]
fn blanks_are_reviewed_and_the_answers_are_counted() {
    let mut rt = page("The {{mitochondria}} makes {{ATP}}.");
    assert_eq!(rt.state.cards(None).len(), 2);
    rt.update(|s, _| s.start_study(None, false));
    for _ in 0..2 { key(&mut rt, " "); key(&mut rt, "3"); }
    assert_eq!((rt.state.reviews.len(), rt.state.due_count(now_ms())), (2, 0));
    tap(&mut rt, "study-progress");
    let p = rt.state.study.as_ref().unwrap().progress.as_ref().expect("progress");
    assert_eq!((p.streak, p.cards, p.coming[2]), (1, 2, 2), "a first good answer is good for two days");
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.study.is_none());
}

#[test]
fn an_older_version_and_a_deleted_page_come_back() {
    let root = std::env::temp_dir().join(format!("canvas-past-{}", new_id()));
    let store = crate::store::Store::at(&root).unwrap();
    let mut p = Page::new("Kept");
    p.note = "The first words.".into();
    let id = p.id;
    store.save(&p).unwrap();
    // As if that was an hour ago.
    let long = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options().append(true).open(root.join(format!("pages/{id}.json"))).unwrap().set_modified(long).unwrap();
    let mut rt = runtime(vec![p, Page::new("Other")]);
    rt.update(|s, _| { s.store = Some(store.clone()); s.open_id(id); });
    settle(&mut rt);
    let at = in_block(&rt, 0, 20.0);
    rt.pointer_move(at[0], at[1]);
    click(&mut rt, at);
    types(&mut rt, "XYZ");
    press(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| { s.autosave(0.0); s.autosave(9.0); s.settle_files(); });
    assert_eq!(store.past(id).len(), 1);
    assert!(text(&rt).contains("XYZ") && store.load().0.iter().any(|p| p.note.contains("XYZ")), "written in the background");
    for _ in 0..3 { rt.update(|s, _| { s.touch(); s.save(); }); }
    assert_eq!(store.past(id).len(), 2, "the old one and one of today's, not one for every save");

    rt.update(|s, tx| s.open_past(tx));
    rt.frame(0.1);
    tap(&mut rt, "past-1");
    tap(&mut rt, "past-restore");
    assert_eq!(text(&rt), "The first words.");
    cmd(&mut rt, 'z');
    assert!(text(&rt).contains("XYZ"), "it's a step to undo");

    // Looking elsewhere on a page doesn't write it.
    rt.update(|s, _| s.save());
    let file = root.join(format!("pages/{id}.json"));
    let was = std::fs::metadata(&file).unwrap().modified().unwrap();
    rt.update(|s, _| { s.set_cam(Cam { x: 5.0, y: 6.0, z: 1.25 }); s.save(); });
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), was);
    assert_eq!(store.load().0.iter().find(|p| p.id == id).unwrap().cam, Cam { x: 5.0, y: 6.0, z: 1.25 });

    rt.update(|s, _| { s.touch(); s.autosave(20.0); s.autosave(30.0); s.delete_page(); });
    assert!(!file.exists() && rt.state.pages.len() == 1);
    cmd(&mut rt, ',');
    tap(&mut rt, "tab-Data");
    tap(&mut rt, &format!("undelete-{id}"));
    assert!(file.exists() && rt.state.pages.iter().any(|p| p.id == id));
    std::fs::remove_dir_all(root).unwrap();
}

/// A run that keeps its pages in a folder of its own, which goes with it.
struct Home { rt: Runtime<App>, dir: std::path::PathBuf }
impl Drop for Home { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }
fn home(name: &str, pages: Vec<Page>) -> Home {
    let dir = std::env::temp_dir().join(format!("canvas-{name}-{}", new_id()));
    let store = crate::store::Store::at(&dir).unwrap();
    let mut rt = Runtime::new(App::new(pages, Some(store)), ui::view, (1280.0, 820.0), Env { system_dark: false, scale: 1.0 });
    settle(&mut rt);
    Home { rt, dir }
}
/// Waits for the threads, as the window's poll does.
fn until(rt: &mut Runtime<App>, what: &str, f: impl Fn(&App) -> bool) {
    for _ in 0..2000 {
        rt.update(|s, tx| { s.roll_on(tx); });
        rt.frame(0.01);
        if f(&rt.state) { return; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never: {what}");
}

#[test]
fn a_pdf_is_read_highlighted_and_made_into_cards() {
    let mut h = home("pdf", vec![Page::new("Other")]);
    let f = h.dir.join("The cell.pdf");
    std::fs::write(&f, crate::pdf::tests::made(&["Every mitochondria makes ATP.\nIt is a small thing.", "Page two"])).unwrap();
    std::fs::write(h.dir.join("bad.pdf"), b"%PDF-1.4 nothing").unwrap();
    let rt = &mut h.rt;
    rt.update(|s, _| s.add_files(&[f, s.store.as_ref().unwrap().root().join("bad.pdf")], crate::media::Place::At([0.0, 0.0])));
    until(rt, "both read", |s| s.papers.reading == 0);
    assert!(rt.state.problem.take().is_some_and(|p| p.contains("bad.pdf")));
    assert_eq!((rt.state.page().title.as_str(), shapes(rt).len()), ("The cell", 2));
    settle(rt);
    rt.update(|s, _| { s.set_cam(Cam { x: -300.0, y: 40.0, z: 1.0 }); s.fit_soon = false; });
    settle(rt);
    until(rt, "a picture of the page", |s| s.papers.drawn() > 0);
    let p = shapes(rt)[0].clone();
    let all = rt.state.leaf(match &p.kind { Kind::Pdf { file, .. } => file, _ => panic!() }, 0).unwrap().0;
    let k = p.w / 612.0;
    let mid = |i: usize| { let w = &all[0].words[i]; [p.x + (w.x + w.w / 2.0) * k, p.y + (w.y + w.h / 2.0) * k] };

    // Two words, highlighted.
    let (a, b) = (on(rt, mid(1)), on(rt, mid(2)));
    drag(rt, a, b);
    assert_eq!(rt.state.quote_text().as_deref(), Some("mitochondria makes"));
    tap(rt, "mark-Green");
    let m = shapes(rt)[2].clone();
    assert!(matches!(&m.kind, Kind::Mark { on, words, rects } if *on == p.id && words == "mitochondria makes" && rects.len() == 1) && m.style.ink == Ink::Green, "{m:?}");
    // The page itself stays put, and a click on the highlight picks it.
    assert_eq!([shapes(rt)[0].x, shapes(rt)[0].y], [p.x, p.y]);
    click(rt, a);
    assert_eq!(rt.state.sel, [m.id]);
    // Moved from the menu, the page takes the highlight along, and goes with it.
    rt.update(|s, _| { s.sel = vec![p.id]; s.nudge([10.0, 5.0]); });
    assert_eq!(shapes(rt)[2].x, m.x + 10.0);
    cmd(rt, 'z');
    rt.update(|s, _| s.sel.clear());

    // A card of the sentence without the word, then one with a question typed.
    let c = on(rt, mid(3));
    double(rt, c);
    assert_eq!(rt.state.quote_text().as_deref(), Some("ATP."));
    rt.frame(0.1);
    tap(rt, "quote-blank");
    assert!(matches!(&shapes(rt)[3].kind, Kind::Card { front, back, .. } if front == "Every mitochondria makes **[ ? ]**." && back == "ATP."), "{:?}", shapes(rt)[3].kind);
    double(rt, c);
    rt.frame(0.1);
    tap(rt, "quote-card");
    types(rt, "energy");
    press(rt, Key::Escape, Mods::default());
    assert!(matches!(&shapes(rt)[4].kind, Kind::Card { front, back, .. } if front == "energy" && back == "ATP."));
    let (x, y) = (&shapes(rt)[3], &shapes(rt)[4]);
    assert!(!rt.state.bounds(x).meets(rt.state.bounds(y)), "one under the other");
    cmd(rt, 'z');
    assert_eq!(shapes(rt).len(), 4, "one step");

    // Ink goes over it, and the eraser leaves the page be.
    key(rt, "d");
    let (from, to) = (on(rt, [p.x + 100.0, p.y + 400.0]), on(rt, [p.x + 300.0, p.y + 400.0]));
    drag(rt, from, to);
    assert_eq!(shapes(rt).len(), 5);
    key(rt, "e");
    drag(rt, from, to);
    assert_eq!(shapes(rt).len(), 4);
    assert!(rt.state.find("small thing").iter().any(|h| h.shape == Some(p.id)), "its words are searched");
}

#[test]
fn labels_on_a_picture_are_hidden_moved_with_it_and_recalled() {
    let mut p = Page::new("Heart");
    let pic = Shape::new(Kind::Image { file: "none.png".into(), name: String::new() }, 900.0, 100.0, 300.0, 200.0, Style::default());
    let id = pic.id;
    p.shapes.push(std::rc::Rc::new(pic));
    let mut rt = runtime(vec![p]);
    rt.update(|s, _| s.set_cam(Cam { x: -300.0, y: 0.0, z: 1.0 }));
    rt.frame(0.1);
    key(&mut rt, "q");
    for [x, y] in [[920.0, 120.0], [1040.0, 200.0], [2.0, 500.0]] {
        let (a, b) = (on(&rt, [x, y]), on(&rt, [x + 80.0, y + 24.0]));
        drag(&mut rt, a, b);
        assert_eq!(rt.state.tool, Tool::Hide, "still in hand for the next one");
    }
    assert_eq!(shapes(&rt).len(), 3, "one off the picture isn't kept");
    assert!(shapes(&rt)[1..].iter().all(|s| s.on() == Some(id)));
    press(&mut rt, Key::Escape, Mods::default());

    // They go where it goes, and grow with it.
    let (a, b) = (on(&rt, [1150.0, 130.0]), on(&rt, [1190.0, 170.0]));
    drag(&mut rt, a, b);
    let s = shapes(&rt);
    assert!(s[0].x == 940.0 && s[0].y > 130.0);
    assert_eq!([s[1].x - s[0].x, s[1].y - s[0].y], [20.0, 20.0]);
    rt.update(|s, _| s.modify(id, |p| [p.w, p.h] = [600.0, 400.0]));
    assert_eq!([shapes(&rt)[1].x, shapes(&rt)[1].w], [980.0, 160.0]);
    rt.update(|s, _| s.undo());
    // A click looks under one.
    let at = on(&rt, [930.0, 130.0]);
    rt.update(|s, _| s.sel.clear());
    click(&mut rt, at);
    assert!(matches!(shapes(&rt)[1].kind, Kind::Hide { open: true, .. }));

    // A copy takes its labels, with a memory of their own.
    rt.update(|s, _| { s.sel = vec![id]; s.duplicate(); });
    assert_eq!(shapes(&rt).len(), 6);
    let new = shapes(&rt)[3].id;
    assert_eq!(shapes(&rt).iter().filter(|s| s.on() == Some(new)).count(), 2);
    rt.update(|s, _| { s.sel = vec![new]; s.delete_picked(); });
    assert_eq!(shapes(&rt).len(), 3, "and they go with it");

    assert_eq!(rt.state.cards(None).len(), 2);
    rt.update(|s, _| s.start_study(None, false));
    rt.frame(0.1);
    assert!(rt.find("study-picture").is_some() && rt.find("study-asked").is_some());
    key(&mut rt, " ");
    assert!(rt.find("study-asked").is_none(), "the answer is what's under it");
    key(&mut rt, "3");
    key(&mut rt, " ");
    key(&mut rt, "3");
    assert_eq!(rt.state.due_count(now_ms()), 0);
}

#[test]
fn a_picture_in_the_text_keeps_its_labels_as_the_words_above_it_grow() {
    let mut p = Page::new("Heart");
    let pic = Shape::new(Kind::Image { file: "none.png".into(), name: String::new() }, 0.0, 0.0, 300.0, 200.0, Style::default());
    p.note = format!("One line.\n\n[[{}]]\n\nAfter.", pic.id);
    p.shapes.push(std::rc::Rc::new(pic));
    let mut rt = runtime(vec![p]);
    let at = [shapes(&rt)[0].x, shapes(&rt)[0].y];
    key(&mut rt, "q");
    let (a, b) = (on(&rt, [at[0] + 20.0, at[1] + 30.0]), on(&rt, [at[0] + 90.0, at[1] + 60.0]));
    drag(&mut rt, a, b);
    press(&mut rt, Key::Escape, Mods::default());
    settle(&mut rt);
    let off = |rt: &Runtime<App>| { let s = shapes(rt); [s[1].x - s[0].x, s[1].y - s[0].y] };
    let was = off(&rt);
    assert!((was[0] - 20.0).abs() < 1.0 && (was[1] - 30.0).abs() < 1.0, "{was:?}");
    rt.update(|s, _| s.write_new(0, "More\nand more\nand more".into(), 0));
    settle(&mut rt);
    press(&mut rt, Key::Escape, Mods::default());
    settle(&mut rt);
    assert!(shapes(&rt)[0].y > at[1] + 20.0);
    let now = off(&rt);
    assert!((was[0] - now[0]).abs() < 0.1 && (was[1] - now[1]).abs() < 0.1, "{was:?} {now:?}");
}

#[test]
fn a_recording_leads_from_what_i_wrote_to_what_was_said_and_back() {
    use rune::{FakeMicrophone, RecordFormat, Recorder};
    let root = std::env::temp_dir().join(format!("canvas-sound-{}", new_id()));
    let mut p = Page::new("Lecture");
    p.note = "From before".into();
    let id = p.id;
    let mut rt = runtime(vec![p, Page::new("Other")]);
    let home = rt.state.pages.iter().position(|p| p.id == id).unwrap();
    rt.update(|s, _| s.open(home));
    settle(&mut rt);
    rt.state.store = Some(crate::store::Store::at(&root).unwrap());
    let beat = |rt: &mut Runtime<App>, ms: u64| for _ in 0..ms / 50 { std::thread::sleep(std::time::Duration::from_millis(50)); rt.update(|s, tx| { crate::sound::poll(s, tx); s.roll_on(tx); }); rt.frame(0.05); };
    let done = |rt: &mut Runtime<App>| for _ in 0..100 { if rt.state.taken.is_none() { break; } beat(rt, 50); };

    FakeMicrophone::sine(440.0, 0.5).install();
    let file = rt.state.store.as_ref().unwrap().media_path("a.wav");
    rt.update(|s, _| s.run_take(Recorder::to_file(file).format(RecordFormat::Wav)));
    beat(&mut rt, 600);
    assert!(rt.find("take-stop").is_some());
    let mut typed = rt.state.page().clone();
    typed.note = "From before\n\nMitosis has four phases".into();
    rt.update(|s, _| s.take_in(typed));
    beat(&mut rt, 600);
    let ink = Shape::new(Kind::Draw { pts: vec![[0.0, 0.0], [40.0, 20.0]], marker: false }, 900.0, 300.0, 40.0, 20.0, Style::default());
    let drawn = ink.id;
    rt.update(|s, _| s.change(|a| a.page_mut().shapes.push(std::rc::Rc::new(ink))));
    // Going to another page doesn't stop it, and it still lands where it was begun.
    let other = rt.state.pages.iter().position(|p| p.id != id).unwrap();
    rt.update(|s, _| s.open(other));
    beat(&mut rt, 300);
    rt.update(|s, _| s.stop_take());
    done(&mut rt);
    assert_eq!(rt.state.problem, None);
    let home = rt.state.pages.iter().position(|p| p.id == id).unwrap();
    rt.update(|s, _| s.open(home));
    settle(&mut rt);
    let (sound, secs, inks, lines) = shapes(&rt).iter().find_map(|s| if let Kind::Sound { secs, ink, lines, .. } = &s.kind { Some((s.id, *secs, ink.clone(), lines.clone())) } else { None }).expect("a recording");
    assert!(rt.state.page().note.starts_with(&format!("[[{sound}]]")), "{}", rt.state.page().note);
    assert!(secs > 1.0, "{secs}");
    assert_eq!(inks.iter().map(|i| i.0).collect::<Vec<_>>(), [drawn]);
    assert_eq!(lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["Mitosis has four phases"], "a line from before isn't part of it");
    assert!(lines[0].1 > 0.3 && lines[0].1 < inks[0].1, "{lines:?} {inks:?}");

    let line = crate::sound::Now::Line("Mitosis has four phases".into());
    assert_eq!(rt.state.said_at(&line), Some((sound, lines[0].1)));
    assert_eq!(rt.state.said_at(&crate::sound::Now::Line("From before".into())), None);
    assert!(rt.find(&format!("listen-{sound}")).is_some());
    rt.update(|s, tx| s.hear((sound, inks[0].1 + 3.0), tx));
    beat(&mut rt, 200);
    assert_eq!(rt.state.heard.as_ref().unwrap().now, Some(crate::sound::Now::Shape(drawn)));
    assert!(rt.state.hearing().is_some());
    rt.update(|s, tx| { s.open(other); crate::sound::poll(s, tx); });
    assert!(rt.state.heard.is_none(), "leaving the page ends it");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_recording_with_nothing_in_it_says_so() {
    use rune::{FakeMicrophone, RecordFormat, Recorder};
    let root = std::env::temp_dir().join(format!("canvas-silent-{}", new_id()));
    let mut rt = blank();
    rt.state.store = Some(crate::store::Store::at(&root).unwrap());
    FakeMicrophone::silence().install();
    let file = rt.state.store.as_ref().unwrap().media_path("a.wav");
    rt.update(|s, _| s.run_take(Recorder::to_file(file).format(RecordFormat::Wav)));
    for i in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        rt.update(|s, tx| { if i == 14 { s.stop_take(); } crate::sound::poll(s, tx); s.roll_on(tx); });
        rt.frame(0.05);
        if i > 14 && rt.state.taken.is_none() { break; }
    }
    assert!(rt.state.said.as_ref().is_some_and(|m| m.0.contains("silent")));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_page_being_typed_in_isnt_swapped_from_under_me() {
    use crate::sync::Change;
    let root = std::env::temp_dir().join(format!("canvas-typing-{}", new_id()));
    let mut rt = page("mine");
    let store = crate::store::Store::at(&root).unwrap();
    let mut other = Page::new("Other");
    other.note = "old".into();
    let (open, id) = (rt.state.page().id, other.id);
    rt.state.pages.push(other.clone());
    rt.state.store = Some(store);
    let top = rt.state.tops().unwrap()[0] + 8.0;
    let at = on(&rt, [rt.state.page().column().text_x() + 20.0, top]);
    click(&mut rt, at);
    types(&mut rt, "x");
    assert!(rt.state.writing.is_some());
    let theirs = |p: &Page| { let mut p = p.clone(); p.note = "theirs".into(); Change::Page(p.id, serde_json::to_vec(&p).unwrap()) };
    let all = vec![theirs(rt.state.page()), theirs(&other)];
    let mut done = Default::default();
    rt.update(|s, _| { s.dirty.clear(); done = s.take_changes(all, None); });
    assert_eq!(done.into_iter().collect::<Vec<_>>(), [id], "the open one waits for me to finish");
    assert!(rt.state.page().id == open && rt.state.page().note.replace('x', "") == "mine" && rt.state.writing.is_some());
    assert_eq!(rt.state.pages.iter().find(|p| p.id == id).unwrap().note, "theirs");
    rt.update(|s, _| { s.finish_edit(); s.dirty.clear(); let p = theirs(s.page()); s.take_changes(vec![p], None); });
    settle(&mut rt);
    assert_eq!(rt.state.page().note, "theirs");
    rt.state.scribe.flush();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_focus_timer_and_the_map_work_by_pointer() {
    let mut a = Page::new("Limits");
    a.note = "See [[Derivatives]]".into();
    let mut rt = runtime(vec![a, Page::new("Derivatives")]);
    let from = rt.state.pages.iter().position(|p| p.title == "Limits").unwrap();
    rt.update(|s, _| s.open(from));
    settle(&mut rt);
    tap(&mut rt, "focus");
    tap(&mut rt, "focus-start");
    assert!(rt.state.focus.timer.is_some());
    if rt.find("focus-pause").is_none() { tap(&mut rt, "focus"); }
    tap(&mut rt, "focus-pause");
    assert!(rt.state.focus.timer.as_ref().unwrap().is_paused());
    tap(&mut rt, "focus-stop");
    assert!(rt.state.focus.timer.is_none());
    if rt.find("focus-panel").is_some() { press(&mut rt, Key::Escape, Mods::default()); }

    key(&mut rt, "g");
    for _ in 0..200 { std::thread::sleep(std::time::Duration::from_millis(5)); rt.update(|s, tx| { s.roll_on(tx); }); rt.frame(0.05); if rt.state.map.as_ref().is_some_and(|m| !m.at.is_empty()) { break; } }
    assert!(rt.find("map").is_some() && rt.state.map.as_ref().unwrap().at.len() == 2);
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.map.is_none() && rt.state.page().title == "Limits");
}

#[test]
fn picked_handwriting_turns_into_what_it_says_and_undo_brings_it_back() {
    let cases: serde_json::Value = serde_json::from_str(include_str!("../tests/hand/two.json")).unwrap();
    for (k, tex) in [(0, true), (1, false)] {
        let mut rt = blank();
        let strokes: Vec<Vec<P>> = serde_json::from_value(cases[k]["strokes"].clone()).unwrap();
        let ink: Vec<_> = strokes.into_iter().map(|pts| std::rc::Rc::new(Shape::new(Kind::Draw { pts, marker: false }, 900.0, 300.0, 0.0, 0.0, Style::default()))).collect();
        let n = ink.len();
        rt.update(|s, _| { s.change(|a| a.add(ink)); s.select_all(); assert!(s.has_ink()); s.read_ink(tex); });
        for _ in 0..400 { std::thread::sleep(std::time::Duration::from_millis(10)); rt.update(|s, tx| { s.roll_on(tx); }); if shapes(&rt).len() == 1 { break; } }
        let want = cases[k]["label"].as_str().unwrap();
        assert!(matches!(&shapes(&rt)[0].kind, Kind::Math { src } if tex && src == want) || matches!(&shapes(&rt)[0].kind, Kind::Text { src } if !tex && src == want), "{:?}", shapes(&rt)[0].kind);
        settle(&mut rt);
        rt.update(|s, _| s.undo());
        assert_eq!(shapes(&rt).len(), n);
        assert!(shapes(&rt).iter().all(|s| matches!(s.kind, Kind::Draw { .. })));
    }
}
