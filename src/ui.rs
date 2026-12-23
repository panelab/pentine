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
pub const COMMANDS: [Command; 48] = [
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
    cx.zoom(if s.talk.is_some() { 1.0 } else { s.prefs.scale.clamp(0.5, 3.0) });
    cx.press_cursor(Cursor::Pointer);
    if s.talk.is_some() { return crate::talk::view(s, cx, l); }
    let now = now_ms();
    if s.bare {
        let body = if s.tasks.is_some() { kanban::view(s, cx, l) } else { board::pane(s, cx, l) };
        return col().key("root").w_full().h_full().fill(l.board).child(body);
    }
    let size = cx.layout_size("root").unwrap_or([1280.0, 820.0]);
    let mut main = col().h_full().grow(1.0).min_w(0.0);
    if s.study.is_some() {
        main = main.child(study::view(s, l, now));
    } else if s.map.is_some() {
        main = main.child(crate::map::view(s, l));
    } else if s.tasks.is_some() {
        main = main.child(kanban::view(s, cx, l));
    } else {
        main = main.child(header(s, l, now)).child(stage(s, cx, l));
    }
    // Everything lands the moment it changes. Only colours ease.
    let mut root = row().key("root").w_full().h_full().fill(l.board).instant_changes().instant_entrances();
    if let Some(v) = settings::view(s, l, size[0]) {
        root = root.child(v);
    } else {
        if s.prefs.sidebar { root = root.child(side::view(s, l, now)); }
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
        root = root.child(l.float(row().key("problem").role("alert").absolute(20.0, 20.0).radius(l.r(8.0)).px(14.0).py(8.0).gap(12.0).items_center())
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

fn header(s: &App, l: &Look, now: i64) -> El {
    let p = s.page();
    let g = s.glance(p);
    let (due, cards) = (g.due(now), g.cards.len());
    let version = (l.version, due, cards, &g.name, &p.folder, s.prefs.sidebar, s.prefs.rulers, (s.setup_open, s.focus.open, s.focus.timer.as_ref().map(|t| (t.rest, t.is_paused())), s.take.as_ref().map(|t| t.paused)), s.can_undo(), s.can_redo());
    memo("header", version, || head(s, l, due, cards))
}

fn head(s: &App, l: &Look, due: usize, cards: usize) -> El {
    let p = s.page();
    let mut r = row().key("header").w_full().h(BAR).px(10.0).gap(4.0).items_center().fill(l.bar).border_bottom(l.edge);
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
    stage = stage.child(row().absolute(0.0, 0.0).w_full().h_full().justify_center().items_end().pb(12.0).hover_passes_below().child(tools(s, l)));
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
    let tall = match shape.kind { Kind::Card { .. } => 200.0 + symbols::TALL, Kind::Math { .. } => 110.0 + symbols::TALL, _ => 240.0 };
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
        Kind::Math { .. } => p.child(boxed("edit-source", "LaTeX", main)).child(symbols::palette(s, l)),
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
            let bad = if math { !part::closed(&w.edit.text) } else { !rune_kit::mermaid::supported(&w.edit.text) };
            let head = row().w_full().h(20.0).items_center().child(text(if math { "LaTeX" } else { "Mermaid" }).font(SMALL).color(l.muted))
                .child(text(if !bad || w.edit.text.trim().is_empty() { "" } else if math { "  Not finished yet, so this is the last version" } else { "  Can't draw this yet, so this is the last version" }).font(SMALL).color(l.ink(Ink::Orange)).grow(1.0)).child(raw());
            let field = col().key("part-box").w_full().h(lines * 20.0 + 14.0).radius(l.r(7.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false }).child(write::source_field(w, l).px(10.0).py(7.0).min_h(lines * 20.0 + 14.0));
            let mut p = col().key("part").w(wide).gap(8.0).child(head).child(field);
            p = p.child(if math { symbols::palette(s, l) } else { crate::block::starters(l) });
            Some(at(p, wide, 52.0 + lines * 20.0 + 14.0 + 8.0 + if math { symbols::TALL } else { crate::block::STARTERS }))
        }
        Part::All if t.contains('$') && !part::fence(t) && w.shown.contains('$') => {
            let wide = c.text_w().min(560.0);
            Some(at(col().key("reads").w(wide).gap(8.0).child(write::shown(l, &w.shown, &format!("p{}", w.id), (wide, w.id))).child(el().w_full().h(1.0).fill(l.edge)).child(symbols::palette(s, l)), wide, symbols::TALL + 80.0))
        }
        _ => None,
    }
}
