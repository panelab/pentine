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
        None => { st.files.clear(); st.mark = format!("{:x}", new_id()); put(&there.join(MARK), serde_json::json!({ "id": st.mark, "about": "Pentine keeps pages in step through this folder" }).to_string().as_bytes())?; }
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

fn git(dir: &Path, args: &[&str]) -> R<String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).args(["-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", "-c", "core.symlinks=false", "-c", "gc.auto=50"]).args(args)
        // Nothing can be asked with no terminal to ask in.
        .env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if std::env::var_os("GIT_SSH_COMMAND").is_none() { c.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes -oConnectTimeout=20"); }
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] { c.env_remove(k); }
    let mut child = c.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "Git isn't installed".into() } else { odd(e) })?;
    let read = |s: Option<Box<dyn Read + Send>>| std::thread::spawn(move || { let mut t = Vec::new(); if let Some(mut s) = s { let _ = s.read_to_end(&mut t); } String::from_utf8_lossy(&t).into_owned() });
    let (o, e) = (read(child.stdout.take().map(|s| Box::new(s) as _)), read(child.stderr.take().map(|s| Box::new(s) as _)));
    let from = Instant::now();
    let how = loop {
        if let Some(s) = child.try_wait().map_err(odd)? { break s; }
        if from.elapsed() > Duration::from_secs(900) { let _ = child.kill(); let _ = child.wait(); return Err("Git took too long".into()); }
        std::thread::sleep(Duration::from_millis(if from.elapsed().as_millis() < 200 { 4 } else { 50 }));
    };
    let (o, e) = (o.join().unwrap_or_default(), e.join().unwrap_or_default());
    if how.success() { return Ok(o.trim().to_owned()); }
    let line = e.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:")).find(|l| l.starts_with("fatal:") || l.starts_with("error:") || l.contains("rejected")).or(e.lines().last()).unwrap_or("it failed");
    // An address can have a password in it.
    let line = line.split(' ').map(|w| if w.contains("://") && w.contains('@') { "the repository" } else { w }).collect::<Vec<_>>().join(" ");
    Err(format!("Git: {}", line.trim_start_matches("fatal: ").trim_start_matches("error: ")))
}

fn through_git(store: &Store, url: &str, st: &mut State, apply: &mut dyn FnMut(Vec<Change>) -> HashSet<Id>) -> R<Report> {
    let dir = store.root().join("git");
    if dir.join(".git").is_dir() && git(&dir, &["config", "remote.origin.url"]).ok().as_deref() != Some(url) { fs::remove_dir_all(&dir).map_err(odd)?; }
    if !dir.join(".git").is_dir() {
        fs::create_dir_all(&dir).map_err(odd)?;
        git(&dir, &["init", "-q", "-b", "main"])?;
        git(&dir, &["config", "remote.origin.url", url])?;
        git(&dir, &["config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"])?;
    }
    let mut sum = Report::default();
    for _ in 0..5 {
        git(&dir, &["fetch", "-q", "--prune", "origin"])?;
        // Its own main branch, or whatever it has when that's called something else.
        let heads = git(&dir, &["for-each-ref", "--format=%(refname:short)", "refs/remotes/origin"])?;
        let heads: Vec<&str> = heads.lines().filter_map(|h| h.strip_prefix("origin/")).filter(|h| *h != "HEAD").collect();
        let b = ["main", "master"].into_iter().find(|b| heads.contains(b)).or(heads.first().copied()).unwrap_or("main").to_owned();
        if heads.is_empty() { let _ = git(&dir, &["rm", "-rfq", "--cached", "."]); } else { git(&dir, &["reset", "-q", "--hard", &format!("origin/{b}")])?; }
        git(&dir, &["clean", "-fdq"])?;
        // Nothing's agreed until it's been taken in there. Noted down any sooner, a page of mine that
        // was turned away would look deleted there on the next try.
        let mut agreed = st.clone();
        let r = merge(store, &dir, &mut agreed, GIT_MOST, apply)?;
        sum = Report { up: r.up, down: sum.down + r.down, copies: sum.copies.max(r.copies), ..r };
        git(&dir, &["add", "-A"])?;
        if git(&dir, &["status", "--porcelain"])?.is_empty() && !heads.is_empty() { *st = agreed; return Ok(sum); }
        let who = if git(&dir, &["config", "user.email"]).is_ok_and(|e| !e.is_empty()) { &[][..] } else { &["-c", "user.name=Pentine", "-c", "user.email=pentine@localhost"][..] };
        git(&dir, &[who, &["commit", "-q", "--allow-empty", "-m", &format!("Pentine: {} {}", r.up, if r.up == 1 { "file" } else { "files" })]].concat())?;
        match git(&dir, &["push", "-q", "origin", &format!("HEAD:refs/heads/{b}")]) {
            Ok(_) => { *st = agreed; return Ok(sum); }
            // Another computer got there first. What it sent is brought in, and this tried again.
            Err(e) if ["rejected", "fetch first", "non-fast-forward", "cannot lock ref", "failed to push"].iter().any(|w| e.contains(w)) => {}
            Err(e) => return Err(e),
        }
    }
    Err("other computers kept getting there first. It will be tried again".into())
}

/// Brings my pages and a place into step.
pub fn run(store: &Store, place: &Place, apply: &mut dyn FnMut(Vec<Change>) -> HashSet<Id>) -> R<Report> {
    let at = store.root().join("sync.json");
    let mut st: State = fs::read(&at).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if st.place.as_ref() != Some(place) { st = State { place: Some(place.clone()), ..State::default() }; }
    let r = match place {
        Place::Folder(p) => {
            if !p.is_dir() { return Err(format!("there's no folder {}. Is its drive plugged in?", p.display())); }
            let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a.starts_with(&b) || b.starts_with(&a));
            if same(p, store.root()) { return Err("that's where Pentine keeps its own files. Choose another folder".into()); }
            merge(store, p, &mut st, u64::MAX, apply)?
        }
        Place::Git(u) => through_git(store, u, &mut st, apply)?,
    };
    put(&at, &serde_json::to_vec(&st).map_err(odd)?)?;
    Ok(r)
}

/// Forgets how things were, so the next time nothing on either side counts as deleted.
pub fn afresh(store: &Store) { let _ = fs::remove_file(store.root().join("sync.json")); }

/// Changes the files themselves, for when there's no app on screen.
pub fn on_disk(store: &Store, all: Vec<Change>) -> HashSet<Id> {
    let mut done = HashSet::new();
    for c in all { match c {
        Change::Page(id, b) => if store.put(id, &b).is_ok() { done.insert(id); },
        Change::Gone(id) => if store.delete(id).is_ok() { done.insert(id); },
        Change::Reviews(r) => { let _ = store.log_reviews(&r); }
        Change::Time(t) => for s in &t { let _ = store.log_focus(s); },
        Change::Looks => {}
    } }
    done
}

// A copy of everything in one file.

const ALL: [&str; 6] = ["pages", "themes", "plugins", "images", "media", "papers"];

pub fn backup(store: &Store, to: &Path) -> R<usize> {
    let part = to.with_extension("part");
    let r = (|| {
        let mut z = zip::ZipWriter::new(fs::File::create(&part).map_err(odd)?);
        let how = |small: bool| zip::write::SimpleFileOptions::default().large_file(true).compression_method(if small { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored });
        let mut n = 0;
        let mut add = |rel: &str, small: bool| -> R<()> {
            let mut f = match fs::File::open(store.root().join(rel)) { Ok(f) => f, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(format!("can't read {rel}: {e}")) };
            z.start_file(rel, how(small)).map_err(odd)?;
            std::io::copy(&mut f, &mut z).map_err(odd)?;
            n += usize::from(rel.starts_with("pages/"));
            Ok(())
        };
        for rel in scan(store.root(), "", &mut HashMap::new())?.keys() { add(rel, !ADDED.iter().any(|d| rel.starts_with(d)))?; }
        for f in ["prefs.json", "views.json", "reviews.log", "focus.log"] { add(f, true)?; }
        z.finish().map_err(odd)?.sync_all().map_err(odd)?;
        Ok(n)
    })();
    if r.is_ok() { fs::rename(&part, to).map_err(odd)?; } else { let _ = fs::remove_file(&part); }
    r
}

/// Puts back what a backup has and I don't. What I've changed since is left as it is.
pub fn restore(store: &Store, from: &Path, apply: &mut dyn FnMut(Vec<Change>) -> HashSet<Id>) -> R<String> {
    let mut z = zip::ZipArchive::new(fs::File::open(from).map_err(odd)?).map_err(|_| "it isn't a backup".to_owned())?;
    let mine = scan(store.root(), "", &mut HashMap::new())?;
    let (mut changes, mut kept, mut files, mut any) = (Vec::new(), 0, 0, false);
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(odd)?;
        let Ok(rel) = f.name().map(|n| n.into_owned()) else { continue };
        let Some((dir, name)) = rel.split_once('/') else { continue };
        if !ALL.contains(&dir) || name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) { continue; }
        any = true;
        let page = name.strip_suffix(".json").and_then(|n| n.parse::<Id>().ok()).filter(|_| dir == "pages");
        if dir == "pages" && page.is_none() { continue; }
        if let Some(have) = mine.get(&rel) {
            if page.is_some() { let mut b = Vec::new(); f.read_to_end(&mut b).map_err(odd)?; kept += usize::from(hash(&b) != *have); }
            continue;
        }
        if let Some(id) = page {
            let mut b = Vec::new();
            f.take(1 << 30).read_to_end(&mut b).map_err(odd)?;
            if serde_json::from_slice::<Page>(&b).is_ok_and(|p| p.id == id) { changes.push(Change::Page(id, b)); }
        } else {
            let to = store.root().join(&rel);
            let part = store.root().join(dir).join(format!(".{name}.part"));
            let r = fs::File::create(&part).and_then(|mut o| std::io::copy(&mut f, &mut o)).and_then(|_| fs::rename(&part, &to));
            if r.is_err() { let _ = fs::remove_file(&part); }
            r.map_err(odd)?;
            files += 1;
        }
    }
    if !any { return Err("it isn't a backup of Pentine".into()); }
    let mut read = |n: &str| { let mut t = String::new(); if let Ok(f) = z.by_name(n) { let _ = f.take(1 << 30).read_to_string(&mut t); } t };
    let (reviews, time) = (read("reviews.log"), read("focus.log"));
    let had: HashSet<String> = store.reviews().iter().map(Review::line).collect();
    changes.push(Change::Reviews(reviews.lines().filter_map(Review::read).filter(|r| !had.contains(&r.line())).collect()));
    let had: HashSet<String> = store.focus().iter().map(crate::focus::Stretch::line).collect();
    changes.push(Change::Time(time.lines().filter_map(crate::focus::Stretch::read).filter(|r| !had.contains(&r.line())).collect()));
    changes.push(Change::Looks);
    let n = apply(changes).len();
    let pages = |n: usize| if n == 1 { "1 page".to_owned() } else { format!("{n} pages") };
    let mut t = if n == 0 && files == 0 { "Everything in it is here already".to_owned() } else { format!("{} and {files} other {} came back", pages(n), if files == 1 { "file" } else { "files" }) };
    if kept > 0 { t.push_str(&format!(". {} changed since, and stayed as {}", if kept == 1 { "1 page has".into() } else { format!("{kept} pages have") }, if kept == 1 { "it is" } else { "they are" })); }
    Ok(t)
}

// In the app.

#[derive(Default)]
pub struct Sync {
    /// When it's next looked at, by the window's clock.
    next: Option<f64>,
    on: bool,
    /// How the last time went, and when.
    pub last: Option<(i64, Result<Report, String>)>,
    /// Pages written since it started, which are newer than what it saw.
    pub wrote: HashSet<Id>,
    pub address: TextEdit,
}

/// Seconds after a change, and between looks for what others changed.
const SOON: f64 = 60.0;
const OFTEN: f64 = 600.0;

impl App {
    pub fn sync_with(&mut self, to: Option<Place>) {
        if let Some(s) = &self.store { afresh(s); }
        self.sync.last = None;
        self.prefer(|p| p.sync = to);
        self.sync_now();
    }

    pub fn sync_now(&mut self) {
        let (Some(store), Some(place), false) = (self.store.clone(), self.prefs.sync.clone(), self.sync.on || self.bare) else { return };
        self.save();
        if !self.dirty.is_empty() { return; }
        self.sync.on = true;
        self.sync.wrote.clear();
        self.links.wire.aside(move |say| {
            let r = run(&store, &place, &mut |all| {
                let (to, back) = channel();
                say(News::Sync(all, to));
                back.recv_timeout(Duration::from_secs(120)).unwrap_or_default()
            });
            say(News::Synced(r));
        });
    }

    /// Takes in pages from elsewhere, all but those I'm in the middle of.
    pub fn take_changes(&mut self, all: Vec<Change>, back: Option<Sender<HashSet<Id>>>) -> HashSet<Id> {
        let mut done = HashSet::new();
        let Some(store) = self.store.clone() else { return done };
        let open = self.page().id;
        let busy = self.writing.is_some() || self.editing.is_some() || self.grid.as_ref().is_some_and(|g| g.edit.is_some()) || !matches!(self.gesture, crate::app::Gesture::Idle) || self.talk.is_some();
        let mut again = false;
        for c in all {
            let mut free = |a: &App, id: Id| !(a.dirty.contains(&id) || a.sync.wrote.contains(&id) || id == open && busy) && done.insert(id);
            match c {
                Change::Page(id, b) => {
                    let Ok(mut p) = serde_json::from_slice::<Page>(&b) else { continue };
                    if !free(self, id) { continue; }
                    p.settle();
                    match self.pages.iter().position(|p| p.id == id) { Some(i) => { p.cam = self.pages[i].cam; self.pages[i] = p; again |= id == open; } None => self.pages.push(p) }
                    self.scribe.write(&store, id, b);
                }
                Change::Gone(id) => {
                    if !free(self, id) { continue; }
                    self.scribe.flush();
                    if let Err(e) = store.delete(id) { done.remove(&id); self.problem = Some(format!("Couldn't delete a page: {e}")); continue; }
                    self.pages.retain(|p| p.id != id);
                    again |= id == open;
                }
                Change::Reviews(r) => { if let Err(e) = store.log_reviews(&r) { self.problem = Some(format!("Couldn't note the answers down: {e}")); } self.reviews.extend(r); self.reviews.sort_by_key(|r| r.at); }
                Change::Time(t) => { for s in &t { let _ = store.log_focus(s); } self.focus.log.extend(t); self.focus.log.sort_by_key(|s| s.at); }
                Change::Looks => { self.themes = store.themes().0; crate::plug::set_up(Some(store.plugins()), &self.prefs.off); self.settling.set(3); }
            }
        }
        if self.pages.is_empty() { self.pages.push(Page::new("")); }
        if again || self.pages.get(self.cur).is_none_or(|p| p.id != open) {
            let i = self.pages.iter().position(|p| p.id == open).unwrap_or(0);
            let (study, tasks, settings, map) = (self.study.take(), self.tasks.take(), self.settings.take(), self.map.take());
            if again { let cam = self.pages[i].cam; self.open(i); if self.pages[i].id == open { self.set_cam(cam); } } else { self.cur = i; }
            (self.study, self.tasks, self.settings, self.map) = (study, tasks, settings, map);
        }
        if let Some(st) = &mut self.study { let here: HashSet<Id> = self.pages.iter().map(|p| p.id).collect(); st.queue.retain(|c| here.contains(&c.page)); }
        if let Some(b) = back { let _ = b.send(done.clone()); }
        done
    }

    pub fn synced(&mut self, r: Result<Report, String>) {
        self.sync.on = false;
        // The first failure is said out loud. The rest of them show in Settings.
        if let Err(e) = &r && !self.sync.last.as_ref().is_some_and(|l| l.1.is_err()) && self.settings.is_none() { self.problem = Some(format!("Couldn't sync: {e}")); }
        if let Ok(r) = &r && r.copies > 0 { self.tell_me(r.say()); }
        self.sync.last = Some((now_ms(), r));
    }

    pub fn save_backup(&mut self) {
        let (Some(store), Some(dir)) = (self.store.clone(), crate::port::downloads()) else { return };
        self.save();
        let day = crate::kanban::today();
        let to = (1..).map(|n| dir.join(if n == 1 { format!("Pentine {day}.zip") } else { format!("Pentine {day} {n}.zip") })).find(|p| !p.exists()).unwrap_or_default();
        self.say("Saving a backup");
        self.links.wire.aside(move |say| say(match backup(&store, &to) { Ok(n) => News::Said(format!("Saved {n} pages and all their files to {}", to.display())), Err(e) => News::Bad(format!("Couldn't save a backup: {e}")) }));
    }

    pub fn choose_backup(&mut self, tx: &mut Tx) {
        self.save();
        tx.open_files(FileDialogOptions { title: "Restore from a backup".into(), filters: vec![("Backups".into(), vec!["zip".into()])], ..Default::default() }, |s: &mut App, r: Result<Option<Vec<PathBuf>>, rune::FileDialogError>, _: &mut Tx| match r {
            Ok(Some(p)) => { let (Some(p), Some(store)) = (p.into_iter().next(), s.store.clone()) else { return }; s.links.wire.aside(move |say| {
                let r = restore(&store, &p, &mut |all| { let (to, back) = channel(); say(News::Sync(all, to)); back.recv_timeout(Duration::from_secs(120)).unwrap_or_default() });
                say(match r { Ok(t) => News::Said(t), Err(e) => News::Bad(format!("Couldn't restore it: {e}")) });
            }); }
            Ok(None) => {}
            Err(e) => s.problem = Some(format!("Couldn't open the file picker: {e}")),
        });
    }

    fn use_address(&mut self) {
        let t = self.sync.address.text.clone();
        match Place::read(&t) { Some(p) => { self.sync.address = TextEdit::default(); self.sync_with(Some(p)); } None => self.say("Paste a repository's address, like git@github.com:me/notes.git") }
    }
}

/// Starts it when it's due: soon after a change, and now and then for changes made elsewhere.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) {
    if s.prefs.sync.is_none() || s.store.is_none() || s.bare { return; }
    let changed = !s.dirty.is_empty();
    let next = *s.sync.next.get_or_insert(now + 3.0);
    if changed && next > now + SOON { s.sync.next = Some(now + SOON); }
    let next = s.sync.next.unwrap_or(now);
    if now < next || changed || s.sync.on { tx.wake_after(Duration::from_secs_f64((next - now).clamp(1.0, OFTEN))); return; }
    s.sync.next = Some(now + OFTEN);
    s.sync_now();
    tx.wake_after(Duration::from_secs_f64(OFTEN));
}

/// The part of Settings about it.
pub fn settings(s: &App, l: &Look) -> El {
    use crate::settings::set;
    let how = match (&s.sync.last, s.sync.on) {
        (_, true) => "Syncing now".to_owned(),
        (Some((at, Ok(r))), _) => format!("{}, {}", r.say(), crate::side::ago(*at, now_ms()).replace("now", "just now")),
        (Some((_, Err(e))), _) => format!("The last time didn't work: {e}"),
        (None, _) => "Not yet since Pentine started".into(),
    };
    let choose = |tx: &mut Tx| tx.open_folder(FileDialogOptions { title: "A folder that's synced".into(), ..Default::default() }, |s: &mut App, r: Result<Option<PathBuf>, rune::FileDialogError>, _: &mut Tx| match r {
        Ok(Some(p)) => s.sync_with(Some(Place::Folder(p))),
        Ok(None) => {}
        Err(e) => s.say(format!("Couldn't open the folder picker: {e}")),
    });
    let mut v = col().w_full();
    if let Some(p) = &s.prefs.sync {
        v = v.child(set("Sync", &format!("{}. {how}.", p.name()), row().gap(8.0)
            .child(button("sync-now", &DICE, "Sync now", l).on_press(|s: &mut App| s.sync_now()))
            .child(button("sync-off", &CLOSE, "Stop", l).on_press(|s: &mut App| { s.sync_with(None); s.say("Stopped. What's there was left as it is."); })), l));
    } else {
        v = v.child(set("Sync", "Keeps pages, cards and files the same on every computer, through a folder that Dropbox, Syncthing or a USB stick carries, or a private Git repository.",
            button("sync-folder", &FOLDER, "Choose a folder", l).on_press(move |_: &mut App, tx: &mut Tx| choose(tx)), l))
            .child(row().w_full().pb(12.0).gap(8.0).items_center()
                .child(text_input(&s.sync.address, UI).key("sync-address").label("Git repository").single_line().grow(1.0).h(32.0).px(10.0).py(7.0).radius(l.r(7.0)).fill(l.text.alpha(0.06)).color(l.text).caret(l.accent, l.accent.alpha(0.28))
                    .placeholder("Or a Git address: git@github.com:me/notes.git", l.muted).on_edit(|s: &mut App| &mut s.sync.address).on_submit(|s: &mut App, _| s.use_address()))
                .child(button("sync-git", &LINK, "Use it", l).on_press(|s: &mut App| s.use_address())))
            .child(el().w_full().h(1.0).fill(l.edge));
    }
    v.child(set("Backup", "Every page, card, picture and recording in one file, in Downloads. Restoring brings back what's missing and changes nothing else.", row().gap(8.0)
        .child(button("backup", &DOWN, "Save a backup", l).on_press(|s: &mut App| s.save_backup()))
        .child(button("restore", &UNDO, "Restore", l).on_press(|s: &mut App, tx: &mut Tx| s.choose_backup(tx))), l))
        .child(text("").font(SMALL).h(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Side(Store);
    impl Drop for Side { fn drop(&mut self) { let _ = fs::remove_dir_all(self.0.root()); } }
    fn side(n: &str) -> Side { Side(Store::at(std::env::temp_dir().join(format!("canvas-sync-{n}-{}", new_id()))).unwrap()) }
    fn say(s: &Side, id: Id, note: &str, edited: i64) -> Page {
        let mut p = s.0.load().0.into_iter().find(|p| p.id == id).unwrap_or_else(|| { let mut p = Page::new("Cells"); p.id = id; p });
        (p.note, p.edited) = (note.into(), edited);
        s.0.save(&p).unwrap();
        p
    }
    fn go(s: &Side, to: &Place) -> R<Report> { run(&s.0, to, &mut |c| on_disk(&s.0, c)) }
    fn notes(s: &Side) -> Vec<(String, String)> { let mut v: Vec<_> = s.0.load().0.into_iter().map(|p| (p.title, p.note)).collect(); v.sort(); v }

    fn in_step(to: &Place, there: &Path) {
        let (a, b) = (side("a"), side("b"));
        say(&a, 1, "one", 10);
        say(&b, 2, "two", 10);
        fs::write(a.0.image_path("p.png"), b"picture").unwrap();
        a.0.log_review(&Review { at: 5, page: 1, grade: 3, days: 0.0, card: 9, since: 0.0 }).unwrap();
        b.0.log_review(&Review { at: 4, page: 2, grade: 3, days: 0.0, card: 8, since: 0.0 }).unwrap();
        go(&a, to).unwrap(); go(&b, to).unwrap(); go(&a, to).unwrap();
        assert_eq!(notes(&a), notes(&b));
        assert_eq!((notes(&a).len(), fs::read(b.0.image_path("p.png")).unwrap()), (2, b"picture".to_vec()));
        assert_eq!(a.0.reviews(), b.0.reviews());
        assert_eq!((go(&a, to).unwrap(), go(&b, to).unwrap()), (Report::default(), Report::default()), "nothing's left to do");

        // Changed on one side, then deleted on the other.
        say(&a, 1, "one more", 20);
        go(&a, to).unwrap(); go(&b, to).unwrap();
        assert!(notes(&b).iter().any(|n| n.1 == "one more"));
        b.0.delete(1).unwrap();
        go(&b, to).unwrap(); go(&a, to).unwrap();
        assert_eq!((notes(&a).len(), a.0.deleted().len()), (1, 1), "deleted there, and still in the bin here");

        // Changed on both: the later stays and the other is kept, the same way on each side.
        say(&a, 2, "from a", 30);
        say(&b, 2, "from b", 40);
        go(&a, to).unwrap();
        assert_eq!(go(&b, to).unwrap().copies, 1);
        go(&a, to).unwrap(); go(&b, to).unwrap();
        assert_eq!(notes(&a), notes(&b));
        assert_eq!(notes(&a).iter().map(|n| n.1.as_str()).collect::<Vec<_>>(), ["from b", "from a"]);
        // Deleted on one side while it changed on the other: the change is worth more.
        a.0.delete(2).unwrap();
        say(&b, 2, "still wanted", 50);
        go(&a, to).unwrap(); go(&b, to).unwrap(); go(&a, to).unwrap();
        assert!(notes(&a).iter().any(|n| n.1 == "still wanted") && notes(&a) == notes(&b));
        assert!(there.exists());
    }

    #[test]
    fn two_computers_stay_in_step_through_a_folder() {
        let f = side("folder");
        let to = f.0.root().join("shared");
        fs::create_dir(&to).unwrap();
        in_step(&Place::Folder(to.clone()), &to);
        // The drive isn't in: an empty folder where it was isn't everything deleted.
        let a = side("c");
        say(&a, 1, "one", 1);
        let p = Place::Folder(to.clone());
        go(&a, &p).unwrap();
        fs::remove_dir_all(&to).unwrap();
        assert!(go(&a, &p).unwrap_err().contains("drive"));
        fs::create_dir(&to).unwrap();
        assert!(go(&a, &p).unwrap_err().contains("last time"));
        assert!(!notes(&a).is_empty());
        assert!(go(&a, &Place::Folder(a.0.root().join("pages"))).is_err(), "not into itself");
    }

    #[test]
    fn two_computers_stay_in_step_through_git() {
        let f = side("git");
        let bare = f.0.root().join("notes.git");
        assert!(Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(&bare).status().unwrap().success());
        let to = Place::read(&bare.display().to_string()).unwrap();
        assert!(matches!(to, Place::Git(_)));
        in_step(&to, &bare);
        let a = side("off");
        say(&a, 1, "one", 1);
        assert!(go(&a, &Place::Git(f.0.root().join("nowhere.git").display().to_string())).is_err());
        assert!(!a.0.root().join("sync.json").exists());
    }

    #[test]
    fn another_computer_getting_there_first_loses_nothing() {
        let f = side("race");
        let bare = f.0.root().join("notes.git");
        assert!(Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(&bare).status().unwrap().success());
        let to = Place::read(&bare.display().to_string()).unwrap();
        let (a, b, c) = (side("ra"), side("rb"), side("rc"));
        say(&a, 1, "one", 1); say(&b, 2, "two", 1); say(&c, 3, "three", 1);
        go(&a, &to).unwrap();
        // While `b` is taking in what `a` sent, `c` sends something of its own.
        let mut first = true;
        run(&b.0, &to, &mut |all| { if std::mem::take(&mut first) { go(&c, &to).unwrap(); } on_disk(&b.0, all) }).unwrap();
        go(&a, &to).unwrap(); go(&c, &to).unwrap();
        assert_eq!(notes(&b).into_iter().map(|n| n.1).collect::<Vec<_>>(), ["one", "three", "two"]);
        assert!(notes(&a) == notes(&b) && notes(&b) == notes(&c));
    }

    /// `cargo test --release sync_time -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn sync_time() {
        let (a, f) = (side("time"), side("time-to"));
        for i in 0..500u64 { let mut p = Page::new("Page"); p.id = i + 1; p.note = "Some words about it. ".repeat(100); for k in 0..100 { p.shapes.push(Rc::new(Shape::new(Kind::Note { src: format!("note {k}") }, k as f32, 0.0, 90.0, 40.0, Style::default()))); } a.0.save(&p).unwrap(); }
        let bare = f.0.root().join("n.git");
        assert!(Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(&bare).status().unwrap().success());
        for (n, to) in [("folder", Place::Folder(f.0.root().join("pages"))), ("git", Place::Git(bare.display().to_string()))] {
            for what in ["all 500 pages", "nothing new", "one page changed"] {
                if what.starts_with("one") { say(&a, 7, n, now_ms()); }
                let t = Instant::now();
                go(&a, &to).unwrap();
                println!("{n}, {what}: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }

    #[test]
    fn cards_reviewed_on_both_keep_the_later_answer_of_each() {
        let (a, b, f) = (side("ca"), side("cb"), side("cf"));
        let to = Place::Folder(f.0.root().join("pages"));
        let mut p = Page::new("Deck");
        for i in 0..2 { let mut s = Shape::new(Kind::Card { front: format!("{i}"), back: String::new(), sched: Default::default() }, 0.0, 0.0, 9.0, 9.0, Style::default()); s.id = 100 + i; p.shapes.push(Rc::new(s)); }
        a.0.save(&p).unwrap();
        go(&a, &to).unwrap(); go(&b, &to).unwrap();
        let answer = |s: &Side, i: usize, at: i64| { let mut p = s.0.load().0.remove(0); let g = crate::srs::Sched::default().graded(crate::srs::Grade::Good, at, &Default::default()); Rc::make_mut(&mut p.shapes[i]).set_sched(g); s.0.save(&p).unwrap(); };
        answer(&a, 0, 1_000_000); answer(&b, 1, 2_000_000); answer(&b, 0, 500_000);
        go(&a, &to).unwrap();
        assert_eq!(go(&b, &to).unwrap().copies, 0);
        go(&a, &to).unwrap();
        for s in [&a, &b] { let p = s.0.load().0; assert_eq!((p.len(), p[0].shapes[0].sched().unwrap().last, p[0].shapes[1].sched().unwrap().last), (1, 1_000_000, 2_000_000)); }
    }

    #[test]
    fn a_backup_brings_back_what_is_missing_and_nothing_else() {
        let (a, b) = (side("ba"), side("bb"));
        say(&a, 1, "one", 1); say(&a, 2, "two", 1);
        fs::write(a.0.media_path("m.mp4"), b"film").unwrap();
        let zip = a.0.root().join("b.zip");
        assert_eq!(backup(&a.0, &zip).unwrap(), 2);
        say(&a, 1, "one, changed", 2);
        a.0.delete(2).unwrap();
        fs::remove_file(a.0.media_path("m.mp4")).unwrap();
        assert_eq!(restore(&a.0, &zip, &mut |c| on_disk(&a.0, c)).unwrap(), "1 page and 1 other file came back. 1 page has changed since, and stayed as it is");
        assert_eq!(notes(&a).into_iter().map(|n| n.1).collect::<Vec<_>>(), ["one, changed", "two"]);
        restore(&b.0, &zip, &mut |c| on_disk(&b.0, c)).unwrap();
        assert_eq!((notes(&b).len(), fs::read(b.0.media_path("m.mp4")).unwrap()), (2, b"film".to_vec()));
        fs::write(&zip, b"no").unwrap();
        assert!(restore(&a.0, &zip, &mut |c| on_disk(&a.0, c)).is_err());
        assert_eq!(Place::read("https://me:secret@git.example/n.git").unwrap().name(), "https://git.example/n.git");
    }
}
