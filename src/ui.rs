//! The chrome round the board: header, tools, panels, menus and search.

use rune::{
    Color, Cursor, Cx, El, Icon, Key, KeyEvent, ScrollSpec, Tx, col, el, memo, row, text, text_input,
};
use rune_kit::{Button, ButtonVariant};

use crate::app::{App, Command, Gesture, Search, Tool};
use crate::board::{self, code_field, in_place};
use crate::model::*;
use crate::part::{self, Part, Reshape};
use crate::{fonts, kanban, paper, settings, symbols, write};
use crate::side::{self, title_of};
use crate::study;
use crate::theme::*;

/// What the search box can do besides find.
pub const COMMANDS: [Command; 52] = [
    ("Add a block: maths, charts, tables, diagrams", "B", |s, tx| crate::gallery::open(s, tx)),
    ("Plugins", "", |s, tx| { settings::open(s, tx); if let Some(x) = &mut s.settings { x.tab = settings::Tab::Plugins; } }),
    ("Write a plugin", "", |s, tx| crate::studio::new(s, 0, tx)),
    ("New page", "Ctrl N", new_page),
    ("New page from a template", "", |s, _| { s.prefer(|p| p.sidebar = true); s.new_menu = true; }),
    ("Add a YouTube video, website or link", "U", |s, tx| s.ask(tx)),
    ("Add pictures or videos from my files", "", |s, tx| s.choose_files(tx)),
    ("Open a PDF to write on, highlight and make cards from", "", |s, tx| s.choose_papers(tx)),
    ("Hide labels on a picture, to recall", "Q", |s, _| s.start_hiding()),
    ("Present this page", "F5", |s, tx| s.present_page(false, tx)),
    ("Present from here", "Shift F5", |s, tx| s.present_page(true, tx)),
    ("Save the slides as a PDF", "", |s, tx| s.save_pdf(tx)),
    ("Find and replace on this page", "Ctrl F", |s, tx| s.look_within(tx)),
    ("Older versions of this page", "", |s, tx| s.open_past(tx)),
    ("Bring back a deleted page", "", |s, tx| { settings::open(s, tx); if let Some(x) = &mut s.settings { x.tab = settings::Tab::Data; } }),
    ("Back to the page I came from", "Alt Left", |s, _| s.go_back()),
    ("Progress: streak, what sticks, what's coming", "", |s, _| s.show_progress()),
    ("Map of linked pages", "G", |s, _| s.show_map()),
    ("Focus timer", "", |s, _| { if s.focus.timer.is_none() { s.start_focus(now_ms()); } s.focus.open = true; }),
    ("Record sound, or stop", "J", |s, _| s.record()),
    ("Hear what was said as this was written", "", |s, tx| match s.written_at(None) { Some(t) => s.hear(t, tx), None => s.tell_me("Nothing was being recorded then") }),
    ("Turn handwriting into text", "", |s, _| s.read_ink(false)),
    ("Turn handwriting into LaTeX", "", |s, _| s.read_ink(true)),
    ("Bring in cards from Anki", "", |s, tx| s.choose_anki(tx)),
    ("Save this page's cards for Anki", "", |s, _| s.keep_anki(false)),
    ("Save every card for Anki", "", |s, _| s.keep_anki(true)),
    ("Bring in Markdown files", "", |s, tx| s.choose_pages(tx)),
    ("Save this page as Markdown", "", |s, _| s.save_markdown(false)),
    ("Save every page as Markdown", "", |s, _| s.save_markdown(true)),
    ("Show every task", "", |s, _| s.show_tasks(None)),
    ("New kanban board", "", |s, _| s.new_board()),
    ("New workflow, or picked text into one", "Shift F", |s, _| s.grow_flow()),
    ("Tidy up the workflow", "Shift T", |s, _| s.tidy()),
    ("Review what's due", "", |s, _| s.start_study(None, false)),
    ("Page setup: paper, width, margins", "", |s, _| s.setup_open = true),
    ("Show or hide rulers", "Shift R", |s, _| s.prefer(|p| p.rulers = !p.rulers)),
    ("Show or hide the sidebar", "Ctrl B", |s, _| s.prefer(|p| p.sidebar = !p.sidebar)),
    ("Settings", "Ctrl ,", settings::open),
    ("Make a theme", "", settings::make),
    ("Switch between dark and light", "", side::flip),
    ("Fit everything in view", "Shift 1", |s, _| s.zoom_fit()),
    ("Make the window bigger", "Ctrl Alt +", |s, _| s.scale_by(Some(true))),
    ("Make the window smaller", "Ctrl Alt -", |s, _| s.scale_by(Some(false))),
    ("Usual window size", "Ctrl Alt 0", |s, _| s.scale_by(None)),
    ("Go to the page", "Home", |s, _| s.frame_page()),
    ("Focus mode (distraction-free page)", "", |s, _| s.toggle_focus_mode()),
    ("Center page frame", "", |s, _| s.center_frame()),
    ("Mirror horizontally", "", |s, _| s.mirror(true)),
    ("Mirror vertically", "", |s, _| s.mirror(false)),
    ("Duplicate this page", "", |s, _| { let id = s.page().id; s.copy_page(id); }),
    ("Rename this page", "", |s, tx| { let id = s.page().id; s.prefer(|p| p.sidebar = true); s.rename(side::Named::Page(id), tx); }),
    ("Delete this page", "", |s, _| s.confirm_delete = true),
];

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    s.dusk.set(cx.system_dark());
    s.lens.views.set(s.lens.views.get() + 1);
    s.filled.set(cx.is_full_screen());
    let l = &*s.look();
    cx.foreground(l.text);
    let scale = if s.talk.is_some() { 1.0 } else { s.prefs.scale.clamp(0.5, 3.0) };
    cx.zoom(scale);
    cx.caption_color(l.text);
    cx.titlebar_height(BAR * scale);
    cx.press_cursor(Cursor::Pointer);
    if s.talk.is_some() { return crate::talk::view(s, cx, l); }
    let now = now_ms();
    if s.bare {
        let body = if s.tasks.is_some() { kanban::view(s, cx, l, rune::ChromeInsets::default()) } else { board::pane(s, cx, l) };
        return col().key("root").w_full().h_full().fill(l.board).child(body);
    }
    let insets = cx.chrome_insets();
    let main_insets = rune::ChromeInsets::new(if s.prefs.sidebar { 0.0 } else { insets.leading }, insets.trailing, insets.height);
    let size = cx.layout_size("root").unwrap_or([1280.0, 820.0]);
    let mut main = col().h_full().grow(1.0).min_w(0.0);
    if s.study.is_some() {
        main = main.child(study::view(s, l, now, main_insets));
    } else if s.map.is_some() {
        main = main.child(crate::map::view(s, l, main_insets));
    } else if s.tasks.is_some() {
        main = main.child(kanban::view(s, cx, l, main_insets));
    } else {
        main = main.child(header(s, l, now, main_insets)).child(stage(s, cx, l));
    }
    // Everything lands the moment it changes. Only colours ease.
    let mut root = row().key("root").w_full().h_full().pt(insets.top).fill(l.board).instant_changes().instant_entrances();
    if let Some(v) = settings::view(s, l, size[0], insets) {
        root = root.child(v);
    } else {
        if s.prefs.sidebar { root = root.child(side::view(s, l, now, insets)); }
        root = root.child(main);
    }
    if let Some(m) = side::menus(s, l, size) { root = root.child(m); }
    if let Some(p) = kanban::panel(s, l) { root = root.child(p); }
    if let Some(p) = fonts::picker(s, l) { root = root.child(p); }
    if let Some(q) = &s.search { root = root.child(search(s, q, l)); }
    if let Some(a) = crate::media::ask_box(s, l) { root = root.child(a); }
    if let Some(f) = crate::film::wide(s, l, size) { root = root.child(f); }
    if let Some(p) = crate::past::view(s, l, size, now) { root = root.child(p); }
    if let Some(g) = crate::gallery::view(s, l, size) { root = root.child(g); }
    if s.confirm_delete { root = root.child(confirm(s, l)); }
    if let Some(p) = &s.problem {
        root = root.child(l.float(row().key("problem").role("alert").absolute(20.0, BAR + 12.0 + insets.top).radius(l.r(8.0)).px(14.0).py(8.0).gap(12.0).items_center())
            .raise()
            .child(text(p.clone()).font(UI).color(l.ink(Ink::Red)))
            .child(tool_button("problem-close", &CLOSE, "Dismiss", false, l).on_press(|s: &mut App| s.problem = None)));
    }
    root
}

/// A square icon button. `on` is the tool or toggle in use.
pub fn tool_button(key: impl Into<String>, i: &'static Icon, name: &str, on: bool, l: &Look) -> El {
    el().key(key.into()).role("button").label(name.to_owned()).help(name.to_owned()).size(32.0, 32.0).center().radius(l.r(7.0))
        .fill(if on { l.text.alpha(0.13) } else { Color::TRANSPARENT }).hover(l.text.alpha(if on { 0.13 } else { 0.07 }))
        .press_scale(0.94).keyboard_focus_only()
        .child(glyph(i, 18.0, if on { l.text } else { l.text.alpha(0.68) }))
}

pub fn new_page(s: &mut App, tx: &mut Tx) {
    s.new_page();
    s.naming = None;
    tx.focus("title", false);
}

fn header(s: &App, l: &Look, now: i64, insets: rune::ChromeInsets) -> El {
    let p = s.page();
    let g = s.glance(p);
    let (due, cards) = (g.due(now), g.cards.len());
    let version = (l.version, due, cards, &g.name, &p.folder, s.prefs.sidebar, s.prefs.rulers, (s.setup_open, s.focus.open, s.focus.timer.as_ref().map(|t| (t.rest, t.is_paused())), s.take.as_ref().map(|t| t.paused)), s.can_undo(), s.can_redo(), insets.leading.to_bits(), insets.trailing.to_bits());
    memo("header", version, || head(s, l, due, cards, insets))
}

fn head(s: &App, l: &Look, due: usize, cards: usize, insets: rune::ChromeInsets) -> El {
    let p = s.page();
    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 10.0 };
    let mut r = row().key("header").w_full().h(BAR).pl(lead).pr(10.0 + insets.trailing).gap(4.0).items_center().fill(l.bar).border_bottom(l.edge).window_drag();
    if !s.prefs.sidebar { r = r.child(tool_button("show-sidebar", &SIDEBAR, "Show sidebar  Ctrl B", false, l).on_press(|s: &mut App| s.prefer(|p| p.sidebar = true))); }
    let mut crumb = row().grow(1.0).min_w(0.0).gap(6.0).px(6.0).items_center();
    if !p.folder.is_empty() { crumb = crumb.child(text(p.folder.clone()).font(SIDE).color(l.muted)).child(text("/").font(UI).color(l.faint)); }
    r = r.child(crumb.child(text(side::called(p)).font(rune::TextStyle { weight: 600.0, ..SIDE }).color(l.text).truncate()));
    if cards > 0 {
        let label = if due > 0 { format!("Review {due}") } else { "Review".into() };
        r = r.child(Button::new(label).variant(if due > 0 { ButtonVariant::Outline } else { ButtonVariant::Ghost })
            .on_press(|s: &mut App, tx: &mut Tx| { tx.blur(); let id = s.page().id; s.start_study(Some(id), false); }).build(&l.k).key("study-page"));
    }
    r = r.child(match crate::sound::chip(s, l) { Some(c) => c, None => tool_button("record", &MIC, "Record sound  J", false, l).on_press(|s: &mut App| s.record()) });
    r = r.child(crate::focus::chip(s, l));
    r = r.child(Button::new("Present").variant(ButtonVariant::Ghost).on_press(|s: &mut App, tx: &mut Tx| s.present_page(false, tx)).build(&l.k).key("present").help("Present this page as slides  F5"));
    r.child(zoom(s, l)).child(el().w(1.0).h(18.0).mx(4.0).fill(l.edge))
        .child(tool_button("rulers-button", &RULER, "Rulers  Shift R", s.prefs.rulers, l).on_press(|s: &mut App| s.prefer(|p| p.rulers = !p.rulers)))
        .child(tool_button("setup-button", &PAGE, "Page setup", s.setup_open, l).on_press(|s: &mut App| s.setup_open = !s.setup_open))
        .child(tool_button("page-more", &MORE, "Page menu", false, l).on_press(|s: &mut App, tx: &mut Tx| {
            let at = tx.press_point().map_or([400.0, 40.0], |p| [p.window_x, p.window_y]);
            s.page_menu = Some(side::PageMenu { of: side::Named::Page(s.page().id), at });
        }))
}

fn stage(s: &App, cx: &mut Cx<App>, l: &Look) -> El {
    let mut stage = el().key("stage").w_full().grow(1.0).min_h(0.0).clip_soft(0.0).child(board::pane(s, cx, l));
    if s.prefs.rulers { stage = stage.child(paper::rulers(s, l)); }
    let held = matches!(s.gesture, Gesture::Move { .. } | Gesture::Draw { .. } | Gesture::Marquee { .. } | Gesture::Graph(_) | Gesture::Grid(_));
    if !held && s.within.is_none() && let Some(p) = style_panel(s, l) { stage = stage.child(p.pin(None, Some(if s.prefs.rulers { paper::RULE + 10.0 } else { 12.0 }), Some(12.0), None)); }
    if s.zen.is_none() {
        stage = stage.child(row().absolute(0.0, 0.0).w_full().h_full().justify_center().items_end().pb(12.0).hover_passes_below().child(tools(s, l)));
    } else {
        stage = stage.child(l.float(row().key("zen-exit").role("button").label("Exit focus mode").pin(None, Some(12.0), Some(14.0), None).h(30.0).px(12.0).gap(6.0).items_center().radius(l.r(8.0)))
            .hover(l.text.alpha(0.08)).on_press(|s: &mut App| s.toggle_focus_mode())
            .child(text("Exit focus").font(UI).color(l.text)).child(text("Esc").font(SMALL).color(l.faint)));
    }
    if let Some(b) = crate::pdf::bar(s, l) { stage = stage.child(b); }
    if let Some(t) = crate::hide::tip(s, l) { stage = stage.child(row().absolute(0.0, 0.0).w_full().justify_center().pt(if s.prefs.rulers { paper::RULE + 10.0 } else { 12.0 }).hover_passes_below().child(t)); }
    if let Some(p) = source_panel(s, l).or_else(|| part_panel(s, l)) { stage = stage.child(p); }
    if let Some(b) = crate::within::bar(s, l) { stage = stage.child(b.pin(None, Some(if s.prefs.rulers { paper::RULE + 10.0 } else { 12.0 }), Some(12.0), None)); }
    if let Some(at) = s.menu { stage = stage.child(menu(s, at, l)); }
    if let Some((t, _)) = &s.said {
        stage = stage.child(row().absolute(0.0, 0.0).w_full().h_full().justify_center().items_end().pb(74.0).inert()
            .child(l.float(row().key("said").role("status").px(14.0).h(34.0).items_center().radius(l.r(9.0))).child(text(t.clone()).font(UI).color(l.text))));
    }
    if let Some(p) = crate::focus::panel(s, l) { stage = stage.child(p.pin(None, Some(6.0), Some(if s.setup_open { 330.0 } else { 150.0 }), None)); }
    if s.setup_open { stage = stage.child(paper::setup(s, l).pin(None, Some(6.0), Some(10.0), None)); }
    stage
}

pub const TOOLS: [(Tool, &Icon, &str); 18] = [
    (Tool::Select, &SELECT, "Select  V"), (Tool::Hand, &HAND, "Pan  H"), (Tool::Draw, &PEN, "Draw  D"),
    (Tool::Marker, &MARKER, "Highlight  I"), (Tool::Erase, &ERASER, "Erase  E"), (Tool::Geo, &SQUARE, "Shape  R"),
    (Tool::Arrow, &ARROW, "Arrow  A"), (Tool::Line, &LINE, "Line  L"), (Tool::Text, &TEXT, "Text  T"),
    (Tool::Note, &NOTE, "Note  N"), (Tool::Math, &MATH, "Math  M"), (Tool::Plot, &PLOT, "Graph  P"),
    (Tool::Sheet, &SHEET, "Table  S"), (Tool::Kanban, &KANBAN, "Kanban board  K"), (Tool::Card, &CARD, "Flashcard  F"), (Tool::Cover, &COVER, "Cover  C"), (Tool::Hide, &HIDE, "Hide labels on a picture  Q"),
    (Tool::Laser, &LASER, "Laser  X"),
];
const GEOS: [(Geo, &Icon, &str); 7] = [
    (Geo::Rect, &SQUARE, "Rectangle"), (Geo::Ellipse, &CIRCLE, "Ellipse"), (Geo::Diamond, &DIAMOND, "Diamond"), (Geo::Triangle, &TRIANGLE, "Triangle"),
    (Geo::Pill, &PILL, "Pill"), (Geo::Cylinder, &DISK, "Cylinder"), (Geo::Hexagon, &HEXAGON, "Hexagon"),
];

fn tools(s: &App, l: &Look) -> El { memo("tools", (l.version, s.tool, s.geo, s.pane.get()[0].to_bits()), || toolbar(s, l)) }

fn toolbar(s: &App, l: &Look) -> El {
    let mut bar = l.float(row().key("tools").role("toolbar").label("Tools").padding(6.0).gap(2.0).radius(l.r(14.0))
        .flex_wrap().justify_center().max_w((s.pane.get()[0] - 16.0).max(120.0))).on_background_press(|_: &mut App| {});
    for (t, i, name) in TOOLS {
        if matches!(t, Tool::Draw | Tool::Geo | Tool::Text) { bar = bar.child(el().w(1.0).h(20.0).mx(3.0).self_center().fill(l.edge)); }
        let i = if t == Tool::Geo { GEOS.iter().find(|g| g.0 == s.geo).map_or(i, |g| g.1) } else { i };
        bar = bar.child(tool_button(format!("tool-{t:?}"), i, name, s.tool == t, l)
            .on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); if t == Tool::Hide { s.start_hiding(); } else { s.set_tool(t); } }));
        if t == Tool::Line { bar = bar.child(tool_button("flow", &FLOW, "Workflow  Shift F", false, l).on_press(|s: &mut App, tx: &mut Tx| { tx.blur(); s.grow_flow(); })); }
        if t == Tool::Kanban { bar = bar.child(tool_button("blocks", &BLOCKS, "Blocks: maths, charts, tables, diagrams  B", false, l).on_press(crate::gallery::open)); }
        if t == Tool::Note { bar = bar.child(tool_button("media", &PICTURE, "Picture, video or website  U", false, l).on_press(|s: &mut App, tx: &mut Tx| s.ask(tx))); }
    }
    bar
}

fn zoom(s: &App, l: &Look) -> El {
    let b = |key: &str, i, name: &str| tool_button(key.to_owned(), i, name, false, l).size(28.0, 28.0);
    let dim = |e: El, on: bool| if on { e } else { e.opacity(0.35) };
    row().key("zoom").items_center()
        .child(dim(b("undo", &UNDO, "Undo  Ctrl Z"), s.can_undo()).on_press(|s: &mut App| s.undo()))
        .child(dim(b("redo", &REDO, "Redo  Ctrl Shift Z"), s.can_redo()).on_press(|s: &mut App| s.redo()))
        .child(el().w(1.0).h(18.0).mx(3.0).fill(l.edge))
        .child(b("zoom-out", &MINUS, "Zoom out  Ctrl -").on_press(|s: &mut App| s.zoom_by(0.8)))
        .child(el().key("zoom-reset").role("button").label("Zoom to 100%").help("Zoom to 100%  Ctrl 0").w(46.0).h(28.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.07)).keyboard_focus_only()
            .on_press(|s: &mut App| { let z = s.cam().z; s.zoom_by(1.0 / z); })
            .child(text(format!("{:.0}%", s.cam().z * 100.0)).font(SMALL).color(l.text).size(42.0, 16.0).align(rune::Align::Center).live_text(&s.lens.percent)))
        .child(b("zoom-in", &PLUS, "Zoom in  Ctrl +").on_press(|s: &mut App| s.zoom_by(1.25)))
        .child(b("zoom-fit", &FIT, "Show everything  Shift 1").on_press(|s: &mut App| s.zoom_fit()))
}

fn style_panel(s: &App, l: &Look) -> Option<El> {
    let picked = s.picked();
    if picked.is_empty() && !board::draws(s.tool) || s.grid.is_some() { return None; }
    // A table, a picture or a chart has no ink to choose.
    if !picked.is_empty() && picked.iter().all(|p| matches!(p.kind, Kind::Sheet { .. } | Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. } | Kind::Chart { .. } | Kind::Kanban { .. } | Kind::Pdf { .. } | Kind::Sound { .. } | Kind::Hide { .. })) { return None; }
    let any = |f: fn(&Kind) -> bool, t: &[Tool]| if picked.is_empty() { t.contains(&s.tool) } else { picked.iter().any(|p| f(&p.kind)) };
    let st = picked.first().map_or(s.style, |p| p.style);
    let is_geo = any(|k| matches!(k, Kind::Geo { .. }), &[Tool::Geo]);
    let lined = is_geo || any(|k| matches!(k, Kind::Line { .. } | Kind::Draw { marker: false, .. }), &[Tool::Draw, Tool::Arrow, Tool::Line]);
    let mut p = l.float(col().key("style").role("group").label("Style").w(156.0).padding(8.0).gap(8.0).radius(l.r(11.0))).on_background_press(|_: &mut App| {});
    let mut inks = row().w_full().flex_wrap().gap(0.0);
    for i in Ink::ALL {
        let on = st.ink == i;
        inks = inks.child(el().key(format!("ink-{}", i.name())).role("radio").label(i.name()).checked(on).help(i.name()).size(35.0, 30.0).center().radius(l.r(7.0))
            .hover(l.text.alpha(0.07)).keyboard_focus_only().fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT })
            .on_press(move |s: &mut App| s.restyle(|t| t.ink = i))
            .child(el().size(18.0, 18.0).radius(9.0).fill(l.ink(i))));
    }
    p = p.child(inks);
    if !picked.is_empty() && picked.iter().all(|p| matches!(p.kind, Kind::Mark { .. })) { return Some(p); }
    let seg = |key: String, name: &str, on: bool, body: El| el().key(key).role("radio").label(name.to_owned()).checked(on).help(name.to_owned()).grow(1.0).h(30.0).center().radius(l.r(7.0))
        .hover(l.text.alpha(0.07)).keyboard_focus_only().fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).child(body);
    if is_geo {
        let geo = picked.iter().find_map(|p| if let Kind::Geo { geo, .. } = p.kind { Some(geo) } else { None }).unwrap_or(s.geo);
        let mut r = row().w_full().flex_wrap();
        for (g, i, name) in GEOS {
            r = r.child(seg(format!("geo-{name}"), name, geo == g, glyph(i, 18.0, l.text)).min_w(35.0).on_press(move |s: &mut App| s.set_geo(g)));
        }
        let mut f = row().w_full();
        for (v, name) in [(Fill::None, "No fill"), (Fill::Tint, "Tint"), (Fill::Solid, "Solid")] {
            let c = l.fill(v, st.ink).unwrap_or(Color::TRANSPARENT);
            f = f.child(seg(format!("fill-{v:?}"), name, st.fill == v, el().size(17.0, 17.0).radius(l.r(4.0)).fill(c).border(1.5, l.ink(st.ink)))
                .on_press(move |s: &mut App| s.restyle(|t| t.fill = v)));
        }
        p = p.child(r).child(f);
    }
    let mut z = row().w_full();
    for v in Size::ALL {
        z = z.child(seg(format!("size-{}", v.name()), v.name(), st.size == v, text(v.name()).font(UI).color(l.text)).on_press(move |s: &mut App| s.restyle(|t| t.size = v)));
    }
    p = p.child(z);
    if lined {
        let mut d = row().w_full();
        for (v, name) in [(false, "Solid line"), (true, "Dashed line")] {
            let mut bar = row().gap(3.0).items_center();
            for _ in 0..if v { 4 } else { 1 } { bar = bar.child(el().w(if v { 6.0 } else { 33.0 }).h(2.0).radius(l.r(1.0)).fill(l.text)); }
            d = d.child(seg(format!("dash-{v}"), name, st.dashed == v, bar).on_press(move |s: &mut App| s.restyle(|t| t.dashed = v)));
        }
        p = p.child(d);
    }
    if any(|k| matches!(k, Kind::Line { .. }), &[Tool::Arrow, Tool::Line]) {
        let elbow = picked.iter().find_map(|p| if let Kind::Line { route, .. } = p.kind { Some(!route.is_curve()) } else { None }).unwrap_or(s.elbow);
        let mut r = row().w_full();
        for (v, i, name) in [(true, &ELBOW, "Right angles"), (false, &LINE, "Straight, or bent by its middle")] {
            r = r.child(seg(format!("route-{v}"), name, elbow == v, glyph(i, 18.0, l.text)).on_press(move |s: &mut App| s.set_route(v)));
        }
        p = p.child(r);
    }
    Some(p)
}

/// The source of math, a plot or a card, beside the shape that draws it.
fn source_panel(s: &App, l: &Look) -> Option<El> {
    let e = s.editing.as_ref()?;
    let shape = s.get(e.id)?;
    let [w, h] = s.pane.get();
    let r = s.bounds(shape);
    let cam = s.cam();
    let (tl, br) = (cam.screen([r.x, r.y]), cam.screen([r.right(), r.bottom()]));
    const W: f32 = symbols::WIDE + 24.0;
    let tall = match shape.kind { Kind::Card { .. } => 200.0 + symbols::TALL, Kind::Math { .. } => 190.0 + symbols::TALL, _ => 240.0 };
    let left = tl[0].clamp(12.0, (w - W - 12.0).max(12.0));
    let top = if br[1] + 14.0 + tall < h - 64.0 { br[1] + 14.0 } else { (tl[1] - tall - 14.0).max(56.0) };
    if in_place(&shape.kind) {
        if matches!(shape.kind, Kind::Geo { .. }) { return None; }
        let tall = symbols::TALL + 24.0;
        let top = if br[1] + 12.0 + tall < h - 64.0 { br[1] + 12.0 } else { (tl[1] - tall - 12.0).max(56.0) };
        return Some(l.float(el().key("inline-symbols").w(W).padding(12.0).radius(l.r(11.0))).absolute(left, top)
            .on_background_press(|_: &mut App| {}).child(symbols::palette(s, l)));
    }
    let boxed = |key: &'static str, name: &str, f: El| col().w_full().gap(4.0)
        .child(text(name.to_owned()).font(SMALL).color(l.muted))
        .child(col().key(format!("{key}-box")).w_full().max_h(150.0).radius(l.r(6.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false })
            .child(f.key(key).label(name.to_owned()).w_full().px(10.0).py(7.0).min_h(if key == "edit-back" { 48.0 } else { 54.0 }).wrap_anywhere()
                .on_input_change(|s: &mut App, tx: &mut Tx| { s.edited(); tx.instant(); })));
    let main = code_field(&e.main, l).on_edit_opt(|s: &mut App| s.editing.as_mut().map(|e| &mut e.main));
    let mut p = l.float(col().key("source").w(W).padding(12.0).gap(10.0).radius(l.r(11.0))).absolute(left, top).on_background_press(|_: &mut App| {});
    p = match &shape.kind {
        Kind::Math { .. } => {
            let caret = e.main.range().0;
            let (unclosed, extra) = symbols::brace_balance(&e.main.text);
            let status = if unclosed > 0 { format!("  {unclosed} unclosed '{{'") } else if extra > 0 { format!("  {extra} extra '}}'") } else { String::new() };
            let head = row().w_full().h(18.0).items_center()
                .child(text("LaTeX").font(SMALL).color(l.muted))
                .child(text(status).font(SMALL).color(l.ink(Ink::Red)).grow(1.0));
            let field = col().key("edit-source-box").w_full().max_h(140.0).radius(l.r(6.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false })
                .child(main.spans(symbols::highlight(&e.main.text, caret, l)).key("edit-source").label("LaTeX").w_full().px(10.0).py(7.0).min_h(52.0).wrap_anywhere()
                    .on_input_change(|s: &mut App, tx: &mut Tx| { s.tex.pick = 0; s.edited(); tx.instant(); }));
            let mut m = p.child(head).child(symbols::preview(&e.main.text, &format!("s{}", e.id), l)).child(field);
            if let Some(ac) = symbols::completions_view(s, &e.main.text, caret, true, l) { m = m.child(ac); }
            m.child(symbols::palette(s, l))
        }
        Kind::Card { .. } => p.child(boxed("edit-source", "Front", main))
            .child(boxed("edit-back", "Back", code_field(&e.back, l).on_edit_opt(|s: &mut App| s.editing.as_mut().map(|e| &mut e.back))))
            .child(symbols::palette(s, l)),
        Kind::Sheet { .. } => p.child(boxed("edit-source", "Table name", main)),
        Kind::Kanban { .. } => p.child(boxed("edit-source", "Board name", main)),
        Kind::Line { .. } => p.child(boxed("edit-source", "Label", main)),
        Kind::Hide { .. } => p.child(boxed("edit-source", "What to ask, if it isn't plain", main)).child(text("In a review the picture is shown with this label asked for and the rest covered.").font(SMALL).color(l.muted).wrap().w_full()),
        _ => p.child(boxed("edit-source", "Curves, one a line", main))
            .child(text("a = 1 adds a slider. d(f(x)) is a derivative, area(x^2, 0, a) shades an integral. (a, f(a)) is a point to drag. x = 0..10 sets the range.").font(SMALL).color(l.muted).wrap().w_full()),
    };
    Some(p)
}

/// What goes with the part of the page's text being typed in: the source of what's drawn, how a line
/// with math in it reads, or what a table's rows and columns can do. It floats, so the page keeps
/// still under it.
fn part_panel(s: &App, l: &Look) -> Option<El> {
    let w = s.writing.as_ref()?;
    if !s.slashes().is_empty() { return None; }
    let i = s.writing_at()?;
    let (t, tops, c, cam) = (&s.blocks[i].text, s.tops()?, s.page().column(), s.cam());
    let [pw, ph] = s.pane.get();
    let (a, b) = (cam.screen([c.text_x(), tops[i]]), cam.screen([c.text_x() + c.text_w(), tops[i + 1] - write::GAP]));
    let at = |e: El, wide: f32, tall: f32| {
        let top = if b[1] + 10.0 + tall < ph - 64.0 { b[1] + 10.0 } else if a[1] - tall - 10.0 > 34.0 { a[1] - tall - 10.0 } else { ph - 64.0 - tall };
        l.float(e.padding(12.0).radius(l.r(11.0))).absolute(a[0].clamp(34.0, (pw - wide - 12.0).max(34.0)), top).on_background_press(|_: &mut App| {}).preserve_focus_on_press(true)
    };
    let link = |key: &'static str, name: &'static str| el().key(key).role("button").label(name).h(28.0).px(9.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).preserve_focus_on_press(true).child(text(name).font(SMALL).color(l.text));
    let raw = || link("as-text", "Edit as Markdown").on_press(|s: &mut App, tx: &mut Tx| { s.as_text(); tx.focus("write", false); });
    match w.cut.part {
        Part::Cell(line, _) => {
            let act = |key: &'static str, name: &'static str, how: Reshape| link(key, name).on_press(move |s: &mut App, tx: &mut Tx| { s.reshape(how); tx.focus("write", false); });
            let rule = || el().w(1.0).h(16.0).mx(4.0).fill(l.edge);
            let mut r = row().key("table-bar").items_center().child(act("row-more", "Add row", Reshape::RowAdd));
            if line > 1 { r = r.child(act("row-less", "Delete row", Reshape::RowCut)); }
            r = r.child(rule()).child(act("col-more", "Add column", Reshape::ColAdd)).child(act("col-less", "Delete column", Reshape::ColCut)).child(rule()).child(raw());
            Some(at(r, 500.0, 36.0).padding(4.0))
        }
        Part::Fence if let Some(f) = &w.form => {
            let wrong = s.test_block(t).and_then(Result::err);
            let tall = crate::block::form_height(f, w.edit.text.split('\n').count());
            let lines = w.edit.text.split('\n').count().clamp(2, 12) as f32;
            let field = col().key("part-box").w_full().h(lines * 20.0 + 14.0).radius(l.r(7.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false }).child(write::source_field(w, l).px(10.0).py(7.0).min_h(lines * 20.0 + 14.0));
            let wide = crate::block::FORM + 24.0;
            let e = at(crate::block::form(f, wrong.as_deref(), field, l), wide, tall + 24.0);
            // With no room above or below, it goes to the side so what's drawn can still be seen.
            let fits = b[1] + 34.0 + tall < ph - 64.0 || a[1] - tall - 34.0 > 34.0;
            Some(if fits { e } else { e.absolute((pw - wide - 12.0).max(34.0), (ph - 88.0 - tall).max(40.0)) })
        }
        Part::Fence if part::drawn(t) => {
            let math = t.starts_with("$$");
            const W: f32 = symbols::WIDE + 24.0;
            let wide = if math { W } else { 460.0 };
            let lines = w.edit.text.split('\n').count().clamp(2, 9) as f32;
            let caret = w.edit.range().0;
            let status = if math {
                let (unclosed, extra) = symbols::brace_balance(&w.edit.text);
                if unclosed > 0 { format!("  {unclosed} unclosed '{{'") }
                else if extra > 0 { format!("  {extra} extra '}}'") }
                else if !part::closed(&w.edit.text) && !w.edit.text.trim().is_empty() { "  Incomplete expression".into() }
                else { String::new() }
            } else if !rune_kit::mermaid::supported(&w.edit.text) && !w.edit.text.trim().is_empty() {
                "  Can't draw this yet, so this is the last version".into()
            } else { String::new() };
            let head = row().w_full().h(20.0).items_center().child(text(if math { "LaTeX" } else { "Mermaid" }).font(SMALL).color(l.muted))
                .child(text(status).font(SMALL).color(l.ink(if math { Ink::Red } else { Ink::Orange })).grow(1.0)).child(raw());
            let mut input = write::source_field(w, l).px(10.0).py(7.0).min_h(lines * 20.0 + 14.0);
            if math { input = input.spans(symbols::highlight(&w.edit.text, caret, l)); }
            let field = col().key("part-box").w_full().h(lines * 20.0 + 14.0).radius(l.r(7.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false }).child(input);
            let mut p = col().key("part").w(wide).gap(8.0).child(head);
            if math { p = p.child(symbols::preview(&w.edit.text, &format!("b{}", w.id), l)); }
            p = p.child(field);
            if math && let Some(ac) = symbols::completions_view(s, &w.edit.text, caret, false, l) { p = p.child(ac); }
            p = p.child(if math { symbols::palette(s, l) } else { crate::block::starters(l) });
            Some(at(p, wide, 52.0 + lines * 20.0 + 14.0 + 8.0 + if math { symbols::TALL + 68.0 } else { crate::block::STARTERS }))
        }
        Part::All if t.contains('$') && !part::fence(t) && w.shown.contains('$') => {
            let wide = c.text_w().min(560.0);
            Some(at(col().key("reads").w(wide).gap(8.0).child(write::shown(l, &w.shown, &format!("p{}", w.id), (wide, w.id))).child(el().w_full().h(1.0).fill(l.edge)).child(symbols::palette(s, l)), wide, symbols::TALL + 80.0))
        }
        _ => None,
    }
}

fn menu(s: &App, at: P, l: &Look) -> El {
    let [w, h] = s.pane.get();
    let some = !s.sel.is_empty();
    let cells = s.grid.is_some();
    let mut m = l.float(col().key("menu").role("menu").w(190.0).padding(5.0).radius(l.r(10.0)))
        .absolute(at[0].min(w - 200.0).max(4.0), at[1].min(h - if some { 262.0 } else { 80.0 }).max(4.0))
        .modal(true, |s: &mut App| s.menu = None);
    let mut item = |key: &str, name: &str, hint: &str, act: fn(&mut App, &mut Tx)| {
        let e = row().key(format!("menu-{key}")).role("menuitem").w_full().h(30.0).px(9.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.07))
            .on_press(move |s: &mut App, tx: &mut Tx| { s.menu = None; act(s, tx); })
            .child(text(name.to_owned()).font(UI).color(l.text).grow(1.0)).child(text(hint.to_owned()).font(SMALL).color(l.muted));
        let old = std::mem::replace(&mut m, el());
        m = old.child(e);
    };
    if cells {
        item("copy", "Copy", "Ctrl C", |s, tx| if let Some(t) = s.copy_cells() { tx.copy(t) });
        item("cut", "Cut", "Ctrl X", |s, tx| if let Some(t) = s.copy_cells() { tx.copy(t); s.clear_cells() });
        item("paste", "Paste", "Ctrl V", |_, tx| paste(false, tx));
        item("row-add", "Insert row above", "", |s, _| s.respace(true, true));
        item("col-add", "Insert column left", "", |s, _| s.respace(false, true));
        item("row-cut", "Delete row", "", |s, _| s.respace(true, false));
        item("col-cut", "Delete column", "", |s, _| s.respace(false, false));
        item("delete", "Delete table", "", |s, _| s.delete_picked());
        return m;
    }
    if some {
        item("copy", "Copy", "Ctrl C", |s, tx| if let Some(t) = s.copy() { tx.copy(t) });
        item("cut", "Cut", "Ctrl X", |s, tx| if let Some(t) = s.copy() { tx.copy(t); s.delete_picked() });
    }
    item("paste", "Paste", "Ctrl V", |_, tx| paste(false, tx));
    if s.written_at(Some(s.pointer)).is_some() { item("hear", "Hear what was said", "", |s, tx| if let Some(t) = s.written_at(Some(s.pointer)) { s.hear(t, tx); }); }
    if s.has_ink() {
        item("read-text", "Turn into text", "", |s, _| s.read_ink(false));
        item("read-tex", "Turn into LaTeX", "", |s, _| s.read_ink(true));
    }
    if some {
        item("duplicate", "Duplicate", "Ctrl D", |s, _| s.duplicate());
        item("mirror-h", "Mirror horizontal", "", |s, _| s.mirror(true));
        item("mirror-v", "Mirror vertical", "", |s, _| s.mirror(false));
        if s.sel.len() > 1 || s.grouped() { item("group", if s.grouped() { "Ungroup" } else { "Group" }, "Ctrl G", |s, _| s.toggle_group()); }
        if s.sel.len() > 1 { item("tidy", "Tidy up", "Shift T", |s, _| s.tidy()); }
        item("front", "Bring to front", "]", |s, _| s.raise(true));
        item("back", "Send to back", "[", |s, _| s.raise(false));
        item("delete", "Delete", "Del", |s, _| s.delete_picked());
    } else {
        item("all", "Select all", "Ctrl A", |s, tx| s.pick_all(tx));
    }
    m
}

/// `plain` leaves links and pictures as words.
pub fn paste(plain: bool, tx: &mut Tx) { tx.read_clipboard(move |s: &mut App, c, tx| s.paste_in(c, plain, tx)); }

pub fn veil(l: &Look) -> El {
    col().absolute(0.0, 0.0).w_full().h_full().items_center().fill(Color::BLACK.alpha(if l.dark() { 0.45 } else { 0.22 })).raise()
}

fn confirm(s: &App, l: &Look) -> El {
    let title = title_of(s.page());
    veil(l).key("confirm").justify_center().child(l.float(col().role("alertdialog").label("Delete page").w(360.0).padding(20.0).gap(14.0).radius(l.r(12.0)))
        .modal(true, |s: &mut App| s.confirm_delete = false)
        .child(text(format!("Delete “{title}”?")).font(TITLE).color(l.text).wrap())
        .child(text("Everything on it and its flashcards go too. It can be brought back from Settings, Data.").font(BODY).color(l.muted).wrap())
        .child(row().w_full().justify_end().gap(8.0)
            .child(Button::new("Keep page").on_press(|s: &mut App| s.confirm_delete = false).build(&l.k).autofocus())
            .child(Button::new("Delete page").variant(ButtonVariant::Danger).on_press(|s: &mut App| s.delete_page()).build(&l.k).key("confirm-delete"))))
}

pub fn open_search(s: &mut App, tx: &mut Tx) {
    s.finish_edit();
    s.search = Some(Search::default());
    tx.focus("search-field", false);
}

fn pick_hit(s: &mut App, h: &crate::app::Hit, tx: &mut Tx) {
    match h.command {
        Some(i) => { s.search = None; tx.blur(); s.study = None; s.settings = None; (COMMANDS[i].2)(s, tx); }
        None => s.go(h),
    }
}

fn search(s: &App, q: &Search, l: &Look) -> El {
    let hits = s.find(&q.query.text);
    let mut list = col().key("hits").role("listbox").label("Results").w_full().max_h(380.0).padding(6.0).scroll(ScrollSpec { stick_bottom: false });
    for (i, h) in hits.iter().enumerate() {
        let (go, on) = (h.clone(), i == q.pick);
        let title = if h.title.trim().is_empty() { "Untitled".to_owned() } else { h.title.clone() };
        let mut r = col().key(format!("hit-{i}")).role("option").a11y_selected(on).label(title.clone()).w_full().px(12.0).py(7.0).gap(1.0).radius(l.r(7.0))
            .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07))
            .on_press(move |s: &mut App, tx: &mut Tx| pick_hit(s, &go, tx))
            .child(row().w_full().gap(8.0).items_center().child(glyph(if h.command.is_some() { &RIGHT } else { &PAGE }, 15.0, l.faint)).child(text(title).font(UI).color(l.text).grow(1.0).min_w(0.0).truncate())
                .child(text(h.command.map_or("", |i| COMMANDS[i].1)).font(SMALL).color(l.faint)));
        if !h.line.is_empty() { r = r.child(text(h.line.clone()).font(SMALL).color(l.muted).pl(23.0).truncate()); }
        list = list.child(r);
    }
    if hits.is_empty() { list = list.child(text("Nothing matches.").font(UI).color(l.muted).px(12.0).py(9.0)); }
    let input = text_input(&q.query, BODY).key("search-field").label("Search").single_line().w_full().px(18.0).py(13.0).color(l.text)
        .caret(l.accent, l.accent.alpha(0.28)).placeholder("Search pages, or type what to do", l.muted).no_focus_ring().autofocus()
        .on_edit_opt(|s: &mut App| s.search.as_mut().map(|q| &mut q.query))
        .on_input_change(|s: &mut App, _| if let Some(q) = &mut s.search { q.pick = 0 })
        .on_input_key(|s: &mut App, e: &KeyEvent, tx| {
            let Some(q) = &s.search else { return false };
            let hits = s.find(&q.query.text);
            let pick = match e.key {
                Key::Down => (q.pick + 1).min(hits.len().saturating_sub(1)),
                Key::Up => q.pick.saturating_sub(1),
                Key::Enter => { if let Some(h) = hits.get(q.pick) { pick_hit(s, h, tx); } return true; }
                _ => return false,
            };
            if let Some(q) = &mut s.search { q.pick = pick; }
            true
        });
    veil(l).key("search-veil").pt(90.0).child(l.float(col().role("dialog").label("Search").w(520.0).radius(l.r(12.0)))
        .modal(true, |s: &mut App| s.search = None)
        .child(input).child(el().w_full().h(1.0).fill(l.edge)).child(list))
}

// Keys. Heard before whatever has focus, so what a text field needs is left to it.

pub fn on_key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.talk.is_some() { return crate::talk::on_key(s, e, tx); }
    if e.key == Key::Function(5) { s.present_page(e.mods.shift, tx); return true; }
    let typing = tx.text_focused();
    if let Key::Command(c) = e.key {
        match (c.to_ascii_lowercase(), e.mods.shift) {
            ('k', _) => { open_search(s, tx); return true; }
            ('n', _) => { new_page(s, tx); return true; }
            ('s', _) => { s.save(); return true; }
            ('f' | 'h', _) if s.settings.is_none() && s.tasks.is_none() && s.study.is_none() && s.past.is_none() => {
                s.look_within(tx);
                if c.eq_ignore_ascii_case(&'h') && let Some(w) = &mut s.within { w.changing = true; }
                return true;
            }
            (',', _) => { if s.settings.is_some() { s.settings = None; } else { settings::open(s, tx); } return true; }
            ('b', _) if !typing && s.span.is_none() => { s.prefer(|p| p.sidebar = !p.sidebar); return true; }
            // The page's zoom, or the whole window's with Alt or where there's no page.
            (k @ ('=' | '+' | '-' | '_' | '0' | ')'), _) => {
                let up = match k { '=' | '+' => Some(true), '-' | '_' => Some(false), _ => None };
                if e.mods.alt || s.settings.is_some() || s.tasks.is_some() || s.study.is_some() { s.scale_by(up); return true; }
                let z = s.cam().z;
                s.zoom_by(match up { Some(true) => 1.25, Some(false) => 0.8, None => 1.0 / z });
                return true;
            }
            _ => {}
        }
    }
    if s.past.is_some() || s.search.is_some() || s.gallery.is_some() || s.picking.is_some() || s.asking.is_some() || s.confirm_delete || s.menu.is_some() || s.page_menu.is_some() || s.new_menu || s.setup_open { return false; }
    if !typing && s.settings.is_none() && s.film_key(e, tx) { return true; }
    if s.settings.is_some() {
        if e.key != Key::Escape { return false; }
        if typing { tx.blur(); } else { settings::back(s); }
        return true;
    }
    if s.naming.is_some() {
        if e.key == Key::Escape { s.naming = None; tx.blur(); return true; }
        return false;
    }
    let on = tx.focused().map(str::to_owned).unwrap_or_default();
    if on.contains("within") {
        if e.key == Key::Escape { s.within = None; tx.blur(); return true; }
        return false;
    }
    if e.key == Key::Left && e.mods.alt && !typing && !s.back.is_empty() { s.go_back(); return true; }
    if s.writing.is_some() && on.ends_with("write") && let Key::Command(c) = e.key {
        match c.to_ascii_lowercase() {
            // All of the block first, then all of the page.
            'a' if s.writing.as_ref().is_some_and(|w| w.edit.range() == (0, w.edit.text.len())) => { s.pick_all(tx); return true; }
            k @ ('b' | 'i' | 'e') if !e.mods.shift => { s.embolden(k); return true; }
            'v' => { paste(e.mods.shift, tx); return true; }
            // With none of its own typing left to undo, the block hands it to the page.
            'z' if !e.mods.shift && s.typed_out() => { s.undo(); tx.blur(); return true; }
            _ => {}
        }
    }
    if on.ends_with("edit-source") && s.editing.as_ref().and_then(|e| s.get(e.id)).is_some_and(|sh| matches!(sh.kind, Kind::Math { .. })) {
        if symbols::tex_key(s, e, true) { return true; }
    }
    if on.ends_with("write") && s.writing.as_ref().is_some_and(|w| w.cut.part == Part::Fence && s.writing_at().is_some_and(|i| s.blocks[i].text.starts_with("$$"))) {
        if symbols::tex_key(s, e, false) { return true; }
    }
    if s.writing.as_ref().is_some_and(|w| w.form.is_some()) && s.form_key(e, &on, tx) { return true; }
    if s.span.is_some() && !typing && s.study.is_none() && s.tasks.is_none() && s.span_key(e, tx) { return true; }
    if s.writing.is_some() && on.ends_with("write") && s.write_key(e, tx) { return true; }
    if s.grid.is_some() && s.study.is_none() && (!typing || on.ends_with("cell-edit")) && s.grid_key(e, tx) { return true; }
    if e.key == Key::Escape {
        if s.desk.opened.is_some() || s.desk.typing.is_some() || s.editing.is_some() || s.writing.is_some() { s.finish_edit(); tx.blur(); }
        else if typing { tx.blur(); }
        else if !matches!(s.gesture, Gesture::Idle) { s.cancel_gesture(); }
        else if s.quote.is_some() { s.quote = None; }
        else if s.study.is_some() { s.study = None; }
        else if s.tasks.is_some() { s.tasks = None; }
        else if s.map.is_some() { s.map = None; }
        else if s.focus.open { s.focus.open = false; }
        else if s.within.is_some() { s.within = None; }
        else if s.zen.is_some() { s.toggle_focus_mode(); }
        else if s.frame_sel { s.frame_sel = false; }
        else if s.tool != Tool::Select { s.set_tool(Tool::Select); }
        else { s.sel.clear(); }
        return true;
    }
    if typing { return false; }
    if s.study.is_some() { return study::on_key(s, e); }
    if s.tasks.is_some() || s.map.is_some() { return false; }
    let step = if e.mods.shift { 10.0 } else { 1.0 };
    let some = !s.sel.is_empty();
    match &e.key {
        Key::Command(c) => match (c.to_ascii_lowercase(), e.mods.shift) {
            ('z', false) => s.undo(),
            ('z', true) | ('y', _) => s.redo(),
            ('c' | 'x', _) if s.grid.is_some() => match s.copy_cells() {
                Some(t) => { tx.copy(t); if c.eq_ignore_ascii_case(&'x') { s.clear_cells(); } }
                None => return false,
            },
            ('d', _) if s.grid.is_some() => {}
            ('a', _) => s.pick_all(tx),
            ('d', _) if some => s.duplicate(),
            ('g', _) if some => s.toggle_group(),
            ('c', _) if s.quote.is_some() => match s.quote_text() { Some(t) => { tx.copy(t); s.quote = None; } None => return false },
            ('c', _) => match s.copy() { Some(t) => tx.copy(t), None => return false },
            ('x', _) => match s.copy() { Some(t) => { tx.copy(t); s.delete_picked(); } None => return false },
            ('v', shift) => paste(shift, tx),
            _ => return false,
        },
        Key::Delete | Key::Backspace if some => s.delete_picked(),
        Key::Left if some || s.frame_sel => s.nudge([-step, 0.0]),
        Key::Right if some || s.frame_sel => s.nudge([step, 0.0]),
        Key::Up if some || s.frame_sel => s.nudge([0.0, -step]),
        Key::Down if some || s.frame_sel => s.nudge([0.0, step]),
        Key::Enter if s.sel.len() == 1 && tx.focused().is_none() => {
            let id = s.sel[0];
            if matches!(s.get(id).map(|s| &s.kind), Some(Kind::Sheet { .. })) { s.grid = Some(crate::grid::Grid::at(id, (0, 0))); } else { s.edit(id); }
            if let Some(id) = s.wanted.take() { s.roll(id, tx); return true; }
            board::focus_open(s, tx);
        }
        Key::Home => s.frame_page(),
        Key::Text(t) if !e.mods.cmd && !e.mods.alt => {
            let tool = match t.to_lowercase().as_str() {
                "v" | "1" => Tool::Select, "h" => Tool::Hand, "d" => Tool::Draw, "i" => Tool::Marker, "e" => Tool::Erase,
                "r" if t == "R" => { s.prefer(|p| p.rulers = !p.rulers); return true; }
                "f" if t == "F" => { s.grow_flow(); return true; }
                "t" if t == "T" => { s.tidy(); return true; }
                "u" => { s.ask(tx); return true; }
                "b" => { crate::gallery::open(s, tx); return true; }
                "/" => { s.write_end(); s.slash_start(); board::focus_open(s, tx); return true; }
                "r" => { s.geo = Geo::Rect; Tool::Geo }
                "o" => { s.geo = Geo::Ellipse; Tool::Geo }
                "a" => Tool::Arrow, "l" => Tool::Line, "t" => Tool::Text, "n" => Tool::Note, "m" => Tool::Math,
                "p" => Tool::Plot, "f" => Tool::Card, "s" => Tool::Sheet, "c" => Tool::Cover, "j" => { s.record(); return true; } "g" => { s.show_map(); return true; } "q" => { s.start_hiding(); return true; } "k" => Tool::Kanban, "x" => Tool::Laser,
                " " if s.sel.len() == 1 && s.get(s.sel[0]).is_some_and(|x| matches!(x.kind, Kind::Video { .. } | Kind::Web { film: true, .. })) => { let id = s.sel[0]; s.roll(id, tx); return true; }
                " " if tx.focused().is_none() => { s.space = true; s.cursor = Cursor::Grab; return true; }
                "]" if some => { s.raise(true); return true; }
                "[" if some => { s.raise(false); return true; }
                "!" => { s.zoom_fit(); return true; }
                _ => return false,
            };
            s.set_tool(tool);
        }
        _ => return false,
    }
    true
}

pub fn on_key_up(s: &mut App, e: &KeyEvent, _: &mut Tx) -> bool {
    if s.space && e.key == Key::Text(" ".into()) {
        s.space = false;
        s.cursor = s.cursor_at(s.pointer);
        return true;
    }
    false
}

pub trait Edges {
    fn border_right(self, c: Color) -> Self;
    fn border_bottom(self, c: Color) -> Self;
    fn border_top(self, c: Color) -> Self;
    fn border_left(self, c: Color) -> Self;
}

impl Edges for El {
    fn border_right(self, c: Color) -> El { self.child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(1.0).fill(c)) }
    fn border_bottom(self, c: Color) -> El { self.child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(c)) }
    fn border_top(self, c: Color) -> El { self.child(el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(1.0).fill(c)) }
    fn border_left(self, c: Color) -> El { self.child(el().pin(Some(0.0), Some(0.0), None, Some(0.0)).w(1.0).fill(c)) }
}
