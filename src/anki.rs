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
                due: if days { review_due(crt, due, &data) } else { due.clamp(1, 1 << 40) * 1000 }, interval: if kind == 2 { ivl.max(1) as f32 } else { 0.0 },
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

/// A card on its way out, from the side that has my pages.
pub struct Going { deck: String, what: What, sched: Vec<(u64, Sched)>, id: u64 }
enum What { Words(String, String), Picture { from: Shown, hides: Vec<[f32; 4]>, hints: Vec<String> } }
enum Shown { Image(String), Pdf(String, u32) }

const TABLES: &str = "
create table col (id integer primary key, crt integer not null, mod integer not null, scm integer not null, ver integer not null, dty integer not null, usn integer not null, ls integer not null, conf text not null, models text not null, decks text not null, dconf text not null, tags text not null);
create table notes (id integer primary key, guid text not null, mid integer not null, mod integer not null, usn integer not null, tags text not null, flds text not null, sfld integer not null, csum integer not null, flags integer not null, data text not null);
create table cards (id integer primary key, nid integer not null, did integer not null, ord integer not null, mod integer not null, usn integer not null, type integer not null, queue integer not null, due integer not null, ivl integer not null, factor integer not null, reps integer not null, lapses integer not null, left integer not null, odue integer not null, odid integer not null, flags integer not null, data text not null);
create table revlog (id integer primary key, cid integer not null, usn integer not null, ease integer not null, ivl integer not null, lastIvl integer not null, factor integer not null, time integer not null, type integer not null);
create table graves (usn integer not null, oid integer not null, type integer not null);
create index ix_notes_usn on notes (usn); create index ix_cards_usn on cards (usn); create index ix_revlog_usn on revlog (usn); create index ix_cards_nid on cards (nid); create index ix_cards_sched on cards (did, queue, due); create index ix_revlog_cid on revlog (cid); create index ix_notes_csum on notes (csum);";

const WORDS: i64 = 1_700_000_000_001;
const PICTURES: i64 = 1_700_000_000_002;

fn model(id: i64, name: &str, cloze: bool, fields: &[&str], q: &str, a: &str) -> Value {
    json!({ "id": id, "name": name, "type": i32::from(cloze), "mod": 0, "usn": 0, "sortf": 0, "did": null, "latexPre": "\\documentclass[12pt]{article}\n\\usepackage{amssymb,amsmath}\n\\begin{document}\n", "latexPost": "\\end{document}", "latexsvg": false,
        "css": ".card { font-family: arial; font-size: 20px; line-height: 1.5; text-align: center; color: black; background-color: white; }\nimg { max-width: 100%; }",
        "originalStockKind": if cloze { 6 } else { 1 }, "req": [[0, "any", [0]]],
        "tmpls": [{ "name": "Card 1", "ord": 0, "qfmt": q, "afmt": a, "bqfmt": "", "bafmt": "", "did": null, "bfont": "", "bsize": 0 }],
        "flds": fields.iter().enumerate().map(|(i, f)| json!({ "name": f, "ord": i, "sticky": false, "rtl": false, "font": "Arial", "size": 20, "media": [], "description": "", "tag": if cloze { json!(i) } else { Value::Null }, "preventDeletion": cloze && i < 4 })).collect::<Vec<_>>() })
}

/// Writes cards as one of Anki's files. Gives how many.
pub fn write(store: &Store, all: Vec<Going>, reviews: &[Review], to: &Path) -> R<usize> {
    let tmp = to.with_extension("anki2.tmp");
    let _ = std::fs::remove_file(&tmp);
    let part = to.with_extension("part");
    let done = write_to(store, all, reviews, &tmp, &part);
    let _ = std::fs::remove_file(&tmp);
    if done.is_ok() { std::fs::rename(&part, to).map_err(odd)?; } else { let _ = std::fs::remove_file(&part); }
    done
}

// Anki stores review dates as whole days. Restore our exact timestamp only
// while it still belongs to that day, so a reschedule in Anki takes priority.
fn review_due(crt: i64, day: i64, data: &Value) -> i64 {
    let start = (crt + day.clamp(-1_000_000, 1_000_000) * DAY) * 1000;
    data["pentine_due_ms"].as_i64()
        .filter(|ms| (start..start + DAY * 1000).contains(ms))
        .unwrap_or(start)
}

fn write_to(store: &Store, all: Vec<Going>, reviews: &[Review], tmp: &Path, part: &Path) -> R<usize> {
    let now = now_ms();
    // Anki counts the days cards are due in from a morning before any of them.
    let first = all.iter().flat_map(|g| &g.sched).map(|s| s.1).filter(|s| s.due > 0).map(|s| s.due.min(s.seen())).chain(reviews.iter().map(|r| r.at)).min().unwrap_or(now).clamp(1, now);
    let morning = jiff::Timestamp::from_millisecond(first).map_err(odd)?.to_zoned_datetime(jiff::tz::TimeZone::system()).date().at(4, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).map_err(odd)?.timestamp().as_second();
    let crt = if morning * 1000 > first { morning - DAY } else { morning };
    let mut db = Connection::open(tmp).map_err(odd)?;
    db.execute_batch("pragma journal_mode = off; pragma synchronous = off").map_err(odd)?;
    let db = db.transaction().map_err(odd)?;
    db.execute_batch(TABLES).map_err(odd)?;
    let mut decks: HashMap<String, i64> = HashMap::new();
    let deck = |id: i64, name: &str| json!({ "id": id, "name": name, "mod": 0, "usn": 0, "lrnToday": [0, 0], "revToday": [0, 0], "newToday": [0, 0], "timeToday": [0, 0], "collapsed": false, "browserCollapsed": false, "desc": "", "dyn": 0, "conf": 1, "extendNew": 0, "extendRev": 0 });
    let mut listed = serde_json::Map::from_iter([("1".to_owned(), deck(1, "Default"))]);
    let mut answers: HashMap<u64, Vec<&Review>> = HashMap::new();
    for r in reviews { answers.entry(r.card).or_default().push(r); }
    let mut zip = zip::ZipWriter::new(File::create(part).map_err(odd)?);
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let (mut named, mut ids, mut noted): (Vec<String>, HashSet<i64>, HashSet<i64>) = Default::default();
    let mut free = |id: u64, set: u8| { let mut id = if id > 100_000_000_000_000 { (id / 1000) as i64 % 10_000_000_000_000 } else { id as i64 }; let s = if set == 0 { &mut ids } else { &mut noted }; while !s.insert(id.max(1)) { id += 1; } id.max(1) };
    let mut put = |zip: &mut zip::ZipWriter<File>, name: String, b: &[u8]| -> R<String> {
        if !named.contains(&name) { zip.start_file(named.len().to_string(), how).map_err(odd)?; zip.write_all(b).map_err(odd)?; named.push(name.clone()); }
        Ok(name)
    };
    let mut n = 0;
    for (i, g) in all.iter().enumerate() {
        let did = match decks.get(&g.deck) { Some(d) => *d, None => { let d = now + decks.len() as i64; decks.insert(g.deck.clone(), d); listed.insert(d.to_string(), deck(d, &g.deck)); d } };
        let mut failed = None;
        let (mid, flds) = match &g.what {
            What::Words(f, b) => {
                let mut picture = |f: &str| match std::fs::read(store.image_path(f)).map_err(odd).and_then(|b| put(&mut zip, f.to_owned(), &b)) { Ok(n) => Some(n), Err(e) => { if !e.contains("No such") { failed = Some(e); } None } };
                (WORDS, [html(f, &mut picture), html(b, &mut picture)].join("\u{1f}"))
            }
            What::Picture { from, hides, hints } => {
                let (name, b) = match from {
                    Shown::Image(f) => (f.clone(), std::fs::read(store.image_path(f)).ok()),
                    Shown::Pdf(f, k) => (format!("{}-{}.png", f.trim_end_matches(".pdf"), k + 1), crate::pdf::png(store, f, *k, 1400).ok()),
                };
                let Some(b) = b else { continue };
                let name = put(&mut zip, name, &b)?;
                let over: Vec<String> = hides.iter().enumerate().map(|(i, r)| format!("{{{{c{}::image-occlusion:rect:left={:.4}:top={:.4}:width={:.4}:height={:.4}:oi=1}}}}", i + 1, r[0], r[1], r[2], r[3])).collect();
                let asked: Vec<String> = hints.iter().enumerate().filter(|h| !h.1.trim().is_empty()).map(|(i, h)| if hints.len() == 1 { safe(h) } else { format!("{}: {}", i + 1, safe(h)) }).collect();
                (PICTURES, [over.join("<br>"), format!("<img src=\"{name}\">"), asked.join("<br>"), String::new(), String::new()].join("\u{1f}"))
            }
        };
        if let Some(e) = failed { return Err(e); }
        let nid = free(g.id, 1);
        let sort = bare(flds.split('\u{1f}').next().unwrap_or_default());
        db.execute("insert into notes values (?, ?, ?, ?, -1, '', ?, ?, 0, 0, '')", params![nid, format!("{MINE}{}", g.id), mid, now / 1000, flds, sort]).map_err(odd)?;
        for (ord, (mark, s)) in g.sched.iter().enumerate() {
            let cid = free(*mark, 0);
            let missed = s.interval <= 0.0 && s.due > 0;
            let (kind, queue, due) = if s.due == 0 { (0, 0, i as i64 + 1) } else if missed { (3, 1, s.due / 1000) } else { (2, 2, (s.due / 1000 - crt).div_euclid(DAY)) };
            let mut data = if s.stable > 0.0 { json!({ "s": s.stable, "d": s.hard, "lrt": s.seen() / 1000 }) } else { json!({}) };
            if kind == 2 { data["pentine_due_ms"] = json!(s.due); }
            let data = data.to_string();
            let ivl = if s.due == 0 { 0 } else { (s.interval.round() as i64).max(1) };
            let ease = if s.due == 0 { 0 } else { ((s.ease * 1000.0) as i64).max(1300) };
            let mine = answers.get(mark).map(Vec::as_slice).unwrap_or_default();
            db.execute("insert into cards values (?, ?, ?, ?, ?, -1, ?, ?, ?, ?, ?, ?, ?, ?, 0, 0, 0, ?)", params![cid, nid, did, ord as i64, now / 1000, kind, queue, due, ivl, ease, s.reps.max(mine.len() as u32), s.lapses, if missed { 1001 } else { 0 }, data]).map_err(odd)?;
            for (k, r) in mine.iter().enumerate() {
                let next = mine.get(k + 1).map_or(s.interval, |n| n.days);
                let whole = |d: f32| if d >= 1.0 { d.round() as i64 } else { -((d * DAY as f32) as i64).max(60) };
                let mut at = r.at;
                while db.execute("insert or ignore into revlog values (?, ?, -1, ?, ?, ?, ?, 0, ?)", params![at, cid, r.grade, whole(next), if k == 0 { 0 } else { whole(r.days) }, ease, i32::from(k > 0)]).map_err(odd)? == 0 { at += 1; }
            }
            n += 1;
        }
    }
    let models = json!({
        WORDS.to_string(): model(WORDS, "Pentine card", false, &["Front", "Back"], "{{Front}}", "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}"),
        PICTURES.to_string(): model(PICTURES, "Pentine picture card", true, &["Occlusion", "Image", "Header", "Back Extra", "Comments"], &over(""), &over("{{#Back Extra}}<div>{{Back Extra}}</div>{{/Back Extra}}")),
    });
    let conf = json!({ "nextPos": all.len() + 1, "estTimes": true, "activeDecks": [1], "sortType": "noteFld", "timeLim": 0, "sortBackwards": false, "addToCur": true, "curDeck": 1, "newSpread": 0, "dueCounts": true, "curModel": WORDS.to_string(), "collapseTime": 1200, "schedVer": 2 });
    let dconf = json!({ "1": { "id": 1, "name": "Default", "mod": 0, "usn": 0, "maxTaken": 60, "autoplay": true, "timer": 0, "replayq": true, "dyn": false,
        "new": { "bury": false, "delays": [1.0, 10.0], "initialFactor": 2500, "ints": [1, 4, 0], "order": 1, "perDay": 20 }, "rev": { "bury": false, "ease4": 1.3, "ivlFct": 1.0, "maxIvl": 36500, "perDay": 200, "hardFactor": 1.2 }, "lapse": { "delays": [10.0], "leechAction": 1, "leechFails": 8, "minInt": 1, "mult": 0.0 } } });
    db.execute("insert into col values (1, ?, ?, ?, 11, 0, 0, 0, ?, ?, ?, ?, '{}')", params![crt, now, now, conf.to_string(), models.to_string(), Value::Object(listed).to_string(), dconf.to_string()]).map_err(odd)?;
    db.commit().map_err(odd)?;
    let packed = zip::write::SimpleFileOptions::default().large_file(true);
    zip.start_file("collection.anki2", packed).map_err(odd)?;
    std::io::copy(&mut File::open(tmp).map_err(odd)?, &mut zip).map_err(odd)?;
    zip.start_file("media", packed).map_err(odd)?;
    let list: serde_json::Map<String, Value> = named.iter().enumerate().map(|(i, n)| (i.to_string(), json!(n))).collect();
    zip.write_all(Value::Object(list).to_string().as_bytes()).map_err(odd)?;
    zip.finish().map_err(odd)?.sync_all().map_err(odd)?;
    Ok(n)
}

/// The picture with its masks, which Anki's own script draws.
fn over(more: &str) -> String {
    format!("{{{{#Header}}}}<div>{{{{Header}}}}</div>{{{{/Header}}}}<div style=\"display: none\">{{{{cloze:Occlusion}}}}</div><div id=\"err\"></div><div id=\"image-occlusion-container\">{{{{Image}}}}<canvas id=\"image-occlusion-canvas\"></canvas></div><script>try {{ anki.imageOcclusion.setup(); }} catch (e) {{ document.getElementById(\"err\").textContent = \"This needs Anki 23.10 or later: \" + e; }}</script>{more}")
}

impl App {
    /// Every card of a page, or of all of them, ready to be written out.
    pub fn going(&self, only: Option<Id>) -> Vec<Going> {
        let mut out = Vec::new();
        for p in self.pages.iter().filter(|p| only.is_none_or(|id| id == p.id)) {
            let deck = p.folder.split(" / ").filter(|f| !f.is_empty()).chain([crate::side::called(p).as_str()]).map(|n| n.replace("::", ":")).collect::<Vec<_>>().join("::");
            let mut pictures: Vec<Id> = Vec::new();
            for (c, sched) in &self.glance(p).cards {
                if let CardKey::Shape(id) = &c.key && let Some(Kind::Hide { on, .. }) = p.shapes.iter().find(|s| s.id == *id).map(|s| &s.kind) { if !pictures.contains(on) { pictures.push(*on); } continue; }
                let Some((front, back, _)) = self.card(c) else { continue };
                out.push(Going { deck: deck.clone(), what: What::Words(front, back), sched: vec![(c.mark(), *sched)], id: c.mark() });
            }
            for on in pictures {
                let Some(pic) = p.shapes.iter().find(|s| s.id == on) else { continue };
                let from = match &pic.kind { Kind::Image { file, .. } => Shown::Image(file.clone()), Kind::Pdf { file, n, .. } => Shown::Pdf(file.clone(), *n), _ => continue };
                let (mut hides, mut hints, mut sched) = (Vec::new(), Vec::new(), Vec::new());
                for s in &p.shapes { if let Kind::Hide { on: o, hint, sched: k, .. } = &s.kind && *o == on {
                    let [x, y] = [((s.x - pic.x) / pic.w).clamp(0.0, 1.0), ((s.y - pic.y) / pic.h).clamp(0.0, 1.0)];
                    hides.push([x, y, (s.w / pic.w).min(1.0 - x), (s.h / pic.h).min(1.0 - y)]);
                    hints.push(hint.clone());
                    sched.push((s.id, *k));
                } }
                out.push(Going { deck: deck.clone(), what: What::Picture { from, hides, hints }, sched, id: on });
            }
        }
        out
    }

    pub fn save_anki(&mut self, only: Option<Id>, to: PathBuf) {
        self.finish_edit();
        let all = self.going(only);
        if all.is_empty() { return self.tell_me("There are no flashcards to save"); }
        let Some(store) = self.store.clone() else { return };
        let reviews = self.reviews.clone();
        self.links.wire.aside(move |say| say(match write(&store, all, &reviews, &to) {
            Ok(n) => News::Said(format!("Saved {n} {} to {}", if n == 1 { "card" } else { "cards" }, to.display())),
            Err(e) => News::Bad(format!("Couldn't save the cards: {e}")),
        }));
    }

    /// Saves cards to the downloads folder, under a name that's free.
    pub fn keep_anki(&mut self, every: bool) {
        let Some(dir) = crate::port::downloads() else { return };
        let name: String = if every { "Pentine cards".into() } else { crate::side::called(self.page()).chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect() };
        let to = (1..).map(|n| dir.join(if n == 1 { format!("{}.apkg", name.trim()) } else { format!("{} {n}.apkg", name.trim()) })).find(|p| !p.exists()).unwrap_or_default();
        self.save_anki((!every).then(|| self.page().id), to);
    }

    pub fn choose_anki(&mut self, tx: &mut Tx) {
        self.finish_edit();
        tx.open_files(FileDialogOptions { title: "Bring in cards from Anki".into(), filters: vec![("Anki".into(), vec!["apkg".into(), "colpkg".into()])], ..Default::default() },
            |s: &mut App, r: Result<Option<Vec<PathBuf>>, rune::FileDialogError>, _: &mut Tx| match r {
                Ok(Some(p)) => s.bring_anki(p),
                Ok(None) => {}
                Err(e) => s.problem = Some(format!("Couldn't open the file picker: {e}. Dropping files on the page works too")),
            });
    }

    pub fn bring_anki(&mut self, files: Vec<PathBuf>) {
        let Some(store) = self.store.clone() else { return self.tell_me("Nothing is being saved in this run, so cards have nowhere to go") };
        self.tell_me("Reading the cards");
        for f in files {
            let store = store.clone();
            self.links.wire.aside(move |say| {
                let r = read(&store, &f).map_err(|e| format!("Couldn't bring in {}: {e}", f.file_name().unwrap_or_default().to_string_lossy()));
                say(News::Cards(Box::new(r)));
            });
        }
    }

    /// Puts what was read on pages. Cards I have already are changed where they are, and keep their
    /// own schedule when it's the later one.
    pub fn cards_came(&mut self, r: R<Haul>) -> Option<String> {
        let haul = match r { Ok(h) => h, Err(e) => { self.problem = Some(e); return None } };
        self.finish_edit();
        let mut where_: HashMap<Id, (usize, usize)> = self.pages.iter().enumerate().flat_map(|(i, p)| p.shapes.iter().enumerate().map(move |(j, s)| (s.id, (i, j)))).collect();
        let marks: HashSet<u64> = self.pages.iter().flat_map(|p| self.glance(p).cards.clone()).map(|c| c.0.mark()).collect();
        let (mut new, mut same, mut first) = (0, 0, None);
        let mut touched: HashSet<usize> = HashSet::new();
        let mut home: HashMap<u64, Id> = HashMap::new();
        for d in haul.decks {
            let mut fresh: Vec<Shape> = Vec::new();
            let mut beside = None;
            for s in d.shapes {
                if let Some(&(i, j)) = where_.get(&s.id) {
                    beside = Some(i);
                    home.insert(s.id, self.pages[i].id);
                    let was = &self.pages[i].shapes[j];
                    let mut n = (**was).clone();
                    if let (Kind::Card { front, back, .. }, Kind::Card { front: f, back: b, .. }) = (&mut n.kind, &s.kind) { (*front, *back) = (f.clone(), b.clone()); }
                    if let (Some(a), Some(b)) = (n.sched(), s.sched()) && b.due != 0 && (a.due == 0 || b.seen() > a.seen()) { n.set_sched(b); }
                    same += usize::from(s.sched().is_some());
                    if n != **was { n.rev = next_rev(); self.pages[i].shapes[j] = Rc::new(n); touched.insert(i); }
                } else if marks.contains(&s.id) { same += 1; } else { new += usize::from(s.sched().is_some()); fresh.push(s); }
            }
            if fresh.is_empty() { continue; }
            // Labels go with their picture, so a page is only cut between other things.
            let mut from = 0;
            let mut parts: Vec<Vec<Shape>> = Vec::new();
            for k in 1..=fresh.len() { if k == fresh.len() || k - from >= FULL && fresh[k].on().is_none() { from = k; parts.push(Vec::new()); } }
            let (mut it, mut left) = (fresh.into_iter().peekable(), parts.len());
            for p in &mut parts { while let Some(s) = it.peek() && (left == 1 || p.len() < FULL || s.on().is_some()) { p.extend(it.next()); } left -= 1; }
            for (k, mut shapes) in parts.into_iter().enumerate() {
                let i = if let Some(i) = beside.filter(|i| k == 0 && self.pages[*i].shapes.len() + shapes.len() <= FULL * 2) { i } else {
                    let name = if k == 0 { d.title.clone() } else { format!("{} {}", d.title, k + 1) };
                    let mut p = Page::new(&name);
                    for n in 2.. { if self.page_called(&p.title).is_none() { break; } p.title = format!("{name} ({n})"); }
                    p.folder.clone_from(&d.folder);
                    // The cards start where the text would, which stands to their left.
                    p.column = Some(Column { x: -800.0, ..Column::default() });
                    self.pages.push(p);
                    self.pages.len() - 1
                };
                let below = self.pages[i].shapes.iter().map(|s| s.y + s.h).fold(f32::NEG_INFINITY, f32::max);
                lay_out(&mut shapes, 0.0, if below.is_finite() { below + 60.0 } else { 0.0 });
                let pid = self.pages[i].id;
                for s in &shapes { home.insert(s.id, pid); }
                let at = self.pages[i].shapes.len();
                for (j, s) in shapes.iter().enumerate() { where_.insert(s.id, (i, at + j)); }
                self.pages[i].shapes.extend(shapes.into_iter().map(Rc::new));
                touched.insert(i);
                first.get_or_insert(pid);
            }
        }
        for i in touched { let p = &mut self.pages[i]; (p.rev, p.edited) = (next_rev(), now_ms()); self.dirty.insert(p.id); }
        self.fresh_save();
        let had: HashSet<(i64, u64)> = self.reviews.iter().map(|r| (r.at, r.card)).collect();
        let reviews: Vec<Review> = haul.reviews.into_iter().filter(|r| !had.contains(&(r.at, r.card))).filter_map(|r| Some(Review { page: *home.get(&r.card)?, ..r })).collect();
        if let Some(Err(e)) = self.store.as_ref().filter(|_| !self.bare).map(|s| s.log_reviews(&reviews)) { self.problem = Some(format!("Couldn't note the answers down: {e}")); }
        self.reviews.extend(reviews);
        self.reviews.sort_by_key(|r| r.at);
        if let Some(id) = first { self.study = None; self.open_id(id); self.fit_soon = true; } else { let i = self.cur; self.open(i); }
        let many = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        let mut t = format!("Brought in {}", many(new, "card"));
        if same > 0 { t.push_str(&format!(", {} were here already", many(same, "card"))); }
        if haul.set_aside > 0 { t.push_str(&format!(". {} left out", many(haul.set_aside, "suspended card"))); }
        if haul.sounds > 0 { t.push_str(&format!(". {} left out", many(haul.sounds, "sound"))); }
        if haul.lost > 0 { t.push_str(&format!(". {} couldn't be read", many(haul.lost, "picture"))); }
        self.tell_me(t.clone());
        Some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(t: &str) -> String { markdown(t, &mut |n| Some(format!("kept-{n}"))) }

    #[test]
    fn a_cards_html_reads_the_same_as_markdown() {
        assert_eq!(md("What makes <b>ATP</b>?<br>Say <i> where </i>."), "What makes **ATP**?  \nSay *where* .");
        assert_eq!(md("<div>one</div><div>two &amp; three</div>"), "one\n\ntwo & three");
        assert_eq!(md("<ul><li>a</li><li>b<ol><li>c</li><li>d</li></ol></li></ul>end"), "- a\n- b\n   1. c\n   2. d\n\nend");
        assert_eq!(md("2*3 costs $5, a_b _c_ {{x}}"), "2\\*3 costs \\$5, a_b \\_c\\_ {\\{x}}");
        assert_eq!(md(r"\(a_1 &lt; b\) and \[x^2\] or [$]y[/$]"), "$a_1 < b$ and\n\n$$x^2$$\n\nor $y$");
        assert_eq!(md("<img src=\"a%20b.png\"><script>x()</script><style>.a{}</style>!"), "![](kept-a b.png)!");
        assert_eq!(md("<table><tr><td>a</td><td>b|c</td></tr><tr><td>1</td><td>2</td></tr></table>"), "| a | b\\|c |\n| --- | --- |\n| 1 | 2 |");
        assert_eq!(md("H<sub>2</sub>O <a href=\"https://x.org\">x</a> 3 < 4 &#8594; &nope;"), "H$_{\\text{2}}$O [x](https://x.org) 3 < 4 → &nope;");
        // Nothing in a broken one trips it.
        for t in ["<", "<b", "&", "{{c1::", "</b></li></tr>", "\\(", "<td>é</td", "<img src=>", "<li><li>", "<!--"] { md(t); cloze(t, 1, true); }
    }

    #[test]
    fn markdown_goes_out_as_html_and_back() {
        for t in ["**a** and *b* `c<d`", "$x<1$", "- a\n- b", "1. a\n2. b", "one  \ntwo", "![](p.png) x", "[t](https://u.v)", "2\\*3", "5 < 6 & 7"] {
            let h = html(t, &mut |f| Some(f.to_owned()));
            assert_eq!(markdown(&h, &mut |f| Some(f.to_owned())), t, "{h}");
        }
    }

    #[test]
    fn templates_and_blanks_are_filled_in_as_anki_does() {
        let m = Model { cloze: false, fields: vec!["Front".into(), "Back".into(), "More".into()], cards: vec![(0, "{{Front}}{{#More}} (more){{/More}}{{^More}} (no more){{/More}}{{type:Back}}".into(), "{{FrontSide}}<hr id=answer>{{Back}}".into())] };
        assert_eq!(sides(&m, 0, &["Q", "A", " <br> "], "D"), Some(("Q (no more)".into(), "A".into())));
        assert_eq!(cloze("{{c1::Paris::city}} in {{c2::France, {{c1::EU}}}}", 1, false), ("<b>[city]</b> in France, <b>[...]</b>".into(), true));
        assert_eq!(cloze("{{c1::Paris::city}} in {{c2::France}}", 2, true).0, "Paris in <b>France</b>");
        assert_eq!(masks("{{c2::image-occlusion:rect:left=.1:top=.2:width=.3:height=.4:oi=1}}<br>{{c1::image-occlusion:polygon:points=0.1,0.1 0.3,0.2}}"), [(2, [0.1, 0.2, 0.3, 0.4]), (1, [0.1, 0.1, 0.3 - 0.1, 0.1])]);
    }

    #[test]
    fn review_time_survives_a_round_trip_but_not_a_reschedule() {
        let crt = 1_700_000_000;
        let start = (crt + 2 * DAY) * 1000;
        let exact = start + 20_700_123;
        let data = json!({ "pentine_due_ms": exact });
        assert_eq!(review_due(crt, 2, &data), exact);
        assert_eq!(review_due(crt, 3, &data), start + DAY * 1000);
        assert_eq!(review_due(crt, 1, &data), start - DAY * 1000);
        assert_eq!(review_due(crt, 2, &json!({})), start);
    }

    /// Decks saved by Anki 26.11 itself, in its new kind of file and its old one.
    #[test]
    fn decks_from_anki_come_in_go_out_and_are_known_again() {
        for file in ["new", "old"] {
            let dir = std::env::temp_dir().join(format!("canvas-anki-{}", new_id()));
            let store = Store::at(&dir).unwrap();
            let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/anki/{file}.apkg"));
            let mut a = App::new(vec![Page::new("Mine")], Some(store.clone()));
            assert_eq!(a.cards_came(read(&store, &from)).unwrap(), "Brought in 8 cards. 1 suspended card left out. 1 sound left out");
            let page = |a: &App, n: &str| a.pages.iter().find(|p| p.title == n).unwrap().clone();
            let cells = page(&a, "Cells");
            assert_eq!((cells.folder.as_str(), cells.shapes.len(), page(&a, "Maths").shapes.len(), a.pages.len()), ("Bio", 6, 3, 3));
            let atp = cells.shapes.iter().find(|s| matches!(&s.kind, Kind::Card { front, back, .. } if front == "What makes **ATP**?  \nSay where." && back == "The *mitochondria*\n\n- inner membrane\n- matrix")).unwrap();
            let k = atp.sched().unwrap();
            assert!(k.interval >= 7.0 && (k.stable - 8.2956).abs() < 1e-3 && k.last > 0 && k.due > k.last, "{k:?}");
            assert_eq!(cells.shapes.iter().filter(|s| matches!(&s.kind, Kind::Hide { hint, .. } if hint == "Name the part")).count(), 2);
            assert_eq!(a.reviews.len(), 3);
            for (i, x) in cells.shapes.iter().enumerate() { for y in &cells.shapes[i + 1..] {
                let apart = x.x + x.w <= y.x || y.x + y.w <= x.x || x.y + x.h <= y.y || y.y + y.h <= x.y;
                assert!(apart || x.on() == Some(y.id) || y.on() == Some(x.id), "nothing lies on anything else");
            } }

            // Out and in again: nothing twice, here or on a computer that has none of it.
            let out = dir.join("out.apkg");
            assert_eq!(write(&store, a.going(None), &a.reviews, &out).unwrap(), 8);
            for f in [&from, &out] { assert!(a.cards_came(read(&store, f)).unwrap().starts_with("Brought in 0 cards, 8 cards were here already")); }
            assert_eq!((a.reviews.len(), a.pages.len()), (3, 3));
            let mut b = App::new(vec![Page::new("Other")], Some(store.clone()));
            b.cards_came(read(&store, &out)).unwrap();
            let there = page(&b, "Cells").shapes.iter().find(|s| s.id == atp.id).unwrap().clone();
            assert_eq!(there.kind, atp.kind);
            // Changed in Anki, reviewed here: the new words, and my schedule.
            let i = a.pages.iter().position(|p| p.title == "Cells").unwrap();
            let j = a.pages[i].shapes.iter().position(|s| s.id == atp.id).unwrap();
            let mine = k.graded(crate::srs::Grade::Good, now_ms() + 1000, &Default::default());
            a.pages[i].shapes[j] = Rc::new(Shape { kind: Kind::Card { front: "Old words".into(), back: String::new(), sched: mine }, ..(**atp).clone() });
            a.cards_came(read(&store, &from)).unwrap();
            assert!(matches!(&a.pages[i].shapes[j].kind, Kind::Card { front, sched, .. } if front.contains("ATP") && *sched == mine));
            assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with(".anki")), "nothing's left behind");
            std::fs::write(dir.join("bad.apkg"), b"PK nothing").unwrap();
            assert!(read(&store, &dir.join("bad.apkg")).is_err());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// `ANKI=<file> cargo test --release anki_time -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn anki_time() {
        let Some(f) = std::env::var_os("ANKI") else { return };
        let dir = std::env::temp_dir().join(format!("canvas-anki-{}", new_id()));
        let store = Store::at(&dir).unwrap();
        let t = std::time::Instant::now();
        let h = read(&store, Path::new(&f)).unwrap();
        let (n, a) = (h.decks.iter().map(|d| d.shapes.len()).sum::<usize>(), t.elapsed());
        let mut s = App::new(vec![Page::new("Mine")], Some(store.clone()));
        let t = std::time::Instant::now();
        s.cards_came(Ok(h));
        let b = t.elapsed();
        let t = std::time::Instant::now();
        s.save();
        let c = t.elapsed();
        let t = std::time::Instant::now();
        let all = s.going(None);
        let d = t.elapsed();
        let t = std::time::Instant::now();
        write(&store, all, &s.reviews, &dir.join("out.apkg")).unwrap();
        println!("  {n} cards, {} answers, {} pages: read {a:.1?} aside, onto pages {b:.1?}, saved {c:.1?}. Out: gathered {d:.1?}, written {:.1?} aside", s.reviews.len(), s.pages.len(), t.elapsed());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
