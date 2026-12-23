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

/// Reads all of something that may be packed with zstd, up to a size.
fn open_up(b: Vec<u8>, most: u64) -> R<Vec<u8>> {
    if !b.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) { return Ok(b); }
    let mut out = Vec::new();
    ruzstd::decoding::StreamingDecoder::new(&b[..]).map_err(odd)?.take(most + 1).read_to_end(&mut out).map_err(odd)?;
    if out.len() as u64 > most { return Err("it's too big".into()); }
    Ok(out)
}

struct Media { zip: zip::ZipArchive<File>, by: HashMap<String, String>, kept: HashMap<String, Option<(String, [f32; 2])>>, store: Store, lost: usize }

impl Media {
    /// Keeps a picture with mine, once, and gives its file and size.
    fn keep(&mut self, name: &str) -> Option<(String, [f32; 2])> {
        if let Some(k) = self.kept.get(name) { return k.clone(); }
        let got = self.by.get(name).cloned().and_then(|n| {
            let mut b = Vec::new();
            self.zip.by_name(&n).ok()?.take(MOST_FILE).read_to_end(&mut b).ok()?;
            let b = open_up(b, MOST_FILE).ok()?;
            let ext = crate::web::kind_of(&b)?;
            let size = crate::web::measure(&b)?;
            // Named after what's in it, so bringing a deck in again doesn't keep it twice.
            let mut h = DefaultHasher::new();
            b.hash(&mut h);
            let file = format!("anki-{:016x}.{ext}", h.finish());
            let to = self.store.image_path(&file);
            if !to.exists() { std::fs::write(to, b).ok()?; }
            Some((file, size))
        });
        if got.is_none() { self.lost += 1; }
        self.kept.insert(name.to_owned(), got.clone());
        got
    }
}

/// About how tall a card comes out. Its real height is known once it's been drawn.
fn tall(t: &str) -> f32 {
    let shown = crate::pics::files(t).count() as f32 * 190.0;
    t.lines().filter(|l| !l.trim().is_empty()).map(|l| (l.chars().count() as f32 / 38.0).ceil() * 23.0).sum::<f32>() + shown + 14.0
}

const COLS: usize = 4;
const CARD: f32 = 300.0;
const GAP: f32 = 24.0;

/// Sets shapes out in columns, each next one where there's most room.
fn lay_out(shapes: &mut [Shape], x: f32, y: f32) {
    let mut ends = [y; COLS];
    let mut moved: HashMap<Id, [f32; 2]> = HashMap::new();
    for s in shapes {
        if let Some(d) = s.on().and_then(|on| moved.get(&on)) { s.x += d[0]; s.y += d[1]; continue; }
        let wide = ((s.w + GAP) / (CARD + GAP)).ceil().clamp(1.0, COLS as f32) as usize;
        let at = |c: usize| ends[c..c + wide].iter().copied().fold(y, f32::max);
        let c = (0..=COLS - wide).min_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap_or(0);
        let to = [x + c as f32 * (CARD + GAP), at(c)];
        moved.insert(s.id, [to[0] - s.x, to[1] - s.y]);
        [s.x, s.y] = to;
        for e in &mut ends[c..c + wide] { *e = to[1] + s.h + GAP; }
    }
}

/// The masks of one of Anki's picture cards, by card, as shares of the picture.
fn masks(t: &str) -> Vec<(u32, [f32; 4])> {
    let mut out = Vec::new();
    for (i, _) in t.match_indices("{{c") {
        let Some(body) = t[i + 3..].split("}}").next() else { continue };
        let Some((n, rest)) = body.split_once("::") else { continue };
        let Some(rest) = rest.strip_prefix("image-occlusion:") else { continue };
        let mut p = rest.split(':');
        let kind = p.next().unwrap_or_default();
        let v: HashMap<&str, &str> = p.filter_map(|x| x.split_once('=')).collect();
        let f = |k: &str| v.get(k).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
        let r = match kind {
            "rect" => [f("left"), f("top"), f("width"), f("height")],
            "ellipse" => [f("left"), f("top"), f("rx") * 2.0, f("ry") * 2.0],
            "polygon" => {
                let at: Vec<P> = v.get("points").into_iter().flat_map(|p| p.split_whitespace()).filter_map(|p| { let (x, y) = p.split_once(',')?; Some([x.parse().ok()?, y.parse().ok()?]) }).collect();
                if at.is_empty() { continue; }
                let r = crate::geom::Rect::of(&at);
                [r.x, r.y, r.w, r.h]
            }
            _ => continue,
        };
        if let Ok(n) = n.parse() && r[2] > 0.0 && r[3] > 0.0 { out.push((n, r)); }
    }
    out
}

/// A note's id, kept apart from a card's: Anki numbers both by the clock.
fn note_shape(nid: i64) -> Id { nid as u64 | 1 << 50 }
/// How a card of mine is known in Anki, so taking it there twice changes it instead of adding it.
const MINE: &str = "canvas:";

/// Reads a file of cards.
pub fn read(store: &Store, from: &Path) -> R<Haul> {
    let mut zip = zip::ZipArchive::new(File::open(from).map_err(odd)?).map_err(|_| "it isn't one of Anki's files".to_owned())?;
    let name = ["collection.anki21b", "collection.anki21", "collection.anki2"].into_iter().find(|n| zip.index_for_name(n).is_some()).ok_or("there are no cards in it")?;
    // SQLite reads from the disk, so it's unpacked beside my pages and taken away after.
    let tmp = store.root().join(format!(".anki-{}", new_id()));
    struct Gone(PathBuf);
    impl Drop for Gone { fn drop(&mut self) { for end in ["", "-wal", "-shm"] { let mut p = self.0.clone().into_os_string(); p.push(end); let _ = std::fs::remove_file(p); } } }
    let _gone = Gone(tmp.clone());
    {
        let f = zip.by_name(name).map_err(odd)?;
        let mut to = File::create(&tmp).map_err(odd)?;
        let n = if name.ends_with('b') { std::io::copy(&mut ruzstd::decoding::StreamingDecoder::new(f).map_err(odd)?.take(MOST_CARDS + 1), &mut to) } else { std::io::copy(&mut f.take(MOST_CARDS + 1), &mut to) }.map_err(odd)?;
        if n > MOST_CARDS { return Err("it's too big".into()); }
    }
    let db = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(odd)?;
    let _ = db.execute_batch("pragma trusted_schema = off");
    // Names are kept in an order SQLite doesn't know, and it won't read the tables without one.
    db.create_collation("unicase", |a, b| a.to_lowercase().cmp(&b.to_lowercase())).map_err(odd)?;
    let list = { let mut b = Vec::new(); if let Ok(f) = zip.by_name("media") { f.take(MOST_FILE).read_to_end(&mut b).map_err(odd)?; } open_up(b, MOST_FILE)? };
    let by: HashMap<String, String> = match serde_json::from_slice::<HashMap<String, String>>(&list) {
        Ok(m) => m.into_iter().map(|(n, name)| (name, n)).collect(),
        Err(_) => proto(&list).iter().filter(|f| f.0 == 1).enumerate().map(|(i, f)| { let e = proto(f.2); (words_at(&e, 1), e.iter().find(|x| x.0 == 255).map_or(i as u64, |x| x.1).to_string()) }).collect(),
    };
    let mut media = Media { zip, by, kept: HashMap::new(), store: store.clone(), lost: 0 };
    haul(&db, &mut media)
}

fn haul(db: &Connection, media: &mut Media) -> R<Haul> {
    let (models, names) = (models(db)?, decks(db)?);
    let crt: i64 = db.query_row("select crt from col", [], |r| r.get(0)).map_err(odd)?;
    let mut out = Haul::default();
    // Every answer, by card.
    let mut last: HashMap<i64, i64> = HashMap::new();
    let mut log: Vec<(i64, i64, u8, f32, f32)> = Vec::new();
    {
        let mut q = db.prepare("select id, cid, ease, lastIvl from revlog where ease between 1 and 4 order by id").map_err(odd)?;
        for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, u8>(2)?, r.get::<_, f64>(3)?))).map_err(odd)? {
            let (at, cid, ease, ivl) = r.map_err(odd)?;
            let since = last.insert(cid, at).map_or(0.0, |b| (at - b) as f32 / 86_400_000.0);
            log.push((at, cid, ease, if ivl > 0.0 { ivl as f32 } else { (ivl.abs() / DAY as f64) as f32 }, since));
        }
    }
    let mut kept: HashSet<i64> = HashSet::new();
    let mut by: Vec<(String, Vec<Shape>)> = Vec::new();
    let mut at: HashMap<i64, usize> = HashMap::new();
    let mut pictures: HashMap<i64, bool> = HashMap::new();
    let mut q = db.prepare("select c.id, c.nid, c.did, c.ord, c.type, c.queue, c.due, c.ivl, c.factor, c.reps, c.lapses, c.odue, c.odid, c.data, n.mid, n.flds, n.guid from cards c join notes n on n.id = c.nid order by c.type = 0 desc, case when c.type = 0 then c.due else 0 end, c.nid, c.ord").map_err(odd)?;
    let mut rows = q.query([]).map_err(odd)?;
    while let Some(r) = rows.next().map_err(odd)? {
        let int = |i: usize| r.get::<_, i64>(i).unwrap_or(0);
        let (cid, nid, did, ord, kind, queue, due, ivl) = (int(0), int(1), if int(12) != 0 { int(12) } else { int(2) }, int(3), int(4), int(5), if int(11) != 0 { int(11) } else { int(6) }, int(7));
        // Cards I put aside in Anki stay put aside.
        if queue == -1 { out.set_aside += 1; continue; }
        let (flds, guid): (String, String) = (r.get(15).map_err(odd)?, r.get(16).unwrap_or_default());
        let Some(model) = models.get(&int(14)) else { continue };
        let data: Value = serde_json::from_str(&r.get::<_, String>(13).unwrap_or_default()).unwrap_or(Value::Null);
        let num = |k: &str| data[k].as_f64().unwrap_or(0.0) as f32;
        let mut sched = Sched::default();
        if kind != 0 {
            let days = kind == 2 || queue == 3;
            sched = Sched {
                due: if days { (crt + due.clamp(-1_000_000, 1_000_000) * DAY) * 1000 } else { due.clamp(1, 1 << 40) * 1000 }, interval: if kind == 2 { ivl.max(1) as f32 } else { 0.0 },
                ease: if int(8) > 0 { int(8) as f32 / 1000.0 } else { 2.5 }, reps: if kind == 2 { int(9).max(1) as u32 } else { 0 }, lapses: int(10).max(0) as u32,
                stable: num("s").max(0.0), hard: if num("s") > 0.0 { num("d").clamp(1.0, 10.0) } else { 0.0 }, last: last.get(&cid).copied().unwrap_or(0),
            };
        }
        let deck = names.get(&did).cloned().unwrap_or_else(|| "Anki".into());
        let fields: Vec<&str> = flds.split('\u{1f}').collect();
        let k = *at.entry(did).or_insert_with(|| { by.push((deck.clone(), Vec::new())); by.len() - 1 });
        let id = guid.strip_prefix(MINE).and_then(|g| g.parse::<Id>().ok()).unwrap_or(cid as u64);
        // Its own picture cards become mine: the picture, with a label for each card.
        let hides = fields.first().map(|f| masks(f)).unwrap_or_default();
        if model.cloze && !hides.is_empty() {
            let pic = if guid.starts_with(MINE) { id } else { note_shape(nid) };
            if let std::collections::hash_map::Entry::Vacant(e) = pictures.entry(nid) {
                let got = fields.get(1).and_then(|f| attr(&f[f.find("<img")?..], "src")).and_then(|s| media.keep(&percent(&s)).map(|p| (p, s)));
                e.insert(got.is_some());
                if let Some(((file, [w, h]), name)) = got {
                    let k2 = (560.0 / w).min(560.0 / h).min(1.0);
                    let mut s = Shape::new(Kind::Image { file, name }, 0.0, 0.0, (w * k2).round(), (h * k2).round(), Style::default());
                    s.id = pic;
                    by[k].1.push(s);
                }
            }
            let Some([w, h]) = by[k].1.iter().find(|s| s.id == pic).map(|s| [s.w, s.h]) else { continue };
            let hint = fields.get(2).map(|f| bare(f)).unwrap_or_default().trim().to_owned();
            for (j, (_, r)) in hides.iter().filter(|m| i64::from(m.0) == ord + 1).enumerate() {
                let mut s = Shape::new(Kind::Hide { on: pic, hint: hint.clone(), open: false, sched }, r[0] * w, r[1] * h, r[2] * w, r[3] * h, Style::default());
                s.id = cid as u64 | (j as u64) << 48;
                by[k].1.push(s);
            }
            kept.insert(cid);
            continue;
        }
        let Some((front, back)) = sides(model, ord as u32, &fields, &deck) else { continue };
        let mut turn = |h: &str| {
            let mut h = h.to_owned();
            while let Some(a) = h.find("[sound:") && let Some(b) = h[a..].find(']') { h.replace_range(a..=a + b, ""); out.sounds += 1; }
            markdown(&h, &mut |n| media.keep(n).map(|p| p.0))
        };
        let (front, back) = (turn(&front), turn(&back));
        if front.is_empty() && back.is_empty() { continue; }
        let h = (tall(&front) + tall(&back)).clamp(70.0, 900.0);
        let mut s = Shape::new(Kind::Card { front, back, sched }, 0.0, 0.0, CARD, h, Style::default());
        s.id = id;
        by[k].1.push(s);
        kept.insert(cid);
        if id != cid as u64 { for l in log.iter_mut().filter(|l| l.1 == cid) { l.1 = id as i64; } kept.insert(id as i64); }
    }
    out.lost = media.lost;
    out.reviews = log.into_iter().filter(|l| kept.contains(&l.1)).map(|(at, card, grade, days, since)| Review { at, page: 0, grade, days, card: card as u64, since }).collect();
    by.retain(|d| !d.1.is_empty());
    out.decks = by.into_iter().map(|(name, shapes)| { let (folder, title) = name.rsplit_once("::").unwrap_or(("", &name)); Deck { folder: folder.replace("::", " / "), title: title.to_owned(), shapes } }).collect();
    if out.decks.is_empty() { return Err(if out.set_aside > 0 { "every card in it is suspended".into() } else { "there are no cards in it".into() }); }
    Ok(out)
}

// Out to Anki.
