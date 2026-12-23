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

/// A piece of a formula where it sits: `axis` is the height a minus would be at, `cap` how tall a
/// capital would be.
#[derive(Clone, Debug)]
struct Bit { b: Rect, axis: f32, cap: f32, tex: String, sym: Option<Sym> }

fn relation(n: &str) -> bool { matches!(n, "=" | "+" | "-" | "<" | ">" | "/" | "," | "." | ":" | ";" | "(" | "[" | "\\{" | "\\langle" | "\\times" | "\\pm" | "\\mp" | "\\div" | "\\in" | "\\notin" | "\\leq" | "\\geq" | "\\neq" | "\\approx" | "\\equiv" | "\\sim" | "\\simeq" | "\\cong" | "\\propto" | "\\subset" | "\\supset" | "\\subseteq" | "\\supseteq" | "\\cup" | "\\cap" | "\\vee" | "\\wedge" | "\\oplus" | "\\otimes" | "\\rightarrow" | "\\leftarrow" | "\\Rightarrow" | "\\Leftarrow" | "\\Leftrightarrow" | "\\leftrightarrow" | "\\mapsto" | "\\forall" | "\\exists" | "\\dots" | "\\setminus" | "\\cdot" | "\\vdash" | "\\prec" | "\\succ") }

fn bit(s: Sym) -> Bit {
    let (n, b) = (s.is(), s.b);
    let foot = b.bottom();
    let (cap, base) = match n {
        "a" | "c" | "e" | "m" | "n" | "o" | "r" | "s" | "u" | "v" | "w" | "x" | "z" | "\\alpha" | "\\epsilon" | "\\varepsilon" | "\\iota" | "\\kappa" | "\\nu" | "\\pi" | "\\sigma" | "\\tau" | "\\omega" => (b.h / 0.62, foot),
        "g" | "p" | "q" | "y" | "\\gamma" | "\\eta" | "\\mu" | "\\rho" | "\\chi" | "\\varphi" => (b.h / 0.95, foot - b.h * 0.33),
        "j" | "f" | "\\beta" | "\\zeta" | "\\xi" | "\\phi" | "\\psi" | "\\|" | "/" => (b.h / 1.25, foot - b.h * 0.18),
        "(" | ")" | "[" | "]" | "\\{" | "\\}" | "\\langle" | "\\rangle" | "|" => { let c = b.h / 1.25; (c, b.center()[1] + c * 0.42) }
        "\\int" | "\\oint" => (b.h / 1.9, foot - b.h * 0.26),
        "\\sum" | "\\prod" => (b.h / 1.35, foot - b.h * 0.13),
        "t" | "i" => (b.h / 0.9, foot),
        "\\infty" => (b.w * 0.75, b.bottom() + b.w * 0.05),
        n if relation(n) || matches!(n, "\\circ" | "\\bullet" | "\\star" | "\\ast") => { let c = b.w.max(b.h) * 1.2; (c, b.y + b.h / 2.0 + c * 0.4) }
        _ => (b.h, foot),
    };
    Bit { b, axis: base - cap * 0.42, cap, tex: n.to_owned(), sym: Some(s) }
}

fn mid(r: &Rect) -> P { r.center() }
fn joined(v: &[Bit]) -> Rect { let mut r = v[0].b; for b in &v[1..] { r = r.union(b.b); } r }
/// Takes out the ones that fit.
fn take(v: &mut Vec<Bit>, f: impl Fn(&Bit) -> bool) -> Vec<Bit> { let (a, b) = v.drain(..).partition(f); *v = b; a }
fn name(b: &Bit) -> &str { b.sym.as_ref().map_or("", Sym::is) }

fn formula(mut v: Vec<Bit>, em: Option<f32>) -> String {
    // Roots hold what's inside them, the outermost first.
    while let Some(i) = v.iter().enumerate().filter(|(_, b)| name(b) == "\\sqrt").max_by(|a, b| a.1.b.w.total_cmp(&b.1.b.w)).map(|x| x.0) {
        let root = v.swap_remove(i);
        let r = root.b;
        let inside = take(&mut v, |b| { let c = mid(&b.b); c[0] > r.x + r.w * 0.12 && c[0] < r.right() + r.h * 0.05 && c[1] > r.y - r.h * 0.04 && c[1] < r.bottom() + r.h * 0.3 });
        let index = take(&mut v, |b| b.b.right() < r.x + r.w * 0.4 && b.b.right() > r.x - r.h * 0.1 && b.b.bottom() < r.y + r.h * 0.65 && b.b.y > r.y - r.h * 0.5 && b.cap < r.h * 0.6);
        let (cap, axis) = if inside.is_empty() { (r.h * 0.9, mid(&r)[1]) } else { let c = middle(inside.iter().map(|b| b.cap).collect()); (c, middle(inside.iter().map(|b| b.axis).collect())) };
        let n = if index.is_empty() { String::new() } else { format!("[{}]", formula(index, None)) };
        let all = if inside.is_empty() { r } else { r.union(joined(&inside)) };
        v.push(Bit { b: all, axis, cap, tex: format!("\\sqrt{n}{{{}}}", formula(inside, em)), sym: None });
    }
    // A line with something over and under it is a fraction. The widest is the outermost.
    let mut lines: Vec<Rect> = v.iter().filter(|b| name(b) == "-").map(|b| b.b).collect();
    lines.sort_by(|a, b| b.w.total_cmp(&a.w));
    for r in lines {
        let y = mid(&r)[1];
        let Some(i) = v.iter().position(|b| b.b == r && name(b) == "-") else { continue };
        let within = |b: &Bit| { let c = mid(&b.b)[0]; b.b != r && c > r.x - r.w * 0.08 && c < r.right() + r.w * 0.08 };
        let over = |b: &Bit| within(b) && mid(&b.b)[1] < y && b.b.bottom() < y + b.b.h * 0.3;
        let under = |b: &Bit| within(b) && mid(&b.b)[1] > y && b.b.y > y - b.b.h * 0.3;
        let near = |f: &dyn Fn(&Bit) -> bool| v.iter().filter(|b| f(b)).map(|b| (mid(&b.b)[1] - y).abs() - b.b.h / 2.0).fold(f32::MAX, f32::min) < r.w.max(middle(v.iter().map(|b| b.cap).collect())) * 1.1;
        if !near(&over) || !near(&under) { continue; }
        v.swap_remove(i);
        let (a, b) = (take(&mut v, over), take(&mut v, under));
        let all = r.union(joined(&a)).union(joined(&b));
        let cap = middle(a.iter().chain(&b).map(|b| b.cap).collect());
        v.push(Bit { b: all, axis: y, cap, tex: format!("\\frac{{{}}}{{{}}}", formula(a, None), formula(b, None)), sym: None });
    }
    // Bars, hats and the like, close over what they're on.
    while let Some(i) = v.iter().position(|a| matches!(name(a), "-" | "\\wedge" | "\\sim" | "\\rightarrow" | ".") && { let r = a.b; let n = name(a);
        v.iter().any(|b| b.b != r && { let c = mid(&b.b)[0]; let t = mid(&r)[0]; !matches!(name(b), "-" | "." | "=" | "\\sum" | "\\prod" | "\\int" | "\\sqrt" | "i" | "j") && b.b.y > mid(&r)[1] - b.b.h * 0.05 && b.b.y - r.bottom() < b.cap * 0.45 && b.cap > r.h * 1.4
            && if n == "-" { c > r.x && c < r.right() } else { t > b.b.x && t < b.b.right() && r.w < b.b.w * 1.7 } }) }) {
        let a = v.swap_remove(i);
        let (r, wide) = (a.b, name(&a) == "-");
        // A line on top of an upright one, touching it, is a T.
        if wide && let Some(k) = v.iter().position(|b| matches!(name(b), "|" | "1" | "l") && b.b.y < r.bottom() + r.w * 0.12 && mid(&b.b)[0] > r.x + r.w * 0.2 && mid(&b.b)[0] < r.right() - r.w * 0.2) {
            let stem = v.swap_remove(k);
            v.push(bit(Sym { b: r.union(stem.b), opts: vec![("T", 0.0)] }));
            continue;
        }
        let on = take(&mut v, |b| { let c = mid(&b.b)[0]; b.b.y > mid(&r)[1] - b.b.h * 0.05 && if wide { c > r.x - r.w * 0.05 && c < r.right() + r.w * 0.05 } else { mid(&r)[0] > b.b.x && mid(&r)[0] < b.b.right() } });
        let (axis, cap, b) = (middle(on.iter().map(|b| b.axis).collect()), middle(on.iter().map(|b| b.cap).collect()), joined(&on));
        let f = match name(&a) { "-" => "\\overline", "\\wedge" => "\\hat", "\\sim" => "\\tilde", "\\rightarrow" => "\\vec", _ => "\\dot" };
        v.push(Bit { b, axis, cap, tex: format!("{f}{{{}}}", formula(on, em)), sym: None });
    }
    // What's written over and under a sum or a limit.
    let mut limits: Vec<(Rect, String)> = Vec::new();
    let big: Vec<Rect> = v.iter().filter(|b| matches!(name(b), "\\sum" | "\\prod")).map(|b| b.b).collect();
    for r in big {
        let mut t = String::new();
        for under in [true, false] {
            let side = |b: &Bit| if under { b.b.y > r.bottom() - r.h * 0.12 } else { b.b.bottom() < r.y + r.h * 0.12 };
            let mut span = (r.x, r.right());
            let mut got: Vec<Bit> = take(&mut v, |b| side(b) && mid(&b.b)[0] > span.0 && mid(&b.b)[0] < span.1);
            while !got.is_empty() {
                span = (got.iter().map(|b| b.b.x).fold(span.0, f32::min), got.iter().map(|b| b.b.right()).fold(span.1, f32::max));
                let m = r.h * 0.22;
                let more = take(&mut v, |b| side(b) && b.b.right() > span.0 - m && b.b.x < span.1 + m && b.cap < r.h);
                if more.is_empty() { break; }
                got.extend(more);
            }
            if !got.is_empty() { t += &format!("{}{{{}}}", if under { "_" } else { "^" }, formula(got, None)); }
        }
        limits.push((r, t));
    }

    v.sort_by(|a, b| a.b.x.total_cmp(&b.b.x));
    // Along the line: each thing is beside the last one on it, raised or lowered.
    struct On { bit: Bit, up: Vec<Bit>, down: Vec<Bit> }
    let mut line: Vec<On> = Vec::new();
    for b in v {
        let Some(last) = line.last_mut() else { line.push(On { bit: b, up: Vec::new(), down: Vec::new() }); continue };
        let on = &last.bit;
        let n = name(&b);
        let small = matches!(n, "." | ",");
        let cap = on.cap.max(1e-3);
        let dy = if small { (b.b.bottom() - (on.axis + cap * 0.42)) / cap } else { (b.axis - on.axis) / cap.max(b.cap * 0.9) };
        let k = b.cap / cap;
        // Signs and opening brackets carry nothing. Smaller things need less of a shift to count.
        let place = if relation(name(on)) { 0 } else if small { if dy > 0.75 { 1 } else if dy < -0.6 { -1 } else { 0 } }
            else {
                let ease = if relation(n) { 0.0 } else { (0.8 - k).clamp(-0.3, 0.35) * 0.5 };
                let (up, down) = if relation(n) { (0.45, 0.45) } else { (0.42, 0.3) };
                // A fraction taller than the line isn't a script of it.
                let whole = b.sym.is_none() && b.b.h > cap * 1.25 && dy.abs() < 0.95;
                if whole { 0 } else if dy < -up + ease { -1 } else if dy > down - ease { 1 } else { 0 }
            };
        // An equals sign is where the line goes on.
        let place = if dy.abs() < 0.75 && relation(n) && !matches!(n, "+" | "-" | "/" | "," | "." | "(" | "[" | "\\times" | "\\pm" | "\\dots" | "\\{") { 0 } else { place };
        // On a fraction or a root it goes by the corners.
        let place = if on.sym.is_none() && on.b.h > b.b.h * 1.2 && !relation(n) { let y = b.b.center()[1]; if y < on.b.y + on.b.h * 0.12 { -1 } else if y > on.b.bottom() - on.b.h * 0.08 { 1 } else { 0 } } else { place };
        // Beside the top of a big sign isn't beside the line.
        let place = if matches!(name(on), "\\int" | "\\oint") && k < 0.8 { if mid(&b.b)[1] < on.b.y + on.b.h * 0.2 { -1 } else if mid(&b.b)[1] > on.b.bottom() - on.b.h * 0.2 { 1 } else { 0 } } else { place };
        match place { -1 => last.up.push(b), 1 => last.down.push(b), _ => line.push(On { bit: b, up: Vec::new(), down: Vec::new() }) }
    }

    // What looks the same but for its size, by the size of the others.
    let twin = |n: &str| n.len() == 1 && "cCoOsSuUvVwWxXzZpP0".contains(n);
    let known = middle(line.iter().filter(|o| !twin(name(&o.bit)) && !relation(name(&o.bit))).map(|o| o.bit.cap).collect::<Vec<_>>());
    let has = line.iter().any(|o| !twin(name(&o.bit)) && !relation(name(&o.bit)));
    let em = if has { Some(known) } else { em };
    let any = em.unwrap_or_else(|| middle(line.iter().filter(|o| !relation(name(&o.bit))).map(|o| o.bit.cap).collect()));
    let level = middle(line.iter().filter(|o| !relation(name(&o.bit))).map(|o| o.bit.axis).collect::<Vec<_>>());
    let picks: Vec<String> = (0..line.len()).map(|i| {
        let o = &line[i];
        let Some(s) = &o.bit.sym else { return o.bit.tex.clone() };
        let n = s.is();
        let digit = |k: Option<usize>| k.and_then(|k| line.get(k)).is_some_and(|o| name(&o.bit).as_bytes().first().is_some_and(u8::is_ascii_digit) && o.up.is_empty() && o.down.is_empty() || name(&o.bit) == ".");
        let beside = digit(i.checked_sub(1)) || digit(Some(i + 1));
        let tall = em.map(|e| s.b.h / e);
        match n {
            "o" | "O" | "0" if beside => "0".into(),
            "o" | "O" | "0" if line.get(i + 1).is_some_and(|o| name(&o.bit) == "(") && tall.is_none_or(|t| t > 0.6) => "O".into(),
            "o" | "O" | "0" => if tall.is_some_and(|t| t < 0.5) && n == "o" { "o".into() } else { "0".into() },
            "x" | "X" | "\\times" if beside && digit(i.checked_sub(1)) && digit(Some(i + 1)) => "\\times".into(),
            "\\times" if s.could("x").is_some_and(|p| p > s.opts[0].1 - 3.0) => "x".into(),
            "k" | "K" => if s.could("K").unwrap_or(-99.0) > s.could("k").unwrap_or(-99.0) + 1.5 { "K".into() } else { "k".into() },
            // One hangs below the line, the other stands on it.
            "p" | "P" => match em { Some(e) if has && line.len() > 1 => if s.b.bottom() - (level + e * 0.42) > e * 0.14 { "p".into() } else { "P".into() }, _ => n.into() },
            n if twin(n) => {
                let (big, small) = (n.to_uppercase(), n.to_lowercase());
                let sure = s.could(&big).unwrap_or(-9.0) - s.could(&small).unwrap_or(-9.0);
                if sure + tall.map_or(0.0, |t| (t - 0.8) * 6.0).clamp(-2.0, 2.0) > 0.0 { big } else { small }
            },
            // A plain stroke is a one, unless it stands taller than its neighbours and has a partner.
            "|" if !(tall.is_some_and(|t| t > 1.15) || line.len() < 2) || line.iter().filter(|o| name(&o.bit) == "|").count() < 2 => "1".into(),
            "l" | "/" if beside && s.could("1").is_some_and(|p| p > s.opts[0].1 - 3.0) => "1".into(),
            "." if line.len() > 1 && (mid(&s.b)[1] - level).abs() < any * if beside { 0.16 } else { 0.34 } => "\\cdot".into(),
            "." if line.len() > 1 && mid(&s.b)[1] < level => "\\cdot".into(),
            "\\cdot" if digit(i.checked_sub(1)) && digit(Some(i + 1)) => ".".into(),
            "\\circ" if line.len() > 1 && tall.is_none_or(|t| t > 0.4) => "0".into(),
            "\\kappa" if s.could("k").is_some_and(|p| p > s.opts[0].1 - 2.0) => "k".into(),
            n => n.into(),
        }
    }).collect();

    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < line.len() {
        // Names of functions are letters in a row that could be them.
        let word = ["\\arctan", "\\arcsin", "\\arccos", "\\sinh", "\\cosh", "\\tanh", "\\sin", "\\cos", "\\tan", "\\log", "\\lim", "\\exp", "\\max", "\\min", "\\sec", "\\csc", "\\cot", "\\det", "\\ln"].into_iter().find(|w| {
            let n = w.len() - 1;
            i + n <= line.len() && w[1..].char_indices().all(|(k, c)| {
                let o = &line[i + k];
                (k + 1 == n || o.up.is_empty() && o.down.is_empty()) && o.bit.sym.as_ref().is_some_and(|s| [c.to_string(), c.to_uppercase().to_string()].iter().any(|c| s.could(c).is_some_and(|p| p > s.opts[0].1 - 3.0))
                    || c == 'l' && matches!(s.is(), "1" | "|" | "\\ell" | "e" | "/") || c == 'o' && matches!(s.is(), "0" | "O" | "\\sigma") || c == 'i' && matches!(s.is(), "1" | "\\iota"))
            })
        });
        let (mut t, last) = match word { Some(w) => (w.to_owned(), i + w.len() - 2), None => (picks[i].clone(), i) };
        let o = &mut line[last];
        let r = o.bit.b;
        let size = Some(o.bit.cap * 0.68);
        // A small mark up high is a prime.
        let ticks = o.up.iter().take_while(|b| b.cap < o.bit.cap * 0.62 && b.b.w < b.b.h * 1.1 && matches!(name(b), "," | "/" | "1" | "|" | "\\setminus" | "l" | ")" | "." | "\\iota")).count();
        if ticks > 0 && ticks == o.up.len() { t += &"'".repeat(ticks); o.up.clear(); }
        if let Some((_, l)) = limits.iter().find(|l| l.0 == r) { t += l; }
        let mut under = String::new();
        if !o.down.is_empty() { let t = formula(std::mem::take(&mut o.down), size); under = format!("_{{{}}}", if matches!(t.as_str(), "\\circ" | "o" | "O") { "0" } else { &t }); }
        if !o.up.is_empty() { under += &format!("^{{{}}}", formula(std::mem::take(&mut o.up), size)); }
        t += &under;
        out.push(t);
        i = last + 1;
    }
    // A command needs a space before a letter.
    let mut s = String::new();
    for t in out {
        let bare = s.rfind('\\').is_some_and(|k| s[k + 1..].chars().all(|c| c.is_ascii_alphabetic()) && s.len() > k + 1);
        if bare && t.starts_with(|c: char| c.is_ascii_alphabetic()) { s.push(' '); }
        s += &t;
    }
    s
}

/// How tall a letter is, about.
pub fn tall(ink: &[Vec<P>]) -> f32 { unit(ink) }

/// What's drawn as LaTeX. The strokes come in the order they were drawn.
pub fn latex(ink: &[Vec<P>]) -> String {
    let ink: Ink = ink.iter().filter(|s| !s.is_empty()).map(|s| thin(s)).collect();
    if ink.is_empty() { return String::new(); }
    formula(symbols(&Sheet::new(ink)).into_iter().map(bit).collect(), None)
}

// Words.

/// Which letter a symbol could be in a word, for the ones that look alike.
fn letter(n: &str) -> Option<(char, f32)> {
    Some(match n {
        n if n.len() == 1 => { let c = n.chars().next()?; match c { '|' | '[' | ']' | '/' => ('l', 0.6), '(' | '<' => ('c', 1.2), '+' => ('t', 0.3), c if c.is_ascii_alphanumeric() || "?!:;,-\"&=".contains(c) => (c, 0.0), _ => return None } }
        "\\ell" | "\\setminus" => ('l', 0.3), "\\alpha" => ('a', 0.2), "\\in" | "\\epsilon" | "\\varepsilon" => ('e', 0.8), "\\cup" | "\\mu" => ('u', 0.4), "\\vee" | "\\nu" => ('v', 0.2),
        "\\subset" | "\\langle" => ('c', 0.6), "\\rho" => ('p', 0.2), "\\omega" => ('w', 0.2), "\\circ" | "\\emptyset" | "\\sigma" => ('o', 0.6), "\\gamma" => ('y', 0.6), "\\Gamma" => ('r', 0.6),
        "\\tau" | "\\top" => ('t', 0.6), "\\kappa" => ('k', 0.2), "\\chi" | "\\times" => ('x', 0.2), "\\partial" | "\\delta" => ('d', 0.8), "\\beta" => ('B', 0.4), "\\eta" | "\\cap" => ('n', 0.6), "\\&" => ('&', 0.0),
        "\\iota" => ('i', 0.4), "\\int" => ('f', 1.2), "\\zeta" | "\\xi" => ('z', 1.2), "\\varphi" => ('q', 1.2), "\\dagger" => ('t', 0.4), _ => return None,
    })
}

/// How unusual a letter is after two others, 26 being the edge of a word.
fn follows(a: usize, b: usize, c: usize) -> f32 { f32::from(include_bytes!("../assets/hand/letters.bin")[(a * 27 + b) * 27 + c]) / 16.0 }

fn common() -> &'static HashMap<&'static str, usize> {
    static W: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    W.get_or_init(|| include_str!("../assets/hand/words.txt").lines().enumerate().map(|(i, w)| (w, i)).collect())
}

/// What a few strokes are as a letter: the letter small, how sure, and whether it looks like a capital.
type Letter = (char, f32, bool);

fn letters(sheet: &Sheet, from: usize, k: usize) -> Vec<Letter> {
    let seen = sheet.looks(from, k);
    let mut all: HashMap<char, (f32, f32, f32)> = HashMap::new();
    for (n, p) in net().names.iter().zip(&seen) {
        let Some((c, off)) = letter(n) else { continue };
        let e = all.entry(c.to_ascii_lowercase()).or_default();
        let p = (p - off).exp();
        e.0 += p;
        if c.is_ascii_uppercase() { e.1 += p; } else { e.2 += p; }
    }
    let mut v: Vec<Letter> = all.into_iter().map(|(c, (p, big, small))| (c, p.max(1e-9).ln(), big > small)).filter(|l| l.1 > -7.0).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(7);
    v
}

#[derive(Clone)]
struct Path { cost: f32, a: usize, b: usize, said: Vec<(char, bool, Rect)> }

/// One word. `mine` are words of my pages, `x` how tall a small letter is.
fn word(sheet: &Sheet, span: std::ops::Range<usize>, mine: &HashSet<String>, u: f32) -> Vec<(char, bool, Rect)> {
    let n = span.len();
    let mut at: Vec<Vec<Path>> = vec![Vec::new(); n + 1];
    at[0].push(Path { cost: 0.0, a: 26, b: 26, said: Vec::new() });
    let foot = middle(sheet.ink[span.clone()].iter().map(|s| around(&[s]).bottom()).collect());
    for i in 0..n {
        if at[i].is_empty() { continue; }
        at[i].sort_by(|a, b| a.cost.total_cmp(&b.cost));
        at[i].truncate(48);
        let from = at[i].clone();
        for k in 1..=4.min(n - i) {
            let st = sheet.strokes(span.start + i, k);
            let b = around(&st);
            if k > 1 && jump(&st) > u * 1.2 { continue; }
            let opts: Vec<Letter> = if k == 1 && b.w.max(b.h) < u * 0.22 { vec![('.', if b.bottom() > foot - u * 0.35 { -0.2 } else { -5.0 }, false)] }
                else if k == 1 && b.w.max(b.h) < u * 0.6 && b.y > foot - u * 0.3 { vec![(',', -0.3, false)] } else { letters(sheet, span.start + i, k) };
            for p in &from {
                for (c, sure, big) in &opts {
                    let code = if c.is_ascii_lowercase() { *c as usize - 97 } else { 26 };
                    // Digits keep to themselves, and signs come at the end.
                    let before = p.said.last().map(|l| l.0);
                    let lang = if code < 26 { follows(p.a, p.b, code) * 0.42 + if before.is_some_and(|c| c.is_ascii_digit()) { 2.0 } else { 0.0 } }
                        else if c.is_ascii_digit() { if before.is_none_or(|c| !c.is_ascii_alphabetic()) { 1.15 } else { 2.6 } }
                        else if i + k == n { 0.9 } else { 3.2 };
                    let mut said = p.said.clone();
                    said.push((*c, *big, b));
                    at[i + k].push(Path { cost: p.cost - sure * (0.55 + 0.45 * k as f32) + lang, a: if code == 26 && before.is_none() { 26 } else { p.b }, b: code, said });
                }
            }
        }
    }
    for p in &mut at[n] {
        let w: String = p.said.iter().map(|l| l.0).filter(|c| c.is_ascii_alphabetic()).collect();
        let l = w.len() as f32;
        if p.b < 26 { p.cost += follows(p.a, p.b, 26) * 0.42; }
        // A word I know, more so for one of my pages and for a common one.
        if mine.contains(&w) { p.cost -= 1.2 + 0.75 * l; } else if let Some(r) = common().get(w.as_str()) { p.cost -= (0.7 + 0.7 * l) * (1.0 - 0.35 * (*r as f32 / 6400.0)); }
    }
    at[n].iter().min_by(|a, b| a.cost.total_cmp(&b.cost)).map(|p| p.said.clone()).unwrap_or_default()
}

/// What's drawn as words, a line for each line. `mine` are the words of my pages, small.
pub fn words(ink: &[Vec<P>], mine: &HashSet<String>) -> String {
    let ink: Ink = ink.iter().filter(|s| !s.is_empty()).map(|s| thin(s)).collect();
    if ink.is_empty() { return String::new(); }
    let boxes: Vec<Rect> = ink.iter().map(|s| around(&[s])).collect();
    let u = middle({ let big = boxes.iter().map(|b| b.h).fold(0.0, f32::max); boxes.iter().map(|b| b.h).filter(|h| *h > big * 0.12).collect() });
    // Lines, by the strokes that are tall enough to tell. The rest go to the nearest.
    let mut tall: Vec<usize> = (0..ink.len()).filter(|i| boxes[*i].h > u * 0.55).collect();
    tall.sort_by(|a, b| mid(&boxes[*a])[1].total_cmp(&mid(&boxes[*b])[1]));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in tall {
        let y = mid(&boxes[i])[1];
        match rows.last_mut() { Some(r) if y - mid(&boxes[*r.last().unwrap()])[1] < u * 0.62 => r.push(i), _ => rows.push(vec![i]) }
    }
    if rows.is_empty() { rows.push(Vec::new()); }
    let at: Vec<f32> = rows.iter().map(|r| middle(r.iter().map(|i| mid(&boxes[*i])[1]).collect())).collect();
    for i in (0..ink.len()).filter(|i| boxes[*i].h <= u * 0.55) {
        let y = mid(&boxes[i])[1];
        // Dots sit over their letters more often than under the line above.
        let k = (0..rows.len()).min_by(|a, b| { let d = |k: usize| { let d = y - at[k]; if d < 0.0 { -d } else { d * 1.15 } }; d(*a).total_cmp(&d(*b)) }).unwrap();
        rows[k].push(i);
    }
    let mut out = Vec::new();
    for mut r in rows {
        r.sort_by(|a, b| boxes[*a].x.total_cmp(&boxes[*b].x));
        let (mut gaps, mut end) = (Vec::new(), f32::MIN);
        for i in &r { if end > f32::MIN { gaps.push(boxes[*i].x - end); } end = end.max(boxes[*i].right()); }
        let split = between(&gaps, u);
        let mut parts: Vec<Vec<usize>> = vec![Vec::new()];
        for (k, i) in r.iter().enumerate() { if k > 0 && gaps[k - 1] > split { parts.push(Vec::new()); } parts.last_mut().unwrap().push(*i); }
        for p in &mut parts { p.sort_by(|a, b| mid(&boxes[*a])[0].total_cmp(&mid(&boxes[*b])[0])); }
        let sheet = Sheet::new(parts.iter().flatten().map(|i| ink[*i].clone()).collect());
        let mut from = 0;
        let read: Vec<Vec<(char, bool, Rect)>> = parts.iter().map(|p| { from += p.len(); word(&sheet, from - p.len()..from, mine, u) }).collect();
        // How tall a small letter is on this line, by the ones that can only be small.
        let x = { let v: Vec<f32> = read.iter().flatten().filter(|l| "aemnru".contains(l.0) && !l.1 || "cosvwxz".contains(l.0)).map(|l| l.2.h).collect(); if v.is_empty() { u } else { middle(v) } };
        out.push(read.iter().map(|w| {
            let shout = w.len() > 1 && w.iter().filter(|l| l.0.is_ascii_alphabetic()).all(|l| l.1 && l.2.h > x * 1.1);
            w.iter().enumerate().map(|(i, (c, big, b))| {
                let same = "coszuvwxkp".contains(*c);
                let up = shout || i == 0 && if same { b.h > x * 1.45 && !"kp".contains(*c) || *big && b.h > x * 1.6 } else { *big && b.h > x * 1.2 };
                if up { c.to_ascii_uppercase() } else { *c }
            }).collect::<String>()
        }).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    }
    out.retain(|l| !l.is_empty());
    out.join("\n")
}

/// The gap that parts words from letters: where the gaps fall into two kinds best.
fn between(gaps: &[f32], u: f32) -> f32 {
    let mut g: Vec<f32> = gaps.iter().copied().filter(|g| *g > 0.0).collect();
    g.sort_by(f32::total_cmp);
    if g.len() < 2 { return u * 0.6; }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let k = (1..g.len()).max_by(|a, b| { let s = |k: usize| { let d = mean(&g[k..]) - mean(&g[..k]); d * d * (k * (g.len() - k)) as f32 }; s(*a).total_cmp(&s(*b)) }).unwrap();
    let (a, b) = (mean(&g[..k]), mean(&g[k..]));
    // One kind only: letters of one word, unless they're all far apart.
    if b < u * 0.45 || b < a * 1.9 && b < u * 0.9 { u * 0.9 } else { ((g[k - 1] + g[k]) / 2.0).max(u * 0.28) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case { label: String, strokes: Ink }

    fn tidy(s: &str) -> Vec<String> {
        let mut s = s.replace("\\longrightarrow", "\\rightarrow").replace("\\triangle", "\\Delta").replace("^{\\prime}", "'").replace("^{\\prime\\prime}", "''");
        // The labels write `log` as three letters.
        for f in ["sin", "cos", "tan", "log", "lim", "exp", "max", "min", "sec", "csc", "cot", "det", "ln"] { s = s.replace(&format!("\\{f}"), f); }
        let c: Vec<char> = s.chars().collect();
        let (mut v, mut i) = (Vec::new(), 0);
        while i < c.len() {
            let k = if c[i] == '\\' { (i + 1..c.len()).take_while(|k| c[*k].is_ascii_alphabetic()).last().unwrap_or(i + 1) } else { i };
            let t: String = c[i..=k.min(c.len() - 1)].iter().collect();
            if t != " " { v.push(t); }
            i = k + 1;
        }
        // Braces only matter around more than one thing.
        let mut k = 0;
        while k + 2 < v.len() { if v[k] == "{" && v[k + 2] == "}" { v.remove(k + 2); v.remove(k); } else { k += 1; } }
        v
    }

    fn edits<T: PartialEq>(a: &[T], b: &[T]) -> usize {
        let mut d: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() { let mut last = d[0]; d[0] = i; for j in 1..=b.len() { let was = d[j]; d[j] = (d[j] + 1).min(d[j - 1] + 1).min(last + usize::from(a[i - 1] != b[j - 1])); last = was; } }
        d[b.len()]
    }

    #[test]
    fn a_formula_and_a_line_of_words_are_read() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("../tests/hand/two.json")).unwrap();
        assert_eq!(latex(&cases[0].strokes), cases[0].label);
        assert_eq!(words(&cases[1].strokes, &HashSet::new()), cases[1].label);
        // Smaller and somewhere else is the same writing.
        let there: Ink = cases[0].strokes.iter().map(|s| s.iter().map(|p| [p[0] * 0.3 + 900.0, p[1] * 0.3 - 40.0]).collect()).collect();
        assert_eq!(latex(&there), cases[0].label);
    }

    #[test]
    fn odd_ink_does_no_harm() {
        let dot = vec![[5.0, 5.0]];
        for ink in [vec![], vec![vec![]], vec![dot.clone()], vec![dot.clone(); 6], vec![vec![[1.0, 1.0]; 9]], vec![vec![[0.0, 0.0], [1e6, 0.0]], dot]] { latex(&ink); words(&ink, &HashSet::new()); }
    }

    /// `HAND=folder PART=mw-valid cargo test --release hand_reads -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, on samples that aren't part of the app"]
    fn hand_reads() {
        let (dir, part) = (std::env::var("HAND").unwrap(), std::env::var("PART").unwrap());
        let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/{part}.json")).unwrap()).unwrap();
        let (mut right, mut near, mut wrong, mut all, mut most) = (0, 0, 0, 0, 0.0f64);
        for c in &cases {
            let t = std::time::Instant::now();
            let (d, n, got) = if part == "words" {
                let got = words(&c.strokes, &HashSet::new());
                let (a, b): (Vec<char>, Vec<char>) = (got.chars().collect(), c.label.chars().collect());
                (edits(&a, &b), b.len(), got)
            } else { let got = latex(&c.strokes); let (a, b) = (tidy(&got), tidy(&c.label)); (edits(&a, &b), b.len(), got) };
            most = most.max(t.elapsed().as_secs_f64() * 1000.0);
            right += usize::from(d == 0); near += usize::from(d == 1); wrong += d; all += n;
            if std::env::var("SHOW").is_ok() && d > 0 { println!("{d:3}  {}\n     {got}", c.label); }
        }
        println!("{part}: {right} of {} all right, {near} one off, {:.1}% of tokens wrong, slowest {most:.0} ms", cases.len(), 100.0 * wrong as f64 / all as f64);
    }
}
