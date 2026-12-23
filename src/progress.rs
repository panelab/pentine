//! How reviewing is going: days in a row, how much sticks, what's coming, and the cards that keep
//! slipping. All of it from the list of answers in `reviews.log` and the cards themselves.

use std::collections::HashMap;

use jiff::ToSpan;
use jiff::civil::Date;
use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::app::{App, CardRef};
use crate::kanban::today;
use crate::model::Id;
use crate::store::Review;
use crate::theme::*;
use crate::ui::tool_button;

/// Weeks across the calendar, and days ahead in the forecast.
const WEEKS: i64 = 26;
const AHEAD: usize = 14;

fn day(ms: i64) -> Date { jiff::Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned_datetime(jiff::tz::TimeZone::system()).date() }
fn on(d: Date, n: i64) -> Date { d.checked_add(n.days()).unwrap_or(d) }

/// When a day starts here.
pub fn midnight(d: Date) -> i64 { d.to_zoned_datetime(jiff::tz::TimeZone::system()).map_or(0, |z| z.timestamp().as_millisecond()) }

pub struct Progress {
    pub days: HashMap<Date, usize>,
    /// Days in a row up to today, and the most there have been.
    pub streak: usize,
    pub best: usize,
    /// Of the cards left a day or more in the last month, how many I still knew.
    pub kept: Option<f32>,
    pub month: usize,
    /// Cards due today or overdue, then on each day after.
    pub coming: [usize; AHEAD],
    pub cards: usize,
    /// Cards with three weeks or more between reviews.
    pub known: usize,
    pub fresh: usize,
    /// Seconds with the focus timer on each of the last seven days, and on each page over them.
    pub focus: [f32; 7],
    pub spent: Vec<(Id, f32)>,
    /// The ones forgotten most.
    pub hard: Vec<(CardRef, u32)>,
}

impl Progress {
    fn of(log: &[Review], cards: &[(CardRef, crate::srs::Sched)], now: Date) -> Progress {
        let mut days: HashMap<Date, usize> = HashMap::new();
        let (mut seen, mut knew, mut month) = (0, 0, 0);
        let since = on(now, -30);
        for r in log {
            let d = day(r.at);
            *days.entry(d).or_default() += 1;
            if d <= since { continue; }
            month += 1;
            if r.days >= 1.0 { seen += 1; knew += usize::from(r.grade > 1); }
        }
        // A day that isn't over yet doesn't break it.
        let last = if days.contains_key(&now) { now } else { on(now, -1) };
        let streak = (0i64..).take_while(|n| days.contains_key(&on(last, -n))).count();
        let mut all: Vec<Date> = days.keys().copied().collect();
        all.sort_unstable();
        let (mut best, mut run, mut before) = (0, 0, None);
        for d in all { run = if before.is_some_and(|b| on(b, 1) == d) { run + 1 } else { 1 }; best = best.max(run); before = Some(d); }
        let mut coming = [0; AHEAD];
        for (_, k) in cards {
            let n = if k.due == 0 { 0 } else { now.until(day(k.due)).map_or(0, |s| s.get_days()).max(0) as usize };
            if let Some(c) = coming.get_mut(n) { *c += 1; }
        }
        let mut hard: Vec<_> = cards.iter().filter(|c| c.1.lapses > 1).map(|c| (c.0.clone(), c.1.lapses)).collect();
        hard.sort_by_key(|h| std::cmp::Reverse(h.1));
        hard.truncate(8);
        Progress {
            focus: [0.0; 7], spent: Vec::new(),
            days, streak, best, kept: (seen > 0).then(|| knew as f32 / seen as f32), month, coming, hard, cards: cards.len(),
            known: cards.iter().filter(|c| c.1.interval >= 21.0).count(), fresh: cards.iter().filter(|c| c.1.due == 0).count(),
        }
    }
}

impl App {
    pub fn show_progress(&mut self) {
        self.start_study(None, false);
        let now = today();
        let mut p = Progress::of(&self.reviews, &self.scheds(None), now);
        for (i, f) in p.focus.iter_mut().enumerate() {
            let d = on(now, i as i64 - 6);
            let (from, to) = (midnight(d), midnight(on(d, 1)));
            *f = self.focus.log.iter().filter(|s| s.at >= from && s.at < to).map(|s| s.secs).sum();
        }
        p.spent = crate::focus::by_page(&self.focus.log, midnight(on(now, -6)));
        if let Some(s) = &mut self.study { s.progress = Some(p); }
    }
}

pub fn view(s: &App, p: &Progress, l: &Look, insets: rune::ChromeInsets) -> El {
    let card = |title: &str, body: El| col().w_full().padding(18.0).gap(12.0).radius(l.r(12.0)).fill(l.sheet).border(1.0, l.edge).child(text(title.to_owned()).font(HEADING).color(l.text)).child(body);
    let stat = |n: String, what: &str| col().grow(1.0).min_w(110.0).padding(16.0).gap(2.0).radius(l.r(12.0)).fill(l.sheet).border(1.0, l.edge)
        .child(text(n).font(rune::TextStyle::new(26.0, 650.0).lh(32.0).tracking(-0.4)).color(l.text)).child(text(what.to_owned()).font(SMALL).color(l.muted).wrap());
    let days = |n: usize| if n == 1 { "1 day".to_owned() } else { format!("{n} days") };
    let top = row().w_full().gap(12.0)
        .child(stat(days(p.streak), &format!("in a row. The most was {}", p.best)))
        .child(stat(p.days.get(&today()).copied().unwrap_or(0).to_string(), "reviewed today"))
        .child(stat(p.kept.map_or("Not yet".into(), |k| format!("{:.0}%", k * 100.0)), "remembered, of cards left a day or more, this month"))
        .child(stat(format!("{} of {}", p.known, p.cards), &format!("cards known well. {} not seen yet", p.fresh)));

    // A square a day, a column a week, Monday first.
    let now = today();
    let monday = on(now, -i64::from(now.weekday().to_monday_zero_offset()));
    let most = p.days.values().copied().max().unwrap_or(1).max(1) as f32;
    let mut grid = row().key("heat").role("img").label(format!("{} cards reviewed in the last 30 days", p.month)).gap(4.0).w_full().justify_center();
    for w in (0..WEEKS).rev() {
        let mut week = col().gap(4.0);
        for d in 0..7 {
            let at = on(monday, d - w * 7);
            let n = p.days.get(&at).copied().unwrap_or(0);
            let sq = el().size(19.0, 19.0).radius(l.r(4.0));
            week = week.child(if at > now { sq } else { sq.fill(if n == 0 { l.text.alpha(0.06) } else { l.accent.alpha(0.28 + 0.72 * (n as f32 / most).sqrt()) }).help(format!("{}: {n}", at.strftime("%a %-d %b"))) });
        }
        grid = grid.child(week);
    }

    let tall = p.coming.iter().copied().max().unwrap_or(1).max(1) as f32;
    let mut bars = row().key("ahead").role("img").label("Cards due on each of the next 14 days").w_full().h(118.0).gap(6.0).items_end();
    for (i, n) in p.coming.iter().enumerate() {
        let name = if i == 0 { "Today".to_owned() } else { on(now, i as i64).strftime("%a").to_string() };
        bars = bars.child(col().grow(1.0).h_full().justify_end().items_center().gap(4.0)
            .child(text(if *n > 0 { n.to_string() } else { String::new() }).font(SMALL).color(l.muted))
            .child(el().w_full().h((*n as f32 / tall * 72.0).max(2.0)).radius(l.r(3.0)).fill(if *n == 0 { l.text.alpha(0.08) } else if i == 0 { l.accent } else { l.accent.alpha(0.5) }))
            .child(text(name).font(SMALL).color(l.faint)));
    }

    let total: f32 = p.focus.iter().sum();
    let mut time = col().w_full().gap(6.0);
    if total < 1.0 { time = time.child(text("Start the focus timer from a page's header, and how long each page got shows here.").font(UI).color(l.muted).wrap()); } else {
        let tall = p.focus.iter().copied().fold(60.0, f32::max);
        let mut week = row().key("focus-week").role("img").label("Time focused on each of the last 7 days").w_full().h(96.0).gap(6.0).items_end();
        for (i, f) in p.focus.iter().enumerate() {
            week = week.child(col().grow(1.0).h_full().justify_end().items_center().gap(4.0)
                .child(text(if *f >= 30.0 { crate::focus::long(*f) } else { String::new() }).font(SMALL).color(l.muted))
                .child(el().w_full().h((f / tall * 50.0).max(2.0)).radius(l.r(3.0)).fill(if *f < 1.0 { l.text.alpha(0.08) } else if i == 6 { l.accent } else { l.accent.alpha(0.5) }))
                .child(text(if i == 6 { "Today".to_owned() } else { on(now, i as i64 - 6).strftime("%a").to_string() }).font(SMALL).color(l.faint)));
        }
        time = time.child(week.mb(8.0));
        let most = p.spent.first().map_or(1.0, |s| s.1);
        for (id, secs) in p.spent.iter().take(8) {
            let (id, page) = (*id, s.pages.iter().find(|p| p.id == *id));
            let name = page.map_or("A deleted page".into(), crate::side::called);
            let r = row().key(format!("spent-{id}")).w_full().h(28.0).px(8.0).gap(12.0).items_center().radius(l.r(6.0))
                .child(text(name.clone()).font(UI).color(l.text).w(200.0).truncate())
                .child(row().grow(1.0).child(el().h(6.0).w(330.0 * secs / most).radius(3.0).fill(l.accent.alpha(0.55))))
                .child(text(crate::focus::long(*secs)).font(SMALL).color(l.muted));
            time = time.child(if page.is_some() { r.role("link").label(name).hover(l.text.alpha(0.06)).keyboard_focus_only().on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); s.study = None; s.open_id(id); }) } else { r });
        }
    }

    let mut hard = col().w_full().gap(2.0);
    if p.hard.is_empty() { hard = hard.child(text("Nothing keeps slipping. Cards forgotten twice or more are listed here.").font(UI).color(l.muted).wrap()); }
    for (i, (c, n)) in p.hard.iter().enumerate() {
        let Some((front, ..)) = s.card(c) else { continue };
        let page = c.page;
        let front: String = front.replace("**", "").lines().next().unwrap_or("").chars().take(110).collect();
        hard = hard.child(row().key(format!("hard-{i}")).role("link").label(front.clone()).w_full().h(34.0).px(8.0).gap(12.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.06)).keyboard_focus_only()
            .on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); s.study = None; s.open_id(page); })
            .child(text(front).font(UI).color(l.text).grow(1.0).min_w(0.0).truncate()).child(text(format!("forgotten {n} times")).font(SMALL).color(l.muted)));
    }
    let due = s.study.as_ref().map_or(0, |s| s.queue.len());
    let go = Button::new(if due == 0 { "Nothing is due".to_owned() } else { format!("Review {due} now") }).variant(ButtonVariant::Contrast).disabled(due == 0)
        .on_press(|s: &mut App| if let Some(st) = &mut s.study { st.progress = None; }).build(&l.k).key("progress-review");
    let lead = if insets.leading > 0.0 { insets.leading + 12.0 } else { 8.0 };
    let bar = row().w_full().h(BAR).fill(l.bar).pl(lead).pr(8.0 + insets.trailing).gap(8.0).items_center().window_drag()
        .child(tool_button("toggle-sidebar", &SIDEBAR, "Sidebar", false, l).on_press(|s: &mut App| s.prefer(|p| p.sidebar = !p.sidebar)))
        .child(text("Progress").font(UI).color(l.text).grow(1.0)).child(go)
        .child(tool_button("study-close", &CLOSE, "Close  Esc", false, l).on_press(|s: &mut App| s.study = None));
    col().w_full().h_full().fill(l.board).child(bar)
        .child(col().key("progress").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).items_center().px(24.0)
            .child(col().w_full().max_w(760.0).py(28.0).gap(14.0).child(top).child(card("The last six months", grid)).child(card("Coming up", bars)).child(card(&if total < 1.0 { "Time on each page".to_owned() } else { format!("Time on each page: {} this week", crate::focus::long(total)) }, time)).child(card("Cards that keep slipping", hard))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_in_a_row_and_what_sticks_are_counted() {
        let now = today();
        let at = |n: i64| on(now, -n).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().as_millisecond() + 12 * 3_600_000;
        let r = |n, grade, days| Review { at: at(n), page: 1, grade, days, card: 0, since: 0.0 };
        let log = [r(9, 3, 0.0), r(8, 3, 0.0), r(7, 3, 0.0), r(6, 3, 0.0), r(2, 1, 3.0), r(1, 3, 3.0), r(1, 4, 5.0), r(1, 3, 0.0)];
        let p = Progress::of(&log, &[], now);
        assert_eq!((p.streak, p.best, p.month), (2, 4, 8), "today isn't over, so it doesn't break it");
        assert!((p.kept.unwrap() - 2.0 / 3.0).abs() < 1e-6, "new cards don't count");
        assert_eq!(Progress::of(&[], &[], now).kept, None);
    }
}
