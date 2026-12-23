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
