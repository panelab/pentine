//! Recordings of a lecture or of me, kept with the page. What was drawn and typed while one ran is
//! tied to when, so playing it shows what I was writing, and what I wrote leads back to what was said.

use std::path::PathBuf;
use std::time::Duration;

use rune::{Drag, El, LineCap, Live, LiveText, Phase, Player, PlayerState, RecordFormat, Recorder, RecorderState, Shape as Path, TextStyle, Tx, col, el, row, text};

use crate::app::App;
use crate::geom::Rect;
use crate::media::Place;
use crate::model::*;
use crate::theme::*;
use crate::web::News;

pub const TALL: f32 = 58.0;
/// The quietest a room with a working microphone gets, as a peak in decibels.
const SILENT: f32 = -55.0;

/// A recording that's running.
pub struct Take {
    rec: Recorder,
    page: Id,
    /// When by the clock on the wall it ran on from how far in. Pauses aren't in the recording.
    marks: Vec<(i64, f64)>,
    /// The page's lines and when each was last typed in, if that was while this ran.
    lines: Vec<(String, Option<i64>)>,
    rev: u64,
    loudest: f32,
    clock: LiveText,
    level: Live<f32>,
    pub paused: bool,
}

/// One that's open to listen to.
pub struct Heard { pub id: Id, page: Id, player: Player, clock: LiveText, knob: Live<[f32; 2]>, fill: Live<[f32; 2]>, hold: bool, pub now: Option<Now>, room: f32 }

/// What was being written at a moment.
#[derive(Clone, PartialEq, Debug)]
pub enum Now { Shape(Id), Line(String) }

fn track_w(w: f32) -> f32 { (w - 62.0).max(40.0) }

fn face(t: f64) -> String { let t = t.max(0.0) as u64; if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) } }

/// How far in a moment was.
fn into(marks: &[(i64, f64)], at: i64) -> Option<f64> {
    let k = marks.iter().rposition(|m| m.0 <= at)?;
    let t = marks[k].1 + (at - marks[k].0) as f64 / 1000.0;
    // Written while it was paused: as if at the moment it went on.
    Some(marks.get(k + 1).map_or(t, |n| t.min(n.1)))
}

/// Carries times over from the lines as they were to the lines as they are. New and changed ones
/// are from now.
fn follow(was: &[(String, Option<i64>)], note: &str, now: i64) -> Vec<(String, Option<i64>)> {
    let new: Vec<&str> = note.lines().filter(|l| !l.trim().is_empty()).collect();
    let head = was.iter().zip(&new).take_while(|(a, b)| a.0 == **b).count();
    let tail = was[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a.0 == **b).count();
    new.iter().enumerate().map(|(i, l)| {
        let at = if i < head { was[i].1 } else if i >= new.len() - tail { was[was.len() - (new.len() - i)].1 } else {
            // A line that's still being typed keeps the time it was begun.
            was.get(i).filter(|w| i < was.len() - tail && (l.starts_with(&w.0) || w.0.starts_with(l))).and_then(|w| w.1).or(Some(now))
        };
        ((*l).to_owned(), at)
    }).collect()
}

/// What was being written at `t`, if that was in the last few minutes of it.
fn at(ink: &[(Id, f32)], lines: &[(String, f32)], t: f32) -> Option<Now> {
    let a = ink.iter().filter(|i| i.1 <= t).max_by(|a, b| a.1.total_cmp(&b.1));
    let b = lines.iter().filter(|i| i.1 <= t).max_by(|a, b| a.1.total_cmp(&b.1));
    let (when, now) = match (a, b) { (Some(a), Some(b)) if a.1 >= b.1 => (a.1, Now::Shape(a.0)), (_, Some(b)) => (b.1, Now::Line(b.0.clone())), (Some(a), None) => (a.1, Now::Shape(a.0)), _ => return None };
    (t - when < 240.0).then_some(now)
}

impl App {
    pub fn record(&mut self) {
        if self.take.is_some() { return self.stop_take(); }
        let Some(store) = &self.store else { return self.tell_me("Nothing is being saved in this run, so a recording has nowhere to go") };
        self.heard = None;
        let to = |ext: &str| store.media_path(&format!("{}.{ext}", new_id()));
        // Small files where they can be made. Speech needs no more than one channel.
        let rec = if cfg!(target_os = "linux") { Recorder::to_file(to("webm")).format(RecordFormat::OpusWebM) } else { Recorder::to_file(to("m4a")).format(RecordFormat::Aac) };
        self.run_take(rec);
    }

    pub(crate) fn run_take(&mut self, rec: Recorder) {
        if let Some(w) = self.links.wire.waker() { rec.set_waker(w); }
        rec.start();
        let (page, note) = (self.page().id, self.page().note.clone());
        self.take = Some(Take { level: rec.live_level(), rec, page, marks: Vec::new(), lines: follow(&[], &note, 0).into_iter().map(|l| (l.0, None)).collect(), rev: self.page().rev, loudest: -99.0, clock: LiveText::new("0:00"), paused: false });
    }

    pub fn pause_take(&mut self) {
        let Some(t) = &mut self.take else { return };
        t.paused = !t.paused;
        if t.paused { t.rec.pause(); } else { t.rec.resume(); t.marks.push((now_ms(), t.rec.elapsed())); }
    }

    pub fn stop_take(&mut self) {
        self.sync_words();
        let Some(mut t) = self.take.take() else { return };
        t.catch_up(self.pages.iter().find(|p| p.id == t.page), now_ms());
        let rec = t.rec.clone();
        self.taken = Some(t);
        let end = move || rec.stop().map(|r| (r.path, r.duration)).map_err(|e| e.to_string());
        // Finishing the file can take a moment. Without a window its clock is this thread's.
        if self.links.wire.waker().is_none() { let r = end(); self.taken_came(r); } else { self.links.wire.aside(move |say| say(News::Taken(end()))); }
    }

    /// Quitting while it records keeps it: the file is finished first, for as long as that's bearable.
    pub fn finish_take(&mut self) {
        if self.take.is_some() { self.stop_take(); }
        for _ in 0..100 {
            if self.taken.is_none() { return; }
            while let Ok(n) = self.links.wire.news.try_recv() { if let News::Taken(r) = n { self.taken_came(r); } }
            if self.taken.is_some() { std::thread::sleep(Duration::from_millis(50)); }
        }
    }

    /// Sets a finished recording on its page, at the top of the text.
    pub fn taken_came(&mut self, r: Result<(PathBuf, f64), String>) {
        let Some(t) = self.taken.take() else { return };
        let (path, secs) = match r { Ok(r) => r, Err(e) => { self.problem = Some(format!("Couldn't record: {e}")); return } };
        let Some(file) = path.file_name().map(|f| f.to_string_lossy().into_owned()) else { return };
        if secs < 0.3 { let _ = std::fs::remove_file(path); return; }
        let Some(p) = self.pages.iter().find(|p| p.id == t.page) else { return };
        // A shape's id says when it was made, to the microsecond.
        let ink = p.shapes.iter().filter_map(|s| Some((s.id, into(&t.marks, (s.id / 1000) as i64).filter(|x| *x <= secs + 0.5)? as f32))).collect();
        let lines = t.lines.into_iter().filter(|l| crate::write::embed(&l.0).is_none()).filter_map(|(l, at)| Some((l, into(&t.marks, at?)? as f32))).collect();
        let name = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%-d %b, %H:%M").to_string();
        let w = p.column().text_w();
        let s = Shape::new(Kind::Sound { file, name, secs: secs as f32, ink, lines }, 0.0, 0.0, w, TALL, Style::default());
        let id = s.id;
        if t.page == self.page().id { let sel = self.sel.clone(); self.set_down(vec![s], Place::Text(0)); self.sel = sel; } else { self.page_by(t.page, |p| { p.note = format!("[[{id}]]\n\n{}", p.note); p.shapes.push(std::rc::Rc::new(s)); }); }
        self.tell_me(if t.loudest < SILENT { "Recorded, but it's silent. Is the microphone on?".to_owned() } else { format!("Recorded {}", face(secs)) });
    }

    // Listening.

    /// Plays one, or pauses it.
    pub fn listen(&mut self, id: Id, tx: &mut Tx) {
        if let Some(h) = self.heard.as_ref().filter(|h| h.id == id) {
            if h.player.state() == PlayerState::Ended { h.player.seek(0.0); h.player.play(); } else if h.player.is_playing() { h.player.pause(); } else { h.player.play(); }
            return;
        }
        self.close_reel(tx);
        self.open_sound(id, 0.0);
    }

    fn open_sound(&mut self, id: Id, from: f64) {
        let Some(Kind::Sound { file, .. }) = self.get(id).map(|s| s.kind.clone()) else { return };
        let Some(path) = self.store.as_ref().map(|s| s.media_path(&file)) else { return };
        if !path.exists() { return self.tell_me("That recording isn't in Pentine's data any more"); }
        if let Some(h) = self.heard.as_ref().filter(|h| h.id == id) { h.player.seek(from); h.player.play(); return; }
        let p = Player::audio(path);
        if let Some(w) = self.links.wire.waker() { p.set_waker(w); }
        p.set_volume(self.prefs.loud.clamp(0.0, 1.0));
        if self.prefs.pace != 1.0 { p.set_rate(self.prefs.pace); }
        if from > 0.0 { p.seek(from); }
        p.play();
        self.heard = Some(Heard { id, page: self.page().id, player: p, clock: LiveText::new(face(from)), knob: Live::new([0.0; 2]), fill: Live::new([-9999.0, 0.0]), hold: false, now: None, room: 1.0 });
    }

    /// The recording that was running when something was written, and how far in that was.
    pub fn said_at(&self, of: &Now) -> Option<(Id, f32)> {
        self.page().shapes.iter().rev().find_map(|s| {
            let Kind::Sound { ink, lines, .. } = &s.kind else { return None };
            let t = match of {
                Now::Shape(id) => ink.iter().find(|i| i.0 == *id)?.1,
                // A line may have been put better since: then it's the one that starts the same.
                Now::Line(l) => { let head: String = l.chars().take(14).collect(); lines.iter().find(|x| x.0 == *l).or_else(|| lines.iter().find(|x| head.chars().count() >= 6 && x.0.starts_with(&head)))?.1 }
            };
            Some((s.id, t))
        })
    }

    /// What's picked, or the line under a point, when something was being said as it was written.
    pub fn written_at(&self, w: Option<P>) -> Option<(Id, f32)> {
        if let [id] = self.sel[..] { return self.said_at(&Now::Shape(id)); }
        let i = match w { Some(w) => self.sheet_rect().contains(w).then(|| self.block_at(w[1])).flatten()?, None => self.blocks.iter().position(|b| Some(b.id) == self.writing.as_ref().map(|w| w.id))? };
        self.blocks[i].text.lines().find_map(|l| self.said_at(&Now::Line(l.to_owned())))
    }

    /// Plays from a couple of seconds before something was written: hearing comes before writing.
    pub fn hear(&mut self, (id, t): (Id, f32), tx: &mut Tx) { self.close_reel(tx); self.open_sound(id, f64::from((t - 3.0).max(0.0))); }

    /// Where what's being heard was written, to point at.
    pub fn hearing(&self) -> Option<Rect> {
        match self.heard.as_ref()?.now.as_ref()? {
            Now::Shape(id) => Some(self.bounds(self.get(*id)?)),
            Now::Line(l) => {
                let i = self.blocks.iter().position(|b| b.text.lines().any(|x| x == l))?;
                let (t, c) = (self.tops()?, self.page().column());
                Some(Rect::new(c.text_x(), t[i], c.text_w(), t[i + 1] - t[i]))
            }
        }
    }

    fn sync_words(&mut self) { if self.writing.is_some() { self.sync_text(); } }
}

impl Take {
    fn catch_up(&mut self, p: Option<&Page>, now: i64) {
        if self.marks.is_empty() && matches!(self.rec.state(), RecorderState::Recording) { self.marks.push((now - (self.rec.elapsed() * 1000.0) as i64, 0.0)); }
        if let Some(p) = p && p.rev != self.rev { self.rev = p.rev; self.lines = follow(&self.lines, &p.note, now); }
        self.loudest = self.loudest.max(self.rec.raw_level().peak_db());
        self.clock.set(face(self.rec.elapsed()));
    }
}

/// Keeps both going. True when there's something to draw again.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(t) = &mut s.take {
        let page = t.page;
        match t.rec.state() {
            RecorderState::Failed(e) => { s.take = None; s.problem = Some(format!("Couldn't record: {e}")); return true; }
            // It was unplugged, say. What there is of it is kept.
            RecorderState::Interrupted(e) => { s.stop_take(); s.problem = Some(format!("The recording stopped: {e}")); return true; }
            _ => {}
        }
        t.catch_up(s.pages.iter().find(|p| p.id == page), now_ms());
        tx.wake_after(Duration::from_millis(250));
    }
    let Some(h) = &s.heard else { return changed };
    let (id, page) = (h.id, h.page);
    let kept = s.get(id).cloned();
    if page != s.page().id || kept.is_none() { s.heard = None; return true; }
    let Some(h) = &mut s.heard else { return changed };
    if let PlayerState::Failed(e) = h.player.state() { s.heard = None; s.problem = Some(format!("Couldn't play it: {e}")); return true; }
    let Some(Kind::Sound { secs, ink, lines, .. }) = kept.as_deref().map(|k| &k.kind) else { return changed };
    let all = h.player.duration().filter(|d| *d > 0.0).unwrap_or(f64::from(*secs));
    h.room = track_w(kept.as_ref().map_or(0.0, |k| k.w));
    if !h.hold { h.show(h.player.time(), all); }
    let now = at(ink, lines, h.player.time() as f32 + 0.2);
    if now != h.now { h.now = now; changed = true; }
    if h.player.is_playing() { tx.wake_after(Duration::from_millis(100)); }
    // One brought in as a file says how long it is once it's open.
    if *secs == 0.0 && all > 0.0 { s.lengthen(id, all as f32); changed = true; }
    changed
}

impl Heard {
    fn show(&self, t: f64, all: f64) {
        let k = if all > 0.0 { (t / all).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.clock.set(face(t));
        self.knob.set([self.room * k, 0.0]);
        self.fill.set([self.room * (k - 1.0), 0.0]);
    }
}

// Drawing.

/// The chip in the header while one's being made.
pub fn chip(s: &App, l: &Look) -> Option<El> {
    let t = s.take.as_ref()?;
    let c = l.ink(Ink::Red);
    let small = |key: &str, i: &'static rune::Icon, name: &str| el().key(key.to_owned()).role("button").label(name.to_owned()).help(name.to_owned()).size(24.0, 24.0).center().radius(l.r(6.0)).hover(c.alpha(0.2)).keyboard_focus_only().child(glyph(i, 14.0, c));
    // The dot grows with how loud it is, so it's plain that it's hearing something.
    let dot = el().size(16.0, 16.0).center().child(el().absolute(0.0, 0.0).size(16.0, 16.0).radius(8.0).fill(c.alpha(0.35)).live_scale(&t.level)).child(el().size(7.0, 7.0).radius(3.5).fill(c));
    Some(row().key("take").role("group").label("Recording").h(28.0).pl(8.0).pr(3.0).gap(5.0).items_center().radius(l.r(7.0)).fill(c.alpha(0.13)).child(dot)
        .child(text(face(t.rec.elapsed())).font(TextStyle { weight: 600.0, ..SMALL }).color(c).size(46.0, 16.0).live_text(&t.clock))
        .child(small("take-pause", if t.paused { &PLAY_ON } else { &PAUSE }, if t.paused { "Go on recording" } else { "Pause the recording" }).on_press(|s: &mut App| s.pause_take()))
        .child(small("take-stop", &TICK, "Stop and keep it").on_press(|s: &mut App| s.stop_take())))
}

pub fn draw(s: &App, l: &Look, shape: &Shape) -> El {
    let Kind::Sound { name, secs, ink, lines, .. } = &shape.kind else { return el() };
    let id = shape.id;
    let on = s.heard.as_ref().filter(|h| h.id == id);
    let playing = on.is_some_and(|h| h.player.is_playing());
    let all = on.and_then(|h| h.player.duration()).filter(|d| *d > 0.0).unwrap_or(f64::from(*secs));
    let room = track_w(shape.w);
    let c = l.ink(Ink::Red);
    let mut track = Path::new().line([0.0, 12.0], [room, 12.0], 3.0, LineCap::Round, l.text.alpha(0.16));
    // A tick for each thing written, so the busy parts show.
    if all > 0.0 { for t in ink.iter().map(|i| i.1).chain(lines.iter().map(|i| i.1)) { let x = (f64::from(t) / all) as f32 * room; if x <= room { track = track.line([x, 6.0], [x, 18.0], 1.5, LineCap::Round, l.text.alpha(0.3)); } } }
    let mut bar = el().key(format!("sound-track-{id}")).role("slider").label("Where it is").size(room, 24.0).child(el().absolute(0.0, 0.0).size(room, 24.0).shape(track))
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            if s.heard.as_ref().is_none_or(|h| h.id != id) { s.listen(id, tx); }
            let Some(h) = &mut s.heard else { return };
            let t = f64::from((d.x / room).clamp(0.0, 1.0)) * all;
            h.hold = d.phase != Phase::Up;
            h.show(t, all);
            if h.hold { if d.phase == Phase::Move { tx.live_only(); } } else { h.player.seek(t); }
            tx.instant();
        });
    if let Some(h) = on {
        bar = bar.child(el().absolute(0.0, 10.5).size(room, 3.0).radius(1.5).clip_rounded(1.5).child(el().absolute(0.0, 0.0).size(room, 3.0).fill(c).live_offset(&h.fill)))
            .child(el().absolute(-6.0, 6.0).size(12.0, 12.0).radius(6.0).fill(c).live_offset(&h.knob));
    }
    let time = text(if on.is_some() { String::new() } else { face(0.0) }).font(SMALL).color(l.muted).size(if all >= 3600.0 { 48.0 } else { 34.0 }, 16.0);
    let time = match on { Some(h) => time.live_text(&h.clock), None => time };
    row().key(format!("sound-{id}")).size(shape.w, shape.h).gap(12.0).items_center()
        .child(el().key(format!("listen-{id}")).role("button").label(if playing { "Pause" } else { "Listen" }).size(40.0, 40.0).center().radius(20.0).fill(c.alpha(0.13)).hover(c.alpha(0.24)).press_scale(0.95).keyboard_focus_only()
            .on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); s.listen(id, tx); }).child(glyph(if playing { &PAUSE } else { &PLAY_ON }, 18.0, c)))
        .child(col().w(room).gap(1.0)
            .child(row().w_full().gap(6.0).items_center().child(text(if name.trim().is_empty() { "Recording".to_owned() } else { name.clone() }).font(UI).color(l.text).grow(1.0).min_w(0.0).truncate())
                .child(time).child(text(if all > 0.0 { format!("/ {}", face(all)) } else { String::new() }).font(SMALL).color(l.muted)))
            .child(bar))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_the_time_it_was_begun() {
        let texts = |v: &[(String, Option<i64>)]| v.iter().map(|l| (l.0.clone(), l.1)).collect::<Vec<_>>();
        let was = vec![("Old".to_owned(), None), ("End".to_owned(), None)];
        let a = follow(&was, "Old\n\nThe c\n\nEnd", 10);
        let b = follow(&a, "Old\n\nThe cell\n\nEnd", 20);
        let c = follow(&b, "Old\n\nThe cell\n\nIts wall\n\nEnd", 30);
        assert_eq!(texts(&c), [("Old".into(), None), ("The cell".into(), Some(10)), ("Its wall".into(), Some(30)), ("End".into(), None)]);
        assert_eq!(follow(&c, "The cell\n\nIts wall\n\nEnd", 40)[0].1, Some(10), "taking a line out moves no times");
        assert_eq!(follow(&[], "", 1), []);
    }

    #[test]
    fn a_pause_isnt_part_of_it() {
        let m = [(1000, 0.0), (20_000, 5.0)];
        assert_eq!([500, 1000, 4000, 9000, 21_000].map(|t| into(&m, t)), [None, Some(0.0), Some(3.0), Some(5.0), Some(6.0)]);
        let (ink, lines) = ([(7, 2.0), (8, 9.0)], [("a".to_owned(), 4.0)]);
        assert_eq!([1.0, 3.0, 5.0, 9.5, 999.0].map(|t| at(&ink, &lines, t)), [None, Some(Now::Shape(7)), Some(Now::Line("a".into())), Some(Now::Shape(8)), None]);
    }
}
