//! Every block there is to put on the page, each drawn and ready to be tried where it stands.

use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::block::{self, Spot};
use crate::plug::{self, Made};
use crate::theme::*;
use crate::ui::{Edges, veil};
use std::rc::Rc;

#[derive(Default)]
pub struct Gallery { pub query: TextEdit, pub pick: String }

pub fn open(s: &mut App, tx: &mut Tx) {
    let pick = plug::blocks().first().map(|m| m.name.clone()).unwrap_or_default();
    s.gallery = Some(Gallery { query: TextEdit::default(), pick });
    tx.focus("gallery-find", false);
}

/// Those that go with what's typed, group by group.
fn found(q: &str) -> Vec<Rc<Made>> {
    let q = q.trim().to_lowercase();
    let all = plug::blocks();
    let mut groups: Vec<String> = Vec::new();
    for m in &all { if !groups.contains(&m.group) { groups.push(m.group.clone()); } }
    let mut v: Vec<_> = all.into_iter().filter(|m| q.split_whitespace().all(|w| [&m.title, &m.also, &m.group, &m.about, &m.name].iter().any(|t| t.to_lowercase().contains(w)))).collect();
    v.sort_by_key(|m| groups.iter().position(|g| *g == m.group));
    v
}

fn add(s: &mut App, name: &str, tx: &mut Tx) {
    let Some(m) = plug::blocks().into_iter().find(|m| m.name == name) else { return };
    s.gallery = None;
    let t = s.tried.remove(name).unwrap_or_else(|| m.fresh());
    s.put_block(t);
    s.refocus(tx);
}

pub fn view(s: &App, l: &Look, size: [f32; 2]) -> Option<El> {
    let g = s.gallery.as_ref()?;
    let (w, h) = ((size[0] - 60.0).min(1000.0), (size[1] - 60.0).min(660.0));
    const LIST: f32 = 240.0;
    let all = found(&g.query.text);
    let now = all.iter().find(|m| m.name == g.pick).or(all.first()).cloned();
    let mut list = col().key("gallery-list").w_full().grow(1.0).min_h(0.0).px(8.0).pb(8.0).scroll(ScrollSpec { stick_bottom: false });
    let mut last = None;
    for m in &all {
        if last != Some(&m.group) { list = list.child(text(m.group.clone()).font(SMALL).color(l.muted).px(9.0).pt(if last.is_some() { 14.0 } else { 6.0 }).pb(4.0)); last = Some(&m.group); }
        let on = now.as_ref().is_some_and(|n| n.name == m.name);
        let (name, twice) = (m.name.clone(), m.name.clone());
        list = list.child(row().key(format!("block-{}", m.name)).role("option").label(m.title.clone()).a11y_selected(on).w_full().h(29.0).px(9.0).items_center().radius(l.r(6.0)).preserve_focus_on_press(true)
            .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06))
            .on_press(move |s: &mut App| if let Some(g) = &mut s.gallery { g.pick = name.clone(); })
            .on_double_press(move |s: &mut App, tx: &mut Tx| add(s, &twice, tx))
            .child(text(m.title.clone()).font(UI).color(l.text).truncate()));
    }
    if all.is_empty() { list = list.child(text("Nothing called that. It could be a plugin of my own.").font(UI).color(l.muted).wrap().px(9.0).py(8.0)); }
    let find = text_input(&g.query, UI).key("gallery-find").label("Find a block").single_line().w_full().h(34.0).px(10.0).py(8.0).radius(l.r(7.0)).fill(l.text.alpha(0.06)).color(l.text)
        .caret(l.accent, l.accent.alpha(0.28)).placeholder("Find a block", l.muted).no_focus_ring().autofocus()
        .on_edit_opt(|s: &mut App| s.gallery.as_mut().map(|g| &mut g.query))
        .on_input_key(|s: &mut App, e: &KeyEvent, tx: &mut Tx| {
            let Some(g) = &mut s.gallery else { return false };
            let all = found(&g.query.text);
            let at = all.iter().position(|m| m.name == g.pick).unwrap_or(0);
            let to = match e.key { Key::Down => at + 1, Key::Up => at.saturating_sub(1), Key::Enter => { if let Some(m) = all.get(at) { let n = m.name.clone(); add(s, &n, tx); } return true; } _ => return false };
            if let Some(m) = all.get(to) { g.pick = m.name.clone(); tx.scroll_into_view_in("gallery-list", format!("block-{}", m.name)); }
            true
        });
    let left = col().w(LIST).h_full().fill(l.bar).border_right(l.edge).child(el().w_full().padding(8.0).child(find)).child(list)
        .child(row().w_full().padding(8.0).border_top(l.edge).child(Button::new("Write my own").variant(ButtonVariant::Ghost).on_press(|s: &mut App, tx: &mut Tx| { s.gallery = None; crate::studio::new(s, 0, tx); }).build(&l.k).key("gallery-own").grow(1.0)));
    let mut right = col().h_full().grow(1.0).min_w(0.0);
    if let Some(m) = now {
        let t = s.tried.get(&m.name).cloned().unwrap_or_else(|| m.fresh());
        let name = m.name.clone();
        let room = w - LIST - 48.0;
        right = right.child(col().w_full().px(24.0).pt(20.0).pb(12.0).gap(3.0).child(text(m.title.clone()).font(TextStyle::new(18.0, 640.0).lh(24.0)).color(l.text)).child(text(m.about.clone()).font(UI).color(l.muted).wrap()))
            .child(col().key(format!("try-{}", m.name)).w_full().grow(1.0).min_h(0.0).px(24.0).py(10.0).scroll(ScrollSpec { stick_bottom: false }).child(block::shown(l, &m, &t, &format!("g{}", m.name), room, &Spot::Try)))
            .child(row().w_full().px(16.0).py(10.0).gap(12.0).items_center().border_top(l.edge)
                .child(text(format!("On the page, type /{} for it", m.title.to_lowercase())).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
                .child(Button::new("Add to page").variant(ButtonVariant::Contrast).on_press(move |s: &mut App, tx: &mut Tx| add(s, &name, tx)).build(&l.k).key("gallery-add")));
    }
    Some(veil(l).key("gallery-veil").justify_center().child(l.float(row().role("dialog").label("Blocks").size(w, h).radius(l.r(12.0))).clip_rounded(l.r(12.0)).modal(true, |s: &mut App| s.gallery = None).child(left).child(right)))
}
