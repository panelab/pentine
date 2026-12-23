//! Links between pages, `[[Derivatives]]`, and words to recall, `{{mitochondria}}`: finding them in
//! the text, drawing them, following them, and keeping them right when a page is renamed.

use std::borrow::Cow;
use std::rc::Rc;

use rune::{TextEdit, Tx};

use crate::app::App;
use crate::model::*;
use crate::write::{embed, marker};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark { Page, Blank }

/// What links are drawn as going to. Rune only knows addresses.
const TO: &str = "https://page.canvas/";

/// Every link and blank in a text, with the brackets, outside code and maths.
fn marks(t: &str) -> Vec<(usize, usize, Mark)> {
    let mut out = Vec::new();
    if !t.contains("[[") && !t.contains("{{") { return out; }
    let (mut at, mut inside) = (0, None);
    for line in t.split_inclusive('\n') {
        let (from, s) = (at, line.trim());
        at += line.len();
        if let Some(f) = inside { if s.ends_with(f) { inside = None; } continue; }
        if let Some(f) = ["```", "~~~", "$$"].into_iter().find(|f| s.starts_with(f)) {
            if f != "$$" || s.len() < 4 || !s.ends_with(f) { inside = Some(f); }
            continue;
        }
        if embed(line).is_some() { continue; }
        let mut i = 0;
        while i < line.len() {
            let r = &line[i..];
            let run = |c: u8| r.bytes().take_while(|b| *b == c).count();
            let (open, close, mark) = match r.as_bytes()[0] {
                b'\\' => { i += 1 + r[1..].chars().next().map_or(0, char::len_utf8); continue; }
                c @ (b'`' | b'$') => {
                    let n = run(c);
                    i += r[n..].find(&r[..n]).map_or(n, |k| k + n * 2);
                    continue;
                }
                b'[' if r.starts_with("[[") => ("[[", "]]", Mark::Page),
                b'{' if r.starts_with("{{") => ("{{", "}}", Mark::Blank),
                _ => { i += r.chars().next().map_or(1, char::len_utf8); continue; }
            };
            match r[2..].find(close).filter(|n| !r[2..2 + n].trim().is_empty() && !r[2..2 + n].contains(open)) {
                Some(n) => { out.push((from + i, from + i + n + 4, mark)); i += n + 4; }
                None => i += 2,
            }
        }
    }
    out
}

/// A link's page, the heading on it, and the words it shows.
fn parts(inner: &str) -> (&str, Option<&str>, &str) {
    let (to, said) = inner.split_once('|').map_or((inner, None), |(a, b)| (a, Some(b)));
    let (page, head) = to.split_once('#').map_or((to, None), |(a, b)| (a, Some(b.trim())));
    (page.trim(), head, said.unwrap_or(inner))
}

fn swap(t: &str, f: impl Fn(&str, Mark) -> Option<String>) -> Cow<'_, str> {
    let all = marks(t);
    if all.is_empty() { return t.into(); }
    let (mut out, mut last) = (String::with_capacity(t.len() + 40 * all.len()), 0);
    for (a, b, m) in all {
        let Some(new) = f(&t[a + 2..b - 2], m) else { continue };
        out.push_str(&t[last..a]);
        out.push_str(&new);
        last = b;
    }
    out.push_str(&t[last..]);
    out.into()
}

/// The text as Markdown that Rune can draw. The words on show are the source's, so a click on one
/// still leads back to its letter.
pub fn drawn(t: &str) -> Cow<'_, str> {
    swap(t, |s, m| Some(match m {
        Mark::Page => { let to = s.split_once('|').map_or(s, |p| p.0); format!("[{}]({TO}{})", parts(s).2, coded(to.trim())) }
        Mark::Blank => format!("**{s}**"),
    }))
}

/// The same for where links lead nowhere, as on a slide.
pub fn plain(t: &str) -> Cow<'_, str> { swap(t, |s, m| Some(if m == Mark::Page { parts(s).2.to_owned() } else { format!("**{s}**") })) }

fn coded(t: &str) -> String { t.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect() }
fn uncoded(t: &str) -> String {
    let (b, mut out, mut i) = (t.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The pages a page links to, by name in small letters, each once.
pub fn links(p: &Page) -> Vec<String> {
    let mut out = Vec::new();
    let mut read = |t: &str| for (a, b, m) in marks(t) { if m == Mark::Page { out.push(parts(&t[a + 2..b - 2]).0.to_lowercase()); } };
    read(&p.note);
    for s in &p.shapes { if let Kind::Text { src: t } | Kind::Note { src: t } = &s.kind { read(t); } }
    out.sort_unstable();
    out.dedup();
    out
}

/// A line with blanks in it as cards, one for each, with the others filled in.
pub fn blanks(line: &str) -> Vec<(String, String)> {
    if !line.contains("{{") { return Vec::new(); }
    let line = line.trim_start_matches(['#', '>', ' ']);
    let line = &line[marker(line).map_or(0, str::len)..];
    let all: Vec<_> = marks(line).into_iter().filter(|m| m.2 == Mark::Blank).collect();
    let fill = |k: usize, hide: bool| {
        let (mut out, mut last) = (String::new(), 0);
        for (i, (a, b, _)) in all.iter().enumerate() {
            out.push_str(&line[last..*a]);
            let s = &line[a + 2..b - 2];
            out.push_str(&if i != k { s.to_owned() } else if hide { "**[ ? ]**".to_owned() } else { format!("**{s}**") });
            last = *b;
        }
        out + &line[last..]
    };
    (0..all.len()).map(|k| (fill(k, true), fill(k, false))).collect()
}

/// The link being typed: where its words start, and what there is of them.
pub fn typing(e: &TextEdit) -> Option<(usize, &str)> {
    let (a, b) = e.range();
    if a != b { return None; }
    let line = e.text[..a].rfind('\n').map_or(0, |n| n + 1);
    let from = e.text[line..a].rfind("[[")? + line + 2;
    let q = &e.text[from..a];
    // Inside code or maths it's only brackets.
    let odd = |c| e.text[line..from].matches(c).count() % 2 == 1;
    (!q.contains(']') && !q.contains('|') && !odd('`') && !odd('$')).then_some((from, q))
}

impl App {
    /// The page a link means: the open one's namesake last, then the one changed most lately.
    pub fn page_called(&self, name: &str) -> Option<usize> {
        let name = name.trim().to_lowercase();
        self.pages.iter().enumerate().filter(|(_, p)| self.glance(p).name.to_lowercase() == name).max_by_key(|(i, p)| (*i != self.cur, p.edited)).map(|p| p.0)
    }

    /// Goes where a link on a page leads. A page that isn't there yet is started.
    pub fn follow(&mut self, to: &str, tx: &mut Tx) {
        let Some(t) = to.strip_prefix(TO) else { let _ = tx.open_url(to); return };
        let t = uncoded(t);
        let (page, head, _) = parts(&t);
        tx.blur();
        self.finish_edit();
        if !page.is_empty() {
            match self.page_called(page) {
                Some(i) => if i != self.cur { self.back.push(self.page().id); self.open(i); },
                None => {
                    let folder = self.page().folder.clone();
                    self.back.push(self.page().id);
                    self.new_page();
                    self.title = TextEdit::new(page.to_owned());
                    self.title_changed();
                    self.titled = None;
                    let id = self.page().id;
                    self.file_page(id, folder);
                    self.tell_me(format!("Started a page called “{page}”"));
                }
            }
        }
        if let Some(h) = head && let Some((i, ..)) = self.outline().into_iter().find(|o| o.2.eq_ignore_ascii_case(h)) {
            if self.tops().is_some() && !self.fit_soon { self.show_block(i); } else { (self.show, self.fit_soon) = (Some(i), true); }
        }
    }

    /// Back to the page the last link was on.
    pub fn go_back(&mut self) {
        while let Some(id) = self.back.pop() {
            if id != self.page().id && self.pages.iter().any(|p| p.id == id) { return self.open_id(id); }
        }
    }

    /// The pages that link to this one, by name.
    pub fn linked_from(&self, id: Id) -> Vec<(Id, String)> {
        let Some(p) = self.pages.iter().find(|p| p.id == id) else { return Vec::new() };
        let name = self.glance(p).name.to_lowercase();
        let mut v: Vec<_> = self.pages.iter().filter(|p| p.id != id).map(|p| (p.id, self.glance(p))).filter(|(_, g)| g.links.contains(&name)).map(|(id, g)| (id, g.name.clone())).collect();
        v.sort_by_key(|p| p.1.to_lowercase());
        v
    }

    /// After a new title has been typed, what linked to the old one links to the new one.
    pub fn retitled(&mut self) {
        let Some((id, was)) = self.titled.take() else { return };
        let Some(to) = self.pages.iter().find(|p| p.id == id).map(|p| p.title.trim().to_owned()) else { return };
        let old = was.trim().to_lowercase();
        // Brackets and bars in a title would end the link early.
        if old.is_empty() || to.is_empty() || old == to.to_lowercase() || to.contains(['[', ']', '|', '#']) || self.page_called(&old).is_some() { return; }
        let fix = |t: &str| match swap(t, |s, m| {
            if m != Mark::Page || parts(s).0.to_lowercase() != old { return None; }
            let rest = s.find(['#', '|']).map_or("", |n| &s[n..]);
            Some(format!("[[{to}{rest}]]"))
        }) { Cow::Owned(t) => Some(t), Cow::Borrowed(_) => None };
        let now = self.page().id;
        for i in 0..self.pages.len() {
            if !self.glance(&self.pages[i]).links.contains(&old) { continue; }
            let p = &mut self.pages[i];
            if let Some(t) = fix(&p.note) { p.note = t; }
            for s in &mut p.shapes {
                let (Kind::Text { src } | Kind::Note { src }) = &s.kind else { continue };
                let Some(t) = fix(src) else { continue };
                let s = Rc::make_mut(s);
                if let Kind::Text { src } | Kind::Note { src } = &mut s.kind { *src = t; }
                s.rev = next_rev();
            }
            p.rev = next_rev();
            self.dirty.insert(p.id);
            if p.id == now { for b in &mut self.blocks { if let Some(t) = fix(&b.text) { b.text = t; } } }
        }
    }

    /// Pages whose names go with a link being typed, the likeliest first, and the name as it's
    /// typed when there's no such page.
    pub fn link_names(&self, q: &str) -> Vec<(String, bool)> {
        let (typed, q) = (q.trim().to_owned(), q.trim().to_lowercase());
        let mut v: Vec<(usize, i64, String)> = self.pages.iter().filter(|p| p.id != self.page().id && !p.title.trim().is_empty()).filter_map(|p| {
            let g = self.glance(p);
            let n = g.name.to_lowercase();
            let fit = if n.starts_with(&q) { 0 } else if n.split(' ').any(|w| w.starts_with(&q)) { 1 } else if n.contains(&q) { 2 } else { return None };
            Some((fit, -p.edited, g.name.clone()))
        }).collect();
        v.sort_unstable();
        let mut v: Vec<(String, bool)> = v.into_iter().take(8).map(|n| (n.2, false)).collect();
        if !q.is_empty() && !v.iter().any(|n| n.0.to_lowercase() == q) { v.push((typed, true)); }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_blanks_are_told_from_code_and_maths() {
        let t = "See [[Chain rule|the rule]] and `[[no]]` and $\\frac{{a}}{b}$ {{here}}\n```\n[[not]]\n```\n[[1798028302108007]]\n$$\n{{x}}\n$$\n[[Limits#Left]]";
        assert_eq!(marks(t).iter().map(|m| &t[m.0..m.1]).collect::<Vec<_>>(), ["[[Chain rule|the rule]]", "{{here}}", "[[Limits#Left]]"]);
        assert_eq!(drawn("a [[B c|d]] {{e}}"), "a [d](https://page.canvas/B%20c) **e**");
        assert_eq!(uncoded(&coded("Ré é/ (x)")), "Ré é/ (x)");
        assert_eq!(drawn("[["), "[[");
    }

    #[test]
    fn a_line_makes_a_card_for_each_blank() {
        assert_eq!(blanks("- The {{mitochondria}} makes {{ATP}}"), [
            ("The **[ ? ]** makes ATP".to_owned(), "The **mitochondria** makes ATP".to_owned()),
            ("The mitochondria makes **[ ? ]**".to_owned(), "The mitochondria makes **ATP**".to_owned()),
        ]);
        assert!(blanks("$\\frac{{1}}{2}$").is_empty());
        assert_eq!(note_cards("```\n{{a}}\n```\n$$\n{{b}}\n$$\n{{c}} d").len(), 1);
    }
}
