//! Slides, read out of a page's own text. The marks are Slidev's, so its files paste in, and a page
//! with none of them is cut at its headings instead.
//!
//! ```text
//! ---                    a new slide, with settings under it if it needs any
//! layout: two-cols       cover, center, two-cols, image-left, quote, fact, full
//! background: #10131c    or a picture on the page, [[its id]]
//! transition: fade       slide-left, slide-up, zoom, none
//! ---
//! ::right::              the second column
//! <v-clicks>             what follows comes a piece at a time. A list with * does too
//! +++                    the rest waits for a click
//! <!-- notes -->         only the presenter sees these
//! ```rust {1|3-4|all}    lines to light, a click each
//! ```

use crate::model::{Id, split_card};
use crate::write::{embed, marker};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layout { #[default] Plain, Cover, Center, Split, Flipped, Quote, Fact, Full }

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Turn { #[default] Slide, Up, Fade, Zoom, None }

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Head(String),
    Text(String),
    /// A fenced block, and which of its lines are lit at each click. None lit is all of them.
    Code { src: String, lit: Vec<Vec<(usize, usize)>> },
    Diagram(String),
    /// A plugin's.
    Block(String),
    Shapes(Vec<Id>),
}

/// A piece of a slide, and the click it comes in on. 0 is there from the start.
#[derive(Clone, PartialEq, Debug)]
pub struct Bit { pub what: What, pub at: usize }

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Slide {
    /// The first block of the page that's on it, for going back to the page.
    pub from: usize,
    pub layout: Layout,
    pub turn: Turn,
    pub back: Option<String>,
    pub title: String,
    pub head: Vec<Bit>,
    pub cols: [Vec<Bit>; 2],
    pub notes: String,
    /// Clicks before the next slide.
    pub steps: usize,
}

impl Slide {
    fn empty(&self) -> bool { self.head.is_empty() && self.cols.iter().all(Vec::is_empty) }
    fn bits(&self) -> impl Iterator<Item = &Bit> { self.cols.iter().flatten() }
    /// Big things: what gets the room that words leave.
    pub fn is_big(w: &What) -> bool { matches!(w, What::Shapes(_) | What::Diagram(_) | What::Block(_)) }
}

const KNOWN: [&str; 6] = ["layout", "background", "transition", "theme", "class", "highlighter"];

/// `name: value` lines about a slide, and nothing else.
pub fn is_settings(t: &str) -> bool {
    let name = |l: &str| l.split_once(':').map(|(k, _)| k.trim().to_owned()).filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.iter().all(|l| l.starts_with([' ', '-']) || name(l).is_some()) && lines.iter().filter_map(|l| name(l)).any(|k| KNOWN.contains(&k.as_str()))
}

/// A block that only means something to slides, in words, for showing it quietly on the page.
pub fn aside(t: &str) -> Option<String> {
    let s = t.trim();
    if let Some(n) = s.strip_prefix("<!--") { return Some(format!("Notes: {}", n.trim_end_matches("-->").trim())); }
    if is_settings(s) { return Some(format!("Slide  {}", s.lines().map(str::trim).collect::<Vec<_>>().join(", "))); }
    match s {
        "+++" | "<v-click>" | "<v-click/>" => Some("On the next click".into()),
        "<v-clicks>" => Some("One at a time from here".into()),
        "</v-click>" | "</v-clicks>" => Some("All at once again".into()),
        "::right::" => Some("Right column".into()),
        "::left::" => Some("Left column".into()),
        _ => None,
    }
}

fn heading(t: &str) -> Option<(usize, &str)> {
    let n = t.bytes().take_while(|c| *c == b'#').count();
    (n > 0 && n < 7).then(|| t[n..].strip_prefix(' ')).flatten().map(|w| (n, w.trim()))
}

/// `1|2-3|all` as the lines lit at each click, counted from 0.
fn lights(t: &str) -> Vec<Vec<(usize, usize)>> {
    t.split('|').map(|set| set.split(',').filter_map(|r| {
        let (a, b) = r.trim().split_once('-').unwrap_or((r.trim(), r.trim()));
        Some((a.trim().parse::<usize>().ok()?.max(1) - 1, b.trim().parse::<usize>().ok()?.max(1) - 1))
    }).collect()).collect()
}

/// A list's lines, a top one with what's under it to each.
fn items(t: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in t.lines() {
        match out.last_mut() {
            Some(last) if l.starts_with([' ', '\t']) || marker(l).is_none() => { last.push('\n'); last.push_str(l); }
            _ => out.push(l.to_owned()),
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Pace { All, Together, Each }

struct Maker { slide: Slide, col: usize, pace: Pace, base: usize, together: usize }

impl Maker {
    fn new(from: usize) -> Maker { Maker { slide: Slide { from, ..Slide::default() }, col: 0, pace: Pace::All, base: 0, together: 0 } }

    fn click(&mut self) -> usize { self.slide.steps += 1; self.slide.steps }

    fn put(&mut self, what: What) {
        let at = match self.pace { Pace::All => self.base, Pace::Together => self.together, Pace::Each => self.click() };
        if let What::Head(t) = &what && self.slide.title.is_empty() { self.slide.title = t.replace(['*', '`', '$'], ""); }
        // The heading stands over both columns.
        let first = matches!(what, What::Head(_)) && self.slide.head.is_empty() && self.slide.cols.iter().all(Vec::is_empty);
        if first { self.slide.head.push(Bit { what, at }); return; }
        let bit = match what {
            What::Code { ref lit, .. } => { let at = Bit { at, what: what.clone() }; self.slide.steps += lit.len().saturating_sub(1); at }
            what => Bit { what, at },
        };
        // Shapes one after another go side by side.
        if let (What::Shapes(new), Some(Bit { what: What::Shapes(all), at })) = (&bit.what, self.slide.cols[self.col].last_mut()) && *at == bit.at { all.extend(new); return; }
        self.slide.cols[self.col].push(bit);
    }

    fn set(&mut self, t: &str) {
        for (k, v) in t.lines().filter_map(|l| l.split_once(':')) {
            let v = v.trim().trim_matches(['"', '\'']);
            match k.trim() {
                "layout" => self.slide.layout = match v {
                    "cover" | "intro" => Layout::Cover,
                    "center" | "section" | "statement" | "end" => Layout::Center,
                    "two-cols" | "two-cols-header" | "image-right" | "iframe-right" => Layout::Split,
                    "image-left" | "iframe-left" => Layout::Flipped,
                    "quote" => Layout::Quote,
                    "fact" => Layout::Fact,
                    "full" | "image" | "none" | "iframe" => Layout::Full,
                    _ => Layout::Plain,
                },
                "background" => self.slide.back = Some(v.to_owned()),
                "transition" => self.slide.turn = match v {
                    "none" => Turn::None, "zoom" => Turn::Zoom,
                    "slide-up" | "slide-down" => Turn::Up,
                    v if v.starts_with("fade") => Turn::Fade,
                    _ => Turn::Slide,
                },
                _ => {}
            }
        }
    }

    fn block(&mut self, t: &str) {
        let mut t = t.trim_end().to_owned();
        if !t.starts_with("```") && !t.starts_with("$$") {
            while let Some((a, rest)) = t.split_once("<!--").map(|(a, r)| (a.to_owned(), r.to_owned())) {
                let (note, z) = rest.split_once("-->").unwrap_or((&rest, ""));
                if !self.slide.notes.is_empty() { self.slide.notes.push_str("\n\n"); }
                self.slide.notes.push_str(note.trim());
                t = format!("{a}{z}");
            }
            if t.trim() == "+++" { self.base = self.click(); return; }
            for (tag, col) in [("::right::", 1), ("::left::", 0)] {
                if let Some(r) = t.trim().strip_prefix(tag) {
                    self.col = col;
                    if self.slide.layout == Layout::Plain { self.slide.layout = Layout::Split; }
                    t = r.trim().to_owned();
                }
            }
        }
        let mut done = false;
        if t.contains("v-click") {
            let ends = t.contains("</v-click") || t.contains("<v-click/>") || t.contains("<v-click />");
            if t.contains("<v-clicks") { self.pace = Pace::Each; } else if t.contains("<v-click") { self.pace = Pace::Together; self.together = self.click(); }
            // `<v-click/>` on its own holds back the rest.
            if t.contains("<v-click/>") || t.contains("<v-click />") { (self.pace, self.base) = (Pace::All, self.together); }
            done = ends;
            let mut out = String::new();
            let mut rest = t.as_str();
            while let Some(i) = rest.find("<v-click").into_iter().chain(rest.find("</v-click")).min() {
                out.push_str(&rest[..i]);
                rest = rest[i..].split_once('>').map_or("", |x| x.1);
            }
            t = (out + rest).trim().to_owned();
        }
        if !t.trim().is_empty() { self.piece(&t); }
        if done { self.pace = Pace::All; }
    }

    fn piece(&mut self, t: &str) {
        if let Some(id) = embed(t) { return self.put(What::Shapes(vec![id])); }
        if t.starts_with("```mermaid") { return self.put(What::Diagram(t.to_owned())); }
        if crate::plug::block(t).is_some() { return self.put(What::Block(t.to_owned())); }
        if t.starts_with("```") || t.starts_with("~~~") {
            let (first, rest) = t.split_once('\n').unwrap_or((t, ""));
            let lit = first.split_once('{').and_then(|x| x.1.split_once('}')).map(|x| lights(x.0)).unwrap_or_default();
            let lang = first.trim_start_matches(['`', '~']).split([' ', '{', '[']).next().unwrap_or_default();
            let fence = &first[..3];
            return self.put(What::Code { src: format!("{fence}{lang}\n{rest}"), lit });
        }
        // A heading runs on into the lines under it when there's no blank line between.
        if heading(t).is_some() {
            let (h, rest) = t.split_once('\n').unwrap_or((t, ""));
            if self.slide.head.is_empty() && self.slide.cols.iter().all(Vec::is_empty) { self.put(What::Head(heading(h).map_or("", |x| x.1).to_owned())); } else { self.put(What::Text(h.to_owned())); }
            if !rest.trim().is_empty() { self.piece(rest.trim()); }
            return;
        }
        if marker(t).is_some() {
            let star = t.starts_with("* ");
            if star || self.pace == Pace::Each {
                for i in items(t) {
                    let was = std::mem::replace(&mut self.pace, Pace::Each);
                    self.put(What::Text(if let Some(r) = i.strip_prefix("* ") { format!("- {r}") } else { i }));
                    self.pace = was;
                }
                return;
            }
        }
        if let Some((q, a)) = split_card(t) {
            // A flashcard asks, then answers.
            self.put(What::Text(format!("**{}**", q.trim().trim_matches('*'))));
            let at = self.click();
            self.slide.cols[self.col].push(Bit { what: What::Text(a.trim().to_owned()), at });
            return;
        }
        self.put(What::Text(t.to_owned()));
    }

    /// Gives a slide that doesn't say how it's laid out the layout that suits what's on it.
    fn done(mut self, first: bool) -> Slide {
        let s = &mut self.slide;
        if s.layout != Layout::Plain { return self.slide; }
        let words: usize = s.bits().map(|b| if let What::Text(t) = &b.what { t.split_whitespace().count() } else { 0 }).sum();
        let (texts, big) = s.bits().fold((0, 0), |(t, g), b| if Slide::is_big(&b.what) { (t, g + 1) } else { (t + 1, g) });
        let plain = |t: &str| marker(t).is_none() && !t.starts_with(['|', '$', '>', '#']);
        s.layout = if !s.head.is_empty() && big == 0 && (texts == 0 || (first && texts <= 2 && words < 40 && s.bits().all(|b| matches!(&b.what, What::Text(t) if plain(t))))) { if first { Layout::Cover } else { Layout::Center } }
            else if s.head.is_empty() && big == 0 && texts < 3 && s.cols[0].iter().enumerate().all(|(i, b)| matches!(&b.what, What::Text(t) if t.starts_with('>') == (i == 0) && (i == 0 || t.len() < 80))) { Layout::Quote }
            else if s.head.is_empty() && big == 1 && texts == 0 { Layout::Full }
            else if big == 1 && texts > 0 && (texts > 2 || words > 24) {
                let (wide, narrow) = std::mem::take(&mut s.cols[0]).into_iter().partition(|b| Slide::is_big(&b.what));
                s.cols = [narrow, wide];
                Layout::Split
            } else { Layout::Plain };
        self.slide
    }
}

/// The slides in a page's blocks.
pub fn slides<'a>(title: &str, blocks: impl IntoIterator<Item = &'a str>) -> Vec<Slide> {
    let blocks: Vec<&str> = blocks.into_iter().collect();
    let ruled = blocks.iter().any(|b| b.trim() == "---");
    let mut out: Vec<Slide> = Vec::new();
    let mut m = Maker::new(0);
    let mut asked = false;
    let next = |m: &mut Maker, out: &mut Vec<Slide>, asked: &mut bool, from: usize| {
        let was = std::mem::replace(m, Maker::new(from));
        // One with a background or a layout is there on purpose, whatever's on it.
        if !was.slide.empty() || *asked { let first = out.is_empty(); out.push(was.done(first)); }
        *asked = false;
    };
    if !ruled && !title.trim().is_empty() && blocks.first().is_none_or(|b| heading(b).is_none_or(|h| h.0 > 1)) {
        // The page's title is the first slide, with the line under it if that's all there is before a heading.
        m.put(What::Head(title.trim().to_owned()));
        let lead = blocks.iter().take_while(|b| heading(b).is_none()).filter(|b| aside(b).is_none()).count();
        let short = blocks.first().is_some_and(|b| b.split_whitespace().count() < 40 && embed(b).is_none() && marker(b).is_none() && !b.starts_with(['`', '$', '|', '>']) && split_card(b).is_none());
        if lead > 1 || !short { next(&mut m, &mut out, &mut asked, 0); }
    }
    let mut i = 0;
    while i < blocks.len() {
        let t = blocks[i].trim();
        if t == "---" {
            next(&mut m, &mut out, &mut asked, i);
            if let Some(b) = blocks.get(i + 1).filter(|b| is_settings(b)) {
                m.set(b);
                asked = m.slide.back.is_some();
                i += if blocks.get(i + 2).is_some_and(|b| b.trim() == "---") { 3 } else { 2 };
                m.slide.from = i;
                continue;
            }
            m.slide.from = i + 1;
        } else {
            if !ruled && heading(t).is_some_and(|h| h.0 < 3) && !m.slide.empty() { next(&mut m, &mut out, &mut asked, i); }
            if is_settings(t) { m.set(t); } else { m.block(blocks[i]); }
        }
        i += 1;
    }
    next(&mut m, &mut out, &mut asked, blocks.len());
    out
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::split;

    fn of(note: &str) -> Vec<Slide> { let b = split(note); slides("Page", b.iter().map(String::as_str)) }
    fn ats(s: &Slide) -> Vec<usize> { s.cols.iter().flatten().map(|b| b.at).collect() }

    #[test]
    fn a_page_with_no_marks_is_cut_at_its_headings() {
        let s = of("What it's about.\n\n## One\n\nWords.\n\n### Under it\n\nMore.\n\n## Two\n\n- a\n- b");
        assert_eq!(s.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Page", "One", "Two"]);
        assert_eq!((s[0].layout, s[0].cols[0].len(), s[1].cols[0].len()), (Layout::Cover, 1, 3));
        assert_eq!(s[2].from, 5);
        // Something long before the first heading gets a slide to itself.
        assert_eq!(of("- a\n- b\n\n## One\n\nWords.").len(), 3);
        assert_eq!(of("# Mine\n\nWords.\n\n## Two\n\nx")[0].title, "Mine");
    }

    #[test]
    fn a_slidev_file_reads_as_slidev_reads_it() {
        let s = of("---\ntheme: seriph\nlayout: cover\ntitle: Deck\n---\n\n# Welcome\n\nHello\n\n<!-- Say hi.\n\nThen wait. -->\n\n---\nlayout: two-cols\ntransition: fade-out\n---\n\n# Sides\n\nLeft\n\n::right::\n\nRight\n\n---\nbackground: '#123456'\n---\n\n---\n\nLast");
        assert_eq!(s.len(), 4, "{s:?}");
        assert_eq!((s[0].layout, s[0].notes.as_str()), (Layout::Cover, "Say hi.\n\nThen wait."));
        assert_eq!((s[1].layout, s[1].turn, s[1].cols[0].len(), s[1].cols[1].len(), s[1].head.len()), (Layout::Split, Turn::Fade, 1, 1, 1));
        assert_eq!(s[2].back.as_deref(), Some("#123456"));
    }

    #[test]
    fn pieces_come_in_a_click_at_a_time() {
        let s = of("---\n\n# A\n\n* one\n  - under it\n* two\n\nThere from the start");
        assert_eq!((s[0].steps, ats(&s[0])), (2, vec![1, 2, 0]));
        let s = of("---\n\n# A\n\n<v-clicks>\n\n- one\n- two\n\n</v-clicks>\n\nHere\n\n<v-click>Together\n\nToo</v-click>\n\n+++\n\nRest");
        assert_eq!((s[0].steps, ats(&s[0])), (4, vec![1, 2, 0, 3, 3, 4]), "{s:?}");
        let s = of("---\n\n```rust {1|2-3,5|all}\na\nb\n```");
        assert_eq!(s[0].steps, 2);
        let What::Code { src, lit } = &s[0].cols[0][0].what else { panic!() };
        assert_eq!((src.as_str(), lit), ("```rust\na\nb\n```", &vec![vec![(0, 0)], vec![(1, 2), (4, 4)], vec![]]));
    }

    #[test]
    fn each_slide_gets_the_layout_that_suits_it() {
        let s = of("---\n\n# Title\n\n---\n\n# Part two\n\n---\n\n> Said once\n\n---\n\n[[1700000000000012]]\n\n---\n\n# Both\n\n- a\n- b\n- c and a good many more words than fit under a picture, so that they need a side of their own to be read from the back of a room\n\n[[1700000000000012]]\n\n---\n\n# Small\n\nA line\n\n[[1700000000000012]]\n\n[[1700000000000013]]");
        assert_eq!(s.iter().map(|s| s.layout).collect::<Vec<_>>(), [Layout::Cover, Layout::Center, Layout::Quote, Layout::Full, Layout::Split, Layout::Plain]);
        assert_eq!(s[5].cols[0][1].what, What::Shapes(vec![1700000000000012, 1700000000000013]));
        assert!(!is_settings("Note: this is a sentence") && !is_settings("layout") && is_settings("layout: quote"));
    }
}
