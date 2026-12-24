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
                if !path.exists() { return self.tell_me("That video isn't in Pentine's data any more"); }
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

fn clock_face(t: f64) -> String {
    let t = t.max(0.0) as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}
fn pace_name(p: f32) -> String { format!("{p}×") }

/// A video, or a film on the web, with its controls over it.
pub fn screen(s: &App, l: &Look, shape: &Shape, size: [f32; 2], picture: &str, wait: bool) -> El {
    // While it fills the screen, its place on the page keeps the still.
    if s.reel.as_ref().is_some_and(|r| r.id == shape.id && r.wide.is_some()) {
        let r = l.r(8.0);
        let mut e = el().size(size[0], size[1]).radius(r).clip_rounded(r).fill(Color::srgb(0x0d0d0e));
        if let Some(i) = (!picture.is_empty()).then(|| s.image(picture)).flatten() { e = e.child(el().absolute(0.0, 0.0).size(size[0], size[1]).pixels_fit(i.pixels(), SurfaceFit::Fill)); }
        return e;
    }
    face(s, l, shape, size, picture, wait, l.r(8.0))
}

/// The video that fills the window.
pub fn wide(s: &App, l: &Look, size: [f32; 2]) -> Option<El> {
    let r = s.reel.as_ref().filter(|r| r.wide.is_some())?;
    let shape = s.get(r.id)?;
    let picture = match &shape.kind { Kind::Video { picture, .. } | Kind::Web { picture, .. } => picture, _ => return None };
    let id = r.id;
    Some(el().key("wide").absolute(0.0, 0.0).w_full().h_full().fill(Color::BLACK).raise()
        .on_background_press(move |s: &mut App, tx: &mut Tx| s.roll(id, tx))
        .on_pointer_move_local(|s: &mut App, _, _| if let Some(r) = &mut s.reel { r.stirred = Instant::now(); })
        .child(face(s, l, shape, size, picture, false, 0.0)))
}

fn face(s: &App, l: &Look, shape: &Shape, [w, h]: [f32; 2], picture: &str, wait: bool, r: f32) -> El {
    let id = shape.id;
    let mut e = el().key(format!("screen-{id}")).size(w, h).radius(r).clip_rounded(r).fill(Color::srgb(0x0d0d0e)).hover_group();
    let on = s.reel.as_ref().filter(|r| r.id == id);
    // The next one has to be on screen to get ready, so it's under the one that's playing.
    if let Some((p, ..)) = on.and_then(|r| r.next.as_ref()).filter(|_| !s.still.get()) { e = e.child(el().key("film-next").absolute(0.0, 0.0).size(w, h).video(p, SurfaceFit::Fit)); }
    let film = on.and_then(|r| r.film.as_ref()).filter(|_| !s.still.get());
    // It has to be on screen to start, so the still lies over it until its first frame comes.
    if let Some(f) = film { e = e.child(el().absolute(0.0, 0.0).size(w, h).fill(Color::BLACK).video(f, SurfaceFit::Fit)); }
    let film = film.filter(|f| f.natural_size().is_some() && f.state() != PlayerState::Loading);
    if film.is_none() && let Some(i) = (!picture.is_empty()).then(|| s.image(picture)).flatten() {
        let fit = if on.is_some_and(|r| r.wide.is_some()) { SurfaceFit::Fit } else { SurfaceFit::Fill };
        e = e.child(el().absolute(0.0, 0.0).size(w, h).pixels_fit(i.pixels(), fit));
    }
    let white = Color::WHITE;
    let url = if let Kind::Web { url, .. } = &shape.kind { Some(url.clone()) } else { None };
    let coming = url.as_ref().and_then(|u| s.links.coming.get(&web::copy_name(u, s.prefs.film))).copied();
    let far = |k: f32| if k > 0.0 { format!("Getting the video, {:.0}%", k * 100.0) } else { "Getting the video".to_owned() };
    let Some(film) = film else {
        let busy = on.is_some();
        let label = if busy { "Loading" } else { "Play" };
        let b = if busy { row().h(40.0).px(16.0).items_center().child(text(coming.filter(|k| *k > 0.0).map_or("Loading".into(), far)).font(UI).color(white)) } else {
            el().size(58.0, 58.0).center().child(el().pl(3.0).child(glyph(&PLAY_ON, 26.0, white)))
        };
        let b = b.key(format!("play-{id}")).role("button").label(label).radius(29.0).border(1.0, white.alpha(0.28)).fill(Color::BLACK.alpha(0.62)).hover(Color::BLACK.alpha(0.85)).press_scale(0.95).keyboard_focus_only()
            // By the time it's pressed, it's nearly ready.
            .on_hover_change(move |s: &mut App, over, _| if over && let Some(u) = &url { s.get_ready(u); })
            .on_press(move |s: &mut App, tx: &mut Tx| { tx.blur(); s.sel = vec![id]; s.roll(id, tx); });
        let mut mid = row().absolute(0.0, 0.0).size(w, h).center();
        if !(wait && picture.is_empty() && !busy) || busy { mid = mid.child(b); } else { mid = mid.child(text("Loading").font(SMALL).color(white.alpha(0.6))); }
        return e.child(mid);
    };
    let Some(reel) = on else { return e };
    if reel.want.is_some() {
        e = e.child(row().absolute(0.0, 0.0).size(w, h).center().inert().child(row().h(36.0).px(14.0).items_center().radius(18.0).fill(Color::BLACK.alpha(0.72))
            .child(text(coming.map_or("Going there".into(), |k| format!("{} to jump there", far(k)))).font(UI).color(white))));
    }
    e.child(controls(s, l, reel, film, [w, h], coming))
}

/// The track, and the buttons under it.
fn controls(s: &App, l: &Look, reel: &Reel, film: &Player, [w, h]: [f32; 2], coming: Option<f32>) -> El {
    let (id, white, playing) = (reel.id, Color::WHITE, film.is_playing());
    let (now, all) = s.clock().unwrap_or((0.0, 0.0));
    let button = |key: &str, name: &str| el().key(format!("{key}-{id}")).role("button").label(name.to_owned()).help(name.to_owned()).h(30.0).min_w(30.0).center().radius(l.r(6.0)).hover(white.alpha(0.16)).keyboard_focus_only();
    let small = |key: &str, i: &'static Icon, name: &str| button(key, name).child(glyph(i, 18.0, white));
    let room = (w - 24.0).max(40.0);
    let k = if all > 0.0 { (now / all).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let at = move |x: f32| f64::from((x / room).clamp(0.0, 1.0)) * all;
    let mut track = el().key(format!("track-{id}")).role("slider").label("Where it is").size(room, 20.0)
        .child(el().absolute(0.0, 8.0).size(room, 4.0).radius(2.0).fill(white.alpha(0.28)))
        .child(el().absolute(0.0, 8.0).size(room * k, 4.0).radius(2.0).fill(l.accent))
        .child(el().absolute(room * k - 6.0, 4.0).size(12.0, 12.0).radius(6.0).fill(white))
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| { if all > 0.0 { s.seek_to(at(d.x), d.phase == Phase::Up); } tx.instant(); })
        .on_pointer_move_local(move |s: &mut App, p, _| if let Some(r) = &mut s.reel { (r.over, r.stirred) = (Some((p.x / room).clamp(0.0, 1.0)), Instant::now()); })
        .on_hover_change(|s: &mut App, over, _| if !over && let Some(r) = &mut s.reel { r.over = None; });
    if let Some(o) = reel.over.filter(|_| all > 0.0) {
        let x = (room * o - 30.0).clamp(0.0, room - 60.0);
        track = track.child(row().absolute(x, -26.0).size(60.0, 22.0).center().radius(l.r(5.0)).fill(Color::BLACK.alpha(0.82)).inert().child(text(clock_face(f64::from(o) * all)).font(SMALL).color(white)));
    }
    let mut r = row().w_full().h(32.0).gap(2.0).items_center()
        .child(small("pause", if playing { &PAUSE } else { &PLAY_ON }, if playing { "Pause  Space" } else { "Play  Space" }).on_press(move |s: &mut App, tx: &mut Tx| s.roll(id, tx)));
    if w >= 380.0 {
        r = r.child(small("back", &BACK_TEN, "Back 10 seconds  J").on_press(|s: &mut App| s.skip(-10.0)))
            .child(small("on", &ON_TEN, "On 10 seconds  L").on_press(|s: &mut App| s.skip(10.0)));
    }
    r = r.child(small("mute", if reel.muted { &MUTED } else { &VOLUME }, if reel.muted { "Sound on  M" } else { "Mute  M" }).on_press(|s: &mut App| s.mute()));
    if w >= 460.0 {
        const V: f32 = 64.0;
        let v = if reel.muted { 0.0 } else { s.prefs.loud.clamp(0.0, 1.0) };
        r = r.child(el().key(format!("loud-{id}")).role("slider").label("Volume").size(V, 30.0).mr(8.0)
            .child(el().absolute(0.0, 13.5).size(V, 3.0).radius(1.5).fill(white.alpha(0.3))).child(el().absolute(0.0, 13.5).size(V * v, 3.0).radius(1.5).fill(white))
            .child(el().absolute((V * v - 5.0).max(0.0), 10.0).size(10.0, 10.0).radius(5.0).fill(white))
            .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| { s.set_loud(d.x / V); tx.instant(); }));
    }
    if w >= 250.0 { r = r.child(el().px(6.0).child(text(format!("{} / {}", clock_face(now), clock_face(all))).font(SMALL).color(white.alpha(0.9)))); }
    r = r.child(el().grow(1.0));
    if w >= 520.0 && let Some(k) = coming.filter(|_| reel.want.is_none()) { r = r.child(text(format!("{}p in {:.0}%", s.prefs.film, k * 100.0)).font(SMALL).color(white.alpha(0.6))).child(el().w(6.0)); }
    let says = |key: &str, name: &str, t: String, m: Menu| button(key, name).px(7.0).fill(white.alpha(if reel.menu == Some(m) { 0.18 } else { 0.0 })).child(text(t).font(SMALL).color(white))
        .on_press(move |s: &mut App| if let Some(r) = &mut s.reel { (r.menu, r.stirred) = ((r.menu != Some(m)).then_some(m), Instant::now()); });
    if w >= 330.0 { r = r.child(says("pace", "Speed  < >", pace_name(s.prefs.pace), Menu::Pace)); }
    // What it is now, which isn't always what was asked for.
    let lines = film.natural_size().map_or(0, |z| z.0.min(z.1));
    if w >= 330.0 && reel.url.as_deref().is_some_and(|u| !web::direct(u)) { r = r.child(says("lines", "Quality", format!("{lines}p"), Menu::Lines)); }
    if s.talk.is_none() { r = r.child(small("wide", if reel.wide.is_some() { &SHRINK } else { &FIT }, if reel.wide.is_some() { "Back to the page  Esc" } else { "Full screen  F" }).on_press(|s: &mut App, tx: &mut Tx| s.widen(tx))); }
    let bar = col().key(format!("controls-{id}")).absolute(0.0, h - 62.0).size(w, 62.0).px(12.0).pt(4.0).pb(6.0).items_center().fill(Color::BLACK.alpha(0.64)).on_background_press(|_: &mut App| {}).child(track).child(r);
    let held = reel.menu.is_some() || reel.hold.is_some() || reel.want.is_some();
    let mut over = el().absolute(0.0, 0.0).size(w, h).hover_passes_below().child(bar);
    if let Some(m) = reel.menu {
        let mut list = col().key("film-menu").role("menu").pin(None, None, Some(12.0), Some(60.0)).w(112.0).padding(5.0).radius(l.r(8.0)).fill(Color::srgb(0x18181a)).border(1.0, white.alpha(0.14)).on_background_press(|_: &mut App| {});
        let item = |name: String, on: bool| row().key(format!("film-{name}")).role("menuitem").label(name.clone()).w_full().h(27.0).px(9.0).items_center().radius(l.r(5.0)).hover(white.alpha(0.12))
            .child(text(name).font(SMALL).color(white.alpha(if on { 1.0 } else { 0.75 })).grow(1.0)).child(if on { glyph(&TICK, 14.0, white) } else { el() });
        match m {
            Menu::Pace => for p in PACES { list = list.child(item(pace_name(p), p == s.prefs.pace).on_press(move |s: &mut App| s.set_pace(p))); }
            Menu::Lines => for n in LINES { list = list.child(item(format!("{n}p"), n == s.prefs.film).on_press(move |s: &mut App, tx: &mut Tx| s.set_lines(n, tx))); }
        }
        over = over.child(list);
    }
    let gone = playing && !held && reel.stirred.elapsed() > LINGER;
    if reel.wide.is_some() { if gone { over.opacity(0.004) } else { over } } else if playing && !held { over.group_opacity(0.0, 1.0) } else { over }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_clocks() {
        assert_eq!((clock_face(65.4), clock_face(3725.0), clock_face(-1.0)), ("1:05".into(), "1:02:05".into(), "0:00".into()));
        assert_eq!((pace_name(1.0), pace_name(1.25)), ("1×".into(), "1.25×".into()));
    }
}
