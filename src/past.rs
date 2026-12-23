//! A page as it was. A version is kept every ten minutes or so while it's worked on, and any of them
//! can be looked at and brought back.

use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::board::md;
use crate::model::*;
use crate::side::{ago, called};
use crate::theme::*;
use crate::ui::{tool_button, veil};

/// The versions of the open page, and the one being looked at.
pub struct Past { page: Id, when: Vec<i64>, pick: usize, seen: Result<Page, String> }

/// How much of a version's text is shown.
const LOOK: usize = 6000;

impl App {
    pub fn open_past(&mut self, tx: &mut Tx) {
        self.finish_edit();
        tx.blur();
        self.save();
        let id = self.page().id;
        let Some(store) = &self.store else { return self.tell_me("Nothing is being saved in this run") };
        let when = store.past(id);
        let Some(first) = when.first() else { return self.tell_me("No older versions yet. One is kept every ten minutes or so while a page changes") };
        let seen = store.past_page(id, *first);
        self.past = Some(Past { page: id, when, pick: 0, seen });
    }

    fn look_at_past(&mut self, i: usize) {
        let (Some(p), Some(store)) = (&mut self.past, &self.store) else { return };
        let Some(when) = p.when.get(i) else { return };
        (p.pick, p.seen) = (i, store.past_page(p.page, *when));
    }

    /// Puts the version being looked at in place of the page, as a step to undo.
    pub fn bring_back(&mut self) {
        let Some(Past { page, seen: Ok(mut old), .. }) = self.past.take() else { return };
        if self.page().id != page { return; }
        // Cards keep what I've learned since.
        for s in &mut old.shapes {
            if let Some(now) = self.get(s.id).and_then(|s| s.sched()) { std::rc::Rc::make_mut(s).set_sched(now); }
        }
        self.take_in(old);
        self.tell_me("Brought back. Ctrl Z undoes it");
    }

    /// Puts a deleted page back.
    pub fn undelete(&mut self, id: Id) {
        self.settle_files();
        let Some(store) = &self.store else { return };
        let Some((_, page)) = store.deleted().into_iter().find(|p| p.1.id == id) else { return self.say("That page isn't there any more") };
        if let Err(e) = store.undelete(id) { return self.say(format!("Couldn't bring it back: {e}")); }
        let name = called(&page);
        self.pages.push(page);
        self.say(format!("“{name}” is back"));
    }
}

/// How a version differs from the page now, in a few words.
fn differs(old: &Page, now: &Page) -> String {
    let words = |p: &Page| p.note.split_whitespace().count() as i64;
    let mut v = Vec::new();
    let mut say = |n: i64, one: &str, many: &str| if n != 0 { v.push(format!("{} {} {}", n.abs(), if n.abs() == 1 { one } else { many }, if n > 0 { "more" } else { "fewer" })); };
    say(words(old) - words(now), "word", "words");
    say(old.shapes.len() as i64 - now.shapes.len() as i64, "shape", "shapes");
    if v.is_empty() { if old.note == now.note { "The same words as now".into() } else { "As many words, but not the same".into() } } else { format!("{} than now", v.join(", ")) }
}

fn said(when: i64) -> String {
    jiff::Timestamp::from_millisecond(when).map_or_else(|_| "Some time ago".into(), |t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%a %-d %b, %H:%M").to_string())
}

pub fn view(s: &App, l: &Look, size: [f32; 2], now: i64) -> Option<El> {
    let p = s.past.as_ref()?;
    let mut list = col().key("past-list").w(230.0).h_full().padding(8.0).gap(1.0).scroll(ScrollSpec { stick_bottom: false });
    for (i, t) in p.when.iter().enumerate() {
        let on = i == p.pick;
        list = list.child(row().key(format!("past-{i}")).role("option").label(said(*t)).a11y_selected(on).w_full().h(34.0).px(10.0).gap(8.0).items_center().radius(l.r(6.0)).keyboard_focus_only()
            .fill(if on { l.text.alpha(0.09) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06)).on_press(move |s: &mut App| s.look_at_past(i))
            .child(text(said(*t)).font(UI).color(l.text).grow(1.0)).child(text(ago(*t, now)).font(SMALL).color(l.muted)));
    }
    let (about, body) = match &p.seen {
        Ok(old) => {
            let cut = old.note.char_indices().nth(LOOK).map_or(old.note.len(), |c| c.0);
            let words: String = old.note[..cut].lines().filter(|t| crate::write::embed(t).is_none()).collect::<Vec<_>>().join("\n");
            let words = if words.trim().is_empty() { "*No text. What's on the board comes back with it.*".to_owned() } else { words };
            (differs(old, s.page()), col().w_full().gap(14.0).child(text(called(old)).font(TITLE).color(l.text)).child(md(l, &words, 14.0, l.text, 1.0).hard_breaks(true).build(&l.k)))
        }
        Err(e) => (String::new(), col().child(text(format!("Couldn't read this one: {e}")).font(UI).color(l.muted))),
    };
    let (w, h) = ((size[0] - 80.0).min(940.0), (size[1] - 100.0).min(640.0));
    Some(veil(l).key("past-veil").justify_center().child(l.float(col().role("dialog").label("Older versions").w(w).h(h).radius(l.r(12.0)))
        .modal(true, |s: &mut App| s.past = None)
        .child(row().w_full().h(48.0).pl(18.0).pr(8.0).items_center().child(text("Older versions of this page").font(HEADING).color(l.text).grow(1.0))
            .child(tool_button("past-close", &CLOSE, "Close  Esc", false, l).on_press(|s: &mut App| s.past = None)))
        .child(el().w_full().h(1.0).fill(l.edge))
        .child(row().w_full().grow(1.0).min_h(0.0).child(list).child(el().w(1.0).h_full().fill(l.edge))
            .child(col().key(format!("past-body-{}", p.pick)).grow(1.0).min_w(0.0).h_full().padding(24.0).scroll(ScrollSpec { stick_bottom: false }).child(body)))
        .child(el().w_full().h(1.0).fill(l.edge))
        .child(row().w_full().px(18.0).py(11.0).gap(10.0).items_center().child(text(about).font(SMALL).color(l.muted).grow(1.0))
            .child(Button::new("Bring this one back").variant(ButtonVariant::Contrast).disabled(p.seen.is_err()).on_press(|s: &mut App| s.bring_back()).build(&l.k).key("past-restore")))))
}
