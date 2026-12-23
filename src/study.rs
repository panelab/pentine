//! Reviewing: one card at a time, graded into its next due date.

use rune::{Color, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::board::md;
use crate::model::Ink;
use crate::srs::{Grade, span};
use crate::theme::*;
use crate::ui::{Edges, tool_button};

pub fn view(s: &App, l: &Look, now: i64, insets: rune::ChromeInsets) -> El {
    let Some(st) = &s.study else { return el() };
    if let Some(p) = &st.progress { return crate::progress::view(s, p, l, insets); }
    let place = match st.page.and_then(|id| s.pages.iter().find(|p| p.id == id)) {
        Some(p) => format!("Review: {}", p.title),
        None => "Review: every page".into(),
    };
    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 8.0 };
    let bar = row().w_full().h(BAR).fill(l.bar).pl(lead).pr(8.0 + insets.trailing).gap(8.0).items_center().border_bottom(l.edge).window_drag()
        .child(tool_button("toggle-sidebar", &SIDEBAR, "Sidebar", false, l).on_press(|s: &mut App| s.prefer(|p| p.sidebar = !p.sidebar)))
        .child(text(place).font(UI).color(l.text).grow(1.0).truncate())
        .child(text(format!("{} left, {} done", st.queue.len(), st.done)).font(SMALL).color(l.muted))
        .child(tool_button("study-progress", &CHART, "Progress", false, l).on_press(|s: &mut App| s.show_progress()))
        .child(tool_button("study-close", &CLOSE, "Close  Esc", false, l).on_press(|s: &mut App| s.study = None));
    let stage = col().w_full().grow(1.0).min_h(0.0).fill(l.board).items_center();
    let card = st.queue.first().and_then(|c| s.card(c).map(|k| (c, k)));
    let Some((c, (front, back, sched))) = card else { return col().w_full().h_full().child(bar).child(stage.justify_center().child(finished(s, l, now))) };
    let from = s.pages.iter().find(|p| p.id == c.page).map_or("", |p| p.title.as_str()).to_owned();

    let wide = s.pane.get()[0].clamp(360.0, 1100.0);
    let picture = crate::hide::face(s, l, c, st.shown, [wide - 48.0, 520.0]);
    let pictured = picture.is_some();
    let mut face = col().key("study-card").w_full().max_w(if pictured { wide } else { 640.0 }).min_h(220.0)
        .child(col().w_full().grow(1.0).padding(32.0).gap(14.0).justify_center()
            .child(text(from).font(SMALL).color(l.muted))
            .child(md(l, &front, 21.0, l.text, 1.0).build(&l.k)));
    if let Some(p) = picture { face = face.items_center().child(p); } else if st.shown {
        face = face.child(el().w_full().h(1.0).fill(l.edge))
            .child(col().key("study-back").w_full().padding(32.0).child(md(l, if back.trim().is_empty() { "*No answer written*" } else { &back }, 19.0, l.text, 1.0).build(&l.k)));
    }
    let foot = if st.shown {
        let mut r = row().w_full().max_w(640.0).gap(8.0);
        for (i, g) in Grade::ALL.into_iter().enumerate() {
            let c = l.ink([Ink::Red, Ink::Orange, Ink::Green, Ink::Blue][i]);
            r = r.child(col().key(format!("grade-{}", g.name())).role("button").label(g.name()).grow(1.0).py(9.0).gap(1.0).items_center().radius(l.r(9.0))
                .fill(c.alpha(0.12)).hover(c.alpha(0.22)).press_scale(0.97)
                .on_press(move |s: &mut App, tx: &mut Tx| { s.grade(g); tx.blur(); })
                .child(text(format!("{}  {}", i + 1, g.name())).font(UI).color(c))
                .child(text(span(sched.graded(g, now, &s.memory()).due - now)).font(SMALL).color(l.muted)));
        }
        r
    } else {
        row().child(Button::new("Show answer").variant(ButtonVariant::Contrast).shortcut("Space")
            .on_press(|s: &mut App, tx: &mut Tx| { show(s); tx.blur(); }).build(&l.k).key("study-show"))
    };
    let scroll = col().key("study-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).items_center().px(24.0).pt(40.0).pb(24.0).child(face);
    col().w_full().h_full().child(bar).child(stage.child(scroll).child(row().w_full().px(24.0).pb(28.0).justify_center().child(foot)))
}

fn finished(s: &App, l: &Look, now: i64) -> El {
    let Some(st) = &s.study else { return el() };
    let page = st.page;
    let all: Vec<i64> = s.scheds(page).iter().map(|c| c.1.due).collect();
    let (head, line) = if all.is_empty() {
        ("No flashcards yet".to_owned(), "Add one with F, or write “question :: answer” on a line of a page, or put {{braces}} round words to recall.".to_owned())
    } else {
        let head = if st.done > 0 { format!("Done: {} reviewed", st.done) } else { "Nothing is due".into() };
        let line = match all.iter().min() {
            Some(due) if *due > now => format!("The next card is due in {}.", span(due - now)),
            _ => "More cards have come due.".into(),
        };
        (head, line)
    };
    let mut c = col().items_center().gap(10.0).max_w(420.0).px(24.0)
        .child(text(head).font(TITLE).color(l.text)).child(text(line).font(BODY).color(l.muted).wrap().align(rune::Align::Center));
    let mut r = row().gap(8.0).pt(8.0);
    if !all.is_empty() {
        r = r.child(Button::new("Go through them anyway").on_press(move |s: &mut App| s.start_study(page, true)).build(&l.k).key("study-anyway"));
    }
    r = r.child(Button::new("Back to the page").variant(ButtonVariant::Contrast).on_press(|s: &mut App| s.study = None).build(&l.k));
    c = c.child(r);
    c.fill(Color::TRANSPARENT)
}

fn show(s: &mut App) { if let Some(st) = &mut s.study && !st.queue.is_empty() { st.shown = true; } }

pub fn on_key(s: &mut App, e: &KeyEvent) -> bool {
    if s.study.as_ref().is_some_and(|st| st.progress.is_some()) { return false; }
    let shown = s.study.as_ref().is_some_and(|st| st.shown);
    match &e.key {
        Key::Text(t) if t == " " && !shown => show(s),
        Key::Enter if !shown => show(s),
        Key::Text(t) if t == " " => s.grade(Grade::Good),
        Key::Enter => s.grade(Grade::Good),
        Key::Text(t) => match t.parse::<usize>() {
            Ok(n @ 1..=4) if shown => s.grade(Grade::ALL[n - 1]),
            _ => return false,
        },
        _ => return false,
    }
    true
}
