//! PDFs: each page of one is a shape on the board, drawn at the sharpness it's looked at with. Its
//! words can be picked, highlighted and made into cards. Reading and drawing happen on threads of
//! their own, the page asked for last first.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, interpret_page, util::TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{BezPath, Point, Rect as Box2};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use rune::{Color, El, Pixels, Shape as Ink2, SurfaceFit, Tx, el, row, text};
use serde::{Deserialize, Serialize};

use crate::app::{App, Gesture};
use crate::geom::Rect;
use crate::model::*;
use crate::store::Store;
use crate::theme::*;
use crate::web::News;

/// How wide a page is on the board. Letter and A4 come out about as big as on paper.
const WIDE: f32 = 800.0;
const APART: f32 = 28.0;
/// The notes beside a PDF are narrower than a page's usual ones, so both fit on the screen.
const NOTES: f32 = 420.0;
/// How much drawn pages may take up.
const ROOM: usize = 192 << 20;
/// Pages waiting to be drawn. Past this the ones asked for longest ago are let go.
const WAITING: usize = 12;

/// A word where it is on its page, in points from the top left.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Word { pub t: String, pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

/// A page as it was read: its size in points and its words.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Leaf { pub size: [f32; 2], pub words: Vec<Word> }

/// What came of reading a file.
pub struct Paper { pub name: String, pub file: String, pub leaves: Vec<Leaf> }

/// Words picked on a page of a PDF, from one to another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Quote { pub on: Id, pub from: usize, pub to: usize }

impl Quote { pub fn range(&self) -> std::ops::RangeInclusive<usize> { self.from.min(self.to)..=self.from.max(self.to) } }

type Want = (String, u32, u32);

#[derive(Default)]
struct Line { jobs: VecDeque<Want> }

struct Shot { pixels: Pixels, wide: u32, bytes: usize, used: u64 }

#[derive(Default)]
pub struct Papers {
    line: Arc<(Mutex<Line>, Condvar)>,
    going: Cell<bool>,
    /// Asked for and not back yet.
    asked: RefCell<HashSet<Want>>,
    shots: RefCell<HashMap<(String, u32), Shot>>,
    turn: Cell<u64>,
    words: RefCell<HashMap<String, Option<Rc<Vec<Leaf>>>>>,
    /// How many are being read in, to say so.
    pub reading: usize,
}

// Reading.

/// Gathers words as a page is gone through.
#[derive(Default)]
struct Reader { words: Vec<Word>, /** Where the last letter ended, its base line and its size. */ last: Option<(f64, f64, f64)> }

impl Reader {
    fn letter(&mut self, t: &str, from: Point, to: Point, size: f64) {
        if t.chars().all(|c| c.is_whitespace() || c.is_control()) { self.last = None; return; }
        let joined = self.last.is_some_and(|(x, y, was)| (from.y - y).abs() < size * 0.3 && from.x > x - size * 0.6 && from.x - x < size * 0.18 && (size - was).abs() < was * 0.6);
        let (x, w) = (from.x.min(to.x) as f32, (to.x - from.x).abs() as f32);
        let (top, h) = ((from.y - size * 0.82) as f32, (size * 1.08) as f32);
        // Ligatures come as one letter that stands for several.
        let t = match t { "\u{fb00}" => "ff", "\u{fb01}" => "fi", "\u{fb02}" => "fl", "\u{fb03}" => "ffi", "\u{fb04}" => "ffl", t => t };
        match self.words.last_mut().filter(|_| joined) {
            Some(l) => {
                l.t.push_str(t);
                l.w = l.w.max(x + w - l.x);
                let foot = (l.y + l.h).max(top + h);
                l.y = l.y.min(top);
                l.h = foot - l.y;
            }
            None => self.words.push(Word { t: t.to_owned(), x, y: top, w, h }),
        }
        self.last = Some((to.x, to.y, size));
    }
}

impl<'a> Device<'a> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            let at = props.transform * g.transform();
            let wide = match &**g { Glyph::Outline(o) => o.advance_width(), Glyph::Type3(t) => t.advance_width() }.map_or(500.0, f64::from);
            let (from, to) = (at * Point::ZERO, at * Point::new(wide, 0.0));
            let up = at * Point::new(0.0, 1000.0);
            let size = (up - from).hypot();
            let t = match g.as_unicode() { Some(BfString::Char(c)) => c.to_string(), Some(BfString::String(s)) => s, None => continue };
            if size.is_finite() && size > 0.5 { self.letter(&t, from, to, size); }
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn load(bytes: Vec<u8>) -> Result<Pdf, String> {
    Pdf::new(bytes).map_err(|e| { let e = format!("{e:?}"); if e.contains("Decryption") || e.contains("Password") { "it needs a password".into() } else { "it isn't a PDF I can read".to_owned() } })
}

/// Every page's size and words.
pub fn read(bytes: Vec<u8>) -> Result<Vec<Leaf>, String> {
    let pdf = load(bytes)?;
    let cache = InterpreterCache::new();
    let leaves: Vec<Leaf> = pdf.pages().iter().map(|page| {
        let (w, h) = page.render_dimensions();
        let mut r = Reader::default();
        let mut cx = Context::new(page.initial_transform(true).to_kurbo(), Box2::new(0.0, 0.0, f64::from(w), f64::from(h)), &cache, page.xref(), InterpreterSettings::default());
        interpret_page(page, &mut cx, &mut r);
        // Printers' marks and hidden words outside the page aren't on it.
        r.words.retain(|x| x.x < w && x.y < h && x.x + x.w > 0.0 && x.y + x.h > 0.0);
        Leaf { size: [w.max(1.0), h.max(1.0)], words: r.words }
    }).collect();
    if leaves.is_empty() { Err("there are no pages in it".into()) } else { Ok(leaves) }
}

/// Draws a page of one so many pixels wide.
fn shoot<'a>(page: &'a hayro::hayro_syntax::page::Page<'a>, cache: &RenderCache<'a>, wide: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = page.render_dimensions();
    let k = (wide as f32 / w.max(1.0)).min(6000.0 / h.max(1.0));
    let p = hayro::render(page, cache, &InterpreterSettings::default(), &RenderSettings::default(), &PixmapSettings { x_scale: k, y_scale: k, bg_color: WHITE });
    let (w, h) = (u32::from(p.width()), u32::from(p.height()));
    // Over white everything is opaque, so there's nothing to divide back out.
    (w, h, p.data_as_u8_slice().to_vec())
}

/// A page of one as a PNG file.
pub fn png(store: &Store, file: &str, n: u32, wide: u32) -> Result<Vec<u8>, String> {
    let pdf = load(std::fs::read(store.paper_path(file)).map_err(|e| e.to_string())?)?;
    let cache = RenderCache::new();
    let (w, h, px) = shoot(pdf.pages().get(n as usize).ok_or("there's no such page")?, &cache, wide);
    Pixels::from_rgba(w, h, px).to_png().map_err(|e| e.to_string())
}

/// Brings a file into the data folder, with its words beside it.
pub fn bring(store: &Store, from: &Path) -> Result<Paper, String> {
    let name = from.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(from).map_err(|e| e.to_string())?;
    let leaves = read(bytes.clone())?;
    let file = format!("{}.pdf", new_id());
    let keep = |f: &str, b: &[u8]| std::fs::write(store.paper_path(f), b).map_err(|e| e.to_string());
    keep(&file, &bytes)?;
    keep(&format!("{file}.words"), &serde_json::to_vec(&leaves).map_err(|e| e.to_string())?)?;
    Ok(Paper { name, file, leaves })
}

/// A page of notes with a PDF down its side.
pub fn page(p: &Paper) -> Page {
    let mut page = Page::new(p.name.replace('_', " "));
    page.column = Some(Column { w: NOTES, left: 32.0, right: 32.0, ..Column::default() });
    let mut y = 0.0;
    for (n, l) in p.leaves.iter().enumerate() {
        let h = (WIDE * l.size[1] / l.size[0]).round();
        page.shapes.push(Rc::new(Shape::new(Kind::Pdf { file: p.file.clone(), n: n as u32, words: spoken(&l.words) }, NOTES + 40.0, y, WIDE, h, Style::default())));
        y += h + APART;
    }
    page
}

/// Words as they're read: lines run on, and a word cut at the end of one is put back together.
pub fn spoken(words: &[Word]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if let Some(b) = i.checked_sub(1).map(|b| &words[b]) {
            let turned = (w.y - b.y).abs() > b.h * 0.6;
            let cut = turned && out.ends_with('-') && w.t.starts_with(char::is_lowercase) && out[..out.len() - 1].ends_with(char::is_lowercase);
            // A gap taller than a line, or going back up to another column, starts a paragraph.
            if cut { out.pop(); } else if turned && !(-0.1..=1.75).contains(&((w.y - b.y) / b.h.max(1.0))) { out.push('\n'); } else { out.push(' '); }
        }
        out.push_str(&w.t);
    }
    out
}

/// One box for each line of the words.
fn lines(words: &[Word]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for w in words {
        let r = Rect::new(w.x, w.y, w.w, w.h);
        match out.last_mut() {
            Some(l) if (l.center()[1] - r.center()[1]).abs() < l.h.max(r.h) * 0.5 && r.x > l.x - 1.0 && r.x - l.right() < l.h * 3.0 => *l = l.union(r),
            _ => out.push(r),
        }
    }
    out
}

impl Papers {
    /// How many pages there's a picture of.
    #[cfg(test)]
    pub fn drawn(&self) -> usize { self.shots.borrow().len() }
}

/// The page of a PDF, the words picked on it, all its words, and which page it is.
type Quoted = (Rc<Shape>, Vec<Word>, Rc<Vec<Leaf>>, usize);

impl App {
    /// Reads PDFs in on the side. Each comes back as a page of its own.
    pub fn bring_papers(&mut self, files: Vec<std::path::PathBuf>) {
        let Some(store) = self.store.clone() else { return self.tell_me("Nothing is being saved in this run, so a PDF has nowhere to go") };
        self.tell_me(if files.len() == 1 { "Reading the PDF".to_owned() } else { format!("Reading {} PDFs", files.len()) });
        self.papers.reading += files.len();
        for f in files {
            let store = store.clone();
            self.links.wire.aside(move |say| {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                // A damaged file can trip the reader up. It's only that file that fails.
                let r = std::panic::catch_unwind(|| bring(&store, &f)).unwrap_or_else(|_| Err("it's damaged".into())).map_err(|e| format!("Couldn't add {name}: {e}"));
                say(News::Paper(Box::new(r)));
            });
        }
    }

    pub fn paper_came(&mut self, r: Result<Paper, String>) {
        self.papers.reading = self.papers.reading.saturating_sub(1);
        match r {
            Ok(p) => {
                let n = p.leaves.len();
                let scan = p.leaves.iter().all(|l| l.words.is_empty());
                self.add_page(page(&p));
                self.papers.words.borrow_mut().insert(p.file, Some(Rc::new(p.leaves)));
                self.tell_me(format!("{n} {}{}", if n == 1 { "page" } else { "pages" }, if scan { ". It's a scan, so its words can't be picked, but it can be drawn on" } else { ". Drag over words to highlight them or make a card" }));
            }
            Err(e) => self.problem = Some(e),
        }
    }

    pub fn choose_papers(&mut self, tx: &mut Tx) {
        self.finish_edit();
        tx.open_files(rune::FileDialogOptions { title: "Open PDFs".into(), filters: vec![("PDF".into(), vec!["pdf".into()])], ..Default::default() },
            |s: &mut App, r: Result<Option<Vec<std::path::PathBuf>>, rune::FileDialogError>, _: &mut Tx| match r {
                Ok(Some(p)) => s.bring_papers(p),
                Ok(None) => {}
                Err(e) => s.problem = Some(format!("Couldn't open the file picker: {e}. Dropping files on the page works too")),
            });
    }

    /// The words of a page, once they've been read from the disk.
    pub fn leaf(&self, file: &str, n: u32) -> Option<(Rc<Vec<Leaf>>, usize)> {
        let mut all = self.papers.words.borrow_mut();
        if let Some(w) = all.get(file) { return w.clone().filter(|w| (n as usize) < w.len()).map(|w| (w, n as usize)); }
        let store = self.store.clone()?;
        all.insert(file.to_owned(), None);
        let file = file.to_owned();
        self.links.wire.aside(move |say| {
            let kept = std::fs::read(store.paper_path(&format!("{file}.words"))).ok().and_then(|b| serde_json::from_slice(&b).ok());
            // Only a copy from somewhere else comes without them.
            let w = kept.or_else(|| std::fs::read(store.paper_path(&file)).ok().and_then(|b| std::panic::catch_unwind(|| read(b)).ok()?.ok()));
            if let Some(w) = w { say(News::Words(file, w)); }
        });
        None
    }

    pub fn words_came(&mut self, file: String, w: Vec<Leaf>) { self.papers.words.borrow_mut().insert(file, Some(Rc::new(w))); }

    pub fn shot_came(&mut self, want: Want, w: u32, h: u32, px: Vec<u8>) {
        self.papers.asked.borrow_mut().remove(&want);
        let (file, n, wide) = want;
        let bytes = px.len();
        let turn = self.papers.turn.get();
        let mut shots = self.papers.shots.borrow_mut();
        shots.insert((file, n), Shot { pixels: Pixels::from_rgba(w, h, px), wide, bytes, used: turn });
        // Never what's being looked at, however much that is.
        let mut all: usize = shots.values().map(|s| s.bytes).sum();
        let mut old: Vec<_> = shots.iter().filter(|s| s.1.used + 1 < turn).map(|(k, s)| (s.used, k.clone(), s.bytes)).collect();
        old.sort();
        for (_, k, b) in old { if all <= ROOM { break; } shots.remove(&k); all -= b; }
    }

    /// A page drawn at least this many pixels wide, or the best there is until it comes.
    fn shot(&self, file: &str, n: u32, wide: u32) -> Option<Pixels> {
        let mut shots = self.papers.shots.borrow_mut();
        let had = shots.get_mut(&(file.to_owned(), n));
        let good = had.as_ref().is_some_and(|s| s.wide >= wide && s.wide <= wide * 3);
        let out = had.map(|s| { s.used = self.papers.turn.get(); s.pixels.clone() });
        if !good { self.want((file.to_owned(), n, wide)); }
        out
    }

    fn want(&self, w: Want) {
        let Some(store) = self.store.clone() else { return };
        if !self.papers.asked.borrow_mut().insert(w.clone()) { return; }
        let line = &self.papers.line;
        {
            let mut l = line.0.lock().unwrap_or_else(PoisonError::into_inner);
            l.jobs.push_back(w);
            while l.jobs.len() > WAITING { if let Some(old) = l.jobs.pop_front() { self.papers.asked.borrow_mut().remove(&old); } }
        }
        line.1.notify_one();
        if self.papers.going.replace(true) { return; }
        for _ in 0..2 {
            let (line, store) = (line.clone(), store.clone());
            self.links.wire.aside(move |say| draw_all(&line, &store, say));
        }
    }

    /// The word under a point of the board, or the nearest one on its line.
    pub fn word_at(&self, id: Id, w: P, near: bool) -> Option<usize> {
        let s = self.get(id)?;
        let Kind::Pdf { file, n, .. } = &s.kind else { return None };
        let (all, n) = self.leaf(file, *n)?;
        let leaf = &all[n];
        let k = leaf.size[0] / s.w;
        let p = [(w[0] - s.x) * k, (w[1] - s.y) * k];
        let away = |x: &Word| { let dx = (x.x - p[0]).max(p[0] - x.x - x.w).max(0.0); let dy = (x.y - p[1]).max(p[1] - x.y - x.h).max(0.0); dx + dy * 4.0 };
        let (i, d) = leaf.words.iter().enumerate().map(|(i, x)| (i, away(x))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        (near || d < 3.0).then_some(i)
    }

    /// The page of a PDF under a point with nothing but highlights over it.
    pub fn pdf_under(&self, w: P) -> Option<Id> {
        let id = self.hit(w)?;
        let s = self.get(id)?;
        let on = s.on().filter(|_| matches!(s.kind, Kind::Mark { .. })).unwrap_or(id);
        self.get(on).filter(|s| matches!(s.kind, Kind::Pdf { .. }) && !self.sel.contains(&on)).map(|s| s.id)
    }

    /// Starts picking words, when the press is on some.
    pub fn down_quote(&mut self, w: P, clicks: u32) -> bool {
        let Some(on) = self.pdf_under(w) else { return false };
        let Some(i) = self.word_at(on, w, false) else { return false };
        self.sel.clear();
        self.grid = None;
        let (mut from, mut to) = (i, i);
        if clicks >= 3 && let Some(all) = self.words_of(on) {
            // The whole sentence.
            let ends = |i: usize| ends(&all[i]);
            from = (0..i).rev().find(|i| ends(*i)).map_or(0, |i| i + 1);
            to = (i..all.len()).find(|i| ends(*i)).unwrap_or(all.len() - 1);
        }
        self.quote = Some(Quote { on, from, to });
        self.gesture = Gesture::Quote { moved: clicks > 1 };
        true
    }

    fn words_of(&self, on: Id) -> Option<Vec<Word>> {
        let Kind::Pdf { file, n, .. } = &self.get(on)?.kind else { return None };
        self.leaf(file, *n).map(|(all, n)| all[n].words.clone())
    }

    /// Picks as far as a point. True when that's more than the word it started on.
    pub fn drag_quote(&mut self, w: P) -> bool {
        let Some(q) = self.quote else { return false };
        let Some(to) = self.word_at(q.on, w, true) else { return false };
        self.quote = Some(Quote { to, ..q });
        to != q.from
    }

    pub fn up_quote(&mut self, moved: bool) {
        if moved { return; }
        self.quote = None;
        // A click with nothing dragged is for the highlight there.
        if let Some(id) = self.hit(self.pointer).filter(|id| self.get(*id).is_some_and(|s| matches!(s.kind, Kind::Mark { .. }))) { self.sel = vec![id]; }
    }

    fn quoted(&self) -> Option<Quoted> {
        let q = self.quote?;
        let s = self.get(q.on)?.clone();
        let Kind::Pdf { file, n, .. } = &s.kind else { return None };
        let (all, n) = self.leaf(file, *n)?;
        let words = all[n].words.get(q.range())?.to_vec();
        Some((s, words, all, n))
    }

    pub fn quote_text(&self) -> Option<String> { self.quoted().map(|q| spoken(&q.1)) }

    /// Boxes round what's picked, on the board.
    fn quote_boxes(&self) -> Option<Vec<Rect>> {
        let (s, words, all, n) = self.quoted()?;
        let k = s.w / all[n].size[0];
        Some(lines(&words).into_iter().map(|r| Rect::new(s.x + r.x * k, s.y + r.y * k, r.w * k, r.h * k)).collect())
    }

    /// Marks what's picked with a colour, or takes the mark there off when it's that colour already.
    pub fn highlight(&mut self, ink: Ink) {
        let (Some(t), Some(b), Some(on)) = (self.quote_text(), self.quote_boxes(), self.quote.map(|q| q.on)) else { return };
        let Some(all) = b.iter().copied().reduce(Rect::union) else { return };
        let had: HashSet<Id> = self.page().shapes.iter().filter(|s| matches!(&s.kind, Kind::Mark { words, .. } if *words == t) && s.x == all.x && s.y == all.y).map(|s| s.id).collect();
        let same = self.page().shapes.iter().any(|s| had.contains(&s.id) && s.style.ink == ink);
        let rects = b.iter().map(|r| [r.x - all.x, r.y - all.y, r.w, r.h]).collect();
        let new = Shape::new(Kind::Mark { on, rects, words: t }, all.x, all.y, all.w, all.h, Style { ink, ..Style::default() });
        self.change(|a| {
            a.remove(&had);
            if !same { let i = a.page().shapes.iter().rposition(|s| matches!(s.kind, Kind::Pdf { .. } | Kind::Mark { .. })).map_or(0, |i| i + 1); a.page_mut().shapes.insert(i, Rc::new(new)); a.touch(); }
        });
        (self.quote, self.prefs.marker) = (None, ink);
        self.prefs_dirty = true;
    }

    /// Makes a card of what's picked, beside the page it's from. With `blank`, the question is the
    /// sentence it's in with the words left out. Otherwise I type one.
    pub fn quote_card(&mut self, blank: bool, tx: &mut Tx) {
        let Some((s, words, all, n)) = self.quoted() else { return };
        let Some(q) = self.quote.take() else { return };
        let said = spoken(&words).replace('\n', " ");
        let front = if blank { around(&all[n].words, *q.range().start(), *q.range().end()) } else { String::new() };
        let y = s.y + words[0].y * s.w / all[n].size[0];
        let x = s.x + s.w + 40.0;
        // Under any card there already.
        let mut at = y;
        let mut near: Vec<Rect> = self.page().shapes.iter().filter(|c| matches!(c.kind, Kind::Card { .. })).map(|c| self.bounds(c)).filter(|r| r.x < x + 300.0 && r.right() > x).collect();
        near.sort_by(|a, b| a.y.total_cmp(&b.y));
        for r in near { if r.y < at + 120.0 && r.bottom() + 14.0 > at { at = r.bottom() + 14.0; } }
        let card = Shape::new(Kind::Card { front, back: said, sched: Default::default() }, x, at, 300.0, 110.0, Style::default());
        let id = card.id;
        let before = self.snapshot();
        self.add(vec![Rc::new(card)]);
        if blank { self.commit(before); return self.tell_me("Made a card"); }
        self.edit(id);
        // Making it and typing the question are one step to undo.
        if let Some(e) = &mut self.editing { e.before = before; }
        crate::board::focus_open(self, tx);
    }

    /// Puts what's picked in my notes, with the page it's from.
    pub fn quote_note(&mut self) {
        let Some((_, words, _, n)) = self.quoted() else { return };
        self.quote = None;
        let t = format!("> {} (page {})", spoken(&words).replace('\n', "\n> "), n + 1);
        self.change(|a| { a.blocks.push(crate::write::Block::new(t)); a.sync_text(); });
        self.settling.set(3);
        self.tell_me("Added to the notes");
    }
}

/// Whether a sentence stops at a word.
fn ends(w: &Word) -> bool { w.t.ends_with(['.', '?', '!', ':', ';']) && w.t.len() > 2 }

/// The sentence round some words, with them left out.
fn around(all: &[Word], from: usize, to: usize) -> String {
    let start = (from.saturating_sub(30)..from).rev().find(|i| ends(&all[*i])).map_or(from.saturating_sub(30), |i| i + 1);
    let end = if ends(&all[to]) { to } else { (to + 1..all.len().min(to + 31)).find(|i| ends(&all[*i])).unwrap_or(all.len().min(to + 31) - 1) };
    // What's stuck to the last word stays in the question.
    let tail: String = all[to].t.chars().rev().take_while(|c| c.is_ascii_punctuation() && *c != ')').collect::<String>().chars().rev().collect();
    [spoken(&all[start..from]), format!("**[ ? ]**{tail}"), if to < end { spoken(&all[to + 1..=end]) } else { String::new() }].iter().filter(|t| !t.is_empty()).map(|t| t.replace('\n', " ")).collect::<Vec<_>>().join(" ")
}

/// Draws whatever is asked for, last first. The file stays open while its pages keep coming.
fn draw_all(line: &(Mutex<Line>, Condvar), store: &Store, say: &dyn Fn(News)) {
    let next = |file: Option<&str>| -> Option<Want> {
        let mut l = line.0.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(w) = l.jobs.pop_back() {
                if file.is_some_and(|f| f != w.0) { l.jobs.push_back(w); return None; }
                return Some(w);
            }
            l = line.1.wait(l).unwrap_or_else(PoisonError::into_inner);
        }
    };
    loop {
        let Some(want) = next(None) else { continue };
        let Some(pdf) = std::fs::read(store.paper_path(&want.0)).ok().and_then(|b| load(b).ok()) else { continue };
        // One bad page is skipped, and stays blank.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let cache = RenderCache::new();
            let mut now = Some(want.clone());
            while let Some(w) = now {
                if let Some(p) = pdf.pages().get(w.1 as usize) { let (a, b, px) = shoot(p, &cache, w.2); say(News::Shot(w.clone(), a, b, px)); }
                now = next(Some(&w.0));
            }
        }));
    }
}

// Drawing.

/// How many pixels wide to draw a page for the zoom it's seen at.
fn sharpness(s: &App, wide: f32) -> u32 {
    let k = match s.detail(s.sharp()) { d if d < 1.0 => 0.4, d => d * 1.5 };
    ((wide * k * s.dots.get()).ceil() as u32).clamp(64, 3000)
}

/// Starts a new look at the board, so pages not in it can go first when there's no room.
pub fn turn(s: &App) { s.papers.turn.set(s.papers.turn.get() + 1); }

/// A page, or a part of one, at a size on the screen.
pub fn picture(s: &App, file: &str, n: u32, [w, h]: [f32; 2]) -> El {
    let e = el().size(w, h).fill(Color::WHITE);
    match s.shot(file, n, sharpness(s, w)) { Some(p) => e.pixels_fit(&p, SurfaceFit::Fill), None => e }
}

pub fn draw(s: &App, l: &Look, shape: &Shape) -> El {
    let Kind::Pdf { file, n, .. } = &shape.kind else { return el() };
    let e = picture(s, file, *n, [shape.w, shape.h]).border(1.0, l.edge);
    if s.store.as_ref().is_some_and(|x| s.papers.shots.borrow().is_empty() && !x.paper_path(file).exists()) { return e.center().child(text("This PDF isn't in Pentine's data").font(UI).color(Color::BLACK.alpha(0.6))); }
    if s.quote.is_none_or(|q| q.on != shape.id) { return e; }
    let mut p = Ink2::new();
    for r in s.quote_boxes().unwrap_or_default() { p = p.rect([r.x - shape.x - 1.0, r.y - shape.y, r.w + 2.0, r.h], Color::srgb(0x3b82f6).alpha(0.3)); }
    e.child(el().absolute(0.0, 0.0).size(shape.w, shape.h).inert().shape(p))
}

/// A highlight: a bar over each line of it.
pub fn mark(l: &Look, s: &Shape, rects: &[[f32; 4]]) -> El {
    // PDFs are white in every theme, and so is what's bright enough to mark them with.
    let c = match s.style.ink { Ink::Ink | Ink::Yellow => Color::srgb(0xffd400), Ink::Green => Color::srgb(0x4ade80), Ink::Blue => Color::srgb(0x60a5fa), Ink::Red => Color::srgb(0xfb7185), Ink::Orange => Color::srgb(0xfb923c), Ink::Violet => Color::srgb(0xc084fc), Ink::Grey => l.muted };
    let mut p = Ink2::new();
    for r in rects { p = p.rounded_rect([r[0] - 1.5, r[1], r[2] + 3.0, r[3]], 2.0, c.alpha(0.38)); }
    el().size(s.w, s.h).shape(p)
}

const MARKS: [Ink; 5] = [Ink::Yellow, Ink::Green, Ink::Blue, Ink::Red, Ink::Violet];

/// What can be done with the words picked, just above them.
pub fn bar(s: &App, l: &Look) -> Option<El> {
    if matches!(s.gesture, Gesture::Quote { .. }) { return None; }
    let r = s.quote_boxes()?.into_iter().reduce(Rect::union)?;
    let (cam, [pw, ph]) = (s.cam(), s.pane.get());
    let (a, b) = (cam.screen([r.x, r.y]), cam.screen([r.right(), r.bottom()]));
    const W: f32 = 452.0;
    let top = if a[1] > 100.0 { a[1] - 50.0 } else { (b[1] + 10.0).min(ph - 110.0) };
    let mut e = l.float(row().key("quote").role("toolbar").label("Picked words").w(W).h(42.0).px(6.0).gap(2.0).items_center().radius(l.r(11.0)))
        .absolute(((a[0] + b[0]) / 2.0 - W / 2.0).clamp(34.0, (pw - W - 12.0).max(34.0)), top).on_background_press(|_: &mut App| {});
    for i in MARKS {
        e = e.child(el().key(format!("mark-{}", i.name())).role("button").label(format!("Highlight in {}", i.name().to_lowercase())).help(i.name()).size(28.0, 30.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).keyboard_focus_only()
            .child(el().size(16.0, 16.0).radius(8.0).fill(l.ink(i))).on_press(move |s: &mut App| s.highlight(i)));
    }
    let act = |key: &'static str, name: &'static str, help: &'static str| el().key(key).role("button").label(name).help(help).h(30.0).px(10.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).keyboard_focus_only().child(text(name).font(UI).color(l.text));
    Some(e.child(el().w(1.0).h(18.0).mx(4.0).fill(l.edge))
        .child(act("quote-card", "Card", "A flashcard with this as the answer").on_press(|s: &mut App, tx: &mut Tx| s.quote_card(false, tx)))
        .child(act("quote-blank", "Blank", "A flashcard of its sentence with this left out").on_press(|s: &mut App, tx: &mut Tx| s.quote_card(true, tx)))
        .child(act("quote-note", "To notes", "Quote it in my notes").on_press(|s: &mut App| s.quote_note()))
        .child(act("quote-copy", "Copy", "Copy  Ctrl C").on_press(|s: &mut App, tx: &mut Tx| if let Some(t) = s.quote_text() { tx.copy(t); s.quote = None; })))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A PDF of one line of words for each string, made by hand. `\n` in it goes to the next line.
    pub fn made(pages: &[&str]) -> Vec<u8> {
        let mut objs: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into(), String::new(), "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into()];
        let mut kids = Vec::new();
        for t in pages {
            let body = format!("BT /F1 20 Tf 26 TL 72 700 Td {} ET 0 0 1 rg 72 300 200 100 re f", t.split('\n').map(|l| format!("({l}) Tj T*")).collect::<Vec<_>>().join(" "));
            objs.push(format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len()));
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", objs.len()));
            kids.push(format!("{} 0 R", objs.len()));
        }
        objs[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len());
        let (mut out, mut at) = (String::from("%PDF-1.4\n"), Vec::new());
        for (i, o) in objs.iter().enumerate() { at.push(out.len()); out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1); }
        let x = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n{}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF", at.len() + 1, at.iter().map(|a| format!("{a:010} 00000 n \n")).collect::<String>(), at.len() + 1);
        out.into_bytes()
    }

    #[test]
    fn words_are_read_with_where_they_are() {
        let l = read(made(&["The cell makes\nATP all day.", "Second page"])).unwrap();
        assert_eq!((l.len(), l[0].size), (2, [612.0, 792.0]));
        let w: Vec<&str> = l[0].words.iter().map(|w| w.t.as_str()).collect();
        assert_eq!(w, ["The", "cell", "makes", "ATP", "all", "day."]);
        let (the, atp) = (&l[0].words[0], &l[0].words[3]);
        assert!((the.x - 72.0).abs() < 0.5 && the.y > 70.0 && the.y + the.h > 90.0 && the.y + the.h < 100.0, "{the:?}");
        assert!(the.w > 30.0 && the.w < 40.0 && (atp.y - the.y - 26.0).abs() < 0.5, "{the:?} {atp:?}");
        assert_eq!(spoken(&l[0].words), "The cell makes ATP all day.");
        assert_eq!(lines(&l[0].words).len(), 2);
        assert_eq!(around(&l[0].words, 3, 3), "The cell makes **[ ? ]** all day.");
        assert_eq!(around(&l[0].words, 5, 5), "The cell makes ATP all **[ ? ]**.");
        assert!(read(b"not one".to_vec()).is_err());
    }

    #[test]
    fn a_word_cut_at_the_end_of_a_line_is_whole_again() {
        let w = |t: &str, y: f32| Word { t: t.into(), x: 0.0, y, w: 10.0, h: 10.0 };
        assert_eq!(spoken(&[w("photo-", 0.0), w("synthesis", 12.0), w("New", 60.0)]), "photosynthesis\nNew");
    }

    #[test]
    fn a_page_is_drawn_as_wide_as_asked() {
        let pdf = load(made(&["Hi"])).unwrap();
        let cache = RenderCache::new();
        let (w, h, px) = shoot(&pdf.pages()[0], &cache, 306);
        assert_eq!((w, h, px.len()), (306, 396, 306 * 396 * 4));
        let at = |x: usize, y: usize| &px[(y * 306 + x) * 4..][..4];
        assert_eq!((at(5, 5), at(80, 210)), (&[255, 255, 255, 255][..], &[0, 0, 255, 255][..]));
    }

    /// `cargo test --release pdf_time -- --ignored --nocapture`, with `PDF` set to a file.
    #[test]
    #[ignore = "a measurement"]
    fn pdf_time() {
        let Some(f) = std::env::var_os("PDF") else { return };
        let bytes = std::fs::read(f).unwrap();
        let t = std::time::Instant::now();
        let l = read(bytes.clone()).unwrap();
        println!("  read {} pages and {} words in {:.0} ms", l.len(), l.iter().map(|l| l.words.len()).sum::<usize>(), t.elapsed().as_secs_f64() * 1000.0);
        println!("  {}", spoken(&l[0].words).chars().take(300).collect::<String>());
        let (pdf, cache) = (load(bytes).unwrap(), RenderCache::new());
        let mut ms: Vec<f64> = pdf.pages().iter().take(40).map(|p| { let t = std::time::Instant::now(); shoot(p, &cache, 1200); t.elapsed().as_secs_f64() * 1000.0 }).collect();
        ms.sort_by(f64::total_cmp);
        println!("  draw a page 1200 wide: middle {:.0} ms, slowest {:.0} ms", ms[ms.len() / 2], ms[ms.len() - 1]);
    }
}
