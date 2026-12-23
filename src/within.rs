//! Finding words on the open page, and changing them: a bar over the page's corner that steps
//! through every place they are, in the text and on the board.

use std::cell::RefCell;
use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text, text_input};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::model::*;
use crate::theme::*;
use crate::ui::tool_button;
use crate::write::embed;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place { Text { block: u64, from: usize, to: usize }, Shape(Id) }

/// The places found, for a version of the page and what was looked for.
pub type Found = (u64, String, Rc<Vec<Place>>);

#[derive(Default)]
pub struct Within { pub query: TextEdit, pub with: TextEdit, pub at: usize, pub changing: bool, pub found: RefCell<Option<Found>> }

/// Where `low`, in small letters, is in `t` whatever its letters are.
fn places(t: &str, low: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < t.len() {
        // Letters are compared one at a time, since a small one can take more room than its capital.
        let mut want = low.chars().peekable();
        let mut end = from;
        for c in t[from..].chars() {
            if want.peek().is_none() || !c.to_lowercase().all(|c| want.next_if_eq(&c).is_some()) { break; }
            end += c.len_utf8();
        }
        if want.peek().is_none() && end > from { out.push((from, end)); from = end; } else { from += t[from..].chars().next().map_or(1, char::len_utf8); }
    }
    out
}

fn swapped(t: &str, low: &str, with: &str) -> Option<String> {
    let all = places(t, low);
    if all.is_empty() { return None; }
    let (mut out, mut last) = (String::with_capacity(t.len()), 0);
    for (a, b) in all { out.push_str(&t[last..a]); out.push_str(with); last = b; }
    Some(out + &t[last..])
}

/// The words of a shape that can be changed where they are.
fn words(k: &mut Kind) -> Vec<&mut String> {
    match k {
        Kind::Text { src } | Kind::Note { src } | Kind::Math { src } | Kind::Geo { label: src, .. } | Kind::Line { label: src, .. } => vec![src],
        Kind::Card { front, back, .. } => vec![front, back],
        Kind::Sheet { cells, .. } => cells.iter_mut().flatten().collect(),
        _ => Vec::new(),
    }
}

impl App {
    pub fn look_within(&mut self, tx: &mut Tx) {
        // What's picked is most likely what I'm after.
        let picked = self.span_text().filter(|t| !t.contains('\n') && t.len() < 80);
        self.finish_edit();
        let w = self.within.get_or_insert_with(Within::default);
        if let Some(t) = picked { w.query = TextEdit::new(t); }
        w.query.set_selection(0, w.query.text.len());
        tx.focus("within", false);
    }

    pub fn found_within(&self) -> Rc<Vec<Place>> {
        let Some(w) = &self.within else { return Rc::default() };
        let (rev, q) = (self.page().rev, w.query.text.to_lowercase());
        if let Some((r, was, f)) = &*w.found.borrow() && *r == rev && *was == q { return f.clone(); }
        let mut out = Vec::new();
        if !q.is_empty() {
            for b in self.blocks.iter().filter(|b| embed(&b.text).is_none()) { out.extend(places(&b.text, &q).into_iter().map(|(from, to)| Place::Text { block: b.id, from, to })); }
            out.extend(self.page().shapes.iter().filter(|s| !places(&s.text(), &q).is_empty()).map(|s| Place::Shape(s.id)));
        }
        let out = Rc::new(out);
        *w.found.borrow_mut() = Some((rev, q, out.clone()));
        out
    }

    /// The block the current place is in, and every block with one.
    pub fn lit_within(&self) -> (Option<u64>, std::collections::HashSet<u64>) {
        let Some(w) = &self.within else { return Default::default() };
        let all = self.found_within();
        let of = |p: &Place| if let Place::Text { block, .. } = p { Some(*block) } else { None };
        (all.get(w.at.min(all.len().saturating_sub(1))).and_then(of), all.iter().filter_map(of).collect())
    }

    /// Goes to the place so many on from this one, round and round.
    pub fn step_within(&mut self, by: isize) {
        let all = self.found_within();
        let Some(w) = &mut self.within else { return };
        if all.is_empty() { return; }
        w.at = (w.at.min(all.len() - 1) as isize + by).rem_euclid(all.len() as isize) as usize;
        match all[w.at] {
            Place::Text { block, .. } => {
                self.sel.clear();
                let Some(i) = self.blocks.iter().position(|b| b.id == block) else { return };
                // Only as far as it takes to see it, so stepping through one paragraph holds still.
                let seen = self.visible();
                if self.tops().is_some_and(|t| t[i] < seen.y + 60.0 || t[i + 1] > seen.bottom() - 90.0) { self.show_block(i); }
            }
            Place::Shape(id) => if let Some(s) = self.get(id).cloned() {
                let r = self.bounds(&s);
                if !self.visible().meets(r) { self.zoom_to(r, self.cam().z.max(0.6)); }
                self.sel = vec![id];
            },
        }
    }

    /// Changes this place, or every one, in one step to undo. Returns how many.
    pub fn change_within(&mut self, every: bool) -> usize {
        let all = self.found_within();
        let Some(w) = &self.within else { return 0 };
        let (low, with, at) = (w.query.text.to_lowercase(), w.with.text.clone(), w.at.min(all.len().saturating_sub(1)));
        if all.is_empty() { return 0; }
        let mut n = 0;
        self.change(|a| {
            let these = if every { &all[..] } else { &all[at..=at] };
            // From the end, so the places before one don't move.
            for p in these.iter().rev() {
                match *p {
                    Place::Text { block, from, to } => if let Some(b) = a.blocks.iter_mut().find(|b| b.id == block) { b.text.replace_range(from..to, &with); n += 1; },
                    Place::Shape(id) => {
                        let Some(mut s) = a.get(id).map(|s| (**s).clone()) else { continue };
                        let mut hit = 0;
                        for t in words(&mut s.kind) { if let Some(new) = swapped(t, &low, &with) { hit += places(t, &low).len(); *t = new; } }
                        if hit > 0 { n += hit; a.modify(id, |x| x.kind = s.kind); }
                    }
                }
            }
            a.sync_text();
        });
        // The words put in may hold what's looked for, which is then behind me.
        let stay = places(&with, &low).len();
        if !every && let Some(w) = &mut self.within { w.at = at + stay; }
        if every { self.tell_me(if n == 1 { "Changed 1 place".to_owned() } else { format!("Changed {n} places") }); } else { self.step_within(0); }
        n
    }
}

pub fn bar(s: &App, l: &Look) -> Option<El> {
    let w = s.within.as_ref()?;
    let n = s.found_within().len();
    let field = |e: &TextEdit, key: &'static str, hint: &str| text_input(e, UI).key(key).label(hint.to_owned()).single_line().w(210.0).h(30.0).px(9.0).py(6.0).radius(l.r(6.0)).fill(l.text.alpha(0.06)).color(l.text)
        .caret(l.accent, l.accent.alpha(0.28)).placeholder(hint.to_owned(), l.muted).no_focus_ring();
    let find = field(&w.query, "within", "Find on this page").autofocus()
        .on_edit_opt(|s: &mut App| s.within.as_mut().map(|w| &mut w.query))
        .on_input_change(|s: &mut App, _| { if let Some(w) = &mut s.within { w.at = 0; } s.step_within(0); })
        .on_input_key(|s: &mut App, e: &KeyEvent, _| match e.key {
            Key::Enter => { s.step_within(if e.mods.shift { -1 } else { 1 }); true }
            Key::Down => { s.step_within(1); true }
            Key::Up => { s.step_within(-1); true }
            _ => false,
        });
    let said = if w.query.text.is_empty() { String::new() } else if n == 0 { "None".into() } else { format!("{} of {n}", w.at.min(n - 1) + 1) };
    let mut b = l.float(col().key("within-bar").role("search").padding(6.0).gap(6.0).radius(l.r(10.0))).raise()
        .child(row().gap(2.0).items_center().child(find)
            .child(row().w(64.0).justify_center().child(text(said).font(SMALL).color(l.muted)))
            .child(tool_button("within-back", &UP, "The one before  Shift Enter", false, l).size(28.0, 28.0).on_press(|s: &mut App| s.step_within(-1)))
            .child(tool_button("within-on", &DOWN, "The next one  Enter", false, l).size(28.0, 28.0).on_press(|s: &mut App| s.step_within(1)))
            .child(tool_button("within-change", &EDIT, "Replace  Ctrl H", w.changing, l).size(28.0, 28.0).on_press(|s: &mut App| if let Some(w) = &mut s.within { w.changing = !w.changing; }))
            .child(tool_button("within-close", &CLOSE, "Close  Esc", false, l).size(28.0, 28.0).on_press(|s: &mut App, tx: &mut Tx| { s.within = None; tx.blur(); })));
    if w.changing {
        b = b.child(row().gap(6.0).items_center()
            .child(field(&w.with, "within-with", "Replace with").on_edit_opt(|s: &mut App| s.within.as_mut().map(|w| &mut w.with)).on_submit(|s: &mut App, _| { s.change_within(false); }))
            .child(Button::new("Replace").variant(ButtonVariant::Outline).on_press(|s: &mut App| { s.change_within(false); }).build(&l.k).key("within-one"))
            .child(Button::new("All").variant(ButtonVariant::Outline).on_press(|s: &mut App| { s.change_within(true); }).build(&l.k).key("within-all")));
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_whatever_their_letters() {
        assert_eq!(places("Sin sin SIN", "sin").len(), 3);
        assert_eq!(places("aaaa", "aa"), [(0, 2), (2, 4)]);
        assert_eq!(places("ÉCOLE école", "école"), [(0, 6), (7, 13)]);
        assert_eq!(swapped("İx x", "x", "yy").as_deref(), Some("İyy yy"));
        assert_eq!(swapped("abc", "z", "y"), None);
    }
}
