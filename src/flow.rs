//! Boxes joined by arrows: laid out on their own, grown one from another with the pointer, and
//! read from a few words of text.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::app::{App, Gesture, Tool};
use crate::geom::{Rect, TURN, dist, steps};
use crate::model::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Node { pub key: String, pub label: String, pub geo: Geo, pub ink: Option<Ink> }

#[derive(Clone, PartialEq, Debug)]
pub struct Link { pub from: usize, pub to: usize, pub label: String, pub arrow: bool, pub dashed: bool }

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Flow { pub nodes: Vec<Node>, pub links: Vec<Link>, pub across: bool }

/// Room between boxes side by side, and between one step and the next.
const BESIDE: f32 = 44.0;
const BETWEEN: f32 = TURN * 2.0;

// Reading.

/// How long an arrow at the start of `s` is, the words on it, and whether it has a head and dashes.
fn arrow_at(s: &str) -> Option<(usize, String, bool, bool)> {
    const PLAIN: [(&str, bool, bool); 9] = [("-.->", true, true), ("-.-", false, true), ("-->", true, false), ("==>", true, false), ("---", false, false), ("===", false, false), ("->", true, false), ("=>", true, false), ("→", true, false)];
    let (mut n, mut label, head, dash) = match PLAIN.iter().find(|a| s.starts_with(a.0)) {
        Some(a) => (a.0.len(), String::new(), a.1, a.2),
        // `-- yes -->` has its words inside.
        None => {
            let body = s.strip_prefix("-- ")?;
            let (end, head) = body.find("-->").map(|e| (e, true)).or_else(|| body.find("---").map(|e| (e, false)))?;
            (3 + end + 3, body[..end].trim().to_owned(), head, false)
        }
    };
    let rest = &s[n..];
    let trimmed = rest.trim_start();
    if let Some(body) = trimmed.strip_prefix('|') && let Some(end) = body.find('|') {
        label = body[..end].trim().trim_matches('"').to_owned();
        n += rest.len() - trimmed.len() + end + 2;
    }
    Some((n, label, head, dash))
}

/// Splits off everything up to the next arrow or `&` that isn't inside brackets or quotes.
fn upto(s: &str) -> usize {
    let (mut deep, mut quoted) = (0i32, false);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '[' | '(' | '{' if !quoted => deep += 1,
            ']' | ')' | '}' if !quoted => deep -= 1,
            '&' if !quoted && deep <= 0 => return i,
            _ if !quoted && deep <= 0 && arrow_at(&s[i..]).is_some() => return i,
            _ => {}
        }
    }
    s.len()
}

fn node(s: &str) -> Option<Node> {
    let (s, class) = s.split_once(":::").map_or((s, None), |(a, b)| (a, Some(b.trim())));
    let s = s.trim();
    let ink = class.and_then(ink_named);
    let open = s.find(['[', '(', '{']).filter(|i| *i > 0 && s.ends_with([']', ')', '}']));
    let Some(i) = open else {
        let label = s.trim_matches('"').trim().to_owned();
        return (!label.is_empty()).then(|| Node { key: label.to_lowercase(), label, geo: Geo::Rect, ink });
    };
    let (key, body) = (s[..i].trim(), &s[i..]);
    let geo = match body.as_bytes() {
        [b'(', b'(', ..] => Geo::Ellipse, [b'(', b'[', ..] => Geo::Pill, [b'[', b'(', ..] => Geo::Cylinder,
        [b'{', b'{', ..] => Geo::Hexagon, [b'{', ..] => Geo::Diamond, _ => Geo::Rect,
    };
    let label = body.trim_matches(['[', ']', '(', ')', '{', '}', '/', '\\']).trim().trim_matches('"').replace("<br/>", "\n").replace("<br>", "\n");
    Some(Node { key: key.to_lowercase(), label: if label.is_empty() { key.to_owned() } else { label }, geo, ink })
}

/// The kind of Mermaid diagram this is, when it isn't boxes and arrows.
pub fn other_kind(src: &str) -> Option<&'static str> {
    const KINDS: [(&str, &str); 14] = [
        ("sequenceDiagram", "sequence diagram"), ("stateDiagram", "state diagram"), ("classDiagram", "class diagram"), ("erDiagram", "table diagram"), ("gantt", "Gantt chart"), ("pie", "pie chart"),
        ("mindmap", "mind map"), ("timeline", "timeline"), ("journey", "user journey"), ("gitGraph", "Git graph"), ("quadrantChart", "quadrant chart"), ("xychart", "chart"), ("sankey", "Sankey diagram"), ("C4", "C4 diagram"),
    ];
    let line = src.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("%%") && !l.starts_with("```"))?;
    // A box can be called Timeline too.
    if line.contains("->") { return None; }
    KINDS.iter().find(|k| line.starts_with(k.0)).map(|k| k.1)
}

pub fn ink_named(s: &str) -> Option<Ink> { let s = s.trim(); Ink::ALL.into_iter().find(|i| i.name().eq_ignore_ascii_case(s)) }

impl Flow {
    /// `A -> B -> C`, one chain a line, with `: words` or `|words|` for what's on an arrow. Mermaid's
    /// flowcharts read the same way.
    pub fn read(src: &str) -> Result<Flow, String> {
        let mut f = Flow::default();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (n, line) in src.split(['\n', ';']).map(str::trim).enumerate() {
            let first = line.split_whitespace().next().unwrap_or_default();
            if line.is_empty() || line.starts_with("%%") || line.starts_with("```") { continue; }
            if matches!(first, "flowchart" | "graph" | "direction") {
                f.across = matches!(line.split_whitespace().nth(1), Some("LR" | "RL" | "right" | "across"));
                continue;
            }
            if matches!(first, "subgraph" | "end" | "classDef" | "class" | "style" | "linkStyle" | "click") { continue; }
            let mut before: Vec<usize> = Vec::new();
            let mut link: Option<(String, bool, bool)> = None;
            let mut rest = line;
            loop {
                let mut group = Vec::new();
                loop {
                    let i = upto(rest);
                    let mut part = rest[..i].trim();
                    rest = &rest[i..];
                    // What follows the last box after a colon is on the arrow into it.
                    if rest.is_empty() && let Some((_, _, _)) = &link && let Some(k) = words_after(part) {
                        if let Some(l) = &mut link { l.0 = part[k + 1..].trim().to_owned(); }
                        part = part[..k].trim();
                    }
                    let Some(node) = node(part) else { return Err(format!("Line {}: there's an arrow with nothing on one side of it: {line}", n + 1)) };
                    group.push(match at.get(&node.key) {
                        Some(&i) => {
                            if part.contains(['[', '(', '{']) { (f.nodes[i].label, f.nodes[i].geo) = (node.label, node.geo); }
                            if node.ink.is_some() { f.nodes[i].ink = node.ink; }
                            i
                        }
                        None => { at.insert(node.key.clone(), f.nodes.len()); f.nodes.push(node); f.nodes.len() - 1 }
                    });
                    match rest.strip_prefix('&') { Some(r) => rest = r, None => break }
                }
                if let Some((label, arrow, dashed)) = link.take() {
                    for &a in &before { for &b in &group {
                        if a == b { return Err(format!("Line {}: an arrow can't go from “{}” to itself", n + 1, f.nodes[a].label)); }
                        f.links.push(Link { from: a, to: b, label: label.clone(), arrow, dashed });
                    } }
                }
                let Some((n, label, arrow, dashed)) = arrow_at(rest) else { break };
                link = Some((label, arrow, dashed));
                before = group;
                rest = &rest[n..];
            }
        }
        if f.nodes.is_empty() { return Err("There's no flow in that. Write one like: Start -> Read -> Recall".into()); }
        Ok(f)
    }

    /// The flow as shapes with its corner at `at`: every box, then every arrow.
    pub fn shapes(&self, at: P) -> Vec<Shape> {
        let sizes: Vec<P> = self.nodes.iter().map(|n| box_size(&n.label, n.geo)).collect();
        let links: Vec<(usize, usize)> = self.links.iter().map(|l| (l.from, l.to)).collect();
        let (places, ways) = layout(&sizes, &links, self.across, room(self.across, self.links.iter().map(|l| l.label.as_str())));
        let mut out: Vec<Shape> = self.nodes.iter().zip(&sizes).zip(&places).map(|((n, z), p)| {
            let ink = n.ink.unwrap_or(Ink::Ink);
            Shape::new(Kind::Geo { geo: n.geo, label: n.label.clone() }, at[0] + p[0], at[1] + p[1], z[0], z[1], Style { ink, fill: Fill::Tint, dashed: false, size: Size::S })
        }).collect();
        for (l, (route, bend)) in self.links.iter().zip(ways) {
            let kind = Kind::Line { arrow: l.arrow, from: Some(out[l.from].id), to: Some(out[l.to].id), bend, route, label: l.label.clone() };
            out.push(Shape::new(kind, at[0], at[1], 0.0, 0.0, Style { ink: Ink::Grey, dashed: l.dashed, size: Size::S, ..Style::default() }));
        }
        out
    }
}

/// Where the colon before an arrow's words is: outside brackets, with a space after it.
fn words_after(s: &str) -> Option<usize> {
    let from = s.rfind([']', ')', '}']).unwrap_or(0);
    s[from..].match_indices(": ").map(|(i, _)| i + from).find(|&i| i > 0 && !s[..i].ends_with(':'))
}

/// A box big enough for its words.
pub fn box_size(label: &str, geo: Geo) -> P {
    let (mut wide, mut rows) = (0usize, 0usize);
    for line in label.lines() {
        let n = line.chars().count();
        wide = wide.max(n.min(26));
        rows += n.div_ceil(26).max(1);
    }
    let (w, h) = ((wide as f32 * 7.6 + 36.0).max(96.0).round(), rows.max(1) as f32 * 19.0 + 23.0);
    // Even, so that boxes one under another have the same middle to the pixel.
    let even = |[w, h]: P| [(w / 2.0).round() * 2.0, (h / 2.0).round() * 2.0];
    even(match geo {
        Geo::Rect | Geo::Pill => [w, h],
        Geo::Hexagon => [w + 20.0, h],
        Geo::Cylinder => [w, h + 20.0],
        Geo::Ellipse => [(w * 1.12).round(), h + 6.0],
        Geo::Diamond | Geo::Triangle => [(w * 1.35).round(), (h * 1.8).round()],
    })
}

// Laying out.

/// Where each box goes, and how far each arrow bows to keep clear of what's between its ends.
/// Steps run down the page, or across it.
pub fn layout(sizes: &[P], links: &[(usize, usize)], across: bool, room: f32) -> (Vec<P>, Vec<(Route, f32)>) {
    let n = sizes.len();
    if n == 0 { return (Vec::new(), Vec::new()); }
    let turn = |p: P| if across { [p[1], p[0]] } else { p };
    let sizes: Vec<P> = sizes.iter().map(|s| turn(*s)).collect();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, &(a, b)) in links.iter().enumerate() { if a != b { out[a].push(i); } }

    // An arrow back to where a walk came from is part of a loop, and counts the other way round.
    let mut state = vec![0u8; n];
    let mut back: HashSet<usize> = HashSet::new();
    let mut into = vec![0usize; n];
    for &(a, b) in links { if a != b { into[b] += 1; } }
    let mut seen = Vec::with_capacity(n);
    // In the order they were written: in a loop, the first one named is where it starts.
    for s in 0..n {
        if state[s] != 0 { continue; }
        let mut stack = vec![(s, 0)];
        (state[s], _) = (1, seen.push(s));
        while let Some((v, k)) = stack.pop() {
            let Some(&e) = out[v].get(k) else { state[v] = 2; continue };
            stack.push((v, k + 1));
            let to = links[e].1;
            match state[to] {
                0 => { state[to] = 1; seen.push(to); stack.push((to, 0)); }
                1 => { back.insert(e); }
                _ => {}
            }
        }
    }
    let ends = |e: usize| { let (a, b) = links[e]; if back.contains(&e) { (b, a) } else { (a, b) } };
    let real: Vec<usize> = (0..links.len()).filter(|&e| links[e].0 != links[e].1).collect();

    // Each box a step after the last of what leads to it.
    let mut need = vec![0usize; n];
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &e in &real { let (a, b) = ends(e); need[b] += 1; next[a].push(b); }
    let mut step = vec![0usize; n];
    let mut ready: VecDeque<usize> = seen.iter().copied().filter(|&i| need[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(v) = ready.pop_front() {
        order.push(v);
        for &t in &next[v] {
            step[t] = step[t].max(step[v] + 1);
            need[t] -= 1;
            if need[t] == 0 { ready.push_back(t); }
        }
    }
    // Something that starts late sits just before what it leads to.
    for &v in order.iter().rev() {
        if into[v] == 0 && let Some(first) = next[v].iter().map(|&t| step[t]).min() { step[v] = first.saturating_sub(1).max(step[v]); }
    }

    // An arrow over several steps holds a place in each, so nothing is put in its way.
    let deep = step.iter().max().map_or(0, |m| m + 1);
    let mut wide: Vec<f32> = sizes.iter().map(|s| s[0]).collect();
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); deep];
    for &v in &seen { rows[step[v]].push(v); }
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut via: HashMap<usize, Vec<usize>> = HashMap::new();
    for &e in &real {
        let (a, b) = ends(e);
        let mut last = a;
        for row in rows.iter_mut().take(step[b]).skip(step[a] + 1) {
            let d = wide.len();
            wide.push(18.0);
            up.push(Vec::new());
            down.push(Vec::new());
            row.push(d);
            via.entry(e).or_default().push(d);
            down[last].push(d);
            up[d].push(last);
            last = d;
        }
        down[last].push(b);
        up[b].push(last);
    }

    // Boxes go under the middle of what they follow, for as long as that uncrosses arrows.
    let place = |rows: &[Vec<usize>]| { let mut at = vec![0usize; wide.len()]; for r in rows { for (i, &v) in r.iter().enumerate() { at[v] = i; } } at };
    let crossings = |rows: &[Vec<usize>]| {
        let at = place(rows);
        let mut c = 0;
        for r in rows {
            let pairs: Vec<(usize, usize)> = r.iter().flat_map(|&v| down[v].iter().map(move |&t| (v, t))).map(|(v, t)| (at[v], at[t])).collect();
            for (i, a) in pairs.iter().enumerate() { for b in &pairs[i + 1..] { if (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1) { c += 1; } } }
        }
        c
    };
    let mut best = (crossings(&rows), rows.clone());
    for round in 0..10 {
        if best.0 == 0 { break; }
        let from_top = round % 2 == 0;
        for i in 0..deep {
            let i = if from_top { i } else { deep - 1 - i };
            let at = place(&rows);
            let by = if from_top { &up } else { &down };
            let mid = |v: usize| if by[v].is_empty() { at[v] as f32 } else { by[v].iter().map(|&t| at[t] as f32).sum::<f32>() / by[v].len() as f32 };
            rows[i].sort_by(|&a, &b| mid(a).total_cmp(&mid(b)));
        }
        let c = crossings(&rows);
        if c < best.0 { best = (c, rows.clone()); }
    }
    let rows = best.1;

    // Middles are pulled towards their neighbours' and pushed off each other.
    let mut mid = vec![0.0f32; wide.len()];
    for r in &rows {
        let all: f32 = r.iter().map(|&v| wide[v] + BESIDE).sum();
        let mut x = -all / 2.0;
        for &v in r { mid[v] = x + (wide[v] + BESIDE) / 2.0; x += wide[v] + BESIDE; }
    }
    for round in 0..24 {
        for i in 0..deep {
            let i = if round % 2 == 0 { i } else { deep - 1 - i };
            let r = &rows[i];
            let by = |v: usize| -> f32 {
                let (a, b) = if round >= 22 { (&up[v], &down[v]) } else if round % 2 == 0 { (&up[v], &up[v]) } else { (&down[v], &down[v]) };
                // A box lines up with boxes before it minds where a long arrow passes.
                let (sum, of) = a.iter().chain(b).fold((0.0, 0.0), |(s, n), &t| { let w = if t < sizes.len() || v >= sizes.len() { 1.0 } else { 0.02 }; (s + mid[t] * w, n + w) });
                if of == 0.0 { mid[v] } else { sum / of }
            };
            let want: Vec<f32> = r.iter().map(|&v| by(v)).collect();
            spread(r, want, &wide, &mut mid);
        }
    }
    // Then what follows from one box alone goes squarely under it, so a chain runs straight.
    let boxes = |all: &[usize]| all.iter().copied().filter(|&t| t < n).collect::<Vec<_>>();
    for r in &rows {
        let want = r.iter().map(|&v| match boxes(&up[v])[..] {
            [u] if v < n => {
                let kin: Vec<usize> = boxes(&down[u]).into_iter().filter(|&t| boxes(&up[t]).len() == 1).collect();
                mid[v] + mid[u] - kin.iter().map(|&t| mid[t]).sum::<f32>() / kin.len().max(1) as f32
            }
            _ => mid[v],
        }).collect();
        spread(r, want, &wide, &mut mid);
    }

    let mut y = 0.0;
    let mut row_mid = Vec::with_capacity(deep);
    for r in &rows {
        let h = r.iter().filter(|&&v| v < n).map(|&v| sizes[v][1]).fold(0.0, f32::max);
        row_mid.push(y + h / 2.0);
        y += h + BETWEEN + room;
    }
    let least = (0..n).map(|v| mid[v] - wide[v] / 2.0).fold(f32::INFINITY, f32::min);
    // Where everything is, with steps running down.
    let mut flat: Vec<Rect> = (0..n).map(|v| Rect::new((mid[v] - least - sizes[v][0] / 2.0).round(), (row_mid[step[v]] - sizes[v][1] / 2.0).round(), sizes[v][0], sizes[v][1])).collect();
    // A pixel out of line looks like a mistake.
    for &v in &order {
        let off = links.iter().filter(|l| l.1 == v && step[v] == step[l.0] + 1).map(|l| flat[l.0].center()[0] - flat[v].center()[0]).find(|d| d.abs() <= 2.0);
        if let Some(d) = off { flat[v].x += d; }
    }
    let floor: Vec<f32> = (0..deep).map(|i| (0..n).filter(|&v| step[v] == i).map(|v| flat[v].bottom()).fold(f32::NEG_INFINITY, f32::max)).collect();
    let mut ways = vec![(0.5f32, 0.0f32); links.len()];

    // From one step to the next, arrows turn in the gap. Those that share an end share the turn, and
    // others that would lie on it get one of their own.
    let near = |e: usize| { let (a, b) = links[e]; step[b] == step[a] + 1 };
    let center = |v: usize| flat[v].x + flat[v].w / 2.0;
    for (i, floor) in floor.iter().enumerate() {
        let mut turns: Vec<Vec<usize>> = Vec::new();
        for e in real.iter().copied().filter(|&e| near(e) && step[links[e].0] == i && (center(links[e].0) - center(links[e].1)).abs() >= 12.0) {
            let (a, b) = links[e];
            let span = |e: usize| { let (a, b) = links[e]; (center(a).min(center(b)), center(a).max(center(b))) };
            let fits = |o: &usize| { let (c, d) = links[*o]; let (s, t) = (span(e), span(*o)); a == c || b == d || s.1 + 8.0 < t.0 || t.1 + 8.0 < s.0 };
            match turns.iter_mut().find(|t| t.iter().all(fits)) { Some(t) => t.push(e), None => turns.push(vec![e]) }
        }
        for (k, t) in turns.iter().enumerate() {
            let y = floor + (BETWEEN + room) * (k + 1) as f32 / (turns.len() + 1) as f32;
            for &e in t { let (a, b) = links[e]; ways[e].0 = ((y - flat[a].bottom()) / (flat[b].y - flat[a].bottom()).max(1.0)).clamp(0.05, 0.95); }
        }
    }

    // The rest run beside the boxes, where they cross the fewest and keep off each other.
    let mut lanes: Vec<(f32, f32, f32)> = Vec::new();
    let mut leftmost = 0.0f32;
    let segments = |way: &[P]| way.windows(2).map(|w| Rect::between(w[0], w[1])).collect::<Vec<_>>();
    let mut drawn: Vec<(usize, Vec<Rect>)> = real.iter().copied().filter(|&e| near(e)).map(|e| { let (a, b) = links[e]; (e, segments(&steps(flat[a], flat[b], Route::Down(ways[e].0), 0.0))) }).collect();
    for &e in &real {
        let (a, b) = links[e];
        if near(e) { continue; }
        let (lo, hi) = (step[a].min(step[b]), step[a].max(step[b]));
        let by: Vec<Rect> = (0..n).filter(|&v| v != a && v != b && step[v] >= lo && step[v] <= hi).map(|v| flat[v]).collect();
        let from = (center(a) + center(b)) / 2.0;
        let all = by.iter().copied().fold(flat[a].union(flat[b]), Rect::union);
        let own = flat[a].union(flat[b]);
        let mut tries: Vec<f32> = via.get(&e).into_iter().flatten().map(|&k| mid[k] - least).collect();
        for k in 0..12 { let d = 28.0 + k as f32 * 14.0; tries.extend([own.right() + d, own.x - d, all.right() + d, all.x - d]); }
        if step[b] > step[a] { tries.push(from); }
        let cost = |x: f32| {
            let lane = if (x - from).abs() < 0.5 { 0.0 } else { x - from };
            let way = steps(flat[a], flat[b], Route::Down(0.5), lane);
            // Out of a side it needs room to turn.
            let tight = way.len() == 4 && dist(way[0], way[1]).min(dist(way[2], way[3])) < 18.0;
            let hit: usize = way.windows(2).map(|w| { let s = Rect::between(w[0], w[1]); by.iter().filter(|r| r.grow(10.0).meets(s)).count() }).sum();
            let s = Rect::of(&way);
            let mine = segments(&way);
            // Arrows with an end in common may run together there.
            let over: usize = drawn.iter().filter(|d| { let (c, t) = links[d.0]; a != c && b != t }).map(|d| d.1.iter().filter(|x| mine.iter().any(|y| x.meets(*y))).count()).sum();
            let shared = lanes.iter().filter(|l| (l.0 - x).abs() < 12.0 && l.1 < s.bottom() && s.y < l.2).count();
            (hit as f32 * 4000.0 + shared as f32 * 600.0 + if tight { 400.0 } else { 0.0 } + over as f32 * 150.0 + lane.abs() + if lane < 0.0 { 6.0 } else { 0.0 }, lane, s)
        };
        let Some((_, lane, s)) = tries.into_iter().map(cost).min_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
        ways[e].1 = lane;
        drawn.push((e, segments(&steps(flat[a], flat[b], Route::Down(0.5), lane))));
        lanes.push((from + lane, s.y, s.bottom()));
        leftmost = leftmost.min(s.x);
    }
    // What runs down the left counts as part of the flow.
    for r in &mut flat { r.x -= leftmost; }
    (flat.iter().map(|r| turn([r.x, r.y])).collect(), ways.into_iter().map(|(at, lane)| (if across { Route::Across(at) } else { Route::Down(at) }, lane)).collect())
}

/// How much further apart the steps go for words on arrows that run along the gap.
fn room<'a>(across: bool, labels: impl Iterator<Item = &'a str>) -> f32 {
    let long = labels.map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    if across && long > 0.0 { (long * 6.4 - 8.0).clamp(12.0, 120.0) } else { 0.0 }
}

/// Puts a row's middles as near to where they'd like to be as their widths allow.
fn spread(r: &[usize], want: Vec<f32>, wide: &[f32], mid: &mut [f32]) {
    let gap = |k: usize| (wide[r[k - 1]] + wide[r[k]]) / 2.0 + BESIDE;
    let (mut right, mut left) = (want.clone(), want);
    for k in 1..r.len() { right[k] = right[k].max(right[k - 1] + gap(k)); }
    for k in (1..r.len()).rev() { left[k - 1] = left[k - 1].min(left[k] - gap(k)); }
    for (k, &v) in r.iter().enumerate() { mid[v] = (right[k] + left[k]) / 2.0; }
}

/// Lays out shapes of a page that arrows join, around where they are now. Those given, or if
/// there are fewer than two, everything joined to anything. Returns how many moved.
pub fn tidy(page: &mut Page, ids: &[Id], size: impl Fn(&Shape) -> Rect) -> usize {
    let lines: Vec<(Id, Id, Id)> = page.shapes.iter().filter_map(|s| if let Kind::Line { from: Some(a), to: Some(b), .. } = s.kind { Some((s.id, a, b)) } else { None }).collect();
    let mut set: HashSet<Id> = ids.iter().copied().filter(|id| page.shapes.iter().any(|s| s.id == *id && !matches!(s.kind, Kind::Line { .. }))).collect();
    if set.len() < 2 {
        let mut grown = if set.is_empty() { lines.iter().flat_map(|l| [l.1, l.2]).collect() } else { set };
        loop {
            let was = grown.len();
            for l in &lines { if grown.contains(&l.1) || grown.contains(&l.2) { grown.extend([l.1, l.2]); } }
            if grown.len() == was { break; }
        }
        set = grown;
    }
    let pinned: HashSet<Id> = page.note.lines().filter_map(crate::write::embed).collect();
    let nodes: Vec<(Id, Rect)> = page.shapes.iter().filter(|s| set.contains(&s.id) && !pinned.contains(&s.id)).map(|s| (s.id, size(s))).collect();
    if nodes.len() < 2 { return 0; }
    let at: HashMap<Id, usize> = nodes.iter().enumerate().map(|(i, n)| (n.0, i)).collect();
    let joined: Vec<(Id, usize, usize)> = lines.iter().filter_map(|l| Some((l.0, *at.get(&l.1)?, *at.get(&l.2)?))).collect();
    if joined.is_empty() { return 0; }
    // Whichever way it mostly ran already.
    let run = joined.iter().fold([0.0, 0.0], |t: P, &(_, a, b)| {
        let (a, b) = (nodes[a].1.center(), nodes[b].1.center());
        [t[0] + (b[0] - a[0]).abs(), t[1] + (b[1] - a[1]).abs()]
    });
    let links: Vec<(usize, usize)> = joined.iter().map(|j| (j.1, j.2)).collect();
    let sizes: Vec<P> = nodes.iter().map(|n| [n.1.w, n.1.h]).collect();
    let across = run[0] > run[1];
    let (places, ways) = layout(&sizes, &links, across, room(across, page.shapes.iter().filter_map(|s| if let Kind::Line { label, .. } = &s.kind { Some(label.as_str()) } else { None })));
    let from = nodes.iter().map(|n| n.1).reduce(Rect::union).unwrap_or_default();
    let mut moved = 0;
    for s in &mut page.shapes {
        if let Some(&i) = at.get(&s.id) {
            // Ink is held by its points, so a shape moves by as much as its bounds do.
            let by = [from.x + places[i][0] - nodes[i].1.x, from.y + places[i][1] - nodes[i].1.y];
            if by[0].abs() + by[1].abs() < 0.5 { continue; }
            let s = Rc::make_mut(s);
            (s.x, s.y, s.rev) = (s.x + by[0], s.y + by[1], next_rev());
            moved += 1;
        } else if let Some(k) = joined.iter().position(|j| j.0 == s.id) {
            let s = Rc::make_mut(s);
            if let Kind::Line { bend, route, .. } = &mut s.kind { (*route, *bend) = ways[k]; }
            s.rev = next_rev();
        }
    }
    moved
}

// By hand.

/// A side of a box an arrow can be pulled from.
pub const SIDES: [P; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

/// How far from the box its dots are, in the window's points.
const OFF: f32 = 20.0;

fn joins(k: &Kind) -> bool { !matches!(k, Kind::Line { .. } | Kind::Draw { .. } | Kind::Cover { .. } | Kind::Pdf { .. } | Kind::Mark { .. } | Kind::Hide { .. }) }

impl App {
    /// The dots round the one box picked, by side.
    pub fn sprouts(&self) -> Option<(Id, [P; 4])> {
        if self.tool != Tool::Select || self.editing.is_some() || self.writing.is_some() || self.grid.is_some() { return None; }
        if !matches!(self.gesture, Gesture::Idle | Gesture::Sprout { .. }) { return None; }
        let [id] = self.sel[..] else { return None };
        let s = self.get(id).filter(|s| joins(&s.kind))?;
        // What's set in the text has words all round it.
        if self.embedded(id).is_some() { return None; }
        let (r, off) = (self.bounds(s), OFF / self.cam().z);
        let c = r.center();
        Some((id, SIDES.map(|d| [c[0] + d[0] * (r.w / 2.0 + off), c[1] + d[1] * (r.h / 2.0 + off)])))
    }

    pub fn sprout_at(&self, w: P) -> Option<usize> {
        let (_, dots) = self.sprouts()?;
        let tol = 9.0 / self.cam().z;
        dots.iter().position(|d| dist(*d, w) <= tol)
    }

    /// The pointer went down on a dot: an arrow comes out of it.
    pub fn down_sprout(&mut self, w: P) -> bool {
        let (Some(side), &[from]) = (self.sprout_at(w), self.sel.as_slice()) else { return false };
        self.gesture_before = Some(self.snapshot());
        let line = Shape::new(Kind::Line { arrow: true, from: Some(from), to: None, bend: 0.0, route: if side % 2 == 0 { Route::Across(0.5) } else { Route::Down(0.5) }, label: String::new() }, w[0], w[1], 0.0, 0.0, self.joint(from));
        self.gesture = Gesture::Sprout { from, side, line: line.id, at: w };
        self.page_mut().shapes.push(Rc::new(line));
        true
    }

    /// An arrow beside others from the same place looks like them.
    fn joint(&self, from: Id) -> Style {
        let like = self.page().shapes.iter().rev().find(|s| matches!(s.kind, Kind::Line { from: Some(a), to: Some(b), .. } if a == from || b == from)).map(|s| s.style);
        let size = self.get(from).map_or(Size::M, |s| s.style.size.min(Size::M));
        like.unwrap_or(Style { ink: Ink::Grey, size, ..Style::default() })
    }

    /// Let go: on a shape it joins them, over nothing it makes the next box there. A click makes one
    /// a step away.
    pub fn up_sprout(&mut self, from: Id, side: usize, line: Id, at: P) {
        let Some(s) = self.get(line).cloned() else { return };
        if matches!(s.kind, Kind::Line { to: Some(_), .. }) { self.sel = vec![line]; return; }
        let Some(like) = self.get(from).cloned() else { return };
        let r = self.bounds(&like);
        let (end, d) = ([s.x + s.w, s.y + s.h], SIDES[side]);
        let kind = if let Kind::Geo { geo, .. } = like.kind { Kind::Geo { geo: if geo == Geo::Rect { geo } else { Geo::Rect }, label: String::new() } } else { Kind::Geo { geo: Geo::Rect, label: String::new() } };
        let style = if matches!(like.kind, Kind::Geo { .. }) { like.style } else { Style { ink: Ink::Ink, fill: Fill::Tint, size: Size::S, dashed: false } };
        let [w, h] = if matches!(like.kind, Kind::Geo { geo: Geo::Rect, .. }) { [r.w, r.h] } else { box_size("", Geo::Rect) };
        let mut to = if dist(at, end) * self.cam().z < 5.0 {
            let c = r.center();
            Rect::new(c[0] + d[0] * (r.w / 2.0 + BETWEEN + w / 2.0) - w / 2.0, c[1] + d[1] * (r.h / 2.0 + BETWEEN + h / 2.0) - h / 2.0, w, h)
        } else {
            Rect::new(end[0] - w / 2.0 + d[0] * w / 2.0, end[1] - h / 2.0 + d[1] * h / 2.0, w, h)
        };
        // Beside what's there already rather than on it.
        let others: Vec<Rect> = self.page().shapes.iter().filter(|s| joins(&s.kind)).map(|s| self.bounds(s)).collect();
        for _ in 0..40 {
            let Some(o) = others.iter().find(|o| o.grow(8.0).meets(to)) else { break };
            if d[0] != 0.0 { to.y = o.bottom() + BESIDE / 2.0; } else { to.x = o.right() + BESIDE / 2.0; }
        }
        let new = Shape::new(kind, to.x, to.y, to.w, to.h, style);
        let id = new.id;
        self.page_mut().shapes.push(Rc::new(new));
        self.modify(line, |s| if let Kind::Line { to, .. } = &mut s.kind { *to = Some(id) });
        self.sel = vec![id];
    }

    /// Lays out what's picked, or the whole workflow it's part of.
    pub fn tidy(&mut self) {
        self.finish_edit();
        let (ids, boxes) = (self.sel.clone(), self.page().shapes.iter().map(|s| (s.id, self.bounds(s))).collect::<HashMap<_, _>>());
        let mut n = 0;
        self.change(|a| { n = tidy(a.page_mut(), &ids, |s| boxes.get(&s.id).copied().unwrap_or_default()); a.touch(); });
        if n == 0 { self.tell_me("Nothing to tidy: join some boxes with arrows first"); } else { self.settling.set(3); }
    }

    /// Turns picked text like `A -> B` into boxes and arrows, or starts a workflow in view.
    pub fn grow_flow(&mut self) {
        self.finish_edit();
        let from = self.picked().into_iter().find(|s| matches!(s.kind, Kind::Text { .. } | Kind::Note { .. }));
        let src = from.as_ref().map_or_else(|| "Start([Start]) -> First step -> Good?{Good?}\ngood? -> Done([Done]): yes\ngood? -> first step: no".to_owned(), |s| s.text());
        let flow = match Flow::read(&src) { Ok(f) if from.is_none() || !f.links.is_empty() => f, Ok(_) => { self.tell_me("Write it with arrows, like: Start -> Read -> Recall"); return; } Err(e) => { self.tell_me(e); return; } };
        let at = from.as_ref().map(|s| [s.x, s.y]).unwrap_or_else(|| {
            let mut free = free_spot(self.page(), |s| self.bounds(s));
            let seen = self.visible();
            if !self.sheet_rect().contains(seen.center()) { free = seen.center(); }
            free
        });
        let new: Vec<Rc<Shape>> = flow.shapes(at).into_iter().map(Rc::new).collect();
        let r = self.bounds_of(&new);
        self.change(|a| { if let Some(s) = &from { a.remove(&HashSet::from([s.id])); } a.add(new); });
        if let Some(r) = r && !self.visible().contains(r.center()) { self.zoom_to(r.grow(40.0), 1.0); }
    }
}

/// Beside the page and below whatever is there already.
pub fn free_spot(page: &Page, size: impl Fn(&Shape) -> Rect) -> P {
    let c = page.column();
    let x = c.x + c.w + 64.0;
    let pinned: HashSet<Id> = page.note.lines().filter_map(crate::write::embed).collect();
    let low = page.shapes.iter().filter(|s| !pinned.contains(&s.id) && !matches!(s.kind, Kind::Line { from: Some(_), to: Some(_), .. })).map(|s| size(s))
        .filter(|r| r.right() > x - 40.0).map(Rect::bottom).fold(f32::NEG_INFINITY, f32::max);
    [x, if low.is_finite() { low + 56.0 } else { c.y + 40.0 }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meet(sizes: &[P], at: &[P]) -> bool {
        let r: Vec<Rect> = sizes.iter().zip(at).map(|(s, p)| Rect::new(p[0], p[1], s[0], s[1])).collect();
        r.iter().enumerate().any(|(i, a)| r[i + 1..].iter().any(|b| a.meets(*b)))
    }

    #[test]
    fn a_flow_reads_from_words_and_from_mermaid() {
        let f = Flow::read("Read the book -> Recall -> Good?{Good enough?}\ngood? -> Done: yes\ngood? -> read the book: not yet").unwrap();
        assert_eq!(f.nodes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(), ["Read the book", "Recall", "Good enough?", "Done"]);
        assert_eq!((f.nodes[2].geo, f.links.len(), f.links[2].label.as_str(), f.links[3].to), (Geo::Diamond, 4, "yes", 0));

        let f = Flow::read("flowchart LR\n  A[Well-known: one] -->|go| B((Two)):::red\n  B -- back --> C & D\n  C -.-> A").unwrap();
        assert!(f.across && f.links[3].dashed);
        assert_eq!((f.nodes[0].label.as_str(), f.nodes[1].geo, f.nodes[1].ink), ("Well-known: one", Geo::Ellipse, Some(Ink::Red)));
        assert_eq!(f.links.iter().map(|l| (l.from, l.to, l.label.as_str())).collect::<Vec<_>>(), [(0, 1, "go"), (1, 2, "back"), (1, 3, "back"), (2, 0, "")]);

        assert!(Flow::read("A -> ").unwrap_err().starts_with("Line 1"));
        assert!(Flow::read("A -> A").is_err() && Flow::read(" \n").is_err());
    }

    /// Whether an arrow runs over a box that isn't at either end of it.
    fn crossed(sizes: &[P], at: &[P], links: &[(usize, usize)], ways: &[(Route, f32)]) -> Vec<(usize, usize)> {
        let r: Vec<Rect> = sizes.iter().zip(at).map(|(s, p)| Rect::new(p[0], p[1], s[0], s[1])).collect();
        links.iter().zip(ways).filter(|&(&(a, b), &(route, lane))| a != b && steps(r[a], r[b], route, lane).windows(2)
            .any(|w| r.iter().enumerate().any(|(i, r)| i != a && i != b && r.meets(Rect::between(w[0], w[1]))))).map(|(l, _)| *l).collect()
    }

    #[test]
    fn boxes_never_overlap_and_arrows_go_round_them() {
        let sizes = vec![[140.0, 48.0]; 9];
        let links = [(0, 1), (0, 2), (0, 3), (1, 4), (2, 4), (3, 5), (4, 6), (5, 6), (6, 0), (0, 6), (7, 6), (1, 2)];
        for across in [false, true] {
            let (at, ways) = layout(&sizes, &links, across, 0.0);
            assert!(!meet(&sizes, &at), "{at:?}");
            assert_eq!(crossed(&sizes, &at, &links, &ways), [], "{at:?} {ways:?}");
        }
        // Loops, pairs and an arrow to itself.
        let (at, ways) = layout(&sizes[..4], &[(0, 1), (1, 0), (2, 2)], false, 0.0);
        assert!(!meet(&sizes[..4], &at) && ways[0].1 == 0.0 && ways[1].1 != 0.0);
        // The way back from 6 to 0 goes round 1, 2 and 3.
        let links = [(0, 1), (0, 2), (0, 3), (1, 4), (2, 4), (3, 4), (4, 5), (4, 6), (5, 7), (6, 0)];
        for across in [false, true] {
            let (at, ways) = layout(&sizes[..8], &links, across, 0.0);
            assert_eq!(crossed(&sizes[..8], &at, &links, &ways), [], "{ways:?}");
        }
        let sizes = vec![[140.0, 48.0]; 400];
        let links: Vec<(usize, usize)> = (1..400).map(|i| (i / 3, i)).collect();
        let t = std::time::Instant::now();
        let (at, _) = layout(&sizes, &links, false, 0.0);
        assert!(!meet(&sizes, &at));
        assert!(t.elapsed().as_secs_f32() < 5.0, "{:?}", t.elapsed());
        // One after another runs straight.
        let chain: Vec<(usize, usize)> = (1..8).map(|i| (i - 1, i)).collect();
        assert!(layout(&sizes[..8], &chain, false, 0.0).0.iter().all(|p| p[0] == 0.0));
    }
}
