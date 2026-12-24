//! Pages on disk: one JSON file each under the app's data folder, and the images they use.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use serde::{Deserialize, Serialize};

use crate::model::{Cam, Id, Ink, Page, Paper, new_id, now_ms};
use crate::paper::Unit;
use crate::theme::{DARK, LIGHT, Theme};

/// How I like the app, whatever page is open.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub light: bool,
    /// Light or dark with the rest of the system, whatever `light` says.
    pub system: bool,
    /// The theme for each side, by id.
    pub night: String,
    pub day: String,
    /// How round corners are: 0 is square, 1 is usual.
    pub round: f32,
    /// Graphs and tables in boxes of their own.
    pub boxed: bool,
    pub size: f32,
    /// Font families, or nothing for the usual ones.
    pub font: String,
    /// The page's words, and its headings. Empty is whatever the one before is.
    pub words: String,
    pub heads: String,
    /// Lines of text, as a multiple of its size.
    pub lead: f32,
    pub mono: String,
    /// What a new page starts with: its paper, and its width and margins.
    pub paper: Paper,
    pub page: [f32; 2],
    pub unit: Unit,
    pub rulers: bool,
    pub sidebar: bool,
    pub width: f32,
    /// How big everything in the window is drawn: 1 is usual.
    pub scale: f32,
    pub outline: bool,
    /// The most lines a film from the web is got in, how fast films play and how loud.
    pub film: u16,
    pub pace: f32,
    pub loud: f32,
    /// The share of cards I want to still know when they come round, and FSRS's numbers when they've
    /// been fitted to me.
    pub keep: f32,
    pub recall: Vec<f32>,
    /// The most new cards brought up in a day when every page is reviewed. 0 is all of them.
    pub fresh: u32,
    /// Where my pages are kept in step with other computers.
    pub sync: Option<crate::sync::Place>,
    /// Minutes of work and of rest on the focus timer.
    pub focus: [u32; 2],
    /// The colour words on a PDF were last marked in.
    pub marker: Ink,
    /// Folders shut in the sidebar.
    pub shut: Vec<String>,
    /// Plugins that are turned off, by id.
    pub off: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Prefs { Prefs {
        light: false, system: false, night: DARK.into(), day: LIGHT.into(), round: 1.0, boxed: false, size: 15.0, font: String::new(), words: String::new(), heads: String::new(), lead: 1.5, mono: String::new(),
        paper: Paper::Dots, page: [760.0, 64.0], unit: Unit::Cm, rulers: true, sidebar: true, width: 248.0, scale: 1.0, outline: true, film: 1080, pace: 1.0, loud: 1.0, keep: 0.9, recall: Vec::new(), fresh: 20, sync: None, focus: [25, 5], marker: Ink::Yellow, shut: Vec::new(), off: Vec::new(),
    } }
}

#[derive(Clone)]
pub struct Store { root: PathBuf }

/// Writes beside the old file and swaps it in once it's really on the disk, so neither a crash nor
/// a power cut can leave half of one.
fn swap(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

/// Pages on their way to disk, on a thread of their own and in the order they came.
#[derive(Default)]
pub struct Scribe { to: Option<mpsc::Sender<(Store, Id, Vec<u8>)>>, state: Arc<(Mutex<Waiting>, Condvar)>, wake: Option<rune::Waker> }

#[derive(Default)]
struct Waiting { left: usize, failed: Vec<(Id, String)> }

impl Scribe {
    pub fn set_waker(&mut self, w: rune::Waker) { self.wake = Some(w); }

    pub fn write(&mut self, store: &Store, id: Id, json: Vec<u8>) {
        let to = self.to.get_or_insert_with(|| {
            let (to, jobs) = mpsc::channel::<(Store, Id, Vec<u8>)>();
            let (state, wake) = (self.state.clone(), self.wake.clone());
            std::thread::spawn(move || for (store, id, json) in jobs {
                let r = store.put(id, &json);
                let mut s = state.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                s.left -= 1;
                let bad = r.map_err(|e| s.failed.push((id, e.to_string()))).is_err();
                drop(s);
                state.1.notify_all();
                if bad && let Some(w) = &wake { w(); }
            });
            to
        });
        self.state.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).left += 1;
        // The thread only ends with this end of the line.
        let _ = to.send((store.clone(), id, json));
    }

    pub fn flush(&self) {
        let s = self.state.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(self.state.1.wait_while(s, |s| s.left > 0));
    }

    pub fn failed(&self) -> Vec<(Id, String)> { std::mem::take(&mut self.state.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).failed) }
}

pub fn home_override() -> Option<std::ffi::OsString> {
    std::env::var_os("PENTINE_HOME").filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("CANVAS_HOME").filter(|v| !v.is_empty()))
}

impl Store {
    /// `$PENTINE_HOME`, else the platform's data folder.
    pub fn open() -> io::Result<Store> {
        let root = home_override().map(PathBuf::from)
            .or_else(|| {
                // Keep existing notebooks in place, including their attachments and sync state.
                let data = |name| rune::dirs::AppDirs::new(name).map(|d| d.data().to_owned());
                let current = data("pentine");
                current.filter(|p| p.is_dir()).or_else(|| data("canvas").filter(|p| p.is_dir()))
                    .or_else(|| data("pentine"))
            })
            .ok_or_else(|| io::Error::other("no data folder: set PENTINE_HOME"))?;
        Store::at(root)
    }

    pub fn at(root: impl Into<PathBuf>) -> io::Result<Store> {
        let root = root.into();
        fs::create_dir_all(root.join("pages"))?;
        fs::create_dir_all(root.join("images"))?;
        fs::create_dir_all(root.join("themes"))?;
        fs::create_dir_all(root.join("media"))?;
        fs::create_dir_all(root.join("films"))?;
        fs::create_dir_all(root.join("plugins"))?;
        fs::create_dir_all(root.join("papers"))?;
        Ok(Store { root })
    }

    fn page_path(&self, id: Id) -> PathBuf { self.root.join("pages").join(format!("{id}.json")) }

    pub fn plugins(&self) -> PathBuf { self.root.join("plugins") }

    pub fn media_path(&self, file: &str) -> PathBuf { self.root.join("media").join(file) }

    /// Copies of films from the web. They can be got again, so they're thrown out when they add up.
    pub fn film_path(&self, file: &str) -> PathBuf { self.root.join("films").join(file) }

    fn films(&self) -> Vec<(std::time::SystemTime, u64, PathBuf)> {
        let mut all: Vec<_> = fs::read_dir(self.root.join("films")).into_iter().flatten().flatten()
            .filter_map(|e| { let m = e.metadata().ok()?; m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path())) }).collect();
        all.sort();
        all
    }
    pub fn films_size(&self) -> (usize, u64) { let f = self.films(); (f.len(), f.iter().map(|f| f.1).sum()) }
    pub fn clear_films(&self) { for f in self.films() { let _ = fs::remove_file(f.2); } }

    /// Keeps them under a size by taking out those watched longest ago, but never `keep`.
    pub fn trim_films(&self, keep: &Path) {
        const MOST: u64 = 6 << 30;
        // Left by a run that was stopped halfway.
        for d in fs::read_dir(self.root.join("films")).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with('.')) {
            if d.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t.as_secs() > 24 * 3600)) { let _ = fs::remove_dir_all(d.path()); }
        }
        let films = self.films();
        let mut all: u64 = films.iter().map(|f| f.1).sum();
        for (_, n, p) in films {
            if all <= MOST { break; }
            if p != keep && fs::remove_file(&p).is_ok() { all -= n; }
        }
    }
    /// Marks one as watched just now.
    pub fn watched(&self, file: &str) { if let Ok(f) = fs::File::options().append(true).open(self.film_path(file)) { let _ = f.set_modified(std::time::SystemTime::now()); } }

    pub fn paper_path(&self, file: &str) -> PathBuf { self.root.join("papers").join(file) }

    pub fn image_path(&self, file: &str) -> PathBuf { self.root.join("images").join(file) }

    /// Every page, oldest first, and a line for each file that couldn't be read (left as it is).
    pub fn load(&self) -> (Vec<Page>, Vec<String>) {
        let (mut pages, mut bad) = (Vec::new(), Vec::new());
        let dir = match fs::read_dir(self.root.join("pages")) {
            Ok(d) => d,
            Err(e) => return (pages, vec![format!("Can't read the pages folder: {e}")]),
        };
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let page = fs::read(&path).map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<Page>(&b).map_err(|e| e.to_string()));
            match page {
                Ok(p) => pages.push(p),
                Err(e) => bad.push(format!("Can't read {}: {e}", path.display())),
            }
        }
        let views: BTreeMap<Id, Cam> = fs::read(self.root.join("views.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for p in &mut pages { if let Some(c) = views.get(&p.id) { p.cam = *c; } }
        pages.sort_by_key(|p| (p.created, p.id));
        (pages, bad)
    }

    #[cfg(test)]
    pub fn save(&self, page: &Page) -> io::Result<()> { self.put(page.id, &serde_json::to_vec(page)?) }

    /// Puts a page on disk in place of the one there, which is kept as history now and then.
    pub fn put(&self, id: Id, json: &[u8]) -> io::Result<()> {
        let path = self.page_path(id);
        self.keep_past(id, &path);
        swap(&path, json)
    }

    /// Where each page was last looked at. Kept out of the pages, so panning doesn't write them.
    pub fn save_views(&self, pages: &[Page]) -> io::Result<()> {
        let all: BTreeMap<Id, Cam> = pages.iter().filter(|p| p.cam.z > 0.0).map(|p| (p.id, p.cam)).collect();
        swap(&self.root.join("views.json"), &serde_json::to_vec(&all)?)
    }

    /// Settings, or the usual ones when there are none to read.
    pub fn prefs(&self) -> Prefs {
        fs::read(self.root.join("prefs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_prefs(&self, p: &Prefs) -> io::Result<()> { swap(&self.root.join("prefs.json"), &serde_json::to_vec(p)?) }

    pub fn root(&self) -> &Path { &self.root }

    /// My own themes, by name, and a line for each file that isn't one.
    pub fn themes(&self) -> (Vec<Theme>, Vec<String>) {
        let (mut all, mut bad) = (Vec::new(), Vec::new());
        for path in fs::read_dir(self.root.join("themes")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
            match fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Theme::read(&t, &id)) {
                Ok(v) => all.extend(v.into_iter().enumerate().map(|(i, t)| Theme { id: if i == 0 { id.clone() } else { format!("{id}#{i}") }, ..t })),
                Err(e) => bad.push(format!("Can't use the theme in {}: {e}", path.display())),
            }
        }
        all.sort_by_key(|t: &Theme| t.name.to_lowercase());
        (all, bad)
    }

    fn theme_path(&self, id: &str) -> PathBuf { self.root.join("themes").join(format!("{id}.json")) }

    pub fn save_theme(&self, t: &Theme) -> io::Result<()> {
        let path = self.theme_path(&t.id);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, t.json())?;
        fs::rename(tmp, path)
    }

    pub fn delete_theme(&self, id: &str) -> io::Result<()> {
        let bin = self.root.join("deleted");
        fs::create_dir_all(&bin)?;
        fs::rename(self.theme_path(id), bin.join(format!("theme-{id}.json")))
    }

    pub fn delete_plugin(&self, id: &str) -> io::Result<()> {
        let bin = self.root.join("deleted");
        fs::create_dir_all(&bin)?;
        fs::rename(crate::plug::path(&self.plugins(), id), bin.join(format!("plugin-{id}.js")))
    }

    fn past_dir(&self, id: Id) -> PathBuf { self.root.join("history").join(id.to_string()) }

    /// Keeps the page as it is on disk, about to be written over, when the last one kept is ten
    /// minutes old. It's a second name for the same file, so it costs nothing to do.
    fn keep_past(&self, id: Id, path: &Path) {
        const APART: i64 = 10 * 60_000;
        let all = self.past(id);
        let Some(when) = fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64) else { return };
        if all.first().is_some_and(|last| when - last < APART) { return; }
        let dir = self.past_dir(id);
        if fs::create_dir_all(&dir).is_err() || fs::hard_link(path, dir.join(format!("{when}.json"))).is_err() { return; }
        for old in thinned(&[&[when][..], &all].concat(), now_ms()) { let _ = fs::remove_file(dir.join(format!("{old}.json"))); }
    }

    /// When the page was kept, newest first.
    pub fn past(&self, id: Id) -> Vec<i64> {
        let mut all: Vec<i64> = fs::read_dir(self.past_dir(id)).into_iter().flatten().flatten().filter_map(|e| e.path().file_stem()?.to_str()?.parse().ok()).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    pub fn past_page(&self, id: Id, when: i64) -> Result<Page, String> {
        fs::read(self.past_dir(id).join(format!("{when}.json"))).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    }

    /// Pages that were deleted and can still be read, the last one first, with when.
    pub fn deleted(&self) -> Vec<(i64, Page)> {
        let mut all: Vec<(i64, Page)> = fs::read_dir(self.root.join("deleted")).into_iter().flatten().flatten().filter_map(|e| {
            let id: Id = e.path().file_stem()?.to_str()?.parse().ok()?;
            let p: Page = serde_json::from_slice(&fs::read(e.path()).ok()?).ok()?;
            let when = e.metadata().ok()?;
            // Moving a file leaves its own time alone. On Unix the move shows in the other one.
            #[cfg(unix)]
            let when = std::os::unix::fs::MetadataExt::ctime(&when) * 1000;
            #[cfg(not(unix))]
            let when = when.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
            (p.id == id).then_some((when, p))
        }).collect();
        all.sort_by_key(|p| std::cmp::Reverse(p.0));
        all
    }

    /// Puts a deleted page back among the others.
    pub fn undelete(&self, id: Id) -> io::Result<()> {
        if self.page_path(id).exists() { return Err(io::Error::other("that page is already back")); }
        fs::rename(self.root.join("deleted").join(format!("{id}.json")), self.page_path(id))
    }

    /// Adds one answer to the list of every card I've reviewed.
    pub fn log_review(&self, r: &Review) -> io::Result<()> {
        let mut f = fs::File::options().create(true).append(true).open(self.root.join("reviews.log"))?;
        writeln!(f, "{}", r.line())
    }

    /// Many at once, from somewhere else.
    pub fn log_reviews(&self, all: &[Review]) -> io::Result<()> {
        if all.is_empty() { return Ok(()); }
        let t: String = all.iter().map(|r| r.line() + "\n").collect();
        fs::File::options().create(true).append(true).open(self.root.join("reviews.log"))?.write_all(t.as_bytes())
    }

    /// Every answer, first to last. They can be out of order in the file once other computers' are in it.
    pub fn reviews(&self) -> Vec<Review> {
        let mut all: Vec<Review> = fs::read_to_string(self.root.join("reviews.log")).map(|t| t.lines().filter_map(Review::read).collect()).unwrap_or_default();
        all.sort_by_key(|r| r.at);
        all
    }

    /// Adds a stretch of work to the list of them.
    pub fn log_focus(&self, s: &crate::focus::Stretch) -> io::Result<()> {
        writeln!(fs::File::options().create(true).append(true).open(self.root.join("focus.log"))?, "{}", s.line())
    }
    pub fn focus(&self) -> Vec<crate::focus::Stretch> { fs::read_to_string(self.root.join("focus.log")).map(|t| t.lines().filter_map(crate::focus::Stretch::read).collect()).unwrap_or_default() }

    /// Moves the page's file to `deleted/`, where it can be brought back by hand.
    pub fn delete(&self, id: Id) -> io::Result<()> {
        let bin = self.root.join("deleted");
        fs::create_dir_all(&bin)?;
        match fs::rename(self.page_path(id), bin.join(format!("{id}.json"))) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }

    /// Brings a video in, so the page still has it when the original moves. On the same disk that
    /// takes no time or room: it's a second name for the same file. Otherwise it's still to be
    /// copied. Returns its file name and whether it's there.
    pub fn import_film(&self, from: &Path) -> io::Result<(String, bool)> {
        let ext = from.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
        let file = format!("{}.{ext}", new_id());
        // Not of a link, which would be a second name for the link.
        let linked = fs::hard_link(fs::canonicalize(from)?, self.media_path(&file)).is_ok();
        Ok((file, linked))
    }

    pub fn copy_film(&self, from: &Path, file: &str) -> io::Result<()> {
        let part = self.media_path(&format!("{file}.part"));
        fs::copy(from, &part)?;
        fs::rename(part, self.media_path(file))
    }
}

/// One answer: when, on which page, how it was graded (1 is again, 4 is easy), and how many days
/// the card had been left before it. Then which card, and how long it really was. Answers from
/// before those were kept have 0 for the card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Review { pub at: i64, pub page: Id, pub grade: u8, pub days: f32, pub card: u64, pub since: f32 }

impl Review {
    pub fn read(l: &str) -> Option<Review> {
        let mut p = l.split(' ');
        Some(Review { at: p.next()?.parse().ok()?, page: p.next()?.parse().ok()?, grade: p.next()?.parse().ok()?, days: p.next()?.parse().ok()?, card: p.next().and_then(|v| v.parse().ok()).unwrap_or(0), since: p.next().and_then(|v| v.parse().ok()).unwrap_or(0.0) })
    }
    pub fn line(&self) -> String { format!("{} {} {} {} {} {}", self.at, self.page, self.grade, self.days, self.card, self.since) }
}

/// Each card's answers in order, for fitting.
pub fn histories(all: &[Review]) -> Vec<crate::srs::History> {
    let mut by: BTreeMap<u64, Vec<&Review>> = BTreeMap::new();
    for r in all.iter().filter(|r| r.card != 0) { by.entry(r.card).or_default().push(r); }
    by.into_values().map(|mut v| {
        v.sort_by_key(|r| r.at);
        v.iter().enumerate().map(|(i, r)| (if i == 0 { 0.0 } else { (r.at - v[i - 1].at) as f32 / 86_400_000.0 }, r.grade)).collect()
    }).collect()
}

/// Which kept versions to let go of: all are kept for a day, then one a day for two months, then one
/// a month. `all` is newest first.
fn thinned(all: &[i64], now: i64) -> Vec<i64> {
    const DAY: i64 = 86_400_000;
    let mut seen = std::collections::HashSet::new();
    all.iter().copied().filter(|t| {
        let age = now - t;
        age > DAY && !seen.insert(if age < 60 * DAY { (0, t / DAY) } else { (1, t / (30 * DAY)) })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Shape, Style};
    use std::rc::Rc;

    #[test]
    fn pages_survive_a_round_trip_and_a_broken_file_is_kept() {
        let root = std::env::temp_dir().join(format!("canvas-store-{}", new_id()));
        let store = Store::at(&root).unwrap();
        let mut page = Page::new("Series");
        page.note = "$\\sum_n 1/n^2$".into();
        page.shapes.push(Rc::new(Shape::new(Kind::Math { src: "e^x".into() }, 1.0, 2.0, 0.0, 0.0, Style::default())));
        store.save(&page).unwrap();
        fs::write(root.join("pages/broken.json"), "{").unwrap();

        let (pages, bad) = store.load();
        assert_eq!((pages.len(), bad.len()), (1, 1));
        assert_eq!((&pages[0].title, &pages[0].note), (&page.title, &page.note));
        assert_eq!(pages[0].shapes[0].kind, page.shapes[0].kind);
        assert!(root.join("pages/broken.json").exists());

        store.delete(page.id).unwrap();
        assert!(store.load().0.is_empty());
        assert!(root.join(format!("deleted/{}.json", page.id)).exists());
        fs::remove_dir_all(root).unwrap();
    }
}
