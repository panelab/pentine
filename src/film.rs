//! Playing videos where they are. A film from the web starts on whatever address plays at once, and
//! a good copy is got in behind it. The copy takes over when it's here, and it's the copy that can
//! be jumped about in: YouTube turns away anyone who asks for the middle of the other one.

use std::path::Path;
use std::time::{Duration, Instant};

use rune::{Color, Drag, El, Icon, Key, KeyEvent, Phase, Player, PlayerState, SurfaceFit, Tx, col, el, row, text};

use crate::app::App;
use crate::model::*;
use crate::theme::*;
use crate::web;

/// Heights a film can be got in, and how fast one can play.
pub const LINES: [u16; 4] = [1080, 720, 480, 360];
const PACES: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// How long the controls stay after the pointer stops.
const LINGER: Duration = Duration::from_millis(2600);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Menu { Pace, Lines }

/// What's playing. One thing at a time.
pub struct Reel {
    pub id: Id,
    page: Id,
    /// Its link, for a film from the web.
    url: Option<String>,
    film: Option<Player>,
    /// The copy that's playing, when it's one of those.
    file: Option<String>,
    /// A better copy that takes over when the one playing gets to where it starts.
    next: Option<(Player, String, f64)>,
    /// Where it's being dragged to, and where it goes on from once there's a copy.
    hold: Option<f64>,
    want: Option<f64>,
    muted: bool,
    from: f64,
    /// Its addresses were asked for again after they stopped working.
    again: bool,
    /// It fills the window, which was full screen already or not.
    pub wide: Option<bool>,
    menu: Option<Menu>,
    /// Where on the track the pointer is, from 0 to 1.
    over: Option<f32>,
    stirred: Instant,
}

impl App {
    /// Where an address to play from turned up, or didn't.
    pub fn stream_came(&mut self, u: String, r: Result<String, String>, tx: &mut Tx) {
        self.links.asking.remove(&format!("play {u}"));
        let wanted = self.reel.as_ref().is_some_and(|r| r.film.is_none() && r.want.is_none() && r.url.as_deref() == Some(&u));
        match r {
            Ok(v) => { self.links.streams.insert(u, (Instant::now(), v.clone())); if wanted { self.start_reel(&v, None); } }
            // The copy may still be on its way.
            Err(e) => if wanted && !self.links.coming.contains_key(&self.copy_of(&u)) { self.give_up(&u, &e, tx); }
        }
    }

    fn give_up(&mut self, url: &str, why: &str, tx: &mut Tx) {
        self.close_reel(tx);
        self.tell_me(format!("{why}. Opened in the browser instead"));
        let _ = tx.open_url(url);
    }

    pub fn close_reel(&mut self, tx: &mut Tx) {
        if self.reel.take().and_then(|r| r.wide) == Some(false) { tx.set_full_screen(false); }
    }

    fn copy_of(&self, url: &str) -> String { web::copy_name(url, self.prefs.film) }

    pub fn copy_came(&mut self, url: &str, file: &str, r: Result<(), String>, tx: &mut Tx) {
        self.links.coming.remove(file);
        if let Err(e) = &r { self.links.lost.insert(file.to_owned()); if e.contains("isn't installed") { self.tell_me(e.clone()); } }
        let here = self.copy_of(url) == file;
        let stream = self.links.streams.get(url).map(|s| s.1.clone());
        let Some(reel) = self.reel.as_mut().filter(|r| here && r.url.as_deref() == Some(url)) else { return };
        let waits = reel.film.is_none() || reel.want.is_some();
        match r {
            Ok(()) if waits => { reel.from = reel.want.take().unwrap_or(reel.from); self.play_copy(file); }
            Ok(()) => self.hand_over(file),
            // Jumping about in the other one hardly ever works, but there's nothing else.
            Err(_) if reel.want.is_some() && reel.film.is_some() => {
                let t = reel.want.take().unwrap_or(0.0);
                if let Some(f) = &reel.film { f.seek(t); f.play(); }
            }
            Err(e) => if reel.film.is_none() && !self.links.asking.contains(&format!("play {url}")) {
                match stream { Some(v) => { reel.want = None; self.start_reel(&v, None); } None => { let u = url.to_owned(); self.give_up(&u, &e, tx); } }
            }
        }
    }

    /// Gets a copy in, unless it's here, on its way, or couldn't be had.
    fn fetch(&mut self, url: &str) {
        let file = self.copy_of(url);
        if web::direct(url) || self.bare || self.links.coming.contains_key(&file) || self.links.lost.contains(&file) { return; }
        let Some(store) = self.store.clone() else { return };
        self.links.coming.insert(file.clone(), 0.0);
        let (url, lines) = (url.to_owned(), self.prefs.film);
        self.links.wire.aside(move |say| {
            let r = web::copy(&store, &url, lines, &|k| say(web::News::Coming(file.clone(), k)));
            say(web::News::Copy(url, file, r));
        });
    }

    fn has_copy(&self, file: &str) -> bool { self.store.as_ref().is_some_and(|s| s.film_path(file).is_file()) }

    fn play_copy(&mut self, file: &str) {
        let Some(store) = &self.store else { return };
        store.watched(file);
        let at = store.film_path(file).to_string_lossy().into_owned();
        self.start_reel(&at, Some(file.to_owned()));
    }

    /// Opens a site, or plays or pauses a video.
    pub fn roll(&mut self, id: Id, tx: &mut Tx) {
        if let Some(r) = self.reel.as_mut().filter(|r| r.id == id) {
            r.stirred = Instant::now();
            let Some(f) = &r.film else { return self.close_reel(tx) };
            if f.state() == PlayerState::Ended { f.seek(0.0); f.play(); return; }
            if r.want.is_some() { return; }
            if f.is_playing() { f.pause(); } else { f.play(); }
            return;
        }
        self.close_reel(tx);
        self.heard = None;
        let page = self.page().id;
        let reel = |url, from| Reel { id, page, url, film: None, file: None, next: None, hold: None, want: None, muted: false, from, again: false, wide: None, menu: None, over: None, stirred: Instant::now() };
        match self.get(id).map(|s| s.kind.clone()) {
            Some(Kind::Video { file, .. }) => {
                let Some(path) = self.store.as_ref().map(|s| s.media_path(&file)) else { return };
                if !path.exists() { return self.tell_me("That video isn't in Canvas's data any more"); }
                self.reel = Some(reel(None, 0.0));
                self.start_reel(&path.to_string_lossy(), None);
            }
            Some(Kind::Web { film: true, url, .. }) => {
                let from = web::starts(&url);
                self.reel = Some(reel(Some(url.clone()), from));
                let file = self.copy_of(&url);
                if self.has_copy(&file) { return self.play_copy(&file); }
                // Asked for by hand, it's worth another try.
                self.links.lost.remove(&file);
                self.fetch(&url);
                if from > 0.0 && !web::direct(&url) && self.links.coming.contains_key(&file) { if let Some(r) = &mut self.reel { r.want = Some(from); } return; }
                match self.links.streams.get(&url).filter(|s| s.0.elapsed() < Duration::from_secs(3 * 3600)).map(|s| s.1.clone()) {
                    Some(v) => self.start_reel(&v, None),
                    None => self.get_ready(&url),
                }
            }
            Some(Kind::Web { url, .. }) => { let _ = tx.open_url(&url); }
            _ => {}
        }
    }

    /// Finds out where a film streams from, so that it starts straight away when it's played.
    pub fn get_ready(&mut self, url: &str) {
        if self.bare || self.store.is_none() || self.has_copy(&self.copy_of(url)) || self.links.streams.contains_key(url) || !self.links.asking.insert(format!("play {url}")) { return; }
        let url = url.to_owned();
        self.links.wire.aside(move |say| { let r = web::stream(&url); say(web::News::Stream(url, r)); });
    }

    fn player(&self, from: &str, local: bool) -> Player {
        let p = if local { Player::file(from) } else { Player::url(from) };
        if let Some(w) = self.links.wire.waker() { p.set_waker(w); }
        p.set_volume(self.prefs.loud.clamp(0.0, 1.0));
        p
    }

    fn start_reel(&mut self, from: &str, copy: Option<String>) {
        let local = Path::new(from).is_absolute();
        let p = self.player(from, local);
        let pace = self.prefs.pace;
        let Some(r) = &mut self.reel else { return };
        p.set_muted(r.muted);
        let jumps = local || r.url.as_deref().is_some_and(web::direct);
        // Changing its pace asks for it again from where it is, as jumping does.
        if jumps && pace != 1.0 { p.set_rate(pace); }
        if r.from > 0.0 { p.seek(r.from); }
        p.play();
        (r.film, r.file, r.next, r.stirred) = (Some(p), copy, None, Instant::now());
    }

    /// Gets a better copy ready to go on where the one playing will be in a moment.
    fn hand_over(&mut self, file: &str) {
        let Some(at) = self.store.as_ref().map(|s| { s.watched(file); s.film_path(file) }) else { return };
        let p = self.player(&at.to_string_lossy(), true);
        let pace = self.prefs.pace;
        let Some(r) = &mut self.reel else { return };
        let Some(f) = &r.film else { return };
        let t = f.time() + if f.is_playing() { 1.2 * f64::from(f.rate()) } else { 0.0 };
        p.set_muted(true);
        if pace != 1.0 { p.set_rate(pace); }
        p.seek(t);
        p.pause();
        r.next = Some((p, file.to_owned(), t));
    }

    /// Swaps the better copy in when its moment comes.
    fn take_over(&mut self) {
        let Some(r) = &mut self.reel else { return };
        let (Some(f), Some((p, _, at))) = (&r.film, &mut r.next) else { return };
        if matches!(p.state(), PlayerState::Failed(_)) { r.next = None; return; }
        let (now, on) = (f.time(), f.is_playing());
        let ready = p.natural_size().is_some() && !p.is_seeking() && p.state() != PlayerState::Loading;
        if !ready || r.hold.is_some() { return; }
        // Too late, or the place was changed meanwhile.
        if (on && now > *at + 0.4) || now < *at - 4.0 || (!on && (now - *at).abs() > 0.05) {
            *at = now + if on { 0.8 * f64::from(f.rate()) } else { 0.0 };
            p.seek(*at);
            return;
        }
        if on && now < *at - 0.02 { return; }
        let Some((p, file, _)) = r.next.take() else { return };
        f.pause();
        p.set_muted(r.muted);
        if on { p.play(); }
        (r.film, r.file) = (Some(p), Some(file));
    }

    /// Whether what's playing can go on from anywhere.
    fn jumps(&self) -> bool {
        self.reel.as_ref().is_some_and(|r| r.file.is_some() || r.url.as_deref().is_none_or(|u| web::direct(u) || self.links.lost.contains(&self.copy_of(u))))
    }

    /// Where it's playing now and how long it is.
    fn clock(&self) -> Option<(f64, f64)> {
        let r = self.reel.as_ref()?;
        let f = r.film.as_ref()?;
        Some((r.hold.or(r.want).unwrap_or_else(|| f.time()), f.duration().unwrap_or(0.0)))
    }

    fn seek_to(&mut self, t: f64, done: bool) {
        let jumps = self.jumps();
        let Some(r) = &mut self.reel else { return };
        r.hold = (!done).then_some(t);
        r.menu = None;
        r.stirred = Instant::now();
        let Some(f) = &r.film else { return };
        if jumps { if done { f.seek(t); } else { f.seek_fast(t); } return; }
        if done { f.pause(); r.want = Some(t); }
    }

    /// Forwards or back, by seconds.
    fn skip(&mut self, by: f64) {
        // Before it knows its own length there's nowhere to go.
        let Some((now, all)) = self.clock().filter(|c| c.1 > 0.0) else { return };
        self.seek_to((now + by).clamp(0.0, (all - 0.1).max(0.0)), true);
    }

    fn mute(&mut self) {
        let Some(r) = &mut self.reel else { return };
        r.muted = !r.muted;
        if let Some(f) = &r.film { f.set_muted(r.muted); }
    }

    fn set_loud(&mut self, v: f32) {
        let v = (v.clamp(0.0, 1.0) * 50.0).round() / 50.0;
        self.prefer(|p| p.loud = v);
        let Some(r) = &mut self.reel else { return };
        (r.muted, r.stirred) = (v == 0.0, Instant::now());
        if let Some(f) = &r.film { f.set_volume(v); f.set_muted(r.muted); }
    }

    fn set_pace(&mut self, v: f32) {
        self.prefer(|p| p.pace = v);
        let jumps = self.jumps();
        let Some(r) = &mut self.reel else { return };
        (r.menu, r.stirred) = (None, Instant::now());
        for p in r.film.iter().filter(|_| jumps).chain(r.next.iter().map(|n| &n.0)) { p.set_rate(v); }
        if !jumps { self.tell_me("The pace changes when the full video is here"); }
    }

    /// How sharp films from the web are. The one playing changes over when it's come.
    pub fn set_lines(&mut self, lines: u16, tx: &mut Tx) {
        self.prefer(|p| p.film = lines);
        let Some(r) = &mut self.reel else { return };
        (r.menu, r.next, r.stirred) = (None, None, Instant::now());
        let Some(url) = r.url.clone() else { return };
        let file = self.copy_of(&url);
        if self.reel.as_ref().is_some_and(|r| r.file.as_ref() == Some(&file)) { return; }
        if self.has_copy(&file) { self.copy_came(&url, &file, Ok(()), tx); return; }
        self.links.lost.remove(&file);
        self.fetch(&url);
    }

    /// Fills the screen with it, or puts it back on the page.
    pub fn widen(&mut self, tx: &mut Tx) {
        let full = self.filled.get();
        let Some(r) = &mut self.reel else { return };
        (r.menu, r.stirred) = (None, Instant::now());
        match r.wide.take() {
            Some(was) => if !was { tx.set_full_screen(false); },
            None => { r.wide = Some(full); tx.set_full_screen(true); tx.blur(); }
        }
    }

    /// Keys while a video is open and picked, or fills the screen.
    pub fn film_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(r) = self.reel.as_ref().filter(|r| r.film.is_some() && (r.wide.is_some() || self.sel == [r.id])) else { return false };
        let (id, wide) = (r.id, r.wide.is_some());
        if e.mods.cmd || e.mods.alt { return false; }
        match &e.key {
            Key::Escape if r.menu.is_some() => if let Some(r) = &mut self.reel { r.menu = None; },
            Key::Escape if wide => self.widen(tx),
            Key::Left => self.skip(-5.0),
            Key::Right => self.skip(5.0),
            Key::Up => self.set_loud(self.prefs.loud + 0.1),
            Key::Down => self.set_loud(self.prefs.loud - 0.1),
            Key::Text(t) => match t.as_str() {
                " " | "k" => self.roll(id, tx),
                "j" => self.skip(-10.0),
                "l" => self.skip(10.0),
                "m" => self.mute(),
                "f" => self.widen(tx),
                "." | "," => if let Some(f) = self.reel.as_ref().and_then(|r| r.film.as_ref()) { f.step(if t == "." { 1 } else { -1 }); },
                "<" | ">" => {
                    let i = PACES.iter().position(|p| *p >= self.prefs.pace).unwrap_or(2);
                    self.set_pace(PACES[if t == ">" { (i + 1).min(PACES.len() - 1) } else { i.saturating_sub(1) }]);
                }
                t if t.len() == 1 && t.as_bytes()[0].is_ascii_digit() => { let k = f64::from(t.as_bytes()[0] - b'0') / 10.0; if let Some((_, all)) = self.clock().filter(|c| c.1 > 0.0) { self.seek_to(all * k, true); } }
                // Nothing drawn or moved by accident behind it.
                _ => return wide,
            },
            _ => return wide,
        }
        true
    }

    /// True while there's a clock to redraw.
    pub fn keep_time(&mut self, tx: &mut Tx) -> bool {
        let Some(r) = &self.reel else { return false };
        if r.page != self.page().id || self.get(r.id).is_none() { self.close_reel(tx); return true; }
        self.take_over();
        let Some(r) = &self.reel else { return false };
        let Some(f) = &r.film else { return false };
        if let PlayerState::Failed(why) = f.state() {
            let (url, at) = (r.url.clone(), f.time().max(r.from));
            let coming = url.as_ref().is_some_and(|u| self.links.coming.contains_key(&self.copy_of(u)));
            if let Some(u) = &url { self.links.streams.remove(u); }
            let Some(r) = &mut self.reel else { return true };
            // It goes on from here when the copy's in.
            if coming { (r.film, r.next, r.want) = (None, None, Some(r.want.unwrap_or(at))); return true; }
            match url {
                Some(u) if !r.again => { (r.film, r.next, r.file, r.again, r.from) = (None, None, None, true, at); self.get_ready(&u); }
                Some(u) => self.give_up(&u, "It wouldn't play here", tx),
                None => { self.close_reel(tx); self.problem = Some(format!("Couldn't play it: {why}")); }
            }
            return true;
        }
        if !f.is_playing() { if r.next.is_some() { tx.wake_after(Duration::from_millis(40)); } return r.next.is_some(); }
        if self.study.is_some() || self.tasks.is_some() || self.settings.is_some() { f.pause(); }
        tx.wake_after(Duration::from_millis(if r.next.is_some() { 20 } else { 200 }));
        true
    }
}

// Drawing.
