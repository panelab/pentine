//! Flashcards in from Anki and out to it, as its `.apkg` files: what's on them, their pictures, when
//! each is due and every answer given. A deck comes in as a page. Reading and writing the files is
//! done on a thread of its own.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rune::{FileDialogOptions, Tx};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};

use crate::app::{App, CardKey};
use crate::model::*;
use crate::srs::Sched;
use crate::store::{Review, Store};
use crate::web::News;

type R<T> = Result<T, String>;
fn odd(e: impl std::fmt::Display) -> String { e.to_string() }

const DAY: i64 = 86_400;
/// Cards on one page. A deck with more goes over several, so none is slow to open.
const FULL: usize = 400;
/// The most a file may unpack to: a small one can hold a great deal of nothing.
const MOST_CARDS: u64 = 4 << 30;
const MOST_FILE: u64 = 200 << 20;

/// A deck as it was read, on its way to being a page.
pub struct Deck { folder: String, title: String, shapes: Vec<Shape> }

/// What was in a file.
#[derive(Default)]
pub struct Haul { decks: Vec<Deck>, reviews: Vec<Review>, set_aside: usize, sounds: usize, lost: usize }

// HTML, which Anki's cards are made of, and the Markdown mine are.

fn entity(t: &str) -> Option<(char, usize)> {
    let end = t[1..].find(';').filter(|n| *n <= 10)? + 1;
    let name = &t[1..end];
    let c = match name {
        "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ', "ndash" => '–', "mdash" => '—', "hellip" => '…', "rarr" => '→', "larr" => '←', "times" => '×', "deg" => '°', "middot" => '·', "bull" => '•', "lsquo" => '‘', "rsquo" => '’', "ldquo" => '“', "rdquo" => '”',
        n => { let n = n.strip_prefix('#')?; char::from_u32(match n.strip_prefix(['x', 'X']) { Some(h) => u32::from_str_radix(h, 16).ok()?, None => n.parse().ok()? })? }
    };
    Some((if c == '\u{a0}' { ' ' } else { c }, end + 1))
}

/// Text without its tags, as it reads.
fn bare(html: &str) -> String {
    let (mut out, mut i) = (String::new(), 0);
    while let Some(c) = html[i..].chars().next() {
        if c == '<' && let Some(n) = html[i..].find('>') { if html[i..].starts_with("<br") { out.push(' '); } i += n + 1; continue; }
        if c == '&' && let Some((c, n)) = entity(&html[i..]) { out.push(c); i += n; continue; }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let at = low.match_indices(name).find(|(i, _)| low[..*i].ends_with(char::is_whitespace) && low[i + name.len()..].trim_start().starts_with('='))?.0;
    let v = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
    let v = match v.chars().next()? { q @ ('"' | '\'') => v[1..].split(q).next()?, _ => v.split([' ', '>']).next()?.trim_end_matches('/') };
    Some(bare(v))
}

fn percent(t: &str) -> String {
    let (b, mut out, mut i) = (t.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What Anki writes maths between, and whether it's on a line of its own.
const MATHS: [(&str, &str, bool); 6] = [("\\(", "\\)", false), ("\\[", "\\]", true), ("[$$]", "[/$$]", true), ("[$]", "[/$]", false), ("[latex]", "[/latex]", false), ("<anki-mathjax>", "</anki-mathjax>", false)];

/// Writes HTML out as Markdown. `picture` gives the file a picture was kept as.
struct Turn<'a> { out: String, marks: Vec<(&'static str, String, usize)>, lists: Vec<Option<usize>>, cell: Option<usize>, row: Option<(usize, usize)>, pre: bool, picture: &'a mut dyn FnMut(&str) -> Option<String> }

impl Turn<'_> {
    fn end(&self) -> &str { self.out.trim_end_matches(' ') }
    fn line(&mut self) { let n = self.end().len(); self.out.truncate(n); if !self.out.is_empty() && !self.out.ends_with('\n') { self.out.push_str("\n\n"); } }

    fn close(&mut self, tag: &str) {
        let Some(k) = self.marks.iter().rposition(|m| m.0 == tag) else { return };
        let (_, mark, at) = self.marks.remove(k);
        let Some(said) = self.out.get(at..).map(str::to_owned) else { return };
        let t = said.trim();
        // Markdown's marks sit against the words and don't run over paragraphs.
        if t.is_empty() || t.contains("\n\n") || t.contains("$$") { return; }
        let (a, b) = (&said[..said.len() - said.trim_start().len()], &said[said.trim_end().len()..]);
        let new = match mark.as_str() {
            "sup" => format!("{a}$^{{\\text{{{t}}}}}${b}"), "sub" => format!("{a}$_{{\\text{{{t}}}}}${b}"),
            m if tag == "a" => format!("{a}[{t}]({m}){b}"),
            m => format!("{a}{m}{t}{m}{b}"),
        };
        self.out.truncate(at);
        self.out.push_str(&new);
    }

    fn end_cell(&mut self) {
        let Some(at) = self.cell.take() else { return };
        let t = self.out[at..].split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|");
        self.out.truncate(at);
        self.out.push_str(&t);
        self.out.push_str(" |");
        if let Some(r) = &mut self.row { r.1 += 1; }
    }

    fn tag(&mut self, raw: &str) {
        let shut = raw.starts_with('/');
        let name: String = raw.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        match (name.as_str(), shut) {
            ("br", _) => if self.pre { self.out.push('\n'); } else { let n = self.end().len(); self.out.truncate(n); if !self.out.is_empty() { self.out.push_str(if self.out.ends_with('\n') { "\n" } else { "  \n" }); } },
            ("div" | "p" | "section" | "center" | "blockquote" | "table" | "tbody" | "thead", _) => if self.cell.is_none() { self.line(); },
            ("hr", _) => { self.line(); if !self.out.is_empty() { self.out.push_str("---\n\n"); } }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => { self.line(); self.out.push_str("### "); }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => self.line(),
            ("ul", false) => { if self.lists.is_empty() { self.line(); } self.lists.push(None); }
            ("ol", false) => { if self.lists.is_empty() { self.line(); } self.lists.push(Some(1)); }
            ("ul" | "ol", true) => { self.lists.pop(); if self.lists.is_empty() { self.line(); } }
            ("li", false) => {
                let n = self.out.trim_end().len();
                if n > 0 { let gap = if self.out[n..].contains("\n\n") && !self.out[..n].rsplit('\n').next().is_some_and(|l| l.trim_start().starts_with(['-', '1', '2', '3', '4', '5', '6', '7', '8', '9'])) { "\n\n" } else { "\n" }; self.out.truncate(n); self.out.push_str(gap); }
                self.out.push_str(&"   ".repeat(self.lists.len().saturating_sub(1)));
                match self.lists.last_mut() { Some(Some(k)) => { self.out.push_str(&format!("{k}. ")); *k += 1; } _ => self.out.push_str("- ") }
            }
            ("tr", false) => { self.row = Some((self.row.map_or(0, |r| r.0 + 1), 0)); let n = self.out.trim_end_matches([' ', '\n']).len(); let gap = if self.row.is_some_and(|r| r.0 > 0) || n == 0 { usize::from(n > 0) } else { 2 }; self.out.truncate(n); self.out.push_str(&"\n".repeat(gap)); self.out.push('|'); }
            ("tr", true) => { self.end_cell(); if let Some((0, n)) = self.row { self.out.push_str(&format!("\n|{}", " --- |".repeat(n.max(1)))); } self.out.push('\n'); }
            ("td" | "th", false) => { self.end_cell(); self.out.push(' '); self.cell = Some(self.out.len()); }
            ("td" | "th", true) => self.end_cell(),
            ("b" | "strong", false) => self.marks.push(("b", "**".into(), self.out.len())),
            ("i" | "em", false) => self.marks.push(("i", "*".into(), self.out.len())),
            ("s" | "del" | "strike", false) => self.marks.push(("s", "~~".into(), self.out.len())),
            ("code" | "tt" | "kbd", false) if !self.pre => self.marks.push(("code", "`".into(), self.out.len())),
            ("sup", false) => self.marks.push(("sup", "sup".into(), self.out.len())),
            ("sub", false) => self.marks.push(("sub", "sub".into(), self.out.len())),
            ("a", false) => if let Some(to) = attr(raw, "href").filter(|t| t.starts_with("http")) { self.marks.push(("a", to.replace(['(', ')', ' '], ""), self.out.len())); },
            ("b" | "strong", true) => self.close("b"), ("i" | "em", true) => self.close("i"), ("s" | "del" | "strike", true) => self.close("s"),
            ("code" | "tt" | "kbd", true) => self.close("code"), ("sup", true) => self.close("sup"), ("sub", true) => self.close("sub"), ("a", true) => self.close("a"),
            ("pre", false) => { self.line(); self.out.push_str("```\n"); self.pre = true; }
            ("pre", true) => if self.pre { if !self.out.ends_with('\n') { self.out.push('\n'); } self.out.push_str("```\n\n"); self.pre = false; },
            ("img", _) => if let Some(f) = attr(raw, "src").and_then(|s| (self.picture)(&percent(&s))) { self.out.push_str(&format!("![{}]({f})", attr(raw, "alt").unwrap_or_default().replace(['[', ']'], ""))); },
            _ => {}
        }
    }

    /// Words, with whatever Markdown would take for its own marked as not.
    fn words(&mut self, t: &str) {
        let all: Vec<char> = t.chars().collect();
        for (i, &c) in all.iter().enumerate() {
            if self.pre { self.out.push(c); continue; }
            if c.is_whitespace() { if !self.out.is_empty() && !self.out.ends_with([' ', '\n']) { self.out.push(' '); } continue; }
            let last = self.out.chars().next_back();
            let code = self.marks.iter().any(|m| m.0 == "code");
            let start = last.is_none_or(|l| l == '\n');
            let next = all.get(i + 1).copied();
            let guard = !code && match c {
                '*' | '`' | '$' => true,
                '_' => !(last.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
                '[' => last == Some('[') || t.contains("]("),
                '{' => last == Some('{'), '~' => last == Some('~') || next == Some('~'), ':' => last == Some(':') && start,
                '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || n == '/'),
                '#' | '>' => start,
                '-' | '+' => start && next.is_none_or(char::is_whitespace),
                '\\' => next.is_some_and(|n| n.is_ascii_punctuation()),
                _ => false,
            };
            if guard { self.out.push('\\'); }
            self.out.push(c);
        }
    }

    fn html(&mut self, t: &str) {
        let mut i = 0;
        let mut said = String::new();
        while let Some(c) = t[i..].chars().next() {
            let rest = &t[i..];
            if let Some((a, b, own)) = MATHS.into_iter().find(|m| rest.starts_with(m.0)) && let Some(n) = rest[a.len()..].find(b) {
                self.words(&std::mem::take(&mut said));
                let tex = bare(&rest[a.len()..a.len() + n]);
                let tex = tex.trim().trim_matches('$').trim();
                if own { self.line(); self.out.push_str(&format!("$${tex}$$\n\n")); } else if !tex.is_empty() { self.out.push_str(&format!("${tex}$")); }
                i += a.len() + n + b.len();
                continue;
            }
            if c == '<' {
                self.words(&std::mem::take(&mut said));
                if rest.starts_with("<!--") { i += rest.find("-->").map_or(rest.len(), |n| n + 3); continue; }
                let low = rest.get(..8).unwrap_or(rest).to_ascii_lowercase();
                if let Some(end) = [("<script", "</script>"), ("<style", "</style>")].iter().find(|p| low.starts_with(p.0)).map(|p| p.1) { i += rest.to_ascii_lowercase().find(end).map_or(rest.len(), |n| (n + end.len()).min(rest.len())); continue; }
                if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') && let Some(n) = rest.find('>') { self.tag(&rest[1..n]); i += n + 1; continue; }
            }
            if c == '&' && let Some((c, n)) = entity(rest) { said.push(c); i += n; continue; }
            said.push(c);
            i += c.len_utf8();
        }
        self.words(&said);
    }
}

fn markdown(html: &str, picture: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let mut t = Turn { out: String::new(), marks: Vec::new(), lists: Vec::new(), cell: None, row: None, pre: false, picture };
    t.html(html);
    t.end_cell();
    let mut s = t.out;
    while s.contains("\n\n\n") { s = s.replace("\n\n\n", "\n\n"); }
    s.trim().to_owned()
}

fn safe(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

/// Markdown as the HTML Anki shows: words, lists, pictures, links and maths.
fn html(md: &str, picture: &mut dyn FnMut(&str) -> Option<String>) -> String {
    fn inline(t: &str, picture: &mut dyn FnMut(&str) -> Option<String>) -> String {
        let (mut out, mut i) = (String::new(), 0);
        while let Some(c) = t[i..].chars().next() {
            let rest = &t[i..];
            let pair = |m: &str| rest.strip_prefix(m).and_then(|r| r.match_indices(m).map(|x| x.0).find(|n| *n > 0 && !r[..*n].ends_with([' ', '\\'])).filter(|_| !r.starts_with(' ')).map(|n| (&r[..n], n + 2 * m.len())));
            if c == '\\' && let Some(n) = rest[1..].chars().next().filter(char::is_ascii_punctuation) { out.push_str(&safe(&n.to_string())); i += 2; continue; }
            if let Some((x, n)) = pair("$$") { out.push_str(&format!("\\[{}\\]", safe(x))); i += n; continue; }
            if let Some((x, n)) = pair("$") { out.push_str(&format!("\\({}\\)", safe(x))); i += n; continue; }
            if let Some((x, n)) = pair("`") { out.push_str(&format!("<code>{}</code>", safe(x))); i += n; continue; }
            if let Some((x, n)) = pair("**") { out.push_str(&format!("<b>{}</b>", inline(x, picture))); i += n; continue; }
            if let Some((x, n)) = pair("~~") { out.push_str(&format!("<s>{}</s>", inline(x, picture))); i += n; continue; }
            if let Some((x, n)) = pair("*").or_else(|| pair("_").filter(|_| !t[..i].ends_with(char::is_alphanumeric))) { out.push_str(&format!("<i>{}</i>", inline(x, picture))); i += n; continue; }
            let shown = rest.starts_with("![");
            if (shown || c == '[') && let Some(m) = rest.find("](") && let Some(e) = rest[m..].find(')') && !rest[..m].contains('\n') {
                let (words, to) = (&rest[if shown { 2 } else { 1 }..m], &rest[m + 2..m + e]);
                if shown { match picture(to) { Some(f) => out.push_str(&format!("<img src=\"{f}\">")), None => out.push_str(&safe(words)) } }
                else { out.push_str(&format!("<a href=\"{}\">{}</a>", safe(to).replace('"', "&quot;"), inline(words, picture))); }
                i += m + e + 1;
                continue;
            }
            match c { '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), c => out.push(c) }
            i += c.len_utf8();
        }
        out
    }
    let md = crate::refs::plain(md);
    let (mut out, mut lines, mut list) = (String::new(), md.lines().peekable(), None::<&str>);
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.starts_with("```") {
            let mut code = String::new();
            for l in lines.by_ref() { if l.trim().starts_with("```") { break; } code.push_str(&safe(l)); code.push('\n'); }
            out.push_str(&format!("<pre>{}</pre>", code.trim_end()));
            continue;
        }
        if t.starts_with("$$") && !(t.len() > 4 && t.ends_with("$$")) {
            let mut tex = t[2..].to_owned();
            for l in lines.by_ref() { tex.push(' '); tex.push_str(l.trim_end_matches("$$")); if l.trim_end().ends_with("$$") { break; } }
            out.push_str(&format!("\\[{}\\]", safe(tex.trim())));
            continue;
        }
        let item = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).map(|r| ("ul", r)).or_else(|| t.split_once(". ").filter(|p| !p.0.is_empty() && p.0.bytes().all(|b| b.is_ascii_digit())).map(|p| ("ol", p.1)));
        if let Some(open) = list && item.is_none_or(|i| i.0 != open) && !t.is_empty() { out.push_str(&format!("</{open}>")); list = None; }
        if let Some((kind, r)) = item {
            if list.is_none() { while out.ends_with("<br>") { out.truncate(out.len() - 4); } out.push_str(&format!("<{kind}>")); list = Some(kind); }
            out.push_str(&format!("<li>{}</li>", inline(r, picture)));
            continue;
        }
        let head = t.trim_start_matches('#');
        if head.len() < t.len() && t.len() - head.len() <= 6 && head.starts_with(' ') { out.push_str(&format!("<h3>{}</h3>", inline(head.trim(), picture))); continue; }
        if list.is_none() || !t.is_empty() { out.push_str(&inline(t, picture)); if lines.peek().is_some() { out.push_str("<br>"); } }
    }
    if let Some(open) = list { out.push_str(&format!("</{open}>")); }
    while out.contains("<br><br><br>") { out = out.replace("<br><br><br>", "<br><br>"); }
    out
}

// Anki's own notes.

/// Shows a field with blanks in it as card `n` does. Says too whether that card has any in it.
fn cloze(t: &str, n: u32, answer: bool) -> (String, bool) {
    let (mut out, mut i, mut had) = (String::new(), 0, false);
    while let Some(k) = t[i..].find("{{c") {
        let at = i + k;
        out.push_str(&t[i..at]);
        let head = t[at + 3..].find("::").map(|e| (&t[at + 3..at + 3 + e], at + e + 5));
        let Some((nums, body)) = head.filter(|h| !h.0.is_empty() && h.0.bytes().all(|b| b.is_ascii_digit() || b == b',')) else { out.push_str("{{c"); i = at + 3; continue };
        // Its own end, past any inside it.
        let (mut deep, mut j) = (1, body);
        while deep > 0 {
            let Some(e) = t[j..].find("}}") else { j = t.len() + 2; break };
            match t[j..].find("{{").filter(|o| *o < e) { Some(o) => { deep += 1; j += o + 2; } None => { deep -= 1; j += e + 2; } }
        }
        let inside = &t[body..(j - 2).min(t.len())];
        let flat = inside.rfind("}}").map_or(0, |n| n + 2);
        let (words, hint) = match inside[flat..].find("::") { Some(h) => (&inside[..flat + h], Some(&inside[flat + h + 2..])), None => (inside, None) };
        let mine = nums.split(',').any(|x| x.parse() == Ok(n));
        let (within, deeper) = cloze(words, n, answer);
        had |= mine || deeper;
        if mine && !answer { out.push_str(&format!("<b>[{}]</b>", hint.unwrap_or("..."))); } else if mine { out.push_str(&format!("<b>{within}</b>")); } else { out.push_str(&within); }
        i = j.min(t.len());
    }
    out.push_str(&t[i..]);
    (out, had)
}

/// Fills a card's template in. `card` is which of the note's cards, from 1.
fn fill(t: &str, get: &dyn Fn(&str) -> Option<String>, card: u32, answer: bool) -> String {
    let (mut out, mut i, mut open): (String, usize, Vec<bool>) = (String::new(), 0, Vec::new());
    let some = |v: &str| v.contains("<img") || !bare(v).trim().is_empty();
    while let Some(k) = t[i..].find("{{") {
        let at = i + k;
        let on = open.iter().all(|o| *o);
        if on { out.push_str(&t[i..at]); }
        let Some(e) = t[at..].find("}}") else { return out };
        let tag = t[at + 2..at + e].trim();
        i = at + e + 2;
        let cond = |f: &str| { let f = f.trim(); f.strip_prefix('c').and_then(|n| n.parse::<u32>().ok()).map_or_else(|| get(f).is_some_and(|v| some(&v)), |n| n == card) };
        if let Some(f) = tag.strip_prefix('#') { open.push(cond(f)); continue; }
        if let Some(f) = tag.strip_prefix('^') { open.push(!cond(f)); continue; }
        if tag.starts_with('/') { open.pop(); continue; }
        if !on { continue; }
        let mut parts: Vec<&str> = tag.split(':').collect();
        // A field can have a colon in its own name.
        let (field, with) = if let Some(v) = get(tag) { (Some(v), Vec::new()) } else { let f = parts.pop().unwrap_or_default().trim(); (get(f), parts) };
        let Some(mut v) = field else { continue };
        for w in with.iter().rev() {
            v = match w.trim() { "cloze" => cloze(&v, card, answer).0, "text" => safe(&bare(&v)), "type" => String::new(), _ => v };
        }
        // A box to type the answer in: it's just shown once the card is turned.
        if with.iter().any(|w| w.trim() == "type") && answer && let Some(f) = get(tag.rsplit(':').next().unwrap_or_default().trim()) { v = if with.iter().any(|w| w.trim() == "cloze") { cloze(&f, card, true).0 } else { f }; }
        out.push_str(&v);
    }
    if open.iter().all(|o| *o) { out.push_str(&t[i..]); }
    out
}

fn sides(m: &Model, ord: u32, fields: &[&str], deck: &str) -> Option<(String, String)> {
    let (q, a) = m.cards.iter().find(|c| c.0 == if m.cloze { 0 } else { ord }).map(|c| (&c.1, &c.2))?;
    let get = |n: &str| match m.fields.iter().position(|f| f == n) { Some(i) => Some(fields.get(i).copied().unwrap_or_default().to_owned()), None => match n { "Deck" => Some(deck.to_owned()), "Subdeck" => deck.rsplit("::").next().map(str::to_owned), "Tags" | "Card" | "Type" | "CardFlag" => Some(String::new()), _ => None } };
    let front = fill(q, &get, ord + 1, false);
    // My cards show the front above the back, so it isn't wanted on it twice.
    let back = fill(a, &|n| if n == "FrontSide" { Some(String::new()) } else { get(n) }, ord + 1, true);
    let low = back.to_ascii_lowercase();
    let cut = ["<hr id=answer>", "<hr id=\"answer\">", "<hr id='answer'>", "<hr id=\"answer\" />", "<hr id=answer />", "<hr id=\"answer\"/>"].iter().find_map(|h| low.find(h).map(|n| n + h.len()));
    Some((front, cut.map_or_else(|| back.clone(), |n| back[n..].to_owned())))
}

struct Model { cloze: bool, fields: Vec<String>, cards: Vec<(u32, String, String)> }

/// The fields of a protobuf message, one deep.
fn proto(mut b: &[u8]) -> Vec<(u64, u64, &[u8])> {
    fn num(b: &mut &[u8]) -> Option<u64> { let mut v = 0u64; for k in 0..10 { let (&x, r) = b.split_first()?; *b = r; v |= u64::from(x & 0x7f) << (7 * k); if x < 0x80 { return Some(v); } } None }
    let mut out = Vec::new();
    while !b.is_empty() {
        let Some(tag) = num(&mut b) else { break };
        let (n, len) = match tag & 7 { 0 => { let Some(v) = num(&mut b) else { break }; (v, 0) } 1 => (0, 8), 5 => (0, 4), 2 => { let Some(v) = num(&mut b) else { break }; (0, v as usize) } _ => break };
        let Some((body, rest)) = b.split_at_checked(len) else { break };
        out.push((tag >> 3, n, body));
        b = rest;
    }
    out
}
fn words_at(p: &[(u64, u64, &[u8])], n: u64) -> String { p.iter().find(|f| f.0 == n).map(|f| String::from_utf8_lossy(f.2).into_owned()).unwrap_or_default() }

fn models(db: &Connection) -> R<HashMap<i64, Model>> {
    let mut all = HashMap::new();
    let new: i64 = db.query_row("select count(*) from sqlite_master where name = 'notetypes'", [], |r| r.get(0)).map_err(odd)?;
    if new == 0 {
        let t: String = db.query_row("select models from col", [], |r| r.get(0)).map_err(odd)?;
        let v: Value = serde_json::from_str(&t).map_err(odd)?;
        let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let ord = |v: &Value, i: usize| v["ord"].as_u64().unwrap_or(i as u64) as u32;
        for (id, m) in v.as_object().into_iter().flatten() {
            let list = |k: &str| m[k].as_array().cloned().unwrap_or_default();
            let mut fields: Vec<(u32, String)> = list("flds").iter().enumerate().map(|(i, f)| (ord(f, i), s(&f["name"]))).collect();
            fields.sort();
            all.insert(id.parse().map_err(odd)?, Model { cloze: m["type"] == 1, fields: fields.into_iter().map(|f| f.1).collect(), cards: list("tmpls").iter().enumerate().map(|(i, t)| (ord(t, i), s(&t["qfmt"]), s(&t["afmt"]))).collect() });
        }
        return Ok(all);
    }
    let mut q = db.prepare("select id, config from notetypes").map_err(odd)?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))).map_err(odd)? {
        let (id, c) = r.map_err(odd)?;
        all.insert(id, Model { cloze: proto(&c).iter().any(|f| f.0 == 1 && f.1 == 1), fields: Vec::new(), cards: Vec::new() });
    }
    let mut q = db.prepare("select ntid, ord, name from fields").map_err(odd)?;
    let mut fields: Vec<(i64, u32, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(odd)?.collect::<Result<_, _>>().map_err(odd)?;
    fields.sort();
    for (id, _, name) in fields { if let Some(m) = all.get_mut(&id) { m.fields.push(name); } }
    let mut q = db.prepare("select ntid, ord, config from templates").map_err(odd)?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?, r.get::<_, Vec<u8>>(2)?))).map_err(odd)? {
        let (id, ord, c) = r.map_err(odd)?;
        let p = proto(&c);
        if let Some(m) = all.get_mut(&id) { m.cards.push((ord, words_at(&p, 1), words_at(&p, 2))); }
    }
    Ok(all)
}

fn decks(db: &Connection) -> R<HashMap<i64, String>> {
    let new: i64 = db.query_row("select count(*) from sqlite_master where name = 'decks'", [], |r| r.get(0)).map_err(odd)?;
    if new > 0 {
        let mut q = db.prepare("select id, name from decks").map_err(odd)?;
        return q.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?.replace('\u{1f}', "::")))).map_err(odd)?.collect::<Result<_, _>>().map_err(odd);
    }
    let t: String = db.query_row("select decks from col", [], |r| r.get(0)).map_err(odd)?;
    let v: Value = serde_json::from_str(&t).map_err(odd)?;
    Ok(v.as_object().into_iter().flatten().filter_map(|(id, d)| Some((id.parse().ok()?, d["name"].as_str()?.to_owned()))).collect())
}
