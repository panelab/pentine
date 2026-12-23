//! The focus timer: a stretch of work, then a rest. Each stretch is noted down in `focus.log` with
//! the page it went on, for Progress to add up.

use std::collections::HashMap;
use std::time::Duration;

use rune::{Color, El, LiveText, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::model::*;
use crate::theme::*;
use crate::ui::tool_button;

/// Minutes of work and rest to pick from.
const LENGTHS: [([u32; 2], &str); 4] = [([15, 3], "15 and 3"), ([25, 5], "25 and 5"), ([50, 10], "50 and 10"), ([90, 15], "90 and 15")];
/// Work is noted down this often, so a crash loses little of it.
const NOTED: i64 = 60_000;

/// Time put in: when it started, on which page, and for how long.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stretch { pub at: i64, pub page: Id, pub secs: f32 }

impl Stretch {
    pub fn line(&self) -> String { format!("{} {} {:.1}", self.at, self.page, self.secs) }
    pub fn read(l: &str) -> Option<Stretch> {
        let mut p = l.split(' ');
        Some(Stretch { at: p.next()?.parse().ok()?, page: p.next()?.parse().ok()?, secs: p.next()?.parse().ok().filter(|s: &f32| s.is_finite() && *s >= 0.0)? })
    }
}

/// The timer while it's on.
pub struct Timer {
    pub rest: bool,
    /// When this part is over, or how much of it is left while it's paused.
    ends: i64,
    paused: Option<i64>,
    /// What's being worked on, and since when it hasn't been noted down.
    on: Id,
    from: i64,
    /// Stretches of work finished.
    pub done: u32,
}

pub struct Focus { pub timer: Option<Timer>, pub open: bool, pub log: Vec<Stretch>, pub clock: LiveText }

impl Default for Focus { fn default() -> Self { Focus { timer: None, open: false, log: Vec::new(), clock: LiveText::new("") } } }

fn clock(ms: i64) -> String { let s = (ms.max(0) + 999) / 1000; format!("{}:{:02}", s / 60, s % 60) }

/// Hours and minutes, for a total.
pub fn long(secs: f32) -> String { match (secs / 60.0).round() as i64 { m if m < 60 => format!("{m} min"), m => format!("{} h {} min", m / 60, m % 60) } }

/// Seconds put in on each page since a time, most first.
pub fn by_page(log: &[Stretch], since: i64) -> Vec<(Id, f32)> {
    let mut all: HashMap<Id, f32> = HashMap::new();
    for s in log.iter().filter(|s| s.at >= since) { *all.entry(s.page).or_default() += s.secs; }
    let mut v: Vec<_> = all.into_iter().collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

impl Timer {
    pub fn is_paused(&self) -> bool { self.paused.is_some() }
    fn left(&self, now: i64) -> i64 { self.paused.unwrap_or(self.ends - now) }
}

impl App {
    fn focus_for(&self, rest: bool) -> i64 { i64::from(self.prefs.focus[usize::from(rest)].clamp(1, 600)) * 60_000 }

    pub fn start_focus(&mut self, now: i64) {
        let on = self.page().id;
        self.focus.timer = Some(Timer { rest: false, ends: now + self.focus_for(false), paused: None, on, from: now, done: 0 });
        self.focus_on(now);
    }

    /// Notes down the work since the last time, up to `to`.
    fn note_focus(&mut self, to: i64) {
        let Some(t) = &mut self.focus.timer else { return };
        if t.rest || t.paused.is_some() { return; }
        let s = Stretch { at: t.from, page: t.on, secs: (to.min(t.ends) - t.from).max(0) as f32 / 1000.0 };
        t.from = to;
        if s.secs < 1.0 { return; }
        self.focus.log.push(s);
        if self.bare { return; }
        if let Some(Err(e)) = self.store.as_ref().map(|x| x.log_focus(&s)) { self.problem = Some(format!("Couldn't note the time down: {e}")); }
    }

    pub fn pause_focus(&mut self, now: i64) {
        self.note_focus(now);
        let Some(t) = &mut self.focus.timer else { return };
        match t.paused.take() { Some(left) => (t.ends, t.from) = (now + left, now), None => t.paused = Some((t.ends - now).max(0)) }
    }

    pub fn stop_focus(&mut self, now: i64) { self.note_focus(now); self.focus.timer = None; }

    /// Goes on to the rest, or to the next stretch of work.
    pub fn next_focus(&mut self, now: i64) {
        self.note_focus(now);
        let (work, rest, page) = (self.focus_for(false), self.focus_for(true), self.page().id);
        let Some(t) = &mut self.focus.timer else { return };
        if !t.rest { t.done += 1; }
        t.rest = !t.rest;
        (t.paused, t.from, t.on, t.ends) = (None, now, page, now + if t.rest { rest } else { work });
    }

    /// Moves the clock on. Gives how long until it should be looked at again, and whether more than
    /// the clock itself changed.
    pub fn focus_on(&mut self, now: i64) -> (Option<Duration>, bool) {
        let Some(t) = &self.focus.timer else { return (None, false) };
        let page = self.page().id;
        let mut turned = false;
        if t.paused.is_none() {
            if t.on != page && !t.rest {
                self.note_focus(now);
                if let Some(t) = &mut self.focus.timer { t.on = page; }
            } else if !t.rest && now - t.from >= NOTED { self.note_focus(now); }
            if self.focus.timer.as_ref().is_some_and(|t| t.left(now) <= 0) {
                self.next_focus(now);
                let rest = self.focus.timer.as_ref().is_some_and(|t| t.rest);
                let n = self.prefs.focus[usize::from(rest)];
                self.tell_me(if rest { format!("Well done. Rest for {n} minutes") } else { format!("Back to it, for {n} minutes") });
                self.focus.open = true;
                turned = true;
            }
        }
        let Some(t) = &self.focus.timer else { return (None, turned) };
        let left = t.left(now);
        self.focus.clock.set(clock(left));
        // Just past the second, so the number is never a tick behind.
        let wait = t.paused.is_none().then(|| Duration::from_millis(((left - 1).rem_euclid(1000) + 5) as u64));
        (wait, turned)
    }
}

/// What the header shows: an icon, or the time left while it's on.
pub fn chip(s: &App, l: &Look) -> El {
    let Some(t) = &s.focus.timer else {
        return tool_button("focus", &CLOCK, "Focus timer", s.focus.open, l).on_press(|s: &mut App| s.focus.open = !s.focus.open);
    };
    let c = if t.paused.is_some() { l.muted } else if t.rest { l.ink(Ink::Green) } else { l.accent };
    let what = if t.paused.is_some() { "Focus timer, paused" } else if t.rest { "Focus timer, resting" } else { "Focus timer" };
    row().key("focus").role("button").label(what).help(what).h(28.0).px(9.0).gap(6.0).items_center().radius(l.r(7.0)).fill(c.alpha(0.14)).hover(c.alpha(0.22)).keyboard_focus_only()
        .on_press(|s: &mut App| s.focus.open = !s.focus.open)
        .child(glyph(&CLOCK, 15.0, c)).child(text(clock(t.left(now_ms()))).font(rune::TextStyle { weight: 600.0, ..SMALL }).color(c).size(40.0, 16.0).live_text(&s.focus.clock))
}

/// The timer's own panel, under the chip.
pub fn panel(s: &App, l: &Look) -> Option<El> {
    if !s.focus.open { return None; }
    let t = s.focus.timer.as_ref();
    let head = match t { None => "Focus timer", Some(t) if t.rest => "Resting", Some(t) if t.paused.is_some() => "Paused", Some(_) => "Focusing" };
    let left = t.map_or_else(|| s.focus_for(false), |t| t.left(now_ms()));
    let big = text(clock(left)).font(rune::TextStyle::new(40.0, 650.0).lh(48.0).tracking(-1.0)).color(l.text).size(216.0, 48.0).align(rune::Align::Center);
    let big = if t.is_some() { big.live_text(&s.focus.clock) } else { big };
    let mut acts = row().w_full().gap(8.0).justify_center();
    match t {
        None => acts = acts.child(Button::new("Start").variant(ButtonVariant::Contrast).on_press(|s: &mut App| s.start_focus(now_ms())).build(&l.k).key("focus-start")),
        Some(t) => {
            let name = if t.paused.is_some() { "Go on" } else { "Pause" };
            acts = acts.child(Button::new(name).on_press(|s: &mut App| s.pause_focus(now_ms())).build(&l.k).key("focus-pause"))
                .child(Button::new(if t.rest { "Skip rest" } else { "Rest now" }).on_press(|s: &mut App| s.next_focus(now_ms())).build(&l.k).key("focus-skip"))
                .child(Button::new("Stop").variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.stop_focus(now_ms())).build(&l.k).key("focus-stop"));
        }
    }
    let mut p = l.float(col().key("focus-panel").role("group").label("Focus timer").w(248.0).padding(16.0).gap(12.0).items_center().radius(l.r(12.0))).on_background_press(|_: &mut App| {})
        .child(text(head).font(SMALL).color(l.muted)).child(big).child(acts);
    if t.is_none() {
        let mut r = row().w_full().flex_wrap().gap(4.0);
        for (v, name) in LENGTHS {
            let on = s.prefs.focus == v;
            r = r.child(el().key(format!("focus-{}", v[0])).role("radio").label(format!("{} minutes, then {} to rest", v[0], v[1])).checked(on).w(106.0).h(30.0).center().radius(l.r(7.0)).keyboard_focus_only()
                .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07)).on_press(move |s: &mut App| s.prefer(|p| p.focus = v)).child(text(name).font(UI).color(l.text)));
        }
        p = p.child(r);
    }
    let day = crate::progress::midnight(crate::kanban::today());
    let (all, here) = s.focus.log.iter().filter(|x| x.at >= day).fold((0.0, 0.0), |(a, b), x| (a + x.secs, b + if x.page == s.page().id { x.secs } else { 0.0 }));
    Some(p.child(text(if all < 30.0 { "Time is counted for the page that's open.".to_owned() } else { format!("Today: {}, {} of it here", long(all), long(here)) }).font(SMALL).color(l.muted).wrap().align(rune::Align::Center)))
}

/// Stops counting before the app goes.
pub fn leave(s: &mut App) { s.note_focus(now_ms()); }

/// Wakes the window when the clock next changes. True when it has to be drawn again.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let (wait, turned) = s.focus_on(now_ms());
    if let Some(w) = wait { tx.wake_after(w); }
    turned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_goes_to_the_page_it_was_spent_on() {
        let (a, b) = (Page::new("A"), Page::new("B"));
        let (x, y) = (a.id, b.id);
        let mut s = App::new(vec![a, b], None);
        s.open_id(x);
        s.start_focus(0);
        assert_eq!(s.focus_on(10_000).0, Some(Duration::from_millis(1004)));
        s.focus_on(60_000);
        s.open_id(y);
        s.focus_on(90_000);
        s.pause_focus(150_000);
        // Paused for an hour, which counts for nothing.
        assert_eq!(s.focus_on(3_750_000), (None, false));
        s.pause_focus(3_750_000);
        let left = 25 * 60_000 - 150_000;
        // Looked at late, as after the lid was shut: only what was asked for counts.
        assert!(s.focus_on(3_750_000 + left + 8 * 3_600_000).1);
        assert!(s.focus.timer.as_ref().is_some_and(|t| t.rest && t.done == 1));
        assert_eq!(by_page(&s.focus.log, 0), [(y, 25.0 * 60.0 - 90.0), (x, 90.0)]);
        s.stop_focus(i64::MAX / 2);
        assert_eq!(by_page(&s.focus.log, 0).len(), 2, "a rest isn't work");
        let l = s.focus.log[0];
        assert_eq!(Stretch::read(&l.line()), Some(l));
        assert_eq!((clock(0), clock(1), clock(61_000), long(5400.0)), ("0:00".into(), "0:01".into(), "1:01".into(), "1 h 30 min".into()));
    }
}
