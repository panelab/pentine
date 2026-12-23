//! Finding things across every page. Each page's words are kept lowercase, line by line, and read
//! again only when the page changes, so a search is one pass over text that's already there.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

use crate::app::{App, Hit};
use crate::model::*;
use crate::side::called;

/// A line of a page's text, or of a shape on it with everything else the shape says.
struct Line { shape: Option<Id>, kind: &'static str, at: usize, words: String, low: String, all: Option<Rc<str>> }

/// A page as it was at a version of it.
pub struct Index { rev: u64, title: String, low: String, lines: Vec<Line> }

/// What a search may be kept to.
#[derive(Default)]
pub struct Only<'a> { pub page: Option<Id>, pub kind: Option<&'a str> }

impl Index {
    fn of(p: &Page) -> Index {
        let line = |shape, kind, (at, t): (usize, &str)| { let words = t.trim(); (!words.is_empty()).then(|| Line { shape, kind, at, words: words.to_owned(), low: words.to_lowercase(), all: None }) };
        let mut lines: Vec<Line> = p.note.lines().enumerate().filter(|l| crate::write::embed(l.1).is_none()).filter_map(|l| line(None, "text", l)).collect();
        for s in &p.shapes {
            let t = s.text();
            let all: Option<Rc<str>> = t.trim().contains('\n').then(|| t.to_lowercase().into());
            lines.extend(t.lines().enumerate().filter_map(|l| line(Some(s.id), s.kind.name(), l)).map(|l| Line { all: all.clone(), ..l }));
        }
        let title = called(p);
        Index { rev: p.rev, low: title.to_lowercase(), title, lines }
    }
}

/// The words to look for: all of them have to be there, and `"a phrase"` in quotes as it stands.
fn terms(q: &str) -> Vec<String> {
    q.to_lowercase().split('"').enumerate().flat_map(|(i, part)| if i % 2 == 1 { vec![part.trim().to_owned()] } else { part.split_whitespace().map(str::to_owned).collect() }).filter(|t| !t.is_empty()).collect()
}

/// How well one word fits: as a word of its own, the start of one, or somewhere inside.
fn fit(t: &str, term: &str) -> u32 {
    let mut best = 0;
    for (i, _) in t.match_indices(term) {
        let open = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        let (head, tail) = (open(t[..i].chars().next_back()), open(t[i + term.len()..].chars().next()));
        best = best.max(if head && tail { 12 } else if head { 8 } else { 3 });
        if best == 12 { break; }
    }
    best
}

/// How well a line answers, or nothing when it doesn't. A word may be in the page's title or the
/// rest of the shape instead, as long as one is in the line.
fn score(low: &str, title: &str, all: Option<&str>, terms: &[String], whole: &str) -> Option<u32> {
    let (mut sum, mut here) = (0, false);
    for t in terms {
        match fit(low, t) {
            0 => { if !title.contains(t.as_str()) && !all.is_some_and(|a| a.contains(t.as_str())) { return None; } sum += 1; }
            n => { here = true; sum += n; }
        }
    }
    if !here { return None; }
    if low == whole { sum += 60; } else if terms.len() > 1 && low.contains(whole) { sum += 24; }
    // Of two lines that say it, a heading or the shorter one is more about it.
    Some(sum * 8 + 24u32.saturating_sub(low.len() as u32 / 2) + if low.starts_with("# ") || low.starts_with("##") { 16 } else { 0 })
}

impl App {
    /// The best answers across every page, best first: one for each shape, and up to `each` lines
    /// of a page's text.
    pub fn seek(&self, query: &str, only: &Only, each: usize, most: usize) -> Vec<Hit> {
        let terms = terms(query);
        if terms.is_empty() { return Vec::new(); }
        let whole = query.trim().trim_matches('"').to_lowercase();
        let mut index = self.index_of.borrow_mut();
        if index.len() > self.pages.len() { index.retain(|id, _| self.pages.iter().any(|p| p.id == *id)); }
        let mut out: Vec<(u32, i64, Hit)> = Vec::new();
        for p in self.pages.iter().filter(|p| only.page.is_none_or(|o| o == p.id)) {
            if index.get(&p.id).is_none_or(|x| x.rev != p.rev) { index.insert(p.id, Index::of(p)); }
            let x = &index[&p.id];
            let hit = |shape, kind, at, line: &str| Hit { page: p.id, shape, title: x.title.clone(), line: line.to_owned(), kind, at, command: None };
            if only.kind.is_none_or(|k| k == "page") && let Some(n) = score(&x.low, "", None, &terms, &whole) { out.push((n + 80, p.edited, hit(None, "page", 0, ""))); }
            let mut found: Vec<(u32, &Line)> = x.lines.iter().filter(|l| only.kind.is_none_or(|k| k == l.kind)).filter_map(|l| Some((score(&l.low, &x.low, l.all.as_deref(), &terms, &whole)?, l))).collect();
            found.sort_by_key(|f| Reverse(f.0));
            let (mut shapes, mut text) = (Vec::new(), 0);
            for (n, l) in found {
                match l.shape {
                    Some(id) => { if shapes.contains(&id) { continue; } shapes.push(id); }
                    None => { if text == each { continue; } text += 1; }
                }
                out.push((n, p.edited, hit(l.shape, l.kind, l.at, &l.words)));
                if shapes.len() >= most { break; }
            }
        }
        out.sort_by_key(|h| Reverse((h.0, h.1)));
        out.into_iter().take(most).map(|h| h.2).collect()
    }

    /// The block of the open page's text with this line of it.
    pub fn block_of_line(&self, line: &str) -> Option<usize> { self.blocks.iter().position(|b| b.text.lines().any(|l| l.trim() == line)) }
}

pub type Indexes = HashMap<Id, Index>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_answer_comes_first_and_changes_are_seen() {
        let mut a = Page::new("Cells");
        a.note = "The mitochondria makes ATP.\n\n## ATP\n\nStep one of the Krebs cycle.".into();
        a.shapes.push(Rc::new(Shape::new(Kind::Note { src: "Krebs happens in the matrix\nATP too".into() }, 0.0, 0.0, 100.0, 100.0, Style::default())));
        let mut b = Page::new("Rates");
        b.note = "An atypical one.".into();
        let mut app = App::new(vec![a, b], None);
        let find = |app: &App, q: &str, only: &Only| app.seek(q, only, 3, 20).into_iter().map(|h| format!("{} {}", h.kind, h.line)).collect::<Vec<_>>();
        let any = Only::default();
        assert_eq!(find(&app, "atp", &any), ["text ## ATP", "note ATP too", "text The mitochondria makes ATP."]);
        assert_eq!(find(&app, "krebs cycle", &any), ["text Step one of the Krebs cycle."]);
        assert_eq!(find(&app, "cycle \"krebs cycle\"", &any).len(), 1);
        assert_eq!(find(&app, "cells matrix", &any), ["note Krebs happens in the matrix"], "a word may be in the title");
        assert_eq!(find(&app, "cells", &any), ["page "]);
        assert_eq!(find(&app, "atp", &Only { kind: Some("note"), page: None }), ["note ATP too"]);
        assert_eq!(find(&app, "matrix atp", &any), ["note ATP too"], "or on another line of the shape");
        assert!(find(&app, "nothing", &any).is_empty());
        let i = app.pages.iter().position(|p| p.title == "Rates").unwrap();
        app.open(i);
        app.title = rune::TextEdit::new("Speeds");
        app.title_changed();
        assert_eq!((find(&app, "speeds", &any).len(), find(&app, "rates", &any).len()), (1, 0));
    }

    /// `cargo test --release seek -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn seek_time() {
        let app = App::new((0..200).map(|_| crate::bench::big(300)).collect(), None);
        for (q, n) in [("bold wrap", 1), ("bold wrap", 200), ("box 121", 200), ("zzz", 200)] {
            let t = std::time::Instant::now();
            let mut found = 0;
            for _ in 0..n { found = app.seek(q, &Only::default(), 3, 40).len(); }
            println!("  {q:<10} {:8.3} ms, {found} found{}", t.elapsed().as_secs_f64() * 1000.0 / f64::from(n), if n == 1 { ", reading every page first" } else { "" });
        }
    }
}
