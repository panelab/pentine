//! Plugins in Settings: what's in, on or off, brought in from elsewhere, and a place to write one
//! that draws it as it's typed.

use std::rc::Rc;

use rune::{Color, El, FileDialogOptions, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use rune_kit::{Button, ButtonVariant, Switch, math};

use crate::app::App;
use crate::block::{self, Spot};
use crate::board::md;
use crate::model::{Ink, Kind, Shape, Style};
use crate::plug::{self, Made};
use crate::settings::{self, H2, Tab, button, head};
use crate::theme::*;
use crate::ui::Edges;
use crate::{graph, web};

/// A plugin being written.
pub struct Studio {
    /// The file it's kept in, once there is one.
    id: Option<String>,
    code: TextEdit,
    kept: String,
    made: Vec<Rc<Made>>,
    wrong: Option<String>,
    guide: bool,
    /// Asked once whether to leave with something not kept.
    leaving: bool,
}

impl Drop for Studio { fn drop(&mut self) { plug::drop_draft(plug::DRAFT); } }

/// Opens the studio on one of the ways to start.
pub fn new(s: &mut App, i: usize, tx: &mut Tx) {
    if s.settings.is_none() { settings::open(s, tx); }
    start(s, i);
    tx.focus("plugin-code", false);
}
pub fn start(s: &mut App, i: usize) { write(s, None, plug::STARTS[i.min(plug::STARTS.len() - 1)].2.to_owned()); }

fn write(s: &mut App, id: Option<String>, code: String) {
    s.settings.get_or_insert_default();
    let kept = if id.is_some() { code.clone() } else { String::new() };
    if let Some(x) = &mut s.settings {
        (x.tab, x.draft, x.said) = (Tab::Plugins, None, None);
        x.studio = Some(Studio { id, code: TextEdit::new(code), kept, made: Vec::new(), wrong: None, guide: false, leaving: false });
    }
    s.try_code();
}

/// Out of the studio. False when it asked first.
pub fn leave(s: &mut App) -> bool {
    let Some(x) = &mut s.settings else { return true };
    let Some(d) = &mut x.studio else { return true };
    if d.code.text != d.kept && !d.leaving && !plug::STARTS.iter().any(|t| t.2 == d.code.text) {
        d.leaving = true;
        x.said = Some("This isn't saved. Go back again to leave it".into());
        return false;
    }
    (x.studio, x.said) = (None, None);
    true
}

impl App {
    fn studio(&mut self) -> Option<&mut Studio> { self.settings.as_mut().and_then(|s| s.studio.as_mut()) }

    fn try_code(&mut self) {
        let Some(d) = self.studio() else { return };
        d.leaving = false;
        match plug::try_out(plug::DRAFT, &d.code.text) {
            Ok(made) => {
                // One whose fields changed starts again. Any other stays where its sliders are.
                let same = |m: &Rc<Made>| d.made.iter().any(|w| w.name == m.name && w.start == m.start && w.fields.iter().map(|f| (&f.key, &f.value)).eq(m.fields.iter().map(|f| (&f.key, &f.value))));
                let fresh: Vec<String> = made.iter().filter(|m| !same(m)).map(|m| m.name.clone()).collect();
                (d.made, d.wrong) = (made, None);
                for n in fresh { self.tried.remove(&n); }
            }
            // What's drawn is the last that ran.
            Err(e) => d.wrong = Some(e),
        }
    }

    fn keep_plugin(&mut self) {
        let Some(at) = self.store.as_ref().map(|s| s.plugins()) else { return self.say("Nothing is being saved in this run.") };
        let Some(d) = self.studio() else { return };
        if let Some(e) = &d.wrong { let t = format!("Not saved. {e}"); return self.say(t); }
        let r = plug::keep(&at, d.id.as_deref(), &d.code.text);
        match r {
            Ok(id) => { d.kept = d.code.text.clone(); d.id = Some(id); d.leaving = false; self.settling.set(3); self.say("Saved. Its blocks are in the / menu"); self.try_code(); }
            Err(e) => self.say(format!("Couldn't save it: {e}")),
        }
    }

    /// Takes a plugin's code in from somewhere else, once it's been tried.
    pub fn bring_plugin(&mut self, code: &str) {
        let r = plug::check(code).and_then(|v| {
            let at = self.store.as_ref().map(|s| s.plugins()).ok_or("Nothing is being saved in this run")?;
            plug::keep(&at, None, code).map_err(|e| e.to_string())?;
            Ok(v)
        });
        match r {
            Ok(v) => { self.settling.set(3); self.say(format!("Added {}", v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("it"))); }
            Err(e) => self.say(format!("Not added. {e}")),
        }
    }

    /// From a link, or from code that's been copied.
    fn bring_text(&mut self, t: &str) {
        let Some(u) = web::link(t, false) else {
            if t.trim().is_empty() { return self.say("There's nothing copied. Copy a link to a plugin, or its code"); }
            return self.bring_plugin(t);
        };
        self.say(format!("Getting it from {}", web::host(&u)));
        self.links.wire.aside(move |say| say(web::News::Plugin(web::code(&u))));
    }

    pub fn plugin_came(&mut self, r: Result<String, String>) { match r { Ok(t) => self.bring_plugin(&t), Err(e) => self.say(e) } }

    pub fn turn_plugin(&mut self, id: &str, on: bool) {
        let off = plug::turn(id, on);
        self.prefer(|p| p.off = off);
        self.settling.set(3);
    }

    pub fn drop_plugin(&mut self, id: &str) -> Result<(), String> {
        let st = self.store.as_ref().ok_or("Nothing is being saved in this run")?;
        st.delete_plugin(id).map_err(|e| format!("Couldn't remove it: {e}"))?;
        plug::reload();
        self.settling.set(3);
        Ok(())
    }
}

/// Every plugin, and the ways to get another.
pub fn list(s: &App, l: &Look) -> El {
    let mut starts = row().w_full().gap(10.0).items_stretch();
    for (i, (name, about, _)) in plug::STARTS.iter().enumerate() {
        starts = starts.child(col().key(format!("start-{i}")).role("button").label(*name).grow(1.0).w(0.0).padding(12.0).gap(3.0).radius(l.r(8.0)).fill(l.text.alpha(0.05)).hover(l.text.alpha(0.06)).press_scale(0.98).keyboard_focus_only()
            .on_press(move |s: &mut App, tx: &mut Tx| new(s, i, tx)).child(text(*name).font(TextStyle { weight: 600.0, ..UI }).color(l.text).wrap()).child(text(*about).font(SMALL).color(l.muted).wrap()));
    }
    let folder = s.store.as_ref().map(|s| s.plugins());
    let bring = row().w_full().gap(8.0).pt(12.0).flex_wrap()
        .child(button("plugin-file", &FOLDER, "Add from a file", l).on_press(|_: &mut App, tx: &mut Tx| {
            let o = FileDialogOptions { title: "Add a plugin".into(), filters: vec![("Plugins".into(), vec!["js".into()])], ..Default::default() };
            tx.open_file(o, |s: &mut App, got, _: &mut Tx| match got {
                Ok(Some(p)) => match std::fs::read_to_string(&p) { Ok(t) => s.bring_plugin(&t), Err(e) => s.say(format!("Can't read {}: {e}", p.display())) },
                Ok(None) => {}
                Err(e) => s.say(format!("Can't open files here: {e}")),
            });
        }))
        .child(button("plugin-paste", &COPY, "Paste a link or code", l).on_press(|_: &mut App, tx: &mut Tx| tx.read_clipboard(|s: &mut App, c, _| { let t = c.text().to_owned(); s.bring_text(&t); })))
        .child(button("plugin-folder", &OPEN, "Open folder", l).help("A .js file put in here is picked up when Pentine is looked at again").on_press(move |s: &mut App, tx: &mut Tx| if let Some(at) = &folder && let Err(e) = tx.open_path(at) { s.say(format!("Can't open {}: {e}", at.display())); }));
    let mut v = col().w_full().child(text("A plugin adds blocks to the page, functions for graphs and tables, and maths buttons. Each is one JavaScript file that runs shut in, with no files and no network.").font(UI).color(l.muted).wrap())
        .child(head("Write one", "It's drawn beside the code as it's typed.", l)).child(starts).child(bring);
    let cards = plug::each(|p| (p.own, card(p, l)));
    for (own, name) in [(true, "Mine"), (false, "With Pentine")] {
        if cards.iter().any(|c| c.0 == own) { v = v.child(head(name, "", l)); }
        for (_, c) in cards.iter().filter(|c| c.0 == own) { v = v.child(c.clone()); }
    }
    v
}

fn card(p: &plug::Plugin, l: &Look) -> El {
    let small = |t: String, c: Color| text(t).font(SMALL).color(c).wrap();
    let by = [p.info.author.as_str(), p.info.version.as_str()].into_iter().filter(|t| !t.is_empty() && *t != "Pentine").collect::<Vec<_>>().join("  ");
    let mut c = col().grow(1.0).min_w(0.0).gap(3.0).child(row().w_full().gap(8.0).items_center().child(text(p.info.name.clone()).font(TextStyle { weight: 600.0, ..UI }).color(l.text)).child(text(by).font(SMALL).color(l.faint)));
    if let Some(e) = &p.error { c = c.child(small(e.clone(), l.ink(Ink::Orange))); }
    if !p.info.about.is_empty() { c = c.child(small(p.info.about.clone(), l.muted)); }
    let has: Vec<String> = [(p.blocks.iter().map(|b| b.title.clone()).collect::<Vec<_>>(), "Blocks"), (p.funcs.iter().map(|f| f.sig.clone()).collect(), "Functions"), (p.signs.iter().map(|x| x.tab.clone()).collect(), "Symbols")]
        .into_iter().filter(|x| !x.0.is_empty()).map(|(v, n)| format!("{n}: {}", v.join(", "))).collect();
    for h in has { c = c.child(small(h, l.text.alpha(0.8))); }
    let (id, code, flip, on, bin) = (p.id.clone(), p.code.clone(), p.id.clone(), p.on, p.id.clone());
    let mut tools = row().gap(6.0).items_center().child(button(&format!("change-{}", p.id), &CODE_ICON, if p.own { "Change" } else { "Look inside" }, l).on_press(move |s: &mut App, tx: &mut Tx| { write(s, Some(id.clone()), code.to_string()); tx.focus("plugin-code", false); }));
    if p.own { tools = tools.child(crate::ui::tool_button(format!("remove-{}", p.id), &TRASH, "Remove. It's kept in the deleted folder", false, l).on_press(move |s: &mut App| match s.drop_plugin(&bin) { Ok(()) => s.say("Removed. The file is in the deleted folder"), Err(e) => s.say(e) })); }
    tools = tools.child(Switch::new(p.on).label(p.info.name.as_str()).hide_label().key(format!("on-{}", p.id)).on_toggle(move |s: &mut App| s.turn_plugin(&flip, !on)).build(&l.k));
    row().w_full().py(14.0).gap(20.0).items_center().border_bottom(l.edge).child(c.opacity(if p.on { 1.0 } else { 0.5 })).child(tools)
}

const GUTTER: f32 = 44.0;
/// The code on the left, and what it makes on the right.
pub fn view(s: &App, d: &Studio, said: &str, l: &Look, wide: f32, trail: f32) -> El {
    let half = ((wide - 1.0) * 0.5).floor();
    let built = d.id.as_ref().is_some_and(|i| plug::each(|p| p.id == *i && !p.own).contains(&true));
    let name = plug::named(&d.code.text).unwrap_or_else(|| "New plugin".into());
    let about = if !said.is_empty() { said.to_owned() } else if built { "Saving makes a copy of my own that's used instead of this one".into() } else if d.code.text != d.kept { "Not saved".into() } else { String::new() };
    let tab = |key: &'static str, name: &'static str, on: bool, guide: bool| el().key(key).role("tab").label(name).checked(on).h(28.0).px(11.0).center().radius(l.r(6.0)).fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06)).keyboard_focus_only()
        .on_press(move |s: &mut App| if let Some(d) = s.studio() { d.guide = guide; }).child(text(name).font(UI).color(if on { l.text } else { l.muted }));
    let top = row().w_full().h(52.0).pl(16.0).pr(16.0 + trail).gap(8.0).items_center().border_bottom(l.edge).window_drag()
        .child(text(name).font(H2).color(l.text)).child(text(about).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
        .child(tab("studio-draws", "What it draws", !d.guide, false)).child(tab("studio-guide", "How to write one", d.guide, true)).child(el().w(6.0))
        .child(Button::new("Back").variant(ButtonVariant::Ghost).on_press(|s: &mut App| { leave(s); }).build(&l.k).key("studio-back"))
        .child(Button::new("Save").variant(ButtonVariant::Contrast).on_press(|s: &mut App| s.keep_plugin()).build(&l.k).key("studio-save"));
    let lines = d.code.text.split('\n').count();
    let long = d.code.text.split('\n').map(|t| t.chars().count()).max().unwrap_or(0);
    let bad = d.wrong.as_ref().and_then(|w| w.strip_prefix("Line ")?.split(':').next()?.parse::<usize>().ok());
    let mut nums = col().w(GUTTER).pt(12.0);
    for i in 1..=lines { nums = nums.child(row().w_full().h(MONO.line_height).pr(12.0).justify_end().items_center().child(text(i.to_string()).font(MONO).color(if bad == Some(i) { l.ink(Ink::Orange) } else { l.faint }))); }
    let field = text_input(&d.code, MONO).key("plugin-code").label("Code").w((long as f32 * MONO.size * 0.64 + 40.0).max(half - GUTTER)).pt(12.0).pb(60.0).color(l.text).caret(l.accent, l.accent.alpha(0.28)).no_focus_ring()
        .on_edit_opt(|s: &mut App| s.studio().map(|d| &mut d.code)).on_input_change(|s: &mut App, tx: &mut Tx| { s.try_code(); tx.instant(); })
        .on_input_key(|s: &mut App, e: &KeyEvent, _: &mut Tx| {
            let Some(d) = s.studio() else { return false };
            match e.key {
                Key::Tab if !e.mods.shift => d.code.insert("  "),
                // A new line starts under the one before, and a step in after an open bracket.
                Key::Enter => {
                    let t = &d.code.text[..d.code.range().0];
                    let line = t.rsplit('\n').next().unwrap_or("");
                    let pad: String = line.chars().take_while(|c| *c == ' ').collect::<String>() + if line.trim_end().ends_with(['{', '(', '[']) { "  " } else { "" };
                    d.code.insert(&format!("\n{pad}"));
                }
                _ => return false,
            }
            s.try_code();
            true
        });
    let code = col().w(half).h_full().fill(l.sheet)
        .child(row().key("plugin-code-box").w_full().grow(1.0).min_h(0.0).scroll_xy().items_start().child(nums).child(field))
        .child(match &d.wrong { Some(w) => row().w_full().px(14.0).py(9.0).gap(8.0).items_start().border_top(l.edge).child(glyph(&WARN, 16.0, l.ink(Ink::Orange))).child(text(w.clone()).font(UI).color(l.text).wrap().grow(1.0).min_w(0.0)), None => el() });
    let room = wide - half - 1.0 - 40.0;
    let mut right = col().key(if d.guide { "studio-read" } else { "studio-made" }).grow(1.0).min_w(0.0).h_full().px(20.0).pt(16.0).pb(60.0).gap(10.0).scroll(ScrollSpec { stick_bottom: false }).border_left(l.edge);
    if d.guide { right = right.child(rune::memo("guide", (l.version, math::version("guide")), || math::collect("guide", || md(l, plug::GUIDE, 13.5, l.text, 1.0).selectable(true).build(&l.k)))); }
    else { for e in made(s, d, l, room) { right = right.child(e); } }
    col().h_full().grow(1.0).min_w(0.0).fill(l.board).child(top).child(row().w_full().grow(1.0).min_h(0.0).child(code).child(right))
}

/// All it adds, drawn.
fn made(s: &App, d: &Studio, l: &Look, room: f32) -> Vec<El> {
    let mut v = Vec::new();
    for m in &d.made {
        let t = s.tried.get(&m.name).cloned().unwrap_or_else(|| m.fresh());
        v.push(row().w_full().gap(8.0).items_center().child(text(m.title.clone()).font(TextStyle { weight: 600.0, ..UI }).color(l.text)).child(text(m.about.clone()).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate()));
        v.push(el().w_full().pb(14.0).child(block::shown(l, m, &t, &format!("d{}", m.name), room, &Spot::Try)));
        v.push(text(plug::fence(&t).map_or("", |f| f.1).to_owned()).font(MONO).color(l.muted).wrap().w_full().px(10.0).py(7.0).radius(l.r(6.0)).fill(l.text.alpha(0.04)));
    }
    let (funcs, signs) = plug::each(|p| (p.id == plug::DRAFT).then(|| (p.funcs.clone(), p.signs.clone()))).into_iter().flatten().next().unwrap_or_default();
    for f in &funcs {
        v.push(row().w_full().gap(10.0).items_center().child(text(f.sig.clone()).font(MONO).color(l.text)).child(text(f.about.clone()).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate()));
        if f.args == 1 { v.push(graph::draw(l, &Shape::new(Kind::Plot { src: format!("y = {}(x)", f.name), view: None }, 0.0, 0.0, room, 170.0, Style::default()))); }
    }
    for g in &signs { v.push(col().w_full().gap(4.0).child(text(g.tab.clone()).font(SMALL).color(l.muted)).child(md(l, &g.signs.iter().map(|x| format!("${}$", x.0)).collect::<Vec<_>>().join(" \u{2003} "), 16.0, l.text, 1.0).build(&l.k))); }
    if v.is_empty() && d.wrong.is_none() { v.push(text("It adds nothing yet. Call block, func or symbols in it.").font(UI).color(l.muted)); }
    v
}
