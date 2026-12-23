//! The same pages on every computer, through a folder something else carries about (Dropbox,
//! Syncthing, a USB stick) or a Git repository. Both sides are compared with how they were when they
//! last agreed, so it's known which one changed. Nothing is ever merged away: when a page changed on
//! both, the later one stays and the other is kept as a page beside it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use rune::{El, FileDialogOptions, TextEdit, Tx, col, el, row, text, text_input};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::App;
use crate::model::*;
use crate::settings::button;
use crate::store::{Review, Store};
use crate::theme::*;
use crate::web::News;

type R<T> = Result<T, String>;
fn odd(e: impl std::fmt::Display) -> String { e.to_string() }

/// Where my pages are kept in step with.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Place { Folder(PathBuf), Git(String) }

impl Place {
    /// A folder, or a repository when that's what it looks like.
    pub fn read(t: &str) -> Option<Place> {
        let t = t.trim();
        if t.is_empty() || t.starts_with('-') { return None; }
        let bare = |p: &Path| p.join("HEAD").is_file() && p.join("objects").is_dir();
        let far = ["https://", "http://", "ssh://", "git://", "file://"].iter().any(|s| t.starts_with(s)) || t.split_once(':').is_some_and(|(a, _)| a.contains('@') && !a.contains('/'));
        if far || t.ends_with(".git") || bare(Path::new(t)) { return Some(Place::Git(t.to_owned())); }
        std::path::absolute(t).ok().map(Place::Folder)
    }
    pub fn name(&self) -> String { match self { Place::Folder(p) => p.display().to_string(), Place::Git(u) => u.split_once("://").and_then(|(a, b)| b.split_once('@').map(|(_, h)| format!("{a}://{h}"))).unwrap_or_else(|| u.clone()) } }
}

/// How the two sides were when they last agreed.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    place: Option<Place>,
    /// Which folder it was, by the mark left in it.
    mark: String,
    files: BTreeMap<String, u64>,
    /// What each file came to, by its size and time, so it isn't read again when it hasn't changed.
    seen: HashMap<String, (u64, u64, u64)>,
}

const MARK: &str = "canvas-sync.json";
/// Files that are only ever added. Each has a name of its own, so the same name is the same file.
const ADDED: [&str; 3] = ["images", "media", "papers"];
/// The biggest file a Git host is sure to take.
const GIT_MOST: u64 = 95 << 20;

/// Something to change here.
#[derive(Debug)]
pub enum Change { Page(Id, Vec<u8>), Gone(Id), Reviews(Vec<Review>), Time(Vec<crate::focus::Stretch>), Looks }

#[derive(Default, Debug, PartialEq, Clone)]
pub struct Report { pub up: usize, pub down: usize, pub copies: usize, pub waiting: usize, pub big: Vec<String> }

impl Report {
    pub fn say(&self) -> String {
        let mut v = Vec::new();
        let many = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
        if self.down > 0 { v.push(format!("{} came in", many(self.down))); }
        if self.up > 0 { v.push(format!("{} went out", many(self.up))); }
        let mut t = if v.is_empty() { "Everything is in step".to_owned() } else { v.join(", ") };
        if self.copies > 0 { t.push_str(&format!(". {} changed on both sides, so the earlier version is kept beside it", if self.copies == 1 { "1 page".into() } else { format!("{} pages", self.copies) })); }
        if let [f, ..] = &self.big[..] { t.push_str(&format!(". {} too big for Git and stayed here", if self.big.len() == 1 { format!("{f} is") } else { format!("{} files are", self.big.len()) })); }
        t
    }
}

/// The same on every computer and in every version.
fn hash(b: &[u8]) -> u64 { b.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)) }

fn put(to: &Path, b: &[u8]) -> R<()> {
    if let Some(d) = to.parent() { fs::create_dir_all(d).map_err(odd)?; }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let mut f = fs::File::create(&part).map_err(odd)?;
    f.write_all(b).and_then(|()| f.sync_all()).map_err(odd)?;
    fs::rename(&part, to).map_err(odd)
}

fn bring(from: &Path, to: &Path) -> R<()> {
    if let Some(d) = to.parent() { fs::create_dir_all(d).map_err(odd)?; }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    fs::copy(from, &part).map_err(|e| format!("couldn't copy {}: {e}", from.display()))?;
    fs::rename(&part, to).map_err(odd)
}

/// Every file on one side with what it comes to. A link isn't followed: it could lead anywhere.
fn scan(root: &Path, side: &str, seen: &mut HashMap<String, (u64, u64, u64)>) -> R<BTreeMap<String, u64>> {
    let mut out = BTreeMap::new();
    let now = std::time::SystemTime::now();
    for dir in ["pages", "themes", "plugins"].iter().chain(&ADDED) {
        let at = root.join(dir);
        if !fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) { continue; }
        for e in fs::read_dir(&at).map_err(|e| format!("can't read {}: {e}", at.display()))? {
            let e = e.map_err(odd)?;
            let Ok(name) = e.file_name().into_string() else { continue };
            let m = e.metadata().map_err(odd)?;
            let fits = match *dir { "pages" => name.strip_suffix(".json").is_some_and(|n| n.parse::<Id>().is_ok()), "themes" => name.ends_with(".json"), "plugins" => name.ends_with(".js"), _ => !name.ends_with(".tmp") };
            if !m.is_file() || name.starts_with('.') || name.ends_with(".part") || !fits { continue; }
            let rel = format!("{dir}/{name}");
            if ADDED.contains(dir) { out.insert(rel, m.len()); continue; }
            let when = m.modified().ok();
            let t = when.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            let key = format!("{side}{rel}");
            let h = match seen.get(&key) { Some(&(s, at, h)) if s == m.len() && at == t => h, _ => hash(&fs::read(e.path()).map_err(|e| format!("can't read {rel}: {e}"))?) };
            // One changed this moment could change again within the same tick of the clock.
            if when.is_some_and(|t| now.duration_since(t).is_ok_and(|d| d.as_secs() > 2)) { seen.insert(key, (m.len(), t, h)); } else { seen.remove(&key); }
            out.insert(rel, h);
        }
    }
    Ok(out)
}

/// A page without what changes by only reviewing or looking at it.
fn gist(b: &[u8]) -> Option<Value> {
    let mut v: Value = serde_json::from_slice(b).ok()?;
    let o = v.as_object_mut()?;
    for k in ["reviews", "cam", "edited", "flow"] { o.remove(k); }
    for s in o.get_mut("shapes")?.as_array_mut()? { for k in ["Card", "Hide"] { if let Some(c) = s["kind"].get_mut(k).and_then(Value::as_object_mut) { c.remove("sched"); } } }
    Some(v)
}

/// A page kept beside the one that won.
type Kept = (Id, Vec<u8>);

/// Gives a page each card's schedule from the other when that one was reviewed later.
fn learn(p: &mut Page, from: &Page) {
    let later = |a: &crate::srs::Sched, b: &crate::srs::Sched| b.due != 0 && (a.due == 0 || b.seen() > a.seen());
    for s in &mut p.shapes {
        if let Some(a) = s.sched() && let Some(b) = from.shapes.iter().find(|o| o.id == s.id).and_then(|o| o.sched()) && later(&a, &b) { Rc::make_mut(s).set_sched(b); }
    }
    for (k, b) in &from.reviews { if p.reviews.get(k).is_none_or(|a| later(a, b)) { p.reviews.insert(k.clone(), *b); } }
}

/// One page out of two that both changed, and the other as a page of its own when it says something else.
fn both(a: &[u8], b: &[u8]) -> R<(Vec<u8>, Option<Kept>)> {
    let read = |b: &[u8]| serde_json::from_slice::<Page>(b).map_err(odd);
    let (pa, pb) = match (read(a), read(b)) { (Ok(a), Ok(b)) => (a, b), (Ok(_), Err(_)) => return Ok((a.to_vec(), None)), (Err(_), Ok(_)) => return Ok((b.to_vec(), None)), (Err(e), _) => return Err(e) };
    // Which of the two comes first is the same whichever computer looks.
    let ((mut p, _), (q, qb)) = if (pa.edited, hash(a)) >= (pb.edited, hash(b)) { ((pa, a), (pb, b)) } else { ((pb, b), (pa, a)) };
    learn(&mut p, &q);
    let same = gist(a) == gist(b);
    let main = serde_json::to_vec(&p).map_err(odd)?;
    if same || q.note.trim().is_empty() && q.shapes.is_empty() { return Ok((main, None)); }
    let mut c = q;
    // Made from what's in it, so both computers make the same copy, and only once.
    c.id = hash(&serde_json::to_vec(&gist(qb)).map_err(odd)?) >> 12 | 1 << 52;
    let day = jiff::Timestamp::from_millisecond(c.edited).map_err(odd)?.strftime("%-d %b").to_string();
    c.title = format!("{} (from {day}, before both changed)", crate::side::title_of(&c));
    c.pinned = false;
    let id = c.id;
    Ok((main, Some((id, serde_json::to_vec(&c).map_err(odd)?))))
}

fn mark_of(there: &Path) -> Option<String> { serde_json::from_slice::<Value>(&fs::read(there.join(MARK)).ok()?).ok()?["id"].as_str().map(str::to_owned) }

/// Lines on either side that the other hasn't got, for the lists that only grow.
fn logs(store: &Store, there: &Path, r: &mut Report, changes: &mut Vec<Change>) -> R<Vec<(PathBuf, Vec<u8>)>> {
    let mut out = Vec::new();
    for name in ["reviews.log", "focus.log"] {
        let read = |p: &Path| match fs::read_to_string(p.join(name)) { Ok(t) => Ok(t), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()), Err(e) => Err(format!("can't read {name}: {e}")) };
        let (a, b) = (read(store.root())?, read(there)?);
        let (mine, theirs): (HashSet<&str>, HashSet<&str>) = (a.lines().collect(), b.lines().collect());
        let new: Vec<&str> = b.lines().filter(|l| !mine.contains(l)).collect();
        if !new.is_empty() {
            r.down += 1;
            changes.push(if name == "reviews.log" { Change::Reviews(new.iter().filter_map(|l| Review::read(l)).collect()) } else { Change::Time(new.iter().filter_map(|l| crate::focus::Stretch::read(l)).collect()) });
        }
        if a.lines().any(|l| !theirs.contains(l)) {
            let mut all: Vec<&str> = mine.union(&theirs).copied().filter(|l| !l.is_empty()).collect();
            all.sort_by_key(|l| (l.split(' ').next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0), *l));
            out.push((there.join(name), (all.join("\n") + "\n").into_bytes()));
        }
    }
    Ok(out)
}

/// Brings the two sides together. `apply` changes the pages here and says which it could: one being
/// typed in waits for the next time.
fn merge(store: &Store, there: &Path, st: &mut State, most: u64, apply: &mut dyn FnMut(Vec<Change>) -> HashSet<Id>) -> R<Report> {
    let here = store.root().to_owned();
    match mark_of(there) {
        Some(m) => if m != st.mark { st.files.clear(); st.mark = m; },
        None if !st.mark.is_empty() => return Err("this isn't what was there last time. Choose it again to start afresh".into()),
        None => { st.files.clear(); st.mark = format!("{:x}", new_id()); put(&there.join(MARK), serde_json::json!({ "id": st.mark, "about": "Canvas keeps pages in step through this folder" }).to_string().as_bytes())?; }
    }
    let mut r = Report::default();
    let (mine, theirs) = (scan(&here, "h/", &mut st.seen)?, scan(there, "t/", &mut st.seen)?);
    let all: std::collections::BTreeSet<&String> = mine.keys().chain(theirs.keys()).chain(st.files.keys()).collect();
    let mut changes: Vec<Change> = Vec::new();
    let mut out: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let mut agreed: Vec<(String, Option<u64>)> = Vec::new();
    let mut looks = false;
    let of = |rel: &str| rel.strip_prefix("pages/").and_then(|n| n.strip_suffix(".json")).and_then(|n| n.parse::<Id>().ok());
    for rel in all {
        let (l, t, b) = (mine.get(rel).copied(), theirs.get(rel).copied(), st.files.get(rel).copied());
        if l == t { agreed.push((rel.clone(), l)); continue; }
        if ADDED.iter().any(|d| rel.starts_with(&format!("{d}/"))) {
            // The longer of two is the whole one: the other is still being copied by something.
            if t > l { bring(&there.join(rel), &here.join(rel))?; r.down += 1; }
            else if l.unwrap_or(0) > most { r.big.push(rel.rsplit('/').next().unwrap_or_default().to_owned()); }
            else { bring(&here.join(rel), &there.join(rel))?; r.up += 1; }
            continue;
        }
        let page = of(rel);
        let read = |root: &Path| fs::read(root.join(rel)).map_err(|e| format!("can't read {rel}: {e}"));
        // Something else may still be writing it. Half a page isn't taken for one.
        let whole = |b: &[u8]| page.is_none() || serde_json::from_slice::<Page>(b).is_ok_and(|p| Some(p.id) == page);
        let take = if l == b { true } else if t == b { false } else if l.is_none() { true } else if t.is_none() { false } else {
            let (x, y) = (read(&here)?, read(there)?);
            if !whole(&y) { r.waiting += 1; continue; }
            if let Some(id) = page {
                let (main, copy) = both(&x, &y)?;
                let h = hash(&main);
                if l != Some(h) { changes.push(Change::Page(id, main.clone())); r.down += 1; }
                if t != Some(h) { out.push((rel.clone(), Some(main))); r.up += 1; }
                agreed.push((rel.clone(), Some(h)));
                if let Some((c, b)) = copy {
                    let rel = format!("pages/{c}.json");
                    r.copies += 1;
                    if !mine.contains_key(&rel) { changes.push(Change::Page(c, b.clone())); }
                    if !theirs.contains_key(&rel) { agreed.push((rel.clone(), Some(hash(&b)))); out.push((rel, Some(b))); }
                }
                continue;
            }
            // A theme or plugin: the later one stays, the other goes with what's been deleted.
            let when = |root: &Path| fs::metadata(root.join(rel)).and_then(|m| m.modified()).ok();
            let theirs = when(there) > when(&here);
            put(&here.join("deleted").join(format!("{}-{}", new_id(), rel.rsplit('/').next().unwrap_or_default())), if theirs { &x } else { &y })?;
            theirs
        };
        match (take, page) {
            (true, Some(id)) => match t {
                Some(h) => { let b = read(there)?; if !whole(&b) { r.waiting += 1; continue; } changes.push(Change::Page(id, b)); agreed.push((rel.clone(), Some(h))); r.down += 1; }
                None => { changes.push(Change::Gone(id)); agreed.push((rel.clone(), None)); r.down += 1; }
            },
            (true, None) => {
                if t.is_some() { put(&here.join(rel), &read(there)?)?; } else { let _ = fs::create_dir_all(here.join("deleted")); let _ = fs::rename(here.join(rel), here.join("deleted").join(rel.replace('/', "-"))); }
                (looks, r.down) = (true, r.down + 1);
                agreed.push((rel.clone(), t));
            }
            (false, _) => { out.push((rel.clone(), if l.is_some() { Some(read(&here)?) } else { None })); agreed.push((rel.clone(), l)); r.up += 1; }
        }
    }
    let (gone, have) = (changes.iter().filter(|c| matches!(c, Change::Gone(_))).count(), mine.keys().filter(|k| of(k).is_some()).count());
    if gone > 5 && gone * 2 > have { return Err(format!("{gone} of my {have} pages are missing there, so nothing was changed. Choose it again to put them back")); }
    if looks { changes.push(Change::Looks); }
    let grown = logs(store, there, &mut r, &mut changes)?;
    // Pages here first: one that has to wait mustn't go out half merged either.
    let wanted: HashSet<Id> = changes.iter().filter_map(|c| match c { Change::Page(id, _) | Change::Gone(id) => Some(*id), _ => None }).collect();
    let done = if changes.is_empty() { HashSet::new() } else { apply(changes) };
    let held = |rel: &str| of(rel).is_some_and(|id| wanted.contains(&id) && !done.contains(&id));
    for (rel, b) in out {
        if held(&rel) { continue; }
        let to = there.join(&rel);
        // It changed while this was going on: that's for the next time.
        let now = fs::read(&to).ok().map(|b| hash(&b));
        if now != theirs.get(&rel).copied() { r.waiting += 1; agreed.retain(|a| a.0 != rel); continue; }
        match b { Some(b) => put(&to, &b)?, None => fs::remove_file(&to).map_err(odd)? }
    }
    for (to, b) in grown { put(&to, &b)?; r.up += 1; }
    r.waiting += wanted.difference(&done).count();
    for (rel, h) in agreed { if held(&rel) { continue; } match h { Some(h) => { st.files.insert(rel, h); } None => { st.files.remove(&rel); } } }
    let live: HashSet<String> = mine.keys().map(|k| format!("h/{k}")).chain(theirs.keys().map(|k| format!("t/{k}"))).collect();
    st.seen.retain(|k, _| live.contains(k));
    Ok(r)
}

// Git.
