//! What's at a link: the title, words and picture of a website or a film, and where a film streams
//! from. Everything here runs on a thread of its own and says what it found over a channel. `curl`,
//! `yt-dlp`, `ffmpeg` and a Chromium do the work, and whatever isn't installed is done without.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{ImageLimits, Waker, probe_raster};
use serde_json::Value;

use crate::model::new_id;
use crate::store::Store;

/// A picture kept with my pages, and its size.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Picture { pub file: String, pub size: [f32; 2] }

/// What a link turned out to be.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Found {
    pub title: String,
    pub about: String,
    pub site: String,
    pub by: String,
    pub picture: Option<Picture>,
    /// It plays.
    pub film: bool,
    /// The link was to a picture and nothing else.
    pub image: bool,
    /// Nothing more is coming.
    pub done: bool,
    /// It couldn't be reached.
    pub failed: bool,
}

pub enum News {
    Link(String, Found),
    /// A plugin's code from a link.
    Plugin(Result<String, String>),
    /// A still from one of my videos.
    Still(String, Option<Picture>),
    /// Where a film streams from.
    Stream(String, Result<String, String>),
    /// How much of a film has been copied in, by its file.
    Coming(String, f32),
    /// A film's link and its copy's file, once that's there, or why it isn't.
    Copy(String, String, Result<(), String>),
    /// A big file that was copied in on the side, or why not.
    Copied(Result<(), String>),
    /// A PDF that was read in, or why not.
    Paper(Box<Result<crate::pdf::Paper, String>>),
    /// The words of a PDF, by its file.
    Words(String, Vec<crate::pdf::Leaf>),
    /// A page of one as a picture: the file, the page and how wide it was asked for, then its size.
    Shot((String, u32, u32), u32, u32, Vec<u8>),
    /// Where the dots of a map have got to, by its number.
    Map(u64, Vec<crate::model::P>),
    /// FSRS's numbers fitted to my answers, when that made it guess better.
    Fitted(Option<crate::srs::Fit>),
    /// Cards read from one of Anki's files, or why not.
    Cards(Box<Result<crate::anki::Haul, String>>),
    /// A recording that was finished: its file and how long it is.
    Taken(Result<(PathBuf, f64), String>),
    /// Handwriting that was read.
    Read(crate::script::Read),
    /// Pages from another computer, and where to say which were taken in.
    Sync(Vec<crate::sync::Change>, Sender<std::collections::HashSet<crate::model::Id>>),
    Synced(Result<crate::sync::Report, String>),
    /// Something that went wrong on the side.
    Bad(String),
    /// Something done on the side, in a line to say in passing.
    Said(String),
}

/// The way back from the threads.
pub struct Wire { send: Sender<News>, pub news: Receiver<News>, wake: Option<Waker> }

impl Default for Wire { fn default() -> Wire { let (send, news) = channel(); Wire { send, news, wake: None } } }

impl Wire {
    pub fn set_waker(&mut self, w: Waker) { self.wake = Some(w); }
    pub fn waker(&self) -> Option<Waker> { self.wake.clone() }
    /// Runs something aside. Each thing it says wakes the window, covered or not.
    pub fn aside(&self, f: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
        let (send, wake) = (self.send.clone(), self.wake.clone());
        std::thread::spawn(move || f(&|n| { let _ = send.send(n); if let Some(w) = &wake { w(); }
            if let Some(a) = crate::link::APP.get() { a.update_if(crate::app::App::roll_on); } }));
    }
}

// Links.

/// The link a piece of text is, when that's all it is. `loose` takes one without its `https://`.
pub fn link(text: &str, loose: bool) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.len() > 4000 || t.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '`' | '\\')) { return None; }
    let low = t.to_ascii_lowercase();
    let full = if low.starts_with("https://") || low.starts_with("http://") { t.to_owned() }
        else if !low.contains("://") && (loose || ["www.", "youtube.com/", "youtu.be/", "m.youtube.com/"].iter().any(|p| low.starts_with(p))) { format!("https://{t}") }
        else { return None };
    let h = host(&full);
    ((h.contains('.') && !h.starts_with('.') && !h.ends_with('.')) || h == "localhost" || h.starts_with('[')).then_some(full)
}

/// `example.com` of `https://me@www.example.com:80/x`.
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |r| r.1);
    let h = rest.split(['/', '?', '#']).next().unwrap_or("");
    let h = h.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let h = if h.starts_with('[') { h } else { h.split(':').next().unwrap_or("").to_owned() };
    h.strip_prefix("www.").unwrap_or(&h).to_owned()
}

/// On this machine or its network, where a page from elsewhere has no business pointing.
fn inside(h: &str) -> bool {
    let private = |b: u8| h.split('.').nth(1).and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| if b == 172 { (16..32).contains(&n) } else { n == 168 });
    !h.contains('.') || h.starts_with('[') || h.ends_with(".local") || h.starts_with("127.") || h.starts_with("10.") || h.starts_with("0.") || h.starts_with("169.254.")
        || (h.starts_with("192.") && private(192)) || (h.starts_with("172.") && private(172))
}

/// The id of a YouTube video.
pub fn youtube(url: &str) -> Option<String> {
    let h = host(url);
    let path = url.split_once("://")?.1.split_once('/')?.1;
    let id = match h.as_str() {
        "youtu.be" => path,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => match ["shorts/", "embed/", "live/", "v/"].iter().find_map(|p| path.strip_prefix(p)) {
            Some(p) => p,
            None => path.split_once('?')?.1.split('&').find_map(|q| q.strip_prefix("v="))?,
        },
        _ => return None,
    };
    let id = id.split(['?', '&', '/', '#']).next()?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| id.to_owned())
}

/// Where a link says to start: `t=90`, `t=1m30s` or `start=90`.
pub fn starts(url: &str) -> f64 {
    let Some(v) = url.split(['?', '&', '#']).skip(1).find_map(|q| q.strip_prefix("t=").or_else(|| q.strip_prefix("start="))) else { return 0.0 };
    let (mut all, mut n) = (0.0, String::new());
    for c in v.chars() {
        if c.is_ascii_digit() { n.push(c); continue; }
        all += n.parse::<f64>().unwrap_or(0.0) * match c { 'h' => 3600.0, 'm' => 60.0, _ => 1.0 };
        n.clear();
    }
    all + n.parse::<f64>().unwrap_or(0.0)
}

fn ends(url: &str, with: &[&str]) -> bool {
    let p = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    with.iter().any(|e| p.ends_with(e))
}
const FILMS: [&str; 4] = [".mp4", ".webm", ".mov", ".m4v"];

/// Known to play before anything's been fetched.
pub fn plays(url: &str) -> bool { youtube(url).is_some() || host(url) == "vimeo.com" || ends(url, &FILMS) }

// Fetching.

struct Said { ok: bool, code: Option<i32>, out: Vec<u8>, err: String }

/// Runs a command for no longer than `secs`, reading no more than `most` bytes.
fn run(c: &mut Command, secs: u64, most: u64) -> Option<Said> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let (out, err) = (child.stdout.take()?, child.stderr.take()?);
    let read = |r: Box<dyn Read + Send>, most: u64| std::thread::spawn(move || { let mut v = Vec::new(); let _ = r.take(most).read_to_end(&mut v); v });
    let (out, err) = (read(Box::new(out), most), read(Box::new(err), 20_000));
    let end = Instant::now() + Duration::from_secs(secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(8)),
            _ => { let _ = child.kill(); let _ = child.wait(); break None; }
        }
    };
    let ok = status.is_some_and(|s| s.success());
    Some(Said { ok, code: status.and_then(|s| s.code()), out: out.join().unwrap_or_default(), err: String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned() })
}

struct Got { body: Vec<u8>, kind: String, url: String }

/// Fetches over http or https and nothing else, or gives curl's reason.
fn get(url: &str, most: u64) -> Result<Got, i32> {
    let mut c = Command::new("curl");
    c.args(["-sSL", "--fail", "--compressed", "--globoff", "--proto", "=http,https", "--proto-redir", "=http,https", "--max-redirs", "8", "--connect-timeout", "5", "--max-time", "12",
        "-A", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36", "-H", "Accept-Language: en", "-w", "%{stderr}\n%{content_type}\n%{url_effective}", "--", url]);
    let s = run(&mut c, 14, most).ok_or(-1)?;
    // Cut short by its size, there may still be enough of it.
    if !s.ok && (s.out.len() as u64) < most { return Err(s.code.unwrap_or(-1)); }
    let mut last = s.err.lines().rev();
    let at = last.next().unwrap_or("").to_owned();
    Ok(Got { body: s.out, url: if at.starts_with("http") { at } else { url.to_owned() }, kind: last.next().unwrap_or("").to_owned() })
}

/// The code at a link, and at the raw file for one on GitHub.
pub fn code(url: &str) -> Result<String, String> {
    let at = match url.split_once("://github.com/") { Some((_, p)) if p.contains("/blob/") => format!("https://raw.githubusercontent.com/{}", p.replacen("/blob/", "/", 1)), _ if host(url) == "gist.github.com" && !url.contains("/raw") => format!("{}/raw", url.trim_end_matches('/')), _ => url.to_owned() };
    let g = get(&at, 2 << 20).map_err(|_| format!("Couldn't get it from {}", host(&at)))?;
    let t = String::from_utf8(g.body).map_err(|_| "That link isn't to a plugin".to_owned())?;
    if t.trim_start().starts_with('<') { Err("That link is to a web page, not to the plugin's file".into()) } else { Ok(t) }
}

/// Keeps a picture, when that's what the bytes are.
pub fn keep(store: &Store, bytes: &[u8]) -> Option<Picture> {
    let ext = kind_of(bytes)?;
    let size = measure(bytes)?;
    let file = format!("{}.{ext}", new_id());
    std::fs::write(store.image_path(&file), bytes).ok()?;
    Some(Picture { file, size })
}

/// What kind of picture it is, by how it starts.
pub fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes { [0x89, b'P', b'N', b'G', ..] => "png", [0xff, 0xd8, ..] => "jpg", [b'G', b'I', b'F', ..] => "gif", [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp", [b'B', b'M', ..] => "bmp", _ => return None })
}

pub fn measure(bytes: &[u8]) -> Option<[f32; 2]> {
    let r = probe_raster(bytes, ImageLimits::new()).ok()?;
    let [w, h] = r.upright_size.unwrap_or(r.encoded_size);
    (w > 0 && h > 0).then_some([w as f32, h as f32])
}

fn picture(store: &Store, url: &str) -> Option<Picture> { get(url, 24 << 20).ok().and_then(|g| keep(store, &g.body)) }

/// Reads what's at a link, saying more as it's found: words first, then the picture.
pub fn read(store: &Store, url: &str, say: &dyn Fn(Found)) {
    if let Some(id) = youtube(url) { return tube(store, url, &id, say); }
    let site = host(url);
    if ends(url, &FILMS) {
        let name = url.split(['?', '#']).next().and_then(|u| u.rsplit('/').next()).unwrap_or("Video").replace("%20", " ");
        let f = Found { title: name, site, film: true, ..Found::default() };
        say(f.clone());
        let mut c = Command::new("ffmpeg");
        c.args(["-protocol_whitelist", "https,http,tls,tcp,crypto"]);
        return say(Found { picture: still_of(store, c, url), done: true, ..f });
    }
    let got = match get(url, 3 << 20) {
        Ok(g) => g,
        // Reached, but it won't talk to curl. A browser may do better.
        Err(22 | 52 | 56 | 92) => {
            let f = Found { title: tail(url), site, ..Found::default() };
            say(f.clone());
            return say(Found { picture: shot(store, url), done: true, ..f });
        }
        Err(_) => return say(Found { title: tail(url), site, failed: true, done: true, ..Found::default() }),
    };
    if got.kind.starts_with("image/") && !got.kind.contains("svg") && let Some(p) = keep(store, &got.body).or_else(|| picture(store, url)) {
        return say(Found { title: tail(url), site, image: true, picture: Some(p), done: true, ..Found::default() });
    }
    let page = String::from_utf8_lossy(&got.body);
    let m = Meta::of(&page);
    let title = m.get(&["og:title", "twitter:title"]).or_else(|| Some(plain(page_title(&page)?))).filter(|t| !t.is_empty()).unwrap_or_else(|| tail(url));
    let name = m.get(&["og:site_name"]).filter(|n| n.chars().count() < 40).unwrap_or(site);
    let film = plays(url) || m.get(&["og:type"]).is_some_and(|t| t.starts_with("video")) || m.get(&["og:video", "og:video:url", "og:video:secure_url"]).is_some();
    let f = Found { title, about: m.get(&["og:description", "description", "twitter:description"]).unwrap_or_default().chars().take(400).collect(), site: name, by: m.get(&["author"]).filter(|a| !a.starts_with("http") && a.chars().count() < 60).unwrap_or_default(), film, ..Found::default() };
    say(f.clone());
    let here = inside(&host(url));
    let og = m.get(&["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"]).and_then(|p| join(&got.url, &p)).filter(|p| here || !inside(&host(p)));
    // A logo says less about a page than the page does.
    let p = og.and_then(|p| picture(store, &p)).filter(|p| p.size[0] >= 280.0 && p.size[1] >= 140.0).or_else(|| shot(store, url));
    say(Found { picture: p, done: true, ..f });
}

fn tube(store: &Store, url: &str, id: &str, say: &dyn Fn(Found)) {
    let still = std::thread::scope(|t| {
        let p = t.spawn(|| ["maxresdefault", "hq720", "mqdefault"].iter().find_map(|n| picture(store, &format!("https://i.ytimg.com/vi/{id}/{n}.jpg"))));
        let told = get(&format!("https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3D{id}"), 1 << 20);
        let v: Value = told.as_ref().ok().and_then(|g| serde_json::from_slice(&g.body).ok()).unwrap_or_default();
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let f = Found { title: s("title"), by: s("author_name"), site: "YouTube".into(), film: true, failed: told.is_err_and(|e| e != 22), ..Found::default() };
        let f = Found { title: if f.title.is_empty() { tail(url) } else { f.title }, ..f };
        say(f.clone());
        Found { picture: p.join().ok().flatten(), done: true, ..f }
    });
    say(Found { failed: still.failed && still.picture.is_none(), ..still });
}

/// A link without its beginning, for when there's no title.
pub fn tail(url: &str) -> String {
    let t = url.split_once("://").map_or(url, |u| u.1).trim_end_matches('/');
    t.strip_prefix("www.").unwrap_or(t).split(['?', '#']).next().unwrap_or(t).chars().take(120).collect()
}

/// An address as a page gives it, in full.
fn join(base: &str, p: &str) -> Option<String> {
    let p = p.trim().replace(' ', "%20");
    let (scheme, rest) = base.split_once("://")?;
    let root = rest.split(['/', '?', '#']).next()?;
    let full = if p.starts_with("http://") || p.starts_with("https://") { p } else if let Some(p) = p.strip_prefix("//") { format!("{scheme}://{p}") }
        else if p.starts_with('/') { format!("{scheme}://{root}{p}") } else if p.contains(':') || p.is_empty() { return None }
        else { let path = rest.split(['?', '#']).next()?; format!("{scheme}://{}/{p}", path.rsplit_once('/').map_or(root, |r| r.0)) };
    link(&full, false)
}

/// The `<meta>` tags of a page, by name.
struct Meta(Vec<(String, String)>);

impl Meta {
    fn of(page: &str) -> Meta {
        let mut out = Vec::new();
        let low = page.to_ascii_lowercase();
        let mut at = 0;
        while let Some(i) = low[at..].find("<meta").map(|i| at + i + 5) {
            let Some(tag) = tag_end(page, i).map(|e| &page[i..e]) else { break };
            at = i + tag.len();
            let (mut name, mut content) = (None, None);
            for (k, v) in attrs(tag) { match k.as_str() { "property" | "name" => name = name.or(Some(v.to_ascii_lowercase())), "content" => content = Some(plain(&v)), _ => {} } }
            if let (Some(n), Some(c)) = (name, content) { out.push((n, c)); }
        }
        Meta(out)
    }
    fn get(&self, names: &[&str]) -> Option<String> { names.iter().find_map(|n| self.0.iter().find(|m| m.0 == *n && !m.1.is_empty())).map(|m| m.1.clone()) }
}

/// Where a tag closes, past any `>` inside quotes.
fn tag_end(page: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (i, b) in page.bytes().enumerate().skip(from) {
        match (quote, b) { (Some(q), b) if q == b => quote = None, (None, b'"' | b'\'') => quote = Some(b), (None, b'>') => return Some(i), _ => {} }
    }
    None
}

fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(i) = rest.find('=') {
        let name = rest[..i].trim().rsplit(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        let v = rest[i + 1..].trim_start();
        let (val, after) = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
            _ => v.split_once(char::is_whitespace).unwrap_or((v, "")),
        };
        out.push((name, val.to_owned()));
        rest = after;
    }
    out
}

fn page_title(page: &str) -> Option<&str> {
    let low = page.to_ascii_lowercase();
    let a = low.find("<title")?;
    let a = a + low[a..].find('>')? + 1;
    Some(&page[a..a + low[a..].find("</title")?])
}

/// Words as they read, with `&amp;` and the like undone.
fn plain(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(10).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| Some((e, match &rest[1..e] {
            "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ', "ndash" => '\u{2013}', "mdash" => '\u{2014}', "hellip" => '\u{2026}', "rsquo" => '\u{2019}', "lsquo" => '\u{2018}',
            n => char::from_u32(match n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")) { Some(h) => u32::from_str_radix(h, 16).ok()?, None => n.strip_prefix('#')?.parse().ok()? })?,
        })));
        match c { Some((e, c)) => { out.push(c); rest = &rest[e + 1..]; } None => { out.push('&'); rest = &rest[1..]; } }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A folder that goes when I'm done with it.
struct Temp(PathBuf);
impl Temp { fn new() -> Option<Temp> { let p = std::env::temp_dir().join(format!("canvas-{}-{}", std::process::id(), new_id())); std::fs::create_dir(&p).ok()?; Some(Temp(p)) } }
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// The top of a page as a browser shows it, from a profile with nothing of mine in it.
fn shot(store: &Store, url: &str) -> Option<Picture> {
    let dir = Temp::new()?;
    let out = dir.0.join("shot.png");
    for b in ["chromium", "google-chrome-stable", "google-chrome", "chromium-browser", "brave", "microsoft-edge-stable"] {
        let mut c = Command::new(b);
        c.args(["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--mute-audio", "--disable-extensions", "--window-size=1280,800", "--virtual-time-budget=5000"])
            .arg(format!("--user-data-dir={}", dir.0.join("profile").display())).arg(format!("--screenshot={}", out.display())).arg(url);
        if run(&mut c, 15, 1 << 16).is_some() { break; }
    }
    keep(store, &std::fs::read(&out).ok()?)
}

/// A frame from a second in, or the first of something shorter.
fn still_of(store: &Store, mut c: Command, from: impl AsRef<std::ffi::OsStr>) -> Option<Picture> {
    let dir = Temp::new()?;
    let out = dir.0.join("still.jpg");
    let first: Vec<_> = c.get_args().map(ToOwned::to_owned).collect();
    for at in ["1", "0"] {
        c = Command::new("ffmpeg");
        c.args(["-v", "error", "-nostdin", "-y"]).args(&first).args(["-ss", at, "-i"]).arg(from.as_ref()).args(["-frames:v", "1", "-vf", "scale='min(1280,iw)':-2", "-q:v", "3"]).arg(&out);
        run(&mut c, 15, 1 << 16)?;
        if let Some(p) = std::fs::read(&out).ok().and_then(|b| keep(store, &b)) { return Some(p); }
    }
    None
}
pub fn still(store: &Store, film: &Path) -> Option<Picture> { still_of(store, Command::new("ffmpeg"), film) }

/// Where a film streams from. Up to 720p, as two streams when that's how it comes.
pub fn stream(url: &str) -> Result<String, String> {
    if ends(url, &FILMS) { return Ok(url.to_owned()); }
    if youtube(url).is_none() { return ask_stream(url); }
    // YouTube ties an address to the IP that asked for it, so behind two lines out, one that comes
    // back can be refused when it's played. Four ask at once, each tries what it got, and the first
    // that plays wins. Refused ones are asked for again.
    let (send, said) = channel();
    let end = Instant::now() + Duration::from_secs(24);
    for _ in 0..4 {
        let (send, url) = (send.clone(), url.to_owned());
        std::thread::spawn(move || loop {
            let r = ask_stream(&url);
            let no = matches!(&r, Ok(u) if refused(u));
            let last = !no || Instant::now() > end;
            if send.send(if no { Err("YouTube wouldn't let it play here".to_owned()) } else { r }).is_err() || last { return; }
        });
    }
    drop(send);
    let mut why = String::new();
    for r in said { match r { Ok(v) => return Ok(v), Err(e) => why = e } }
    Err(why)
}

/// What a film's copy is called, at a height.
pub fn copy_name(url: &str, height: u16) -> String {
    let id = youtube(url).unwrap_or_else(|| { let mut h = DefaultHasher::new(); url.hash(&mut h); format!("{:016x}", h.finish()) });
    format!("{id}-{height}.mp4")
}

/// Links straight to a film, which can be jumped about in as they are.
pub fn direct(url: &str) -> bool { ends(url, &FILMS) }

/// Copies a film in, picture and sound, no taller than `height`. The address YouTube gives to play
/// from only plays forwards and only at 360p, so this is the one to watch.
pub fn copy(store: &Store, url: &str, height: u16, say: &dyn Fn(f32)) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    let film = store.film_path(&copy_name(url, height));
    if film.exists() { return Ok(()); }
    // Beside the others, so it only has to be renamed.
    let dir = store.film_path(&format!(".{}", new_id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make room for the video: {e}"))?;
    let _tidy = Temp(dir.clone());
    // H.264 plays everywhere and is the least work. Long ones come smaller than asked.
    let pick = format!("bv*[vcodec^=avc1][height<={height}][filesize<1200M]+ba[ext=m4a]/bv*[vcodec^=avc1][height<={h}]+ba[ext=m4a]/b[height<={height}]/bv*[height<={height}]+ba/b", h = height.min(720));
    let mut child = Command::new("yt-dlp").args(["--no-playlist", "--no-warnings", "--no-config", "--no-part", "--no-mtime", "-N", "6", "--match-filter", "!is_live", "--merge-output-format", "mp4", "--newline", "--progress",
        "--progress-template", "download:at %(info.format_id)s %(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s", "-f", &pick, "-o"]).arg(dir.join("film.%(ext)s")).args(["--", url])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "yt-dlp isn't installed, so it can't play here".to_owned())?;
    let err = child.stderr.take().map(|e| std::thread::spawn(move || { let mut t = String::new(); let _ = e.take(20_000).read_to_string(&mut t); t }));
    let (mut parts, mut told): (Vec<(String, f32, f32)>, f32) = (Vec::new(), -1.0);
    for line in child.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
        let mut w = line.strip_prefix("at ").unwrap_or("").split(' ');
        let (Some(id), Some(Ok(at)), Some(Ok(all))) = (w.next(), w.next().map(str::parse::<f32>), w.next().map(str::parse::<f32>)) else { continue };
        match parts.iter_mut().find(|p| p.0 == id) { Some(p) => (p.1, p.2) = (at, all), None => parts.push((id.to_owned(), at, all)) }
        let k = parts.iter().map(|p| p.1).sum::<f32>() / parts.iter().map(|p| p.2).sum::<f32>().max(1.0);
        if (k - told).abs() > 0.01 { told = k; say(k.min(0.99)); }
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    let said = err.and_then(|e| e.join().ok()).unwrap_or_default();
    let got = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|n| n == "film") && p.extension().is_some_and(|e| e != "part"));
    match got.filter(|_| ok) {
        Some(p) => { std::fs::rename(p, &film).map_err(|e| format!("Couldn't keep the video: {e}"))?; store.trim_films(&film); Ok(()) }
        None => Err(said.lines().rev().find_map(|l| l.strip_prefix("ERROR: ")).map_or("It couldn't be copied in".into(), |l| l.chars().take(140).collect())),
    }
}

fn ask_stream(url: &str) -> Result<String, String> {
    let mut c = Command::new("yt-dlp");
    c.args(["--no-playlist", "--no-warnings", "--no-config", "-g", "-f", "b[height<=720][protocol=https]/b", "--", url]);
    let s = run(&mut c, 25, 1 << 20).ok_or("yt-dlp isn't installed, so it can't play here")?;
    let at = String::from_utf8_lossy(&s.out).lines().find(|l| l.starts_with("https://") || l.starts_with("http://")).map(str::to_owned);
    at.filter(|_| s.ok).ok_or_else(|| "It won't play outside a browser".into())
}

/// Whether an address turns the player away. It has to be asked for as a whole, the way it's
/// played: a small piece can be given when the whole isn't. Not knowing isn't a no.
fn refused(url: &str) -> bool {
    let mut c = Command::new("curl");
    c.args(["-sL", "--globoff", "--proto", "=http,https", "--proto-redir", "=http,https", "--max-time", "6", "-r", "0-", "--max-filesize", "1", "-o", "/dev/null", "-w", "%{http_code}", "--", url]);
    run(&mut c, 7, 64).is_some_and(|s| s.out == b"403")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Goes to the network. Run it with `cargo test stream_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn stream_time() {
        for _ in 0..5 { let t = Instant::now(); let r = stream("https://youtu.be/aircAruvnKk"); println!("{:.1} s, {:?}", t.elapsed().as_secs_f32(), r.map(|v| v.len() > 9)); }
    }

    #[test]
    fn links_are_told_from_words() {
        assert_eq!(link(" https://a.b/c?d=1 \n", false).as_deref(), Some("https://a.b/c?d=1"));
        assert_eq!(link("youtu.be/aircAruvnKk", false).as_deref(), Some("https://youtu.be/aircAruvnKk"));
        assert_eq!(link("rust-lang.org", true).as_deref(), Some("https://rust-lang.org"));
        for t in ["", "hello", "see https://a.b", "rust-lang.org", "file:///etc/passwd", "javascript://a.b/x", "https://", "http://a.b/\"x"] { assert_eq!(link(t, false), None, "{t}"); }
        assert_eq!(link("file:///etc/passwd", true), None);
        assert_eq!(host("https://me@www.Example.com:80/x"), "example.com");
        for (u, id) in [("https://www.youtube.com/watch?list=x&v=aircAruvnKk&t=3", true), ("https://youtu.be/aircAruvnKk?t=9", true), ("https://youtube.com/shorts/aircAruvnKk", true), ("https://youtube.com/@me", false), ("https://notyoutube.com/watch?v=aircAruvnKk", false)] { assert_eq!(youtube(u).is_some(), id, "{u}"); }
        assert_eq!([starts("https://y.be/x?t=90"), starts("https://y.be/x?v=1&t=1h2m3s"), starts("https://y.be/x")], [90.0, 3723.0, 0.0]);
        assert!(["localhost", "127.0.0.1", "10.1.1.1", "192.168.1.4", "172.20.0.1", "[::1]"].iter().all(|h| inside(h)));
        assert!(["example.com", "192.0.2.1", "172.64.0.1"].iter().all(|h| !inside(h)));
    }

    #[test]
    fn a_page_gives_its_title_words_and_picture() {
        let p = "<html><HEAD><title>\n Plain &amp; simple </title><meta property=\"og:title\" content='It&#39;s > &quot;good&quot;'><META content=\"/a b.png\" property=og:image /><meta name=description content=\"\">";
        let m = Meta::of(p);
        assert_eq!(m.get(&["og:title"]).as_deref(), Some("It's > \"good\""));
        assert_eq!(m.get(&["description"]), None);
        assert_eq!(plain(page_title(p).unwrap()), "Plain & simple");
        assert_eq!(join("https://a.b/c/d?e", &m.get(&["og:image"]).unwrap()).as_deref(), Some("https://a.b/a%20b.png"));
        assert_eq!(join("https://a.b/c/d", "e.png").as_deref(), Some("https://a.b/c/e.png"));
        assert_eq!(join("https://a.b", "data:image/png;base64,x"), None);
    }
}
