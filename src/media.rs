//! Pictures, videos and websites on a page: how they get there, how they're drawn, and playing
//! them where they are. Fetching is in `web`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use rune::{ClipboardContent, El, FileDialogOptions, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use rune_kit::{Button, ButtonVariant};

use crate::app::App;
use crate::model::*;
use crate::store::Store;
use crate::theme::*;
use crate::film::screen;
use crate::ui::tool_button;
use crate::web::{self, Found, News, Picture};
use crate::write::embed;

/// Room under a link's picture for its title and where it's from.
pub const CAPTION: f32 = 52.0;
/// How tall a link is without a picture.
const BARE: f32 = 66.0;
/// Shape of a picture that hasn't come yet.
const WIDE: f32 = 9.0 / 16.0;

const IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
const SOUNDS: [&str; 7] = ["mp3", "m4a", "wav", "ogg", "opus", "flac", "aac"];
const VIDEOS: [&str; 7] = ["mp4", "m4v", "webm", "mov", "mkv", "avi", "ogv"];

fn has(p: &Path, of: &[&str]) -> bool { p.extension().and_then(|e| e.to_str()).is_some_and(|e| of.contains(&e.to_ascii_lowercase().as_str())) }

/// What's known about links this run, and what's being asked.
#[derive(Default)]
pub struct Links {
    pub wire: web::Wire,
    found: HashMap<String, Found>,
    stills: HashMap<String, Picture>,
    pub streams: HashMap<String, (Instant, String)>,
    pub asking: HashSet<String>,
    /// Films being copied in, by their file, and how far along each is.
    pub coming: HashMap<String, f32>,
    /// Those that couldn't be, so they aren't tried again until they're asked for.
    pub lost: HashSet<String>,
    /// The page last looked over for links nobody has asked about.
    looked: (Id, u64),
    /// The film last picked, so it's only got ready once.
    picked: Id,
}

/// The box for adding a link or a file, and the block of the text it goes in front of.
pub struct Ask { pub edit: TextEdit, into: Option<usize> }

/// Where new media goes.
#[derive(Clone, Copy)]
pub enum Place { At(P), Text(usize) }

impl Links {
    /// What's known, or whether it's still being asked.
    pub fn waiting(&self, url: &str) -> bool { self.asking.contains(url) }
}

/// A link as it's first set down.
pub fn link_kind(url: String) -> Kind {
    let film = web::plays(&url);
    let site = if web::youtube(&url).is_some() { "YouTube".into() } else { web::host(&url) };
    Kind::Web { title: web::tail(&url), site, url, about: String::new(), by: String::new(), picture: String::new(), film, known: false }
}

/// The size something starts with.
pub fn first_size(k: &Kind) -> [f32; 2] {
    match k {
        Kind::Web { film: true, .. } => [560.0, 560.0 * WIDE + CAPTION],
        Kind::Web { .. } => [440.0, 440.0 * WIDE + CAPTION],
        Kind::Video { .. } => [560.0, 560.0 * WIDE],
        _ => [320.0, 240.0],
    }
}

fn fitted([w, h]: [f32; 2], most: f32) -> [f32; 2] { let k = (most / w).min(720.0 / h).min(1.0); [(w * k).max(24.0), (h * k).max(24.0)] }

/// Whether something keeps its shape when it's resized, and how much of its height is words.
pub fn keeps(s: &Shape) -> Option<f32> {
    match &s.kind { Kind::Image { .. } | Kind::Video { .. } | Kind::Pdf { .. } => Some(0.0), Kind::Web { .. } => Some(if s.h <= BARE { s.h } else { CAPTION }), _ => None }
}

/// Puts what was found into a link. True when it changed.
fn fill(s: &mut Shape, f: &Found) -> bool {
    let was = (s.kind.clone(), s.h);
    if f.image && let Some(p) = &f.picture {
        s.kind = Kind::Image { file: p.file.clone(), name: f.title.clone() };
        [s.w, s.h] = fitted(p.size, s.w.max(560.0));
        return true;
    }
    let Kind::Web { title, about, site, by, picture, film, known, .. } = &mut s.kind else { return false };
    if !f.failed {
        (*title, *about, *site, *by, *film) = (f.title.clone(), f.about.clone(), f.site.clone(), f.by.clone(), f.film);
        if let Some(p) = &f.picture { picture.clone_from(&p.file); }
        *known = f.done;
    }
    if f.done {
        s.h = match &f.picture { Some(p) => (s.w * (p.size[1] / p.size[0]).clamp(0.3, 1.8)).round() + CAPTION, None if *film => (s.w * WIDE).round() + CAPTION, None => BARE };
    }
    (s.kind.clone(), s.h) != was
}

/// Brings a file in and makes the shape for it. `later` copies a big one on the side.
pub fn from_file(store: &Store, path: &Path, later: &mut dyn FnMut(PathBuf, String)) -> Result<Shape, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fail = |e: std::io::Error| format!("Couldn't add {name}: {e}");
    let make = |kind, [w, h]: [f32; 2]| Shape::new(kind, 0.0, 0.0, w, h, Style::default());
    if has(path, &IMAGES) {
        let bytes = std::fs::read(path).map_err(fail)?;
        let p = web::keep(store, &bytes).ok_or_else(|| format!("{name} isn't a picture I can read"))?;
        return Ok(make(Kind::Image { file: p.file, name }, fitted(p.size, 560.0)));
    }
    if has(path, &VIDEOS) {
        if !path.is_file() { return Err(format!("There's no file {}", path.display())); }
        let (file, linked) = store.import_film(path).map_err(fail)?;
        if !linked { later(path.to_owned(), file.clone()); }
        let k = Kind::Video { file, name, picture: String::new() };
        let size = first_size(&k);
        return Ok(make(k, size));
    }
    if has(path, &SOUNDS) {
        if !path.is_file() { return Err(format!("There's no file {}", path.display())); }
        let (file, linked) = store.import_film(path).map_err(fail)?;
        if !linked { later(path.to_owned(), file.clone()); }
        return Ok(make(Kind::Sound { file, name, secs: 0.0, ink: Vec::new(), lines: Vec::new() }, [560.0, crate::sound::TALL]));
    }
    Err(format!("{name} isn't a picture, a video or a sound"))
}

impl App {
    /// Sets new things down: in the text, or on the board with the first one's top at a point.
    pub fn set_down(&mut self, new: Vec<Shape>, place: Place) {
        if new.is_empty() { return; }
        self.finish_edit();
        let c = self.page().column();
        self.change(|a| match place {
            Place::Text(i) => {
                let i = i.min(a.blocks.len());
                let y = a.tops().map_or(c.y, |t| t[i.min(t.len() - 1)]);
                let mut ids = Vec::new();
                for (k, mut s) in new.into_iter().enumerate() {
                    // Films and pages fill the column.
                    let words = keeps(&s).unwrap_or(0.0);
                    if matches!(s.kind, Kind::Video { .. } | Kind::Web { film: true, .. }) { s.h = (s.h - words) * c.text_w() / s.w + words; s.w = c.text_w(); }
                    [s.x, s.y] = [c.text_x(), y];
                    ids.push(s.id);
                    a.blocks.insert(i + k, crate::write::Block::new(format!("[[{}]]", s.id)));
                    a.page_mut().shapes.push(Rc::new(s));
                }
                a.fit_widths();
                a.sel = ids;
                a.sync_text();
            }
            Place::At(at) => {
                let mut y = at[1];
                let all: Vec<Rc<Shape>> = new.into_iter().map(|mut s| { [s.x, s.y] = [at[0] - s.w / 2.0, y]; y += s.h + 24.0; Rc::new(s) }).collect();
                a.add(all.clone());
                // Over the page they go into its text, as one dragged there would.
                for s in &all { a.sel = vec![s.id]; a.dock(); }
                a.sel = all.iter().map(|s| s.id).collect();
            }
        });
        self.settling.set(3);
    }

    /// Where a paste goes on the board: under the pointer when it's over it.
    pub fn spot_for(&self) -> P {
        if self.visible().contains(self.pointer) { self.pointer } else { let c = self.visible().center(); [c[0], c[1] - 160.0] }
    }

    pub fn add_files(&mut self, paths: &[PathBuf], place: Place) {
        let (pages, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown")));
        if !pages.is_empty() { self.bring_pages(&pages); }
        let (pdfs, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| has(p, &["pdf"]));
        if !pdfs.is_empty() { self.bring_papers(pdfs); }
        let (cards, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| has(p, &["apkg", "colpkg"]));
        if !cards.is_empty() { self.bring_anki(cards); }
        if paths.is_empty() { return; }
        let Some(store) = self.store.clone() else { return };
        let (mut new, mut copies) = (Vec::new(), Vec::new());
        for p in &paths {
            match from_file(&store, p, &mut |from, file| copies.push((from, file))) { Ok(s) => new.push(s), Err(e) => self.problem = Some(e) }
        }
        for (from, file) in copies {
            let store = store.clone();
            self.links.wire.aside(move |say| { let r = store.copy_film(&from, &file).map_err(|e| e.to_string()); say(News::Copied(r)); });
        }
        self.set_down(new, place);
    }

    pub fn add_link(&mut self, url: String, place: Place) {
        let k = link_kind(url);
        let [w, h] = first_size(&k);
        self.set_down(vec![Shape::new(k, 0.0, 0.0, w, h, Style::default())], place);
    }

    /// Stops typing and says where in the text the next thing goes: in place of an empty block, or
    /// after the one I was in.
    pub fn leave_write(&mut self) -> Option<usize> {
        let w = self.writing.as_ref()?;
        let (i, n) = (self.blocks.iter().position(|b| b.id == w.id)?, self.blocks.len());
        let empty = w.whole().trim().is_empty();
        self.finish_write();
        Some(if empty { i } else { i + 1 + self.blocks.len().saturating_sub(n) }.min(self.blocks.len()))
    }

    // Pasting.

    /// Puts what was copied where it belongs. `plain` is only ever words.
    pub fn paste_in(&mut self, c: &ClipboardContent, plain: bool, tx: &mut Tx) {
        let words = c.text().replace("\r\n", "\n");
        if self.writing.is_none() && self.span.is_none() && self.paste_cells(&words) { return; }
        let url = if plain { None } else { web::link(&words, false) };
        if !plain && self.span.is_none() {
            let files: Vec<PathBuf> = c.files().iter().filter(|p| has(p, &IMAGES) || has(p, &VIDEOS) || has(p, &SOUNDS)).cloned().collect();
            let place = |a: &mut App| a.leave_write().map_or_else(|| Place::At(a.spot_for()), Place::Text);
            if !files.is_empty() { let at = place(self); tx.blur(); return self.add_files(&files, at); }
            if words.trim().is_empty() && let Some(i) = c.image() {
                let Some(p) = self.store.as_ref().and_then(|s| web::keep(s, i.png())) else { return };
                let at = place(self);
                tx.blur();
                let [w, h] = fitted(p.size, 560.0);
                return self.set_down(vec![Shape::new(Kind::Image { file: p.file, name: String::new() }, 0.0, 0.0, w, h, Style::default())], at);
            }
            // A link on a line of its own is the thing it links to.
            if let Some(u) = &url && self.writing.as_ref().is_none_or(|w| w.whole().trim().is_empty()) {
                let at = place(self);
                tx.blur();
                return self.add_link(u.clone(), at);
            }
        }
        let name = |picked: &str, u: &str| if picked.trim().is_empty() || picked.contains('\n') || web::link(picked, false).is_some() { u.to_owned() } else { format!("[{picked}]({u})") };
        if self.span.is_some() {
            if let Some((full, new)) = self.uncut(&words) { self.type_over(&full, new, tx); return self.settle_paste(&full, tx); }
            let t = match &url { Some(u) => name(&self.span_text().unwrap_or_default(), u), None => words };
            self.type_over(&t, Vec::new(), tx);
            return self.settle_paste(&t, tx);
        }
        let with = self.uncut(&words);
        if with.is_some() && self.writing.is_none() { self.write_end(); }
        if self.writing.is_none() { return self.paste(&words); }
        let (t, new) = with.unwrap_or((words, Vec::new()));
        self.page_mut().shapes.extend(new);
        if let Some(w) = &mut self.writing {
            let t = match &url { Some(u) => name(w.edit.selected(), u), None => t.clone() };
            w.edit.insert(&t);
        }
        self.wrote();
        self.settle_paste(&t, tx);
    }

    /// Paragraphs pasted at once become blocks, with the caret after the last of them.
    fn settle_paste(&mut self, t: &str, tx: &mut Tx) {
        if !t.contains("[[") { return; }
        self.finish_write();
        self.settling.set(3);
        if !t.lines().last().is_some_and(|l| embed(l).is_some()) { return; }
        tx.blur();
    }

    // The box for a link or a file.

    pub fn ask(&mut self, tx: &mut Tx) {
        let into = self.leave_write();
        self.finish_edit();
        self.asking = Some(Ask { edit: TextEdit::default(), into });
        tx.focus("ask-link", false);
        // What's been copied is most likely what I came with.
        tx.read_clipboard(|s: &mut App, c, _| if let (Some(u), Some(a)) = (web::link(c.text(), false), &mut s.asking) && a.edit.text.is_empty() {
            a.edit = TextEdit::new(u);
            a.edit.set_selection(0, a.edit.text.len());
        });
    }

    fn asked_place(&mut self) -> Place { let into = self.asking.take().and_then(|a| a.into); into.map_or_else(|| { let c = self.visible().center(); Place::At([c[0], c[1] - 160.0]) }, Place::Text) }

    pub fn ask_done(&mut self, tx: &mut Tx) {
        let Some(t) = self.asking.as_ref().map(|a| a.edit.text.trim().to_owned()) else { return };
        // A path works as well as a link.
        let file = t.strip_prefix("file://").unwrap_or(&t).to_owned();
        if file.starts_with('/') && Path::new(&file).is_file() { let at = self.asked_place(); tx.blur(); return self.add_files(&[file.into()], at); }
        match web::link(&t, true) {
            Some(u) => { let at = self.asked_place(); tx.blur(); self.add_link(u, at); }
            None => if !t.is_empty() { self.tell_me("That isn't a link"); },
        }
    }

    /// Picks files with the desktop's own window.
    pub fn choose_files(&mut self, tx: &mut Tx) {
        let into = self.leave_write();
        let place = if self.asking.is_some() { self.asked_place() } else { into.map_or_else(|| Place::At(self.spot_for()), Place::Text) };
        let list = |v: &[&str]| v.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>();
        let both: Vec<&str> = IMAGES.iter().chain(&VIDEOS).copied().collect();
        tx.open_files(FileDialogOptions { title: "Add pictures or videos".into(), filters: vec![("Pictures and videos".into(), list(&both)), ("Pictures".into(), list(&IMAGES)), ("Videos".into(), list(&VIDEOS))], ..Default::default() },
            move |s: &mut App, r: Result<Option<Vec<PathBuf>>, _>, _: &mut Tx| match r {
                Ok(Some(p)) => s.add_files(&p, place),
                Ok(None) => {}
                Err(e) => { let e: rune::FileDialogError = e; s.problem = Some(format!("Couldn't open the file picker: {e}. Dropping files on the page works too")); }
            });
    }

    // What comes back.

    /// Asks about links and videos on the open page nobody's asked about yet.
    fn look_over(&mut self) -> bool {
        let now = (self.page().id, self.page().rev);
        if self.links.looked == now || self.bare || self.store.is_none() { return false; }
        self.links.looked = now;
        let (mut urls, mut films) = (Vec::new(), Vec::new());
        for s in &self.page().shapes {
            match &s.kind {
                Kind::Web { url, known: false, .. } => urls.push(url.clone()),
                Kind::Video { file, picture, .. } if picture.is_empty() => films.push(file.clone()),
                _ => {}
            }
        }
        let mut changed = false;
        for u in urls {
            // Undo can bring one back from before it was read.
            if let Some(f) = self.links.found.get(&u).cloned() { changed |= self.fill_links(&u, &f); continue; }
            let Some(store) = self.store.clone() else { return changed };
            if !self.links.asking.insert(u.clone()) { continue; }
            self.links.wire.aside(move |say| web::read(&store, &u, &|f| say(News::Link(u.clone(), f))));
        }
        for f in films {
            if let Some(p) = self.links.stills.get(&f).cloned() { changed |= self.fill_stills(&f, &p); continue; }
            let Some(store) = self.store.clone() else { return changed };
            let path = store.media_path(&f);
            if !path.exists() || !self.links.asking.insert(f.clone()) { continue; }
            self.links.wire.aside(move |say| say(News::Still(f, web::still(&store, &path))));
        }
        changed
    }

    /// Changes shapes on any page, without a step to undo: nothing I did.
    fn quietly(&mut self, mut f: impl FnMut(&mut Shape) -> bool) -> bool {
        let mut here = false;
        for i in 0..self.pages.len() {
            let mut changed = false;
            for s in &mut self.pages[i].shapes {
                if !matches!(s.kind, Kind::Web { .. } | Kind::Video { .. } | Kind::Sound { .. }) { continue; }
                let mut n = (**s).clone();
                if f(&mut n) { n.rev = next_rev(); *s = Rc::new(n); changed = true; }
            }
            if !changed { continue; }
            self.pages[i].rev = next_rev();
            self.dirty.insert(self.pages[i].id);
            here |= i == self.cur;
        }
        if here { self.stale.set(true); self.settling.set(3); self.mark(); }
        here
    }

    /// Notes down how long a recording is.
    pub fn lengthen(&mut self, id: Id, to: f32) { self.quietly(|s| if s.id == id && let Kind::Sound { secs, .. } = &mut s.kind { *secs = to; true } else { false }); }

    fn fill_links(&mut self, u: &str, f: &Found) -> bool { self.quietly(|s| matches!(&s.kind, Kind::Web { url, known: false, .. } if url == u) && fill(s, f)) }

    fn fill_stills(&mut self, of: &str, p: &Picture) -> bool {
        self.quietly(|s| {
            let Kind::Video { file, picture, .. } = &mut s.kind else { return false };
            if file != of || !picture.is_empty() { return false; }
            picture.clone_from(&p.file);
            s.h = (s.w * (p.size[1] / p.size[0]).clamp(0.3, 1.8)).round();
            true
        })
    }

    /// Everything waiting is read here and now, for when there's no window to do it in.
    pub fn read_links(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let mut all: Vec<(bool, String)> = self.pages.iter().filter(|p| self.dirty.contains(&p.id)).flat_map(|p| &p.shapes).filter_map(|s| match &s.kind {
            Kind::Web { url, known: false, .. } => Some((true, url.clone())), Kind::Video { file, picture, .. } if picture.is_empty() => Some((false, file.clone())), _ => None }).collect();
        all.sort();
        all.dedup();
        let store = &store;
        for some in all.chunks(8) {
            let got: Vec<(String, Found, Option<Picture>)> = std::thread::scope(|t| {
                let ts: Vec<_> = some.iter().map(|(link, u)| t.spawn(move || if *link {
                    let last = std::cell::RefCell::new(Found::default());
                    web::read(store, u, &|f| *last.borrow_mut() = f);
                    (u.clone(), last.into_inner(), None)
                } else { (u.clone(), Found::default(), web::still(store, &store.media_path(u))) })).collect();
                ts.into_iter().filter_map(|t| t.join().ok()).collect()
            });
            for (u, f, still) in got { if let Some(p) = still { self.fill_stills(&u, &p); } else if f.done { self.fill_links(&u, &f); } }
        }
    }

    /// Takes in what the threads found, and keeps what's playing going. True when it shows.
    pub fn roll_on(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        while let Ok(n) = self.links.wire.news.try_recv() {
            changed = true;
            match n {
                News::Link(u, f) => {
                    self.fill_links(&u, &f);
                    if f.done {
                        self.links.asking.remove(&u);
                        self.links.found.insert(u, f);
                    }
                }
                News::Plugin(r) => self.plugin_came(r),
                News::Still(file, p) => {
                    // Without one it isn't asked for again this run.
                    if let Some(p) = p { self.fill_stills(&file, &p); self.links.asking.remove(&file); self.links.stills.insert(file, p); }
                }
                News::Copied(Ok(())) => self.links.looked = (0, 0),
                News::Copied(Err(e)) => self.problem = Some(format!("Couldn't copy the video in: {e}")),
                News::Said(t) => self.tell_me(t),
                News::Taken(r) => self.taken_came(r),
                News::Read(r) => self.read_came(r),
                News::Bad(e) => self.problem = Some(e),
                News::Cards(r) => { self.cards_came(*r); }
                News::Sync(all, back) => { self.take_changes(all, Some(back)); }
                News::Synced(r) => self.synced(r),
                News::Map(no, at) => self.map_came(no, at),
                News::Fitted(f) => self.fitted(f),
                News::Paper(r) => self.paper_came(*r),
                News::Words(f, w) => self.words_came(f, w),
                News::Shot(want, w, h, px) => self.shot_came(want, w, h, px),
                News::Stream(u, r) => self.stream_came(u, r, tx),
                News::Coming(file, k) => { self.links.coming.insert(file, k); }
                News::Copy(url, file, r) => self.copy_came(&url, &file, r, tx),
            }
        }
        changed |= self.look_over();
        // A film that was just added or picked is likely to be played next.
        if let [id] = self.sel[..] && id != self.links.picked {
            self.links.picked = id;
            if let Some(Kind::Web { film: true, url, .. }) = self.get(id).map(|s| s.kind.clone()) { self.get_ready(&url); }
        }
        changed | self.keep_time(tx)
    }
}

// Drawing.

pub fn draw(s: &App, l: &Look, shape: &Shape) -> El {
    let (w, h) = (shape.w, shape.h);
    let id = shape.id;
    match &shape.kind {
        Kind::Video { picture, .. } => screen(s, l, shape, [w, h], picture, false),
        Kind::Web { url, title, about, site, by, picture, film, .. } => {
            let wait = s.links.waiting(url);
            let from = if by.is_empty() { site.clone() } else { format!("{site} · {by}") };
            let words = |lines: bool| {
                let mut c = col().grow(1.0).min_w(0.0).gap(1.0).child(text(title.clone()).font(TextStyle { weight: 600.0, ..SIDE }).color(l.text).truncate());
                if lines && !about.is_empty() { c = c.child(text(about.clone()).font(SMALL).color(l.text.alpha(0.72)).truncate()); }
                c.child(text(if wait { format!("{from}, loading") } else { from.clone() }).font(SMALL).color(l.muted).truncate())
            };
            let to = url.clone();
            let open = tool_button(format!("visit-{id}"), &OPEN, "Open in the browser", false, l).size(28.0, 28.0).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_url(&to); });
            if picture.is_empty() && !*film && h <= BARE {
                return row().size(w, h).gap(12.0).items_center().child(el().w(2.0).h_full().radius(1.0).fill(l.edge)).child(words(true)).child(open);
            }
            let top = (h - CAPTION).max(24.0);
            let r = l.r(8.0);
            let seen = if *film { screen(s, l, shape, [w, top], picture, wait) } else {
                let e = el().size(w, top).radius(r).clip_rounded(r).fill(l.text.alpha(0.05));
                match (!picture.is_empty()).then(|| s.image(picture)).flatten() {
                    // Seen against a page of its own colour, it still has an edge.
                    Some(i) => e.child(el().absolute(0.0, 0.0).size(w, top).pixels_fit(i.pixels(), SurfaceFit::Fill)).child(el().absolute(0.0, 0.0).size(w, top).radius(r).border(1.0, l.text.alpha(0.12))),
                    None => e.center().child(text(site.clone()).font(UI).color(l.faint)),
                }
            };
            col().size(w, h).child(seen).child(row().w_full().h(CAPTION).pt(6.0).gap(8.0).items_center().child(words(false)).child(open))
        }
        _ => el(),
    }
}

/// The box that takes a link, or opens the file picker.
pub fn ask_box(s: &App, l: &Look) -> Option<El> {
    let a = s.asking.as_ref()?;
    let input = text_input(&a.edit, BODY).key("ask-link").label("Link").single_line().w_full().px(18.0).py(13.0).color(l.text)
        .caret(l.accent, l.accent.alpha(0.28)).placeholder("Paste a link to a video, picture or website", l.muted).no_focus_ring().autofocus()
        .on_edit_opt(|s: &mut App| s.asking.as_mut().map(|a| &mut a.edit)).on_submit(|s: &mut App, tx| s.ask_done(tx));
    Some(crate::ui::veil(l).key("ask-veil").pt(90.0).child(l.float(col().role("dialog").label("Add a video, picture or website").w(520.0).radius(l.r(12.0)))
        .modal(true, |s: &mut App| s.asking = None)
        .child(input).child(el().w_full().h(1.0).fill(l.edge))
        .child(row().w_full().px(10.0).py(8.0).gap(8.0).items_center()
            .child(Button::new("Choose files").variant(ButtonVariant::Ghost).on_press(|s: &mut App, tx: &mut Tx| s.choose_files(tx)).build(&l.k).key("ask-files"))
            .child(text("Files can be dropped on the page too.").font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
            .child(Button::new("Add").on_press(|s: &mut App, tx: &mut Tx| s.ask_done(tx)).build(&l.k).key("ask-add")))))
}

