//! Reading my handwriting: what's drawn into LaTeX or into words. It all happens on this computer.
//!
//! A small network says what a few strokes look like. Which strokes make up a symbol is whichever
//! split it's happiest with. A formula then comes from where the symbols sit, words from what
//! letters usually follow each other and from the words on my pages.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::geom::{Rect, dist as far, length};
use crate::model::P;

type Ink = Vec<Vec<P>>;

/// Cells across the picture of a symbol, and across the one of where its strokes end.
const G: usize = 12;
const M: usize = 6;
/// Pieces a symbol is cut in.
const N: usize = 64;

struct Layer { scale: Vec<f32>, bias: Vec<f32>, w: Vec<i8>, from: usize }
struct Net { names: Vec<String>, layers: Vec<Layer> }

fn net() -> &'static Net {
    static NET: OnceLock<Net> = OnceLock::new();
    NET.get_or_init(|| {
        let b = include_bytes!("../assets/hand/symbols.bin");
        let int = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let n = int(5);
        let names = String::from_utf8_lossy(&b[9..9 + n]).split('\n').map(str::to_owned).collect();
        let mut at = 9 + n;
        let mut layers = Vec::new();
        while at < b.len() {
            let (to, from) = (int(at), int(at + 4));
            let floats = |at: usize| (0..to).map(|i| f32::from_le_bytes(b[at + i * 4..at + i * 4 + 4].try_into().unwrap())).collect();
            layers.push(Layer { scale: floats(at + 8), bias: floats(at + 8 + to * 4), w: b[at + 8 + to * 8..at + 8 + to * 8 + to * from].iter().map(|x| *x as i8).collect(), from });
            at += 8 + to * 8 + to * from;
        }
        Net { names, layers }
    })
}

fn around(s: &[&[P]]) -> Rect {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in s.iter().copied().flatten() { for k in 0..2 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); } }
    Rect::new(lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1])
}

/// The strokes as the network sees them: which way the ink runs in each cell, and where strokes end.
fn features(st: &[&[P]]) -> Vec<f32> {
    let r = around(st);
    let size = r.w.max(r.h).max(1e-3);
    let off = [(1.0 - r.w / size) / 2.0, (1.0 - r.h / size) / 2.0];
    let len: Vec<f32> = st.iter().map(|s| length(s)).collect();
    let total = len.iter().sum::<f32>().max(1e-6);
    let mut n: Vec<usize> = len.iter().map(|l| ((N as f32 * l / total) as usize).max(1)).collect();
    let top = |v: &[f32]| v.iter().enumerate().fold(0, |k, (i, x)| if *x > v[k] { i } else { k });
    while n.iter().sum::<usize>() > N { let k = top(&n.iter().map(|x| *x as f32).collect::<Vec<_>>()); n[k] -= 1; }
    n[top(&len)] += N - n.iter().sum::<usize>();

    let mut f = vec![0.0f32; 4 * G * G + M * M + 6];
    let put = |f: &mut [f32], from: usize, g: usize, p: P, v: f32| {
        let q = p.map(|c| c * (g - 1) as f32);
        let c = q.map(|c| c.floor().clamp(0.0, (g - 2) as f32));
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let w = |k: usize, d: usize| { let t = q[k] - c[k]; if d == 1 { t } else { 1.0 - t } };
            f[from + (c[1] as usize + dy) * g + c[0] as usize + dx] += v * w(0, dx) * w(1, dy);
        }
    };
    let mut ran = 0.0;
    for ((s, l), n) in st.iter().zip(&len).zip(&n) {
        // `n` even steps along it.
        let (mut k, mut done) = (0, 0.0);
        let mut last = [0.0; 2];
        for i in 0..=*n {
            let want = l * i as f32 / *n as f32;
            while k + 2 < s.len() && done + far(s[k], s[k + 1]) < want { done += far(s[k], s[k + 1]); k += 1; }
            let p = if s.len() < 2 { s[0] } else { let d = far(s[k], s[k + 1]); let t = if d > 0.0 { ((want - done) / d).clamp(0.0, 1.0) } else { 0.0 }; [0, 1].map(|c| s[k][c] + (s[k + 1][c] - s[k][c]) * t) };
            let p = [(p[0] - r.x) / size + off[0], (p[1] - r.y) / size + off[1]];
            if i == 0 || i == *n { put(&mut f, 4 * G * G, M, p, 1.0); }
            if i > 0 {
                let d = far(last, p);
                ran += d;
                let o = ((p[1] - last[1]).atan2(p[0] - last[0]) / std::f32::consts::PI * 4.0).rem_euclid(4.0);
                let (a, t) = (o.floor() as usize % 4, o.fract());
                let mid = [(last[0] + p[0]) / 2.0, (last[1] + p[1]) / 2.0];
                put(&mut f, a * G * G, G, mid, (1.0 - t) * d * G as f32);
                put(&mut f, (a + 1) % 4 * G * G, G, mid, t * d * G as f32);
            }
            last = p;
        }
    }
    let k = f.len() - 6;
    for x in &mut f[..k] { *x = x.min(2.0); }
    f[k] = ((r.w / size + 0.02) / (r.h / size + 0.02)).ln() / 2.0;
    f[k + st.len().clamp(1, 4)] = 1.0;
    f[k + 5] = ran / 4.0;
    f
}

/// What was written, with what's needed to look at a few strokes of it among the others.
struct Sheet { ink: Ink, unit: f32, bits: Vec<Vec<(P, f32)>> }

impl Sheet {
    fn new(ink: Ink) -> Sheet {
        let bits = ink.iter().map(|s| if s.len() < 2 { vec![(s[0], 0.0)] } else { s.windows(2).map(|w| ([(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0], far(w[0], w[1]))).collect() }).collect();
        Sheet { unit: unit(&ink), ink, bits }
    }
    fn strokes(&self, from: usize, n: usize) -> Vec<&[P]> { self.ink[from..from + n].iter().map(Vec::as_slice).collect() }

    /// How likely each symbol is for `n` strokes from `from`, as logarithms. Besides the strokes it
    /// goes by the ink around them, three times as far out, and by how big they are next to the rest.
    fn looks(&self, from: usize, n: usize) -> Vec<f32> {
        let st = self.strokes(from, n);
        let mut f = features(&st);
        let r = around(&st);
        let (c, size) = (r.center(), r.w.max(r.h).max(1e-3));
        let mut near = vec![0.0f32; G * G];
        for (p, l) in self.bits.iter().enumerate().filter(|(i, _)| *i < from || *i >= from + n).flat_map(|(_, b)| b) {
            let q = [0, 1].map(|k| ((p[k] - c[k]) / (3.0 * size) + 0.5) * (G - 1) as f32);
            if q.iter().any(|v| *v < 0.0 || v.floor() > (G - 2) as f32) { continue; }
            let (x, y) = (q[0] as usize, q[1] as usize);
            let (tx, ty) = (q[0].fract(), q[1].fract());
            let w = l / (3.0 * size) * G as f32;
            for (dx, dy, k) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] { near[(y + dy) * G + x + dx] += w * k; }
        }
        f.extend(near.into_iter().map(|v| v.min(2.0)));
        let u = (size / self.unit).ln().clamp(-3.0, 2.0);
        f.extend([u / 2.0, f32::from(u8::from(u < -1.0)), f32::from(u8::from(u.abs() < 0.4))]);
        run(f)
    }
}

/// The network itself.
fn run(mut x: Vec<f32>) -> Vec<f32> {
    let layers = &net().layers;
    for (i, l) in layers.iter().enumerate() {
        x = l.w.chunks_exact(l.from).zip(l.scale.iter().zip(&l.bias)).map(|(w, (s, b))| {
            let y = w.iter().zip(&x).map(|(w, x)| f32::from(*w) * x).sum::<f32>() * s + b;
            if i + 1 < layers.len() { y.max(0.0) } else { y }
        }).collect();
    }
    let top = x.iter().copied().fold(f32::MIN, f32::max);
    let all = x.iter().map(|v| (v - top).exp()).sum::<f32>().ln() + top;
    for v in &mut x { *v -= all; }
    x
}

// Symbols.


#[derive(Clone, Debug)]
struct Sym { b: Rect, opts: Vec<(&'static str, f32)> }
impl Sym {
    fn is(&self) -> &'static str { self.opts[0].0 }
    fn could(&self, n: &str) -> Option<f32> { self.opts.iter().find(|o| o.0 == n).map(|o| o.1) }
}

/// How much rarer a symbol is in formulas than letters and digits are.
fn rare(n: &str) -> f32 {
    match n {
        "@" | "\\aleph" | "\\&" | "\\#" | "\\$" | "\"" | "\\checkmark" | "\\%" | "?" | ";" => 3.0,
        "\\setminus" | "\\square" | "\\bullet" | "\\star" | "\\ast" | "\\odot" | "\\top" | "\\ddots" | "\\triangleleft" | "\\triangleright" | "\\because" | "\\mp" | "\\succ" | "\\prec" | "\\ni" | "\\nexists" | "\\gtrsim" | "\\lesssim" | "\\triangleq" | "\\rceil" | "\\lceil" | "\\Xi" | "\\iota" | "\\mathcal{F}" | "\\mathcal{H}" | "\\mathcal{L}" | "\\vDash" | "\\not\\equiv" | "\\mapsto" | "\\vdash" | "\\simeq" | "\\hookrightarrow" | "\\rightleftharpoons" | "\\models" | "\\uparrow" | "\\downarrow" | "\\mathbb{E}" | "\\mathbb{P}" => 1.8,
        "\\epsilon" | "\\kappa" | "\\nu" | "\\Theta" | "\\Lambda" | "\\wedge" | "\\vee" | "\\cup" | "\\cap" | "\\propto" | "\\subset" | "\\supset" | "\\Phi" | "\\Psi" | "\\ell" | "\\circ" | "\\perp" | "\\langle" | "\\rangle" | "\\lfloor" | "\\rfloor" | "\\{" | "\\}" | "!" | ":" | "\\chi" | "\\varepsilon" | "\\upsilon" => 0.9,
        "\\pi" | "\\alpha" | "\\beta" | "\\theta" | "\\lambda" | "\\mu" | "\\sigma" | "\\partial" | "\\sum" | "\\int" | "\\Delta" | "\\infty" | "\\in" | "\\leq" | "\\geq" | "\\neq" | "\\rightarrow" => 0.4,
        "[" | "]" | "|" | "/" | "<" | ">" | "," | "." => 0.4,
        n if n.len() == 1 && n.as_bytes()[0].is_ascii_uppercase() => 0.5,
        n if n.starts_with('\\') => 0.8,
        _ => 0.0,
    }
}

/// How far apart two strokes are where they're closest.
fn apart(a: &[P], b: &[P]) -> f32 { a.iter().flat_map(|p| b.iter().map(move |q| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2))).fold(f32::MAX, f32::min).sqrt() }

/// The biggest jump there is between strokes that would be one symbol.
fn jump(st: &[&[P]]) -> f32 {
    let mut rest: Vec<usize> = (1..st.len()).collect();
    let (mut inside, mut most) = (vec![0], 0.0f32);
    while !rest.is_empty() {
        let (k, d) = rest.iter().enumerate().map(|(k, r)| (k, inside.iter().map(|i| apart(st[*i], st[*r])).fold(f32::MAX, f32::min))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        most = most.max(d);
        inside.push(rest.swap_remove(k));
    }
    most
}

fn middle(mut v: Vec<f32>) -> f32 { if v.is_empty() { return 1.0; } v.sort_by(f32::total_cmp); v[v.len() / 2].max(1e-3) }

/// Forty points evenly along a stroke, however fast it was drawn.
fn thin(s: &[P]) -> Vec<P> {
    let all = length(s);
    if s.len() < 2 || all < 1e-6 { return vec![s[0]]; }
    let (mut k, mut done) = (0, 0.0);
    (0..40).map(|i| {
        let want = all * i as f32 / 39.0;
        while k + 2 < s.len() && done + far(s[k], s[k + 1]) < want { done += far(s[k], s[k + 1]); k += 1; }
        let d = far(s[k], s[k + 1]);
        let t = if d > 0.0 { ((want - done) / d).clamp(0.0, 1.0) } else { 0.0 };
        [0, 1].map(|c| s[k][c] + (s[k + 1][c] - s[k][c]) * t)
    }).collect()
}

/// The size of a letter here, about.
fn unit(ink: &[Vec<P>]) -> f32 {
    let all: Vec<f32> = ink.iter().map(|s| { let r = around(&[s]); r.w.max(r.h) }).collect();
    let big = all.iter().copied().fold(0.0, f32::max);
    middle(all.into_iter().filter(|x| *x > big * 0.08).collect())
}

/// The strokes as symbols, in the order they were drawn.
fn symbols(sheet: &Sheet) -> Vec<Sym> {
    let (u, n) = (sheet.unit, sheet.ink.len());
    let mut best: Vec<(f32, usize, Option<Sym>)> = vec![(f32::MAX, 0, None); n + 1];
    best[0].0 = 0.0;
    for i in 0..n {
        for k in 1..=4.min(n - i) {
            let st = sheet.strokes(i, k);
            let b = around(&st);
            let gap = if k > 1 { jump(&st) / u } else { 0.0 };
            if gap > 1.3 { break; }
            let mut opts: Vec<(&'static str, f32)> = net().names.iter().zip(sheet.looks(i, k)).filter(|o| o.0 != "junk").map(|(n, p)| (n.as_str(), p - rare(n) * 0.7)).collect();
            opts.sort_by(|a, b| b.1.total_cmp(&a.1));
            opts.truncate(8);
            // A symbol of more strokes answers for each of them.
            let cost = -opts[0].1 * (1.0 + 0.3 * (k - 1) as f32) + 0.3 + 0.5 * (gap - 0.3).max(0.0);
            let all = best[i].0 + cost;
            if all < best[i + k].0 { best[i + k] = (all, i, Some(Sym { b, opts })); }
        }
    }
    let (mut out, mut at) = (Vec::new(), n);
    while at > 0 { let (_, from, s) = best[at].clone(); out.extend(s); at = from; }
    out.reverse();
    settle(stacked(out), u)
}

/// Symbols that are the same strokes as a commoner one, or told apart by where they are.
fn settle(mut v: Vec<Sym>, u: f32) -> Vec<Sym> {
    // Plain upright strokes: bars when they stand tall and in pairs, ones when they don't.
    let plain = |s: &Sym| matches!(s.is(), "|" | "1" | "l" | "(" | ")" | "I" | "/" | "'" | ",") && s.b.w < s.b.h * 0.16;
    let tall = |s: &Sym| plain(s) && s.b.h > u * 1.2 && v.iter().filter(|o| !plain(o) && o.b.h < s.b.h * 0.85).count() > 0;
    let bars: Vec<bool> = v.iter().map(tall).collect();
    let paired = bars.iter().filter(|b| **b).count() >= 2;
    for i in 0..v.len() {
        let s = &v[i];
        let could = |n: &'static str, by: f32| if s.could(n).is_some_and(|p| p > s.opts[0].1 - by) { n } else { "" };
        // What's on its left on the same line, and whether something's on its right.
        let level = |o: &Sym| o.b.y < s.b.bottom() && o.b.bottom() > s.b.y && o.b.h.max(o.b.w) > u * 0.12;
        let left = v[..i].iter().chain(&v[i + 1..]).filter(|o| level(o) && o.b.center()[0] < s.b.x && s.b.x - o.b.right() < u * 2.0).max_by(|a, b| a.b.right().total_cmp(&b.b.right()));
        let right = v.iter().any(|o| level(o) && o.b.center()[0] > s.b.right() && o.b.x - s.b.right() < u * 2.0);
        let between = right && left.is_some_and(|l| !relation(l.is()) || matches!(l.is(), "." | "\\dots"));
        let new = match s.is() {
            _ if paired && bars[i] => "|",
            "l" | "|" | "(" | ")" if plain(s) && s.b.h > u * 0.4 => could("1", 3.0),
            "1" | "l" | "|" | "," if s.b.w > s.b.h * 0.3 && s.b.h > u * 0.75 => could("/", 2.5),
            "\\times" => could("x", 3.0),
            "\\kappa" => could("k", 3.0),
            "\\chi" => could("x", 2.5),
            "\\nu" => could("v", 1.0),
            "\\prod" if s.b.h < u * 1.25 => could("\\pi", 2.5),
            "\\epsilon" | "\\varepsilon" if between => could("\\in", 2.0),
            "\\in" if !between => if could("\\epsilon", 4.0).is_empty() { could("\\varepsilon", 4.0) } else { "\\epsilon" },
            // These stand between two things.
            "\\subset" if !between => if could("C", 4.0).is_empty() { could("c", 4.0) } else { "C" },
            "\\cup" if !between => if could("U", 4.0).is_empty() { could("u", 4.0) } else { "U" },
            "\\cap" if !between => could("n", 4.0),
            "\\vee" if !between => could("v", 4.0),
            "\\wedge" if !between => could("\\Lambda", 1.0),
            // A prime hangs beside the top of something, a comma by its foot.
            "'" => { let l = v[..i].iter().filter(|o| o.b.center()[0] < s.b.center()[0] && o.b.h > s.b.h * 1.1 && s.b.x - o.b.right() < u).max_by(|a, b| a.b.right().total_cmp(&b.b.right()));
                match l { Some(l) if s.b.center()[1] < l.b.y + l.b.h * 0.35 => "", Some(l) if s.b.center()[1] > l.b.y + l.b.h * 0.8 => ",", _ => "1" } }
            _ => "",
        };
        if !new.is_empty() { let p = v[i].opts[0].1; v[i].opts.insert(0, (new, p)); }
    }
    v
}

/// Two short lines over each other are an equals sign, two dots a colon, however far apart.
fn stacked(v: Vec<Sym>) -> Vec<Sym> {
    let mut out: Vec<Sym> = Vec::new();
    for s in v {
        if let Some(l) = out.last_mut() {
            let (a, b) = (l.b, s.b);
            let share = a.right().min(b.right()) - a.x.max(b.x);
            let gap = (b.center()[1] - a.center()[1]).abs();
            let new = match (l.is(), s.is()) {
                ("-", "-") if share > a.w.min(b.w) * 0.6 && a.w.max(b.w) < a.w.min(b.w) * 2.2 && gap < a.w.max(b.w) * 1.1 => "=",
                (".", ".") if (a.center()[0] - b.center()[0]).abs() < gap * 0.4 => ":",
                // A dot just over a short stroke makes it an i or a j.
                (_, ".") if b.bottom() < a.y + a.h * 0.2 && a.y - b.bottom() < a.h * 1.7 && b.w.max(b.h) < a.h * 0.5 && b.center()[0] > a.x - a.h * 0.25 && b.center()[0] < a.right() + a.h * 0.35 && a.w < a.h * 0.9 =>
                    if ["j", ")", ","].contains(&l.is()) && a.h > a.w { "j" } else if ["1", "|", "l", "\\iota", "/", "i", "\\setminus", "(", "c", "v", "L", "r", "\\lfloor"].contains(&l.is()) { "i" } else { "" },
                _ => "",
            };
            if !new.is_empty() { *l = Sym { b: a.union(b), opts: vec![(new, 0.0)] }; continue; }
        }
        out.push(s);
    }
    out
}

// Formulas.
