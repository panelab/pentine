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
