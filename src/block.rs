//! Blocks from plugins on the page: drawing what one gave back, the sliders, buttons and handles in
//! it, and the form beside it that means nobody has to know how it's written.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use rune::{Align, Color, Cursor, Drag, El, Key, KeyEvent, LineCap, Phase, ScrollSpec, Shape as Path, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
use rune_kit::{Switch, math};
use serde_json::Value;

use crate::app::{App, Snapshot};
use crate::board::md;
use crate::deck::What;
use crate::model::*;
use crate::part::Alert;
use crate::plug::{self, Body, Made, Type};
use crate::theme::*;
use crate::ui::Edges;
use crate::{graph, write};

/// Where a drawn block is, for its controls to change it there.
#[derive(Clone, PartialEq, Debug)]
pub enum Spot { Page(u64), Slide, Try }

struct Pen<'a> { l: &'a Look, m: &'a Rc<Made>, all: Rc<str>, src: Rc<str>, spot: Spot, key: &'a str, width: f32, n: std::cell::Cell<usize> }

/// A block as its plugin draws it.
pub fn shown(l: &Look, m: &Rc<Made>, t: &str, key: &str, width: f32, spot: &Spot) -> El {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    memo(format!("k{key}"), (h.finish(), l.version, plug::version(), math::version(key), width.to_bits()), || math::collect(key, || {
        let src = plug::fence(t).map_or("", |f| f.1);
        match plug::draw(m, src, width.floor(), l.dark()) {
            Ok(v) => Pen { l, m, all: t.into(), src: src.into(), spot: spot.clone(), key, width: width.floor(), n: 0.into() }.piece(&v, width.floor()),
            Err(e) => wrong(l, &m.title, &e),
        }
    }))
}

/// What stands in for a block that can't be drawn.
pub fn wrong(l: &Look, title: &str, e: &str) -> El {
    let c = l.ink(Ink::Orange);
    row().w_full().gap(10.0).px(12.0).py(10.0).radius(l.r(8.0)).fill(c.alpha(0.09)).items_start().child(el().pt(1.0).child(glyph(&WARN, 17.0, c)))
        .child(col().grow(1.0).min_w(0.0).child(text(title.to_owned()).font(TextStyle { weight: 600.0, ..UI }).color(l.text)).child(text(e.to_owned()).font(UI).color(l.muted).wrap()))
}

/// Everything after a colour's name: how much of it there is, in hundredths.
fn colour(l: &Look, s: &str) -> Option<Color> {
    let (name, part) = s.split_once('/').map_or((s, None), |(a, b)| (a, b.parse::<f32>().ok()));
    let c = match name {
        "none" | "" => return None,
        "text" => l.text, "muted" => l.muted, "faint" => l.faint, "line" => l.text.alpha(0.10), "accent" => l.accent, "sheet" => l.sheet, "panel" => l.panel,
        n => Ink::ALL.into_iter().find(|i| i.name().eq_ignore_ascii_case(n)).map(|i| l.ink(i)).or_else(|| rune::color::hex(n))?,
    };
    Some(part.map_or(c, |p| c.alpha(c.a * (p / 100.0).clamp(0.0, 1.0))))
}

fn num(v: &Value, k: &str) -> Option<f32> { v.get(k)?.as_f64().map(|n| n as f32).filter(|n| n.is_finite()) }
fn word<'a>(v: &'a Value, k: &str) -> &'a str { v.get(k).and_then(Value::as_str).unwrap_or("") }
fn yes(v: &Value, k: &str) -> bool { v.get(k).and_then(Value::as_bool).unwrap_or(false) }
fn many<'a>(v: &'a Value, k: &str) -> &'a [Value] { v.get(k).and_then(Value::as_array).map_or(&[], Vec::as_slice) }

/// Rows as a Markdown table, which is how the page draws every other one.
fn as_table(rows: &[Value], align: &[Value]) -> String {
    let cell = |c: &Value| c.as_str().unwrap_or("").replace('\n', " ").replace("\\|", "|").replace('|', "\\|");
    let n = rows.iter().filter_map(Value::as_array).map(Vec::len).max().unwrap_or(0);
    let line = |r: &Value| { let r = r.as_array().map_or(&[][..], Vec::as_slice); format!("| {} |", (0..n).map(|i| r.get(i).map_or(String::new(), cell)).collect::<Vec<_>>().join(" | ")) };
    let rule: Vec<&str> = (0..n).map(|i| match align.get(i).and_then(Value::as_str) { Some("end") => "---:", Some("middle") => ":---:", _ => "---" }).collect();
    let mut out: Vec<String> = rows.iter().take(400).map(line).collect();
    if out.is_empty() { return String::new(); }
    out.insert(1, format!("| {} |", rule.join(" | ")));
    out.join("\n")
}

impl Pen<'_> {
    fn id(&self, what: &str) -> String { let n = self.n.get(); self.n.set(n + 1); format!("{}-{what}{n}", self.key) }
    fn words(&self, s: &str, size: f32, c: Color) -> El { md(self.l, s, size, c, 1.0).hard_breaks(true).build(&self.l.k).selection_group(false) }

    /// What sets fields when something's pressed or pulled.
    fn at(&self) -> At { At { made: self.m.clone(), all: self.all.clone(), src: self.src.clone(), spot: self.spot.clone(), width: self.width } }

    fn piece(&self, v: &Value, w: f32) -> El {
        let l = self.l;
        let gap = num(v, "gap").unwrap_or(8.0).clamp(0.0, 80.0);
        match word(v, "t") {
            "md" => self.words(word(v, "s"), l.shapes.size, l.text).w_full(),
            "text" => {
                let c = colour(l, word(v, "color")).unwrap_or(l.text);
                let size = num(v, "size").unwrap_or(l.shapes.size).clamp(6.0, 96.0);
                let mut f = l.shapes.of(size, 0.94);
                if yes(v, "bold") { f.weight = 640.0; }
                text(word(v, "s").to_owned()).font(f).color(c).wrap().align(match word(v, "align") { "middle" => Align::Center, "end" => Align::End, _ => Align::Start })
            }
            "space" => el().h(num(v, "h").unwrap_or(10.0).clamp(0.0, 400.0)),
            "note" => {
                let kind = Alert::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(word(v, "kind"))).unwrap_or(Alert::Note);
                write::callout(l, kind, self.words(word(v, "s"), l.shapes.size, l.text))
            }
            "table" => { let t = as_table(many(v, "rows"), many(v, "align")); if t.is_empty() { el() } else { self.words(&t, l.shapes.size, l.text).w_full() } }
            "plot" => {
                let s = Shape::new(Kind::Plot { src: word(v, "s").to_owned(), view: None }, 0.0, 0.0, num(v, "w").unwrap_or(w).min(w), num(v, "h").unwrap_or(300.0).clamp(80.0, 900.0), Style::default());
                graph::draw(l, &s)
            }
            "picture" => self.picture(v, w),
            "slider" => self.slider(v, w),
            "button" => {
                let (set, act, on) = (v.get("set").filter(|s| s.is_object()).cloned(), v.get("act").and_then(Value::as_str).map(str::to_owned), yes(v, "on"));
                let at = self.at();
                el().key(self.id("b")).role("button").label(word(v, "label").to_owned()).h(28.0).px(11.0).center().radius(l.r(7.0)).fill(l.text.alpha(if on { 0.15 } else { 0.07 })).hover(l.text.alpha(0.12)).press_scale(0.97).keyboard_focus_only()
                    .on_press(move |s: &mut App| {
                        let set: Vec<(String, String)> = set.as_ref().and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect()).unwrap_or_default();
                        if !set.is_empty() { s.set_block(&at, &set, true); }
                        if let Some(a) = &act { match plug::act(&at.made, &at.src, (at.width, s.dark()), a) { Ok(set) => s.set_block(&at, &set, true), Err(e) => s.tell_me(e) } }
                    })
                    .child(text(word(v, "label").to_owned()).font(UI).color(l.text))
            }
            "choice" => {
                let mut r = row().gap(3.0).items_center().flex_wrap();
                if !word(v, "label").is_empty() { r = r.child(text(word(v, "label").to_owned()).font(SMALL).color(l.muted).pr(8.0)); }
                let (key, now) = (word(v, "key").to_owned(), self.value(word(v, "key")));
                for o in many(v, "options").iter().filter_map(Value::as_str) {
                    let (at, k, o) = (self.at(), key.clone(), o.to_owned());
                    let on = now.eq_ignore_ascii_case(&o);
                    r = r.child(el().key(self.id("c")).role("radio").label(o.clone()).checked(on).h(27.0).px(10.0).center().radius(l.r(7.0)).fill(if on { l.text.alpha(0.13) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07)).keyboard_focus_only()
                        .child(text(o.clone()).font(UI).color(if on { l.text } else { l.muted })).on_press(move |s: &mut App| s.set_block(&at, &[(k.clone(), o.clone())], true)));
                }
                r
            }
            kind @ ("row" | "col" | "card") => {
                let inner = if kind == "card" { w - 28.0 } else { w };
                let kids = many(v, "kids");
                let mut e = if kind == "row" { row().gap(gap) } else { col().gap(gap) };
                e = match word(v, "align") { "center" | "middle" => e.items_center(), "end" => e.items_end(), _ if kind == "row" => e.items_start(), _ => e };
                // Room kept for something whose height changes, so nothing under it jumps.
                if let Some(h) = num(v, "h") { e = e.min_h(h.clamp(0.0, 2000.0)); if kind != "row" { e = e.justify_center(); } }
                if yes(v, "wrap") { e = e.flex_wrap(); }
                if kind == "row" {
                    // What isn't given a width shares what's left.
                    let set: Vec<Option<f32>> = kids.iter().map(|k| match word(k, "t") { "picture" | "col" | "row" | "card" | "plot" => num(k, "w").filter(|_| !yes(k, "grow")), "button" | "choice" => Some(0.0), "text" if word(k, "s").len() < 14 => Some(0.0), _ => None }).collect();
                    let left = (inner - set.iter().flatten().sum::<f32>() - gap * kids.len().saturating_sub(1) as f32).max(40.0);
                    let share = left / set.iter().filter(|s| s.is_none()).count().max(1) as f32;
                    for (k, s) in kids.iter().zip(set) {
                        let e2 = self.piece(k, s.filter(|s| *s > 0.0).unwrap_or(share));
                        e = e.child(match s { Some(s) if s > 0.0 && word(k, "t") != "picture" => col().w(s).child(e2), Some(_) => e2, None => col().grow(1.0).min_w(0.0).child(e2) });
                    }
                } else {
                    for k in kids { e = e.child(self.piece(k, inner)); }
                }
                if kind == "card" { let c = colour(l, word(v, "color")).unwrap_or(l.text); e = e.w_full().px(14.0).py(8.0).radius(l.r(8.0)).fill(c.alpha(if l.dark() { 0.10 } else { 0.07 })); } else { e = e.w_full(); }
                e
            }
            other => text(format!("There's nothing called “{other}” to draw")).font(SMALL).color(l.ink(Ink::Orange)),
        }
    }

    /// What a field is now.
    fn value(&self, key: &str) -> String {
        let (set, _) = self.m.split(&self.src);
        self.m.fields.iter().zip(set).find(|(f, _)| f.key.eq_ignore_ascii_case(key)).map_or(String::new(), |(f, v)| v.unwrap_or(&f.value).to_owned())
    }

    fn slider(&self, v: &Value, w: f32) -> El {
        let key = word(v, "key").to_owned();
        let f = self.m.fields.iter().find(|f| f.key == key);
        let get = |k: &str, own: Option<f64>| v.get(k).and_then(Value::as_f64).or(own);
        let (lo, hi) = (get("min", f.and_then(|f| f.min)).unwrap_or(0.0), get("max", f.and_then(|f| f.max)).unwrap_or(10.0));
        let step = get("step", f.and_then(|f| f.step)).unwrap_or(0.0);
        let now = get("value", None).unwrap_or_else(|| self.value(&key).parse().unwrap_or(lo));
        let name = v.get("label").and_then(Value::as_str).or(f.map(|f| f.label.as_str())).unwrap_or("").to_owned();
        let at = self.at();
        pull(self.l, &self.id("s"), &name, &format!("{}{}", tidy(now, step), word(v, "unit")), [lo, hi, step, now], w, move |s, x, done| s.set_block(&at, &[(key.clone(), x)], done))
    }

    fn picture(&self, v: &Value, room: f32) -> El {
        let l = self.l;
        let (w, h) = (num(v, "w").unwrap_or(300.0).clamp(1.0, 4000.0), num(v, "h").unwrap_or(200.0).clamp(1.0, 4000.0));
        // One wider than the page is drawn smaller, words and all.
        let k = (room / w).min(1.0);
        let mut e = el().size(w * k, h * k).min_w(w * k);
        let mut g = Path::new();
        let mut over: Vec<El> = Vec::new();
        let mut pulls: Vec<El> = Vec::new();
        for i in many(v, "items") {
            let line = colour(l, i.get("color").and_then(Value::as_str).unwrap_or("text"));
            let wide = num(i, "width").unwrap_or(1.6) * k;
            let at = |x: &str, y: &str| [num(i, x).unwrap_or(0.0) * k, num(i, y).unwrap_or(0.0) * k];
            let mut hint = |r: [f32; 4]| if let Some(t) = i.get("tip").and_then(Value::as_str) { over.push(el().key(self.id("t")).absolute(r[0], r[1]).size(r[2], r[3]).help(t.to_owned())); };
            match word(i, "k") {
                "poly" => {
                    let mut p: Vec<P> = many(i, "p").iter().filter_map(|q| Some([q.get(0)?.as_f64()? as f32 * k, q.get(1)?.as_f64()? as f32 * k])).collect();
                    if p.len() < 2 { continue; }
                    let r = crate::geom::Rect::of(&p);
                    if let Some(c) = i.get("fill").and_then(Value::as_str).and_then(|c| colour(l, c)) { g = g.fill(p.clone(), c); }
                    let Some(c) = line else { hint([r.x, r.y, r.w, r.h]); continue };
                    if yes(i, "close") { p.push(p[0]); let q = p[1]; p.push([p[0][0] + (q[0] - p[0][0]) * 0.01, p[0][1] + (q[1] - p[0][1]) * 0.01]); }
                    if yes(i, "dash") { for s in dashes(&p, 5.0 * k.max(0.6), 4.0 * k.max(0.6)) { g = g.stroke(s, wide, c); } }
                    else if let [a, b] = p[..] { g = g.line(a, b, wide, LineCap::Round, c); } else { g = g.stroke(p, wide, c); }
                    hint([r.x, r.y, r.w.max(6.0), r.h.max(6.0)]);
                }
                "rect" => {
                    let ([x, y], rw, rh) = (at("x", "y"), num(i, "w").unwrap_or(0.0) * k, num(i, "h").unwrap_or(0.0) * k);
                    if rw <= 0.0 || rh <= 0.0 { continue; }
                    let r = (num(i, "radius").unwrap_or(0.0) * k).min(rw / 2.0).min(rh / 2.0);
                    if let Some(c) = i.get("fill").and_then(Value::as_str).and_then(|c| colour(l, c)) { g = g.rounded_rect([x, y, rw, rh], r, c); }
                    if i.get("color").is_some() && let Some(c) = line { g = g.stroke(round_box([x, y, rw, rh], r), wide, c); }
                    hint([x, y, rw, rh]);
                }
                "text" => {
                    let [x, y] = at("x", "y");
                    let size = num(i, "size").unwrap_or(13.0).clamp(4.0, 96.0) * k;
                    let c = line.unwrap_or(l.text);
                    let s = word(i, "s");
                    let t = if s.contains('$') { md(l, s, size, c, 1.0).build(&l.k).w_fit() } else { text(s.to_owned()).font(TextStyle::new(size, if yes(i, "bold") { 640.0 } else { 460.0 }).lh((size * 1.3).round()).family(l.shapes.words)).color(c) };
                    const W: f32 = 700.0;
                    let r = row().h(40.0).w(W).items_center().inert();
                    over.push(match word(i, "at") { "middle" => r.justify_center().absolute(x - W / 2.0, y - 20.0), "end" => r.justify_end().absolute(x - W, y - 20.0), _ => r.absolute(x, y - 20.0) }.child(t));
                }
                "handle" => {
                    let ([x, y], id, a) = (at("x", "y"), word(i, "id").to_owned(), self.at());
                    let c = i.get("color").and_then(Value::as_str).and_then(|c| colour(l, c)).unwrap_or(l.accent);
                    const R: f32 = 14.0;
                    pulls.push(el().key(format!("{}-h{id}", self.key)).role("slider").label(format!("Drag {id}")).absolute(x - R, y - R).size(R * 2.0, R * 2.0).center().cursor(Cursor::Grab)
                        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
                            // The handle moves as it's dragged, and the pointer is given from where it is now.
                            let to = [(x - R + d.x) / k, (y - R + d.y) / k];
                            if d.phase != Phase::Down { match plug::drag(&a.made, &a.src, (a.width, s.dark()), &id, to[0], to[1]) { Ok(set) => s.set_block(&a, &set, d.phase == Phase::Up), Err(e) => s.tell_me(e) } }
                            tx.instant();
                        })
                        .child(el().size(22.0, 22.0).radius(11.0).center().fill(c.alpha(0.24)).child(el().size(13.0, 13.0).radius(6.5).fill(c).border(2.0, l.sheet))));
                }
                _ => {}
            }
        }
        e = e.child(el().absolute(0.0, 0.0).size(w * k, h * k).inert().shape(g));
        // What's dragged is on top of the words.
        for o in over.into_iter().chain(pulls) { e = e.child(o); }
        e
    }
}

/// The edge of a box with round corners, all the way round and a little over the start.
fn round_box([x, y, w, h]: [f32; 4], r: f32) -> Vec<P> {
    let mut p = Vec::new();
    for (k, [cx, cy]) in [[x + w - r, y + r], [x + w - r, y + h - r], [x + r, y + h - r], [x + r, y + r]].into_iter().enumerate() {
        let n = if r > 0.5 { 6 } else { 0 };
        for i in 0..=n { let t = (k as f32 - 1.0 + i as f32 / n.max(1) as f32) * std::f32::consts::FRAC_PI_2; p.push([cx + r * t.cos(), cy + r * t.sin()]); }
    }
    let (a, b) = (p[0], p[1]);
    p.push(a);
    p.push([a[0] + (b[0] - a[0]) * 0.05, a[1] + (b[1] - a[1]) * 0.05]);
    p
}

fn dashes(p: &[P], on: f32, off: f32) -> Vec<Vec<P>> {
    let (mut out, mut run, mut left, mut ink) = (Vec::new(), vec![p[0]], on, true);
    for w in p.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        loop {
            let d = crate::geom::dist(a, b);
            if d <= left { left -= d; if ink { run.push(b); } break; }
            let t = left / d;
            a = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if ink { run.push(a); out.push(std::mem::take(&mut run)); } else { run = vec![a]; }
            ink = !ink;
            left = if ink { on } else { off };
            if out.len() > 3000 { return out; }
        }
    }
    if run.len() > 1 { out.push(run); }
    out
}

/// A number to as many places as its step has.
fn tidy(v: f64, step: f64) -> String {
    let d = if step > 0.0 { (0..6).find(|d| { let k = step * 10f64.powi(*d); (k - k.round()).abs() < 1e-6 }).unwrap_or(4) } else { 2 };
    let s = format!("{v:.*}", d as usize);
    if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { s.replace('-', "") } else { s }
}

/// A slider: its name, its track and what it's at. `f` is told each place it's pulled to, and whether that's the last.
fn pull(l: &Look, key: &str, name: &str, said: &str, [lo, hi, step, now]: [f64; 4], w: f32, f: impl Fn(&mut App, String, bool) + 'static) -> El {
    let head = if name.is_empty() { 0.0 } else { 84.0 };
    let t = (w - head - 64.0).max(60.0);
    let k = if hi > lo { ((now - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let mut r = row().w_full().h(26.0).items_center();
    if head > 0.0 { r = r.child(text(name.to_owned()).font(SMALL).color(l.muted).w(head).truncate()); }
    let c = l.accent;
    r.child(el().key(key.to_owned()).role("slider").label(name.to_owned()).size(t, 26.0).preserve_focus_on_press(true)
        .child(el().absolute(0.0, 11.5).size(t, 3.0).radius(1.5).fill(l.text.alpha(0.13))).child(el().absolute(0.0, 11.5).size(t * k, 3.0).radius(1.5).fill(c))
        .child(el().absolute(k * (t - 14.0), 6.0).size(14.0, 14.0).radius(7.0).fill(c).border(2.0, l.sheet))
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let v = lo + f64::from(((d.x - 7.0) / (t - 14.0)).clamp(0.0, 1.0)) * (hi - lo);
            let v = if step > 0.0 { (lo + ((v - lo) / step).round() * step).min(hi) } else { v };
            f(s, tidy(v, step), d.phase == Phase::Up);
            tx.instant();
        }))
        .child(el().grow(1.0)).child(text(said.to_owned()).font(SMALL.mono()).color(l.text))
}

/// A block's own place and what it said when it was drawn.
#[derive(Clone)]
pub struct At { made: Rc<Made>, all: Rc<str>, src: Rc<str>, spot: Spot, width: f32 }

/// The fields of the block being changed by its own controls, and the page before that began.
pub struct Tuning { id: u64, before: Snapshot }

impl App {
    /// Sets fields of a block. `done` is the end of it, which is one step to undo.
    pub fn set_block(&mut self, at: &At, set: &[(String, String)], done: bool) {
        let whole = |t: &str| { let src = plug::fence(t).map_or("", |f| f.1); let new = at.made.with(src, set); format!("{}\n{new}\n```", t.split('\n').next().unwrap_or("")) };
        match &at.spot {
            Spot::Try => { let t = self.tried.get(&at.made.name).cloned().unwrap_or_else(|| at.made.fresh()); self.tried.insert(at.made.name.clone(), whole(&t)); }
            Spot::Page(id) if self.writing.as_ref().is_some_and(|w| w.id == *id) => {
                let Some(w) = &mut self.writing else { return };
                let new = at.made.with(&w.edit.text, set);
                if new != w.edit.text {
                    if let Some(f) = &mut w.form { f.step(&w.edit.text); f.read(&new); if done { f.last = None; } }
                    w.edit.replace_text(new);
                }
                self.wrote();
            }
            Spot::Page(_) | Spot::Slide => {
                // Whatever else was being written is finished with first, so steps to undo don't overlap.
                if self.writing.is_some() { self.finish_edit(); }
                let found = match at.spot { Spot::Page(id) => self.blocks.iter().position(|b| b.id == id), _ => self.blocks.iter().position(|b| *b.text == *at.all) };
                if let Some(i) = found {
                    let id = self.blocks[i].id;
                    if self.tuning.as_ref().is_none_or(|t| t.id != id) { if let Some(t) = self.tuning.take() { self.commit(t.before); } self.tuning = Some(Tuning { id, before: self.snapshot() }); }
                    let new = whole(&self.blocks[i].text);
                    if new != self.blocks[i].text { self.blocks[i].text = new.clone(); self.sync_text(); }
                    if let Some(t) = &mut self.talk { for b in t.slides.iter_mut().flat_map(|s| s.cols.iter_mut().flatten()) { if matches!(&b.what, What::Block(x) if **x == *at.all) { b.what = What::Block(new.clone()); } } }
                }
                if done && let Some(t) = self.tuning.take() { self.commit(t.before); }
            }
        }
    }

    /// Something in the form was typed in.
    fn form_typed(&mut self) {
        let Some(w) = &mut self.writing else { return };
        let Some(f) = &mut w.form else { return };
        let new = f.write(&w.edit.text);
        if new != w.edit.text { f.step(&w.edit.text); w.edit.replace_text(new); }
        self.wrote();
    }

    fn form(&mut self) -> Option<&mut Form> { self.writing.as_mut().and_then(|w| w.form.as_mut()) }

    /// What the keyboard goes to when a block's opened.
    pub fn write_focus(&self) -> String { self.writing.as_ref().and_then(|w| w.form.as_ref()).filter(|f| !f.raw).map_or_else(|| "write".into(), Form::first) }

    /// Tries what the block says now, for the form to say what's wrong with it.
    pub fn test_block(&self, t: &str) -> Option<Result<(), String>> {
        let (m, src) = plug::block(t)?;
        Some(plug::draw(&m, src, self.page().column().text_w().floor(), self.look().dark()).map(|_| ()))
    }
}

// The form.
