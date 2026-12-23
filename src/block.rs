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
    fn words(&self, s: &str, size: f32, c: Color) -> El {
        let slot = self.id("md");
        let e = crate::board::steady_md(self.l, &slot, s, size, c, true).selection_group(false);
        if s.trim_start().starts_with("$$") { col().w_full().min_h(52.0).justify_center().child(e) } else { e }
    }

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

pub struct Form {
    made: Rc<Made>,
    edits: Vec<TextEdit>,
    body: TextEdit,
    cells: Vec<Vec<TextEdit>>,
    /// Its own source is shown instead.
    pub raw: bool,
    /// The source before each change, and those taken back.
    past: Vec<String>,
    next: Vec<String>,
    last: Option<std::time::Instant>,
}

/// Rows of cells, as `plug.js` reads them.
fn cells(t: &str) -> Vec<Vec<String>> {
    let src: Vec<&str> = t.split('\n').filter(|l| !l.trim().is_empty()).collect();
    let by = ['\t', ',', '|', ';'].into_iter().find(|c| src.iter().any(|l| l.contains(*c))).unwrap_or(',');
    src.iter().map(|l| {
        let (mut out, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        let mut it = l.chars().peekable();
        while let Some(c) = it.next() {
            if quoted { if c == '"' { if it.peek() == Some(&'"') { cell.push('"'); it.next(); } else { quoted = false; } } else { cell.push(c); } }
            else if c == '"' && cell.trim().is_empty() { quoted = true; cell.clear(); }
            else if c == by { out.push(std::mem::take(&mut cell).trim().to_owned()); } else { cell.push(c); }
        }
        out.push(cell.trim().to_owned());
        out
    }).collect()
}
fn as_cells(rows: &[Vec<String>]) -> String {
    let one = |c: &String| if c.contains([',', ';', '|', '\t', '"']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() };
    rows.iter().map(|r| { let t = r.iter().map(one).collect::<Vec<_>>().join(", "); if t.trim().is_empty() { "\"\"".into() } else { t } }).collect::<Vec<_>>().join("\n")
}

impl Form {
    pub fn of(made: Rc<Made>, src: &str) -> Form {
        let mut f = Form { edits: vec![TextEdit::default(); made.fields.len()], made, body: TextEdit::default(), cells: Vec::new(), raw: false, past: Vec::new(), next: Vec::new(), last: None };
        f.read(src);
        f
    }

    /// Takes in what the source says, leaving alone whatever says it already.
    fn read(&mut self, src: &str) {
        let (set, body) = self.made.split(src);
        for ((e, f), v) in self.edits.iter_mut().zip(&self.made.fields).zip(set) { let v = v.unwrap_or(&f.value); if e.text.trim() != v { *e = TextEdit::new(v.to_owned()); } }
        match self.made.body {
            Body::Text => if self.body.text != body { self.body = TextEdit::new(body.to_owned()); },
            Body::Table => if as_cells(&self.rows()) != body || self.cells.is_empty() { self.put(cells(body)); },
            Body::None => {}
        }
    }
    fn rows(&self) -> Vec<Vec<String>> { self.cells.iter().map(|r| r.iter().map(|c| c.text.trim().to_owned()).collect()).collect() }
    fn put(&mut self, rows: Vec<Vec<String>>) {
        let n = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        self.cells = rows.into_iter().map(|mut r| { r.resize(n, String::new()); r.into_iter().map(TextEdit::new).collect() }).collect();
        if self.cells.is_empty() { self.cells.push(vec![TextEdit::default(); n]); }
    }

    /// Notes how the source was, unless it's still the same bit of typing or dragging.
    fn step(&mut self, was: &str) {
        if self.last.is_none_or(|t| t.elapsed().as_millis() > 700) { self.past.push(was.to_owned()); }
        self.last = Some(std::time::Instant::now());
        self.next.clear();
    }

    /// The source with what's been typed put in it.
    fn write(&self, src: &str) -> String {
        let (was, _) = self.made.split(src);
        let mut set: Vec<(String, String)> = self.made.fields.iter().zip(&self.edits).zip(was).filter(|((f, e), w)| e.text.trim() != w.unwrap_or(&f.value)).map(|((f, e), _)| (f.key.clone(), e.text.trim().to_owned())).collect();
        match self.made.body { Body::Text => set.push(("body".into(), self.body.text.clone())), Body::Table => set.push(("body".into(), as_cells(&self.rows()))), Body::None => {} }
        self.made.with(src, &set)
    }

    fn first(&self) -> String {
        if let Some(i) = self.made.fields.iter().position(|f| f.is == Type::Text || (f.is == Type::Number && self.made.body == Body::None)) && self.made.body == Body::None { return format!("field-{i}"); }
        match self.made.body { Body::Text => "block-body".into(), Body::Table => "cell-0-0".into(), Body::None => "part".into() }
    }
}

/// Each kind of diagram Mermaid draws, to start again from.
const DIAGRAMS: [(&str, &str); 9] = [
    ("Flow", "flowchart LR\n  A[Start] --> B{Choice}\n  B -->|yes| C[One]\n  B -->|no| D[Other]"), ("Sequence", "sequenceDiagram\n  Me->>Server: ask\n  Server-->>Me: answer"),
    ("Mind map", "mindmap\n  root((Topic))\n    One\n      Detail\n    Two\n    Three"), ("States", "stateDiagram-v2\n  [*] --> Draft\n  Draft --> Review: submit\n  Review --> Draft: changes\n  Review --> [*]: approve"),
    ("Classes", "classDiagram\n  class Animal {\n    +name\n    +eat()\n  }\n  Animal <|-- Dog\n  Animal <|-- Cat"), ("Database", "erDiagram\n  USER ||--o{ POST : writes\n  USER {\n    int id PK\n    string name\n  }\n  POST {\n    int id PK\n    int user_id FK\n  }"),
    ("Gantt", "gantt\n  dateFormat YYYY-MM-DD\n  section Plan\n  Read :a, 2026-01-05, 4d\n  Practise :b, after a, 5d\n  Test :after b, 1d"), ("Timeline", "timeline\n  1687 : Newton\n  1905 : Special relativity\n  1915 : General relativity"),
    ("Pie", "pie\n  \"Reading\" : 40\n  \"Practice\" : 45\n  \"Review\" : 15"),
];
pub const STARTERS: f32 = 30.0;
pub fn starters(l: &Look) -> El {
    let mut r = row().key("starters").w_full().h(STARTERS).gap(2.0).items_center();
    for (name, src) in DIAGRAMS {
        r = r.child(el().key(format!("start-{name}")).role("button").label(name).help(format!("Start again as {name}. Ctrl Z brings this back")).h(26.0).grow(1.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.09)).preserve_focus_on_press(true)
            .child(text(name).font(SMALL).color(l.muted))
            .on_press(move |s: &mut App, tx: &mut Tx| { if let Some(w) = &mut s.writing { w.edit.replace_text(src.to_owned()); } s.wrote(); tx.focus("write", false); }));
    }
    r
}

fn entry(l: &Look, e: &TextEdit, key: String, name: &str) -> El {
    text_input(e, UI).key(key).label(name.to_owned()).single_line().w_full().h(30.0).px(9.0).py(6.0).radius(l.r(6.0)).fill(l.text.alpha(0.06)).color(l.text).caret(l.accent, l.accent.alpha(0.28))
}

pub const FORM: f32 = 480.0;
/// About how tall the form is, to find room for it.
pub fn form_height(f: &Form, lines: usize) -> f32 {
    if f.raw { return 56.0 + lines.clamp(2, 12) as f32 * 20.0; }
    let body = match f.made.body { Body::Text => f.body.text.split('\n').count().clamp(3, 9) as f32 * 20.0 + 14.0 + 26.0, Body::Table => f.cells.len().min(7) as f32 * 29.0 + 64.0, Body::None => 0.0 };
    40.0 + f.made.fields.len().div_ceil(2) as f32 * 0.0 + rows_of(f).len() as f32 * 38.0 + body
}

/// Fields side by side where they're small enough.
fn rows_of(f: &Form) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let small = |i: usize| { let x = &f.made.fields[i]; matches!(x.is, Type::Toggle) || (x.is == Type::Number && (x.min.is_none() || x.max.is_none())) || (x.is == Type::Text && x.value.len() < 4) };
    for i in 0..f.made.fields.len() {
        match out.last_mut() { Some(r) if r.len() < 2 && small(r[0]) && small(i) => r.push(i), _ => out.push(vec![i]) }
    }
    out
}

pub fn form(f: &Form, wrong: Option<&str>, source: El, l: &Look) -> El {
    let m = &f.made;
    let link = |key: &'static str, name: &'static str| el().key(key).role("button").label(name).h(24.0).px(8.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).child(text(name).font(SMALL).color(l.muted));
    let head = row().w_full().h(22.0).gap(6.0).items_center().child(text(m.title.clone()).font(TextStyle { weight: 600.0, ..UI }).color(l.text))
        .child(text(wrong.unwrap_or("").to_owned()).font(SMALL).color(l.ink(Ink::Orange)).grow(1.0).min_w(0.0).truncate())
        .child(link("form-raw", if f.raw { "Form" } else { "Source" }).on_press(|s: &mut App, tx: &mut Tx| {
            if let Some(w) = &mut s.writing && let Some(f) = &mut w.form { f.raw = !f.raw; f.read(&w.edit.text); }
            let to = s.write_focus();
            tx.focus(&to, false);
        }))
        .child(link("form-done", "Done").on_press(|s: &mut App, tx: &mut Tx| { s.finish_edit(); tx.blur(); }));
    let mut p = col().key("part").w(FORM + 24.0).gap(8.0).child(head);
    if f.raw { return p.child(source); }
    for r in rows_of(f) {
        let mut line = row().w_full().gap(16.0);
        let two = r.len() > 1;
        for i in r {
            let x = &m.fields[i];
            let w = if two { (FORM - 16.0) / 2.0 } else { FORM };
            let label = if two { 92.0 } else { 118.0 };
            line = line.child(row().w(w).h(30.0).items_center().child(text(x.label.clone()).font(SMALL).color(l.muted).w(label).truncate()).child(col().grow(1.0).min_w(0.0).child(control(f, i, w - label, l))));
        }
        p = p.child(line);
    }
    match m.body {
        Body::None => p,
        Body::Text => {
            let lines = f.body.text.split('\n').count().clamp(3, 9) as f32;
            p.child(col().w_full().gap(4.0).child(text(m.label.clone()).font(SMALL).color(l.muted))
                .child(col().key("body-box").w_full().h(lines * 20.0 + 14.0).radius(l.r(7.0)).fill(l.text.alpha(0.05)).scroll(ScrollSpec { stick_bottom: false })
                    .child(text_input(&f.body, MONO).key("block-body").label(m.label.clone()).w_full().px(10.0).py(7.0).min_h(lines * 20.0 + 14.0).wrap_anywhere().color(l.text).caret(l.accent, l.accent.alpha(0.28)).no_focus_ring()
                        .on_edit_opt(|s: &mut App| s.form().map(|f| &mut f.body)).on_input_change(|s: &mut App, tx: &mut Tx| { s.form_typed(); tx.instant(); })
                        .on_input_key(|s: &mut App, e: &KeyEvent, _| {
                            if e.key != Key::Tab || e.mods.shift { return false; }
                            if let Some(f) = s.form() { f.body.insert("  "); }
                            s.form_typed();
                            true
                        }))))
        }
        Body::Table => p.child(sheet(f, l)),
    }
}

fn control(f: &Form, i: usize, w: f32, l: &Look) -> El {
    let (x, e) = (&f.made.fields[i], &f.edits[i]);
    let put = move |s: &mut App, v: String| { if let Some(f) = s.form() { f.edits[i] = TextEdit::new(v); } s.form_typed(); };
    let input = || entry(l, e, format!("field-{i}"), &x.label).placeholder(x.hint.clone(), l.faint)
        .on_edit_opt(move |s: &mut App| s.form().and_then(|f| f.edits.get_mut(i))).on_input_change(|s: &mut App, tx: &mut Tx| { s.form_typed(); tx.instant(); });
    match x.is {
        Type::Number => match (x.min, x.max) {
            (Some(lo), Some(hi)) => {
                let now = e.text.trim().parse().unwrap_or(lo);
                row().w_full().items_center().gap(8.0).child(el().w(w - 72.0).clip_soft(0.0).child(pull(l, &format!("pull-{i}"), "", "", [lo, hi, x.step.unwrap_or(0.0), now], w - 72.0 + 64.0, move |s, v, _| put(s, v)))).child(el().w(64.0).child(input()))
            }
            _ => input(),
        },
        Type::Text => input(),
        Type::Toggle => { let on = matches!(e.text.trim().to_lowercase().as_str(), "true" | "yes" | "on" | "1"); row().h(30.0).items_center().child(Switch::new(on).label(x.label.as_str()).hide_label().key(format!("switch-{i}")).on_toggle(move |s: &mut App| put(s, (!on).to_string())).build(&l.k)) }
        Type::Choice | Type::Color => {
            let color = x.is == Type::Color;
            let all: Vec<String> = if color { Ink::ALL.iter().map(|i| i.name().to_lowercase()).collect() } else { x.options.clone() };
            let mut r = row().w_full().gap(2.0).clip_soft(0.0);
            for o in all {
                let on = o.eq_ignore_ascii_case(e.text.trim());
                let v = o.clone();
                let face = if color { el().size(16.0, 16.0).radius(8.0).fill(colour(l, &o).unwrap_or(l.text)) } else { text(o.clone()).font(SMALL).color(if on { l.text } else { l.muted }) };
                r = r.child(el().key(format!("pick-{i}-{o}")).role("radio").label(o.clone()).checked(on).h(28.0).px(if color { 6.0 } else { 9.0 }).center().radius(l.r(6.0)).fill(if on { l.text.alpha(0.12) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07)).keyboard_focus_only()
                    .child(face).on_press(move |s: &mut App| put(s, v.clone())));
            }
            r
        }
    }
}

const ROWS: usize = 200;
/// Cells to type in, as a spreadsheet has them.
fn sheet(f: &Form, l: &Look) -> El {
    let n = f.cells.first().map_or(1, Vec::len);
    let w = ((FORM - 4.0) / n as f32).max(68.0);
    let mut g = col().w(w * n as f32);
    for (r, line) in f.cells.iter().enumerate().take(ROWS) {
        let mut e = row().key(format!("row-{r}")).border_bottom(l.edge);
        for (c, cell) in line.iter().enumerate() {
            e = e.child(text_input(cell, if r == 0 { TextStyle { weight: 600.0, ..UI } } else { UI }).key(format!("cell-{r}-{c}")).label(format!("Row {}, column {}", r + 1, c + 1)).single_line().w(w).h(28.0).px(8.0).py(5.0).color(l.text).caret(l.accent, l.accent.alpha(0.28))
                .on_edit_opt(move |s: &mut App| s.form().and_then(|f| f.cells.get_mut(r)?.get_mut(c))).on_input_change(|s: &mut App, tx: &mut Tx| { s.form_typed(); tx.instant(); })
                .on_input_key(move |s: &mut App, e: &KeyEvent, tx: &mut Tx| s.cell_key(e, r, c, tx)));
        }
        g = g.child(e);
    }
    let link = |key: &'static str, name: &'static str, act: fn(&mut Form)| el().key(key).role("button").label(name).h(26.0).px(8.0).center().radius(l.r(6.0)).hover(l.text.alpha(0.08)).preserve_focus_on_press(true).child(text(name).font(SMALL).color(l.text))
        .on_press(move |s: &mut App| { if let Some(f) = s.form() { act(f); } s.form_typed(); });
    let bar = row().w_full().items_center().child(link("grid-row", "Add row", |f| { let n = f.cells[0].len(); f.cells.push(vec![TextEdit::default(); n]); })).child(link("grid-col", "Add column", |f| for r in &mut f.cells { r.push(TextEdit::default()); }))
        .child(link("grid-row-less", "Delete last row", |f| if f.cells.len() > 1 { f.cells.pop(); })).child(link("grid-col-less", "Delete last column", |f| if f.cells[0].len() > 1 { for r in &mut f.cells { r.pop(); } }));
    col().w_full().gap(4.0).child(text(format!("{}. A spreadsheet can be pasted in", f.made.label)).font(SMALL).color(l.muted).truncate())
        .child(el().key("cells").w_full().h(f.cells.len().min(7) as f32 * 29.0 + 2.0).radius(l.r(7.0)).fill(l.text.alpha(0.04)).scroll(ScrollSpec { stick_bottom: false }).scroll_x().child(g)).child(bar)
}

impl App {
    /// Keys in a form, before its field gets them.
    pub fn form_key(&mut self, e: &KeyEvent, on: &str, tx: &mut Tx) -> bool {
        let Some(w) = &mut self.writing else { return false };
        let Some(f) = &mut w.form else { return false };
        if e.key == Key::Enter && e.mods.cmd {
            if let Some(i) = self.writing_at() { self.write_new(i + 1, String::new(), 0); self.refocus(tx); }
            return true;
        }
        if f.raw { return false; }
        if e.key == Key::Enter && on.contains("field-") { self.finish_edit(); tx.blur(); return true; }
        let Key::Command(c) = e.key else { return false };
        let cell = on.rsplit_once("cell-").and_then(|(_, r)| { let (r, c) = r.split_once('-')?; Some((r.parse::<usize>().ok()?, c.parse::<usize>().ok()?)) });
        match c.to_ascii_lowercase() {
            z @ ('z' | 'y') => {
                let back = z == 'z' && !e.mods.shift;
                let Some(t) = (if back { f.past.pop() } else { f.next.pop() }) else {
                    // With nothing of its own left to undo, it's the page's turn.
                    if back { self.finish_edit(); self.undo(); tx.blur(); }
                    return true;
                };
                let was = w.edit.text.clone();
                if back { f.next.push(was); } else { f.past.push(was); }
                f.last = None;
                f.read(&t);
                w.edit.replace_text(t);
                self.wrote();
                true
            }
            'v' if cell.is_some() => {
                let (r, c) = cell.unwrap_or_default();
                tx.read_clipboard(move |s: &mut App, t, tx: &mut Tx| {
                    let t = t.text().replace("\r\n", "\n");
                    let t = t.trim_end_matches('\n');
                    if t.contains(['\n', '\t']) { s.paste_rows(t, r, c); } else { if let Some(e) = s.form().and_then(|f| f.cells.get_mut(r)?.get_mut(c)) { e.insert(t); } s.form_typed(); }
                    tx.instant();
                });
                true
            }
            _ => false,
        }
    }

    fn cell_key(&mut self, e: &KeyEvent, r: usize, c: usize, tx: &mut Tx) -> bool {
        let Some(f) = self.form() else { return false };
        let (rows, cols) = (f.cells.len(), f.cells[0].len());
        let to = match e.key {
            Key::Enter if e.mods.shift => (r.checked_sub(1), c),
            Key::Enter => { if r + 1 == rows { f.cells.push(vec![TextEdit::default(); cols]); self.form_typed(); } (Some(r + 1), c) }
            Key::Tab if e.mods.shift => if c > 0 { (Some(r), c - 1) } else { (r.checked_sub(1), cols - 1) },
            Key::Tab => if c + 1 < cols { (Some(r), c + 1) } else { if r + 1 == rows { f.cells.push(vec![TextEdit::default(); cols]); self.form_typed(); } (Some(r + 1), 0) },
            Key::Up => (r.checked_sub(1), c),
            Key::Down if r + 1 < rows => (Some(r + 1), c),
            Key::Backspace if rows > 1 && f.cells[r].iter().all(|x| x.text.is_empty()) => { f.cells.remove(r); self.form_typed(); (Some(r.saturating_sub(1)), c) }
            _ => return false,
        };
        if let Some(r) = to.0 {
            if let Some(e) = self.form().and_then(|f| f.cells.get_mut(r)?.get_mut(to.1)) { let n = e.text.len(); e.set_selection(0, n); }
            tx.focus(format!("cell-{r}-{}", to.1), false);
        }
        true
    }

    /// Cells copied from a spreadsheet go in from this one on.
    fn paste_rows(&mut self, t: &str, r: usize, c: usize) {
        let Some(f) = self.form() else { return };
        let new = cells(t);
        let mut rows = f.rows();
        let wide = new.iter().map(Vec::len).max().unwrap_or(0) + c;
        rows.resize(rows.len().max(r + new.len()).min(ROWS * 5), Vec::new());
        for x in &mut rows { let n = x.len().max(wide); x.resize(n, String::new()); }
        for (i, line) in new.into_iter().enumerate() { for (k, v) in line.into_iter().enumerate() { if let Some(x) = rows.get_mut(r + i) { x[c + k] = v; } } }
        // What was there to start with isn't part of what's pasted over it.
        f.put(rows);
        self.form_typed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_go_out_and_come_back() {
        let rows = vec![vec!["a, b".to_owned(), "say \"hi\"".into()], vec![String::new(), "x|y".into()]];
        assert_eq!(cells(&as_cells(&rows)), rows);
        assert_eq!(cells("a\tb\n1\t2"), [["a", "b"], ["1", "2"]]);
        assert_eq!((tidy(1.25, 0.5), tidy(-0.0, 1.0), tidy(3.12, 0.1)), ("1.2".into(), "0".into(), "3.1".into()));
    }

    #[test]
    fn dashes_cover_a_line() {
        let d = dashes(&[[0.0, 0.0], [100.0, 0.0]], 5.0, 5.0);
        assert_eq!((d.len(), d[9].clone()), (10, vec![[90.0, 0.0], [95.0, 0.0]]));
    }
}
