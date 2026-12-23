//! LaTeX editing helpers: live syntax & brace highlighting, inline preview, `\command`
//! autocomplete, auto-pairing, Tab-slot jumping, and the searchable symbol palette.

use std::borrow::Cow;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Color, El, Key, KeyEvent, Span, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
use rune_kit::math;

use crate::app::App;
use crate::board::{focus_open, md, steady_md};
use crate::model::Ink;
use crate::theme::*;

/// What the button shows, what it types with `|` for the caret, and its name.
type Sign = (&'static str, &'static str, &'static str);

const ACROSS: usize = 9;
const CELL: [f32; 2] = [40.0, 36.0];
pub const WIDE: f32 = ACROSS as f32 * CELL[0];
/// Search bar, wrapped tab rows, divider, two rows of buttons, and the footer.
pub const TALL: f32 = 30.0 + 6.0 + 54.0 + 13.0 + CELL[1] * 2.0 + 6.0 + 18.0;

#[derive(Default)]
pub struct TexUi {
    pub tab: usize,
    pub lit: Option<usize>,
    pub filter: TextEdit,
    pub pick: usize,
    pub hush: Option<usize>,
}

const SETS: [(&str, [Sign; 18]); 6] = [
    ("Basic", [
        (r"\frac{a}{b}", r"\frac{|}{}", "Fraction"), (r"x^n", "^{|}", "Power"), (r"x_n", "_{|}", "Subscript"), (r"\sqrt{x}", r"\sqrt{|}", "Square root"), (r"\sqrt[n]{x}", r"\sqrt[|]{}", "Root"),
        (r"(x)", r"\left( | \right)", "Brackets that fit"), (r"|x|", r"\lvert | \rvert", "Size of"), (r"\times", r"\times ", "Times"), (r"\cdot", r"\cdot ", "Dot"),
        (r"\div", r"\div ", "Divide"), (r"\pm", r"\pm ", "Plus or minus"), (r"\ne", r"\ne ", "Not equal"), (r"\le", r"\le ", "At most"), (r"\ge", r"\ge ", "At least"),
        (r"\approx", r"\approx ", "About equal"), (r"\infty", r"\infty ", "Infinity"), (r"\pi", r"\pi ", "Pi"), (r"{}^\circ", r"^\circ ", "Degrees"),
    ]),
    ("Calculus", [
        (r"\frac{d}{dx}", r"\frac{d}{dx} ", "Derivative"), (r"\frac{\partial}{\partial x}", r"\frac{\partial |}{\partial x}", "Partial derivative"), (r"f'", "'", "Prime"), (r"\int", r"\int | \,dx", "Integral"), (r"\int_a^b", r"\int_{|}^{} \,dx", "Integral between"),
        (r"\iint", r"\iint | \,dA", "Double integral"), (r"\oint", r"\oint ", "Round a loop"), (r"\sum", r"\sum_{|}^{} ", "Sum"), (r"\prod", r"\prod_{|}^{} ", "Product"),
        (r"\lim", r"\lim_{| \to 0} ", "Limit"), (r"\to", r"\to ", "Goes to"), (r"\partial", r"\partial ", "Partial"), (r"\nabla", r"\nabla ", "Del"), (r"\Delta", r"\Delta ", "Change in"),
        (r"\dot{x}", r"\dot{|}", "Rate"), (r"\ln", r"\ln ", "Natural log"), (r"\sin", r"\sin ", "Sine"), (r"\cos", r"\cos ", "Cosine"),
    ]),
    ("Greek", [
        (r"\alpha", r"\alpha ", "Alpha"), (r"\beta", r"\beta ", "Beta"), (r"\gamma", r"\gamma ", "Gamma"), (r"\delta", r"\delta ", "Delta"), (r"\varepsilon", r"\varepsilon ", "Epsilon"),
        (r"\theta", r"\theta ", "Theta"), (r"\lambda", r"\lambda ", "Lambda"), (r"\mu", r"\mu ", "Mu"), (r"\pi", r"\pi ", "Pi"),
        (r"\rho", r"\rho ", "Rho"), (r"\sigma", r"\sigma ", "Sigma"), (r"\tau", r"\tau ", "Tau"), (r"\varphi", r"\varphi ", "Phi"), (r"\omega", r"\omega ", "Omega"),
        (r"\Gamma", r"\Gamma ", "Capital gamma"), (r"\Phi", r"\Phi ", "Capital phi"), (r"\Sigma", r"\Sigma ", "Capital sigma"), (r"\Omega", r"\Omega ", "Capital omega"),
    ]),
    ("Compare", [
        (r"=", "= ", "Equals"), (r"\ne", r"\ne ", "Not equal"), (r"<", "< ", "Less than"), (r">", "> ", "More than"), (r"\le", r"\le ", "At most"),
        (r"\ge", r"\ge ", "At least"), (r"\ll", r"\ll ", "Far less than"), (r"\gg", r"\gg ", "Far more than"), (r"\approx", r"\approx ", "About equal"),
        (r"\equiv", r"\equiv ", "Identical to"), (r"\sim", r"\sim ", "Similar to"), (r"\cong", r"\cong ", "Congruent to"), (r"\propto", r"\propto ", "In proportion to"), (r"\parallel", r"\parallel ", "Parallel to"),
        (r"\perp", r"\perp ", "At right angles to"), (r"\angle", r"\angle ", "Angle"), (r"\therefore", r"\therefore ", "Therefore"), (r"\because", r"\because ", "Because"),
    ]),
    ("Sets", [
        (r"\in", r"\in ", "In"), (r"\notin", r"\notin ", "Not in"), (r"\subset", r"\subset ", "Inside"), (r"\subseteq", r"\subseteq ", "Inside or equal"), (r"\cup", r"\cup ", "Union"),
        (r"\cap", r"\cap ", "Overlap"), (r"\emptyset", r"\emptyset ", "Empty set"), (r"\forall", r"\forall ", "For all"), (r"\exists", r"\exists ", "There is"),
        (r"\neg", r"\neg ", "Not"), (r"\land", r"\land ", "And"), (r"\lor", r"\lor ", "Or"), (r"\Rightarrow", r"\Rightarrow ", "Implies"), (r"\Leftrightarrow", r"\Leftrightarrow ", "If and only if"),
        (r"\mathbb{N}", r"\mathbb{N} ", "Counting numbers"), (r"\mathbb{Z}", r"\mathbb{Z} ", "Whole numbers"), (r"\mathbb{Q}", r"\mathbb{Q} ", "Fractions"), (r"\mathbb{R}", r"\mathbb{R} ", "Real numbers"),
    ]),
    ("Layout", [
        (r"[\,\vdots\,]", r"\begin{bmatrix} | & \\ & \end{bmatrix}", "Matrix"), (r"(\,\vdots\,)", r"\begin{pmatrix} | & \\ & \end{pmatrix}", "Matrix in round brackets"), (r"|\vdots|", r"\begin{vmatrix} | & \\ & \end{vmatrix}", "Determinant"), (r"\{\,\vdots", r"\begin{cases} | & \\ & \end{cases}", "Cases"), (r"\tbinom{n}{k}", r"\binom{|}{}", "Choose"),
        (r"\vec{v}", r"\vec{|}", "Vector"), (r"\hat{x}", r"\hat{|}", "Hat"), (r"\bar{x}", r"\bar{|}", "Bar"), (r"\overline{ab}", r"\overline{|}", "Line over"),
        (r"\langle x \rangle", r"\langle | \rangle", "Angle brackets"), (r"\lfloor x \rfloor", r"\lfloor | \rfloor", "Round down"), (r"\lceil x \rceil", r"\lceil | \rceil", "Round up"), (r"\leftarrow", r"\leftarrow ", "Left arrow"), (r"\leftrightarrow", r"\leftrightarrow ", "Both ways"),
        (r"\mapsto", r"\mapsto ", "Maps to"), (r"\ldots", r"\ldots ", "Dots"), (r"\text{ab}", r"\text{|}", "Plain words"), (r"\mathbf{b}", r"\mathbf{|}", "Bold"),
    ]),
];

/// Extra commands for `\command` autocomplete and symbol search.
const EXTRA: [Sign; 28] = [
    (r"\mathcal{L}", r"\mathcal{|}", "Calligraphic"),
    (r"\mathbb{E}", r"\mathbb{|}", "Blackboard bold"),
    (r"\mathrm{d}", r"\mathrm{|}", "Roman upright"),
    (r"\operatorname{arg}", r"\operatorname{|}", "Operator name"),
    (r"\begin{aligned} a &= b \end{aligned}", r"\begin{aligned} | &= \\ &= \end{aligned}", "Aligned equations"),
    (r"\tan", r"\tan ", "Tangent"),
    (r"\log", r"\log ", "Logarithm"),
    (r"\exp", r"\exp(|)", "Exponential"),
    (r"\max", r"\max ", "Maximum"),
    (r"\min", r"\min ", "Minimum"),
    (r"\arg\max", r"\arg\max_{|} ", "Argmax"),
    (r"\det", r"\det ", "Determinant"),
    (r"\mp", r"\mp ", "Minus or plus"),
    (r"\cdots", r"\cdots ", "Centered dots"),
    (r"\vdots", r"\vdots ", "Vertical dots"),
    (r"\ddots", r"\ddots ", "Diagonal dots"),
    (r"\underline{x}", r"\underline{|}", "Underline"),
    (r"\tilde{x}", r"\tilde{|}", "Tilde"),
    (r"\widehat{x}", r"\widehat{|}", "Wide hat"),
    (r"\ddot{x}", r"\ddot{|}", "Second derivative"),
    (r"\implies", r"\implies ", "Implies"),
    (r"\iff", r"\iff ", "If and only if"),
    (r"\setminus", r"\setminus ", "Set difference"),
    (r"\top", r"\top ", "Transpose / Top"),
    (r"\bot", r"\bot ", "Bottom / Orthogonal"),
    (r"\quad", r"\quad ", "Space"),
    (r"\qquad", r"\qquad ", "Wide space"),
    (r"\left[ x \right]", r"\left[ | \right]", "Square brackets that fit"),
];

/// A tab's name and its buttons. Those from plugins come after mine.
type Set = (Cow<'static, str>, Vec<[Cow<'static, str>; 3]>);
fn sets() -> Vec<Set> {
    let own = SETS.iter().map(|(n, s)| ((*n).into(), s.iter().map(|x| [x.0.into(), x.1.into(), x.2.into()]).collect()));
    own.chain(crate::plug::signs().into_iter().map(|s| (s.tab.into(), s.signs.into_iter().take(ACROSS * 2).map(|x| [x.0.into(), x.1.into(), x.2.into()]).collect()))).collect()
}

/// Counts unclosed `{` and extra `}` braces, ignoring `\{` and `\}`.
pub fn brace_balance(src: &str) -> (usize, usize) {
    let b = src.as_bytes();
    let (mut open, mut extra, mut i) = (0usize, 0usize, 0usize);
    while i < b.len() {
        if b[i] == b'\\' { i += 2; continue; }
        match b[i] {
            b'{' => open += 1,
            b'}' => if open > 0 { open -= 1; } else { extra += 1; },
            _ => {}
        }
        i += 1;
    }
    (open, extra)
}

/// Auto-closes temporarily unclosed `{` braces so formulas still preview while typing.
pub fn preview_tex(src: &str) -> String {
    let lines: Vec<&str> = src.lines().map(str::trim).filter(|t| !t.is_empty()).collect();
    let mut joined = lines.join(" ");
    let (open, _) = brace_balance(&joined);
    if open > 0 && open <= 8 {
        for _ in 0..open { joined.push('}'); }
    }
    joined
}

/// Live rendered preview card shown right above the LaTeX input.
pub fn preview(src: &str, key: &str, l: &Look) -> El {
    let trimmed = src.trim();
    let body = if trimmed.is_empty() {
        text("Live preview").font(SMALL).color(l.faint)
    } else {
        let tex = preview_tex(trimmed);
        let raw = format!("$$\n{tex}\n$$");
        let mut h = DefaultHasher::new();
        raw.hash(&mut h);
        let slot = format!("tex-prev-{key}");
        let k = slot.clone();
        memo(format!("mp-{key}"), (h.finish(), l.version, math::version(&slot)), move || {
            math::collect(&k, || steady_md(l, &k, &raw, 17.0, l.text, false).w_fit())
        })
    };
    row().key(format!("preview-{key}")).w_full().min_h(52.0).max_h(136.0).px(12.0).py(8.0)
        .center().radius(l.r(8.0)).fill(l.board).border(1.0, l.edge).clip_rounded(l.r(8.0))
        .child(body)
}

/// Live syntax & matching/unclosed brace highlights for a LaTeX `text_input`.
pub fn highlight(src: &str, caret: usize, l: &Look) -> Vec<Span> {
    let b = src.as_bytes();
    let mut spans = Vec::new();

    // 1. Match braces/brackets/parens and collect unmatched indices.
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut bad: HashSet<usize> = HashSet::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' { i += 2; continue; }
        match b[i] {
            b'{' | b'(' | b'[' => stack.push((b[i], i)),
            b'}' | b')' | b']' => {
                let want = match b[i] { b'}' => b'{', b')' => b'(', _ => b'[' };
                if let Some(pos) = stack.iter().rposition(|(c, _)| *c == want) {
                    let (_, open) = stack.remove(pos);
                    pairs.push((open, i));
                } else {
                    bad.insert(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    for (_, open) in stack { bad.insert(open); }

    // Highlight the pair adjacent to the caret, else the innermost enclosing pair.
    let active = pairs.iter().copied()
        .find(|&(o, c)| caret == o || caret == o + 1 || caret == c || caret == c + 1)
        .or_else(|| pairs.iter().copied().filter(|&(o, c)| o < caret && caret <= c).min_by_key(|&(o, c)| c - o));

    // 2. Tokenize commands, environments, numbers, operators, and delimiters.
    let cmd_c = l.ink(Ink::Blue);
    let env_c = l.ink(Ink::Violet);
    let num_c = l.ink(Ink::Green);
    let op_c = l.ink(Ink::Orange);
    let bad_c = l.ink(Ink::Red);
    let bad_bg = bad_c.alpha(0.22);
    let active_bg = l.accent.alpha(0.24);

    let mut i = 0;
    let mut expect_env = false;
    while i < b.len() {
        if b[i] == b'\\' {
            let start = i;
            i += 1;
            if i < b.len() && b[i].is_ascii_alphabetic() {
                while i < b.len() && b[i].is_ascii_alphabetic() { i += 1; }
                let word = &src[start..i];
                let is_env = word == r"\begin" || word == r"\end";
                expect_env = is_env;
                spans.push(Span::new(start, i).color(if is_env { env_c } else { cmd_c }));
            } else if i < b.len() {
                // Single-char escaped symbol (`\\`, `\,`, `\{`, etc.)
                let ch_len = src[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
                spans.push(Span::new(start, i).color(op_c));
            }
            continue;
        }
        if expect_env && b[i] == b'{' {
            expect_env = false;
            if let Some(&(_, close)) = pairs.iter().find(|&&(o, _)| o == i) {
                spans.push(Span::new(i, i + 1).color(l.muted));
                if close > i + 1 { spans.push(Span::new(i + 1, close).color(env_c)); }
                spans.push(Span::new(close, close + 1).color(l.muted));
                i = close + 1;
                continue;
            }
        }
        match b[i] {
            b'{' | b'}' | b'(' | b')' | b'[' | b']' => {
                if bad.contains(&i) {
                    spans.push(Span::new(i, i + 1).color(bad_c).bg(bad_bg, 1.5));
                } else if active.is_some_and(|(o, c)| i == o || i == c) {
                    spans.push(Span::new(i, i + 1).color(l.text).bg(active_bg, 1.5));
                } else {
                    spans.push(Span::new(i, i + 1).color(l.muted));
                }
                i += 1;
            }
            b'^' | b'_' | b'&' | b'=' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' => {
                spans.push(Span::new(i, i + 1).color(op_c));
                i += 1;
            }
            c if c.is_ascii_digit() => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit())) { i += 1; }
                spans.push(Span::new(start, i).color(num_c));
            }
            _ => {
                i += src[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    spans
}

#[derive(Clone, Debug)]
pub struct Completion {
    pub show: String,
    pub cmd: String,
    pub tex: String,
    pub name: String,
}

fn lead_cmd(tex: &str) -> String {
    let t = tex.trim();
    if let Some(rest) = t.strip_prefix('\\') {
        let len = rest.bytes().take_while(|c| c.is_ascii_alphabetic()).count();
        if len > 0 {
            let cmd = &t[..len + 1];
            if cmd == r"\begin" && let Some(end) = t.find('}') { return t[..=end].to_owned(); }
            return cmd.to_owned();
        }
    }
    t.replace('|', "").trim().to_owned()
}

fn all_signs() -> Vec<[String; 3]> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |show: &str, tex: &str, name: &str| {
        if seen.insert(tex.to_owned()) {
            out.push([show.to_owned(), tex.to_owned(), name.to_owned()]);
        }
    };
    for (_, signs) in SETS {
        for (show, tex, name) in signs { push(show, tex, name); }
    }
    for (show, tex, name) in EXTRA { push(show, tex, name); }
    for g in crate::plug::signs() {
        for (show, tex, name) in g.signs { push(&show, &tex, &name); }
    }
    out
}

/// Finds `\prefix` completions at `caret` (e.g. `\fr` -> `\frac`).
pub fn completions(src: &str, caret: usize, hush: Option<usize>) -> Option<(usize, usize, Vec<Completion>)> {
    let caret = caret.min(src.len());
    if !src.is_char_boundary(caret) { return None; }
    let before = &src[..caret];
    let letters = before.bytes().rev().take_while(|c| c.is_ascii_alphabetic()).count();
    if letters == 0 { return None; }
    let slash = caret - letters;
    if slash == 0 || before.as_bytes()[slash - 1] != b'\\' { return None; }
    let start = slash - 1;
    // Ignore `\\foo` (a line break followed by letters).
    if start > 0 && before.as_bytes()[start - 1] == b'\\' { return None; }
    if hush == Some(start) { return None; }
    let q = before[slash..caret].to_ascii_lowercase();

    let mut ranked: Vec<(u8, usize, Completion)> = Vec::new();
    for [show, tex, name] in all_signs() {
        let cmd = lead_cmd(&tex);
        let cl = cmd.trim_start_matches('\\').to_ascii_lowercase();
        let nl = name.to_ascii_lowercase();
        let score = if cl == q { 0 }
            else if cl.starts_with(&q) { 1 }
            else if cl.contains(&q) { 2 }
            else if nl.starts_with(&q) { 3 }
            else if nl.contains(&q) { 4 }
            else { continue };
        ranked.push((score, cl.len(), Completion { show, cmd, tex, name }));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmd.cmp(&b.2.cmd)));
    ranked.truncate(6);
    if ranked.is_empty() { return None; }
    Some((start, caret, ranked.into_iter().map(|x| x.2).collect()))
}

pub fn apply_completion(edit: &mut TextEdit, start: usize, end: usize, tex: &str) {
    let caret_off = tex.find('|').unwrap_or(tex.len());
    let clean = tex.replacen('|', "", 1);
    edit.set_selection(start, end);
    edit.insert(&clean);
    edit.set_caret(start + caret_off);
}

/// Inline `\command` autocomplete list rendered right under the LaTeX field.
pub fn completions_view(s: &App, src: &str, caret: usize, is_shape: bool, l: &Look) -> Option<El> {
    let (start, end, items) = completions(src, caret, s.tex.hush)?;
    let pick = s.tex.pick.min(items.len() - 1);
    let mut box_ = col().key("tex-ac").role("listbox").label("LaTeX commands").w_full().padding(4.0).gap(1.0)
        .radius(l.r(8.0)).fill(l.board).border(1.0, l.edge);
    for (i, c) in items.into_iter().enumerate() {
        let on = i == pick;
        let tex = c.tex.clone();
        let key = format!("ac-{}-{}", i, c.cmd);
        let glyph_el = memo(format!("acg-{}", c.show), (l.version, math::version(&key)), || {
            math::collect(&key, || md(&l.plain(), &format!("${}$", c.show), 13.5, l.text, 1.0).build(&l.k).w_fit())
        });
        box_ = box_.child(row().key(format!("tex-ac-{i}")).role("option").label(c.cmd.clone()).w_full().h(28.0).px(8.0).gap(8.0).items_center().radius(l.r(6.0))
            .fill(if on { l.accent.alpha(0.16) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.07)).preserve_focus_on_press(true)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(edit) = active_tex_edit(s, is_shape) {
                    apply_completion(edit, start, end, &tex);
                }
                s.tex.pick = 0;
                s.tex.hush = None;
                if is_shape { s.edited(); } else { s.wrote(); }
                focus_open(s, tx);
            })
            .child(el().w(34.0).h_full().center().clip_soft(0.0).child(glyph_el.inert()))
            .child(text(c.cmd).font(TextStyle::new(12.0, 560.0).lh(16.0).mono()).color(if on { l.text } else { l.ink(Ink::Blue) }))
            .child(text(c.name).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
            .child(text(if on { "Tab" } else { "" }).font(SMALL).color(l.faint)));
    }
    Some(box_)
}

fn active_tex_edit(s: &mut App, is_shape: bool) -> Option<&mut TextEdit> {
    if is_shape {
        s.editing.as_mut().map(|e| &mut e.main)
    } else {
        s.writing.as_mut().map(|w| &mut w.edit)
    }
}

/// Finds the next (or previous) LaTeX argument slot for `Tab` / `Shift+Tab`.
pub fn next_slot(src: &str, caret: usize, back: bool) -> Option<usize> {
    let b = src.as_bytes();
    let caret = caret.min(b.len());
    if !back {
        // 1. Empty `{}` or `[]` after caret -> jump inside it.
        let mut i = caret;
        while i + 1 < b.len() {
            if b[i] == b'\\' { i += 2; continue; }
            if (b[i] == b'{' && b[i + 1] == b'}') || (b[i] == b'[' && b[i + 1] == b']') {
                return Some(i + 1);
            }
            if b[i] == b'}' || b[i] == b']' || b[i] == b')' {
                // If `}{` immediately follows (like `\frac{a}{b}`), jump into the next `{`!
                if b[i] == b'}' && i + 1 < b.len() && b[i + 1] == b'{' { return Some(i + 2); }
                return Some(i + 1);
            }
            if b[i] == b'&' {
                let mut j = i + 1;
                while j < b.len() && b[j] == b' ' { j += 1; }
                return Some(j);
            }
            i += 1;
        }
        // Step past `\right)` or trailing `}` / `]` / `)` at the end.
        if caret < b.len() { return Some(b.len()); }
        None
    } else {
        // Backward: jump into previous `{` or before previous closing delimiter.
        let mut i = caret;
        while i > 0 {
            i -= 1;
            if i > 0 && b[i - 1] == b'\\' { continue; }
            if b[i] == b'{' && i + 1 < caret { return Some(i + 1); }
            if b[i] == b'[' && i + 1 < caret { return Some(i + 1); }
            if b[i] == b'&' && i > 0 { return Some(i); }
        }
        (caret > 0).then_some(0)
    }
}

/// Handles smart LaTeX keys: `\cmd` autocomplete, `Tab` slot jumping, auto-pairing, and `/` fraction wrap.
pub fn tex_key(s: &mut App, e: &KeyEvent, is_shape: bool) -> bool {
    let (src, caret, sel) = {
        let Some(edit) = active_tex_edit(s, is_shape) else { return false };
        let (a, b) = edit.range();
        (edit.text.clone(), a.min(edit.text.len()), (a, b))
    };

    // 1. Autocomplete navigation when active.
    if sel.0 == sel.1 && let Some((start, end, items)) = completions(&src, caret, s.tex.hush) {
        let n = items.len();
        let pick = s.tex.pick.min(n - 1);
        match e.key {
            Key::Down => { s.tex.pick = (pick + 1) % n; return true; }
            Key::Up => { s.tex.pick = (pick + n - 1) % n; return true; }
            Key::Escape => { s.tex.hush = Some(start); return true; }
            Key::Tab | Key::Enter if !e.mods.shift && !e.mods.ctrl && !e.mods.cmd => {
                let tex = items[pick].tex.clone();
                if let Some(edit) = active_tex_edit(s, is_shape) { apply_completion(edit, start, end, &tex); }
                s.tex.pick = 0;
                s.tex.hush = None;
                if is_shape { s.edited(); } else { s.wrote(); }
                return true;
            }
            _ => {}
        }
    }

    if e.mods.ctrl || e.mods.cmd || e.mods.alt { return false; }

    // 2. Tab / Shift+Tab argument-slot navigation.
    if e.key == Key::Tab {
        if let Some(to) = next_slot(&src, caret, e.mods.shift) {
            if let Some(edit) = active_tex_edit(s, is_shape) { edit.set_caret(to); }
            return true;
        }
        return false;
    }

    // 3. Pair-deleting Backspace on `{|}`, `(|)`, `[|]`.
    if e.key == Key::Backspace && sel.0 == sel.1 && caret > 0 && caret < src.len() {
        let b = src.as_bytes();
        let paired = matches!((b[caret - 1], b[caret]), (b'{', b'}') | (b'(', b')') | (b'[', b']'));
        if paired && (caret < 2 || b[caret - 2] != b'\\') {
            if let Some(edit) = active_tex_edit(s, is_shape) {
                edit.set_selection(caret - 1, caret + 1);
                edit.insert("");
            }
            if is_shape { s.edited(); } else { s.wrote(); }
            return true;
        }
    }

    // 4. Auto-pairing delimiters, step-over closers, and selection `/` -> `\frac{sel}{|}`.
    if let Key::Text(t) = &e.key {
        let s_str = t.as_str();
        // Reset autocomplete hush on typing a new backslash.
        if s_str == "\\" { s.tex.hush = None; s.tex.pick = 0; return false; }
        if matches!(s_str, "{" | "(" | "[") {
            let close = match s_str { "{" => "}", "(" => ")", _ => "]" };
            let escaped = sel.0 == sel.1 && caret > 0 && src.as_bytes()[caret - 1] == b'\\';
            if !escaped {
                if let Some(edit) = active_tex_edit(s, is_shape) {
                    if sel.0 < sel.1 {
                        let picked = edit.text[sel.0..sel.1].to_owned();
                        edit.insert(&format!("{s_str}{picked}{close}"));
                        edit.set_selection(sel.0 + 1, sel.0 + 1 + picked.len());
                    } else {
                        edit.insert(&format!("{s_str}{close}"));
                        edit.set_caret(caret + 1);
                    }
                }
                if is_shape { s.edited(); } else { s.wrote(); }
                return true;
            }
        }
        if matches!(s_str, "}" | ")" | "]") && sel.0 == sel.1 && caret < src.len() && &src[caret..caret + 1] == s_str {
            if let Some(edit) = active_tex_edit(s, is_shape) { edit.set_caret(caret + 1); }
            return true;
        }
        if s_str == "/" && sel.0 < sel.1 {
            if let Some(edit) = active_tex_edit(s, is_shape) {
                let picked = edit.text[sel.0..sel.1].to_owned();
                let inserted = format!(r"\frac{{{picked}}}{{}}");
                let den_caret = sel.0 + inserted.len() - 1;
                edit.insert(&inserted);
                edit.set_caret(den_caret);
            }
            if is_shape { s.edited(); } else { s.wrote(); }
            return true;
        }
    }

    false
}

pub fn palette(s: &App, l: &Look) -> El {
    let query = s.tex.filter.text.trim().to_ascii_lowercase();
    let filtering = !query.is_empty();

    let mut search = row().w(WIDE).h(28.0).px(8.0).gap(6.0).items_center().radius(l.r(7.0))
        .fill(l.text.alpha(0.05)).border(1.0, l.edge)
        .child(glyph(&SEARCH, 13.0, l.faint))
        .child(text_input(&s.tex.filter, SMALL).key("signs-filter").label("Search symbols").single_line().grow(1.0).min_w(0.0)
            .color(l.text).caret(l.accent, l.accent.alpha(0.28)).placeholder("Search symbols or type \\cmd…", l.faint).no_focus_ring()
            .on_edit(|s: &mut App| &mut s.tex.filter)
            .on_input_change(|s: &mut App, _| s.tex.lit = None));
    if filtering {
        search = search.child(el().key("signs-clear").role("button").label("Clear filter").size(18.0, 18.0).center().radius(l.r(4.0))
            .hover(l.text.alpha(0.10)).preserve_focus_on_press(true)
            .on_press(|s: &mut App| { s.tex.filter.replace_text(String::new()); s.tex.lit = None; })
            .child(glyph(&CLOSE, 11.0, l.muted)));
    }

    let sets = sets();
    let tab = s.tex.tab.min(sets.len() - 1);
    let active_list: Vec<[Cow<'static, str>; 3]> = if filtering {
        all_signs().into_iter().filter(|[_, tex, name]| {
            tex.to_ascii_lowercase().contains(&query) || name.to_ascii_lowercase().contains(&query)
        }).take(ACROSS * 2).map(|[a, b, c]| [a.into(), b.into(), c.into()]).collect()
    } else {
        sets[tab].1.clone()
    };

    let mut out = col().key("symbols").w(WIDE).gap(6.0).child(search);
    if !filtering {
        let mut tabs = row().w(WIDE).flex_wrap().gap(4.0);
        for (i, (name, _)) in sets.iter().enumerate() {
            let on = i == tab;
            tabs = tabs.child(el().key(format!("signs-{name}")).role("tab").label(name.to_string()).checked(on).h(25.0).px(9.0).center().radius(l.r(6.0)).preserve_focus_on_press(true)
                .fill(if on { l.text.alpha(0.11) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06)).on_press(move |s: &mut App| { s.tex.tab = i; s.tex.lit = None; })
                .child(text(name.to_string()).font(SMALL).color(if on { l.text } else { l.muted })));
        }
        out = out.child(tabs).child(el().w_full().h(1.0).fill(l.edge));
    }

    // Two rows of room whatever's in it, so nothing under it moves.
    let mut grid = col().w(WIDE).h(CELL[1] * 2.0);
    if active_list.is_empty() {
        grid = grid.center().child(text("No matching symbols").font(SMALL).color(l.faint));
    } else {
        for (r, signs) in active_list.chunks(ACROSS).enumerate() {
            let mut line = row().w_full();
            for (c, [show, tex, name]) in signs.iter().enumerate() {
                let n = r * ACROSS + c;
                let key = format!("sign{}-{n}-{}", if filtering { 999 } else { tab }, show);
                let face = memo(format!("f{key}"), (l.version, crate::plug::version(), math::version(&key)), || math::collect(&key, || md(&l.plain(), &format!("${show}$"), 15.0, l.text, 1.0).build(&l.k).w_fit()));
                let tex = tex.to_string();
                line = line.child(el().key(format!("tex-{n}-{name}")).role("button").label(name.to_string()).size(CELL[0], CELL[1]).center().clip_soft(0.0).radius(l.r(6.0)).hover(l.text.alpha(0.09)).preserve_focus_on_press(true)
                    .on_hover_change(move |s: &mut App, over, _| if over { s.tex.lit = Some(n); } else if s.tex.lit == Some(n) { s.tex.lit = None; })
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.insert_tex(&tex);
                        if s.editing.as_ref().is_none_or(|e| !e.back.focused) { focus_open(s, tx); }
                    })
                    .child(face.inert()));
            }
            grid = grid.child(line);
        }
    }

    let said = s.tex.lit.and_then(|n| active_list.get(n));
    let foot = row().w(WIDE).h(18.0).px(6.0).gap(12.0).items_center()
        .child(text(said.map_or("\\cmd autocomplete · Tab next slot".to_owned(), |s| s[2].to_string())).font(SMALL).color(if said.is_some() { l.text } else { l.faint }).grow(1.0).truncate())
        .child(text(said.map_or(String::new(), |s| s[1].replace('|', "").trim().to_owned())).font(TextStyle::new(11.5, 420.0).lh(16.0).mono()).color(l.muted).truncate());
    out.child(grid).child(foot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_types_something_whole() {
        for (set, signs) in sets() { for [show, tex, name] in signs {
            assert!(crate::part::closed(&tex.replacen('|', "", 1)) && crate::part::closed(&show), "{set} {name}");
        } }
    }

    #[test]
    fn completions_and_slots_work() {
        let (start, end, items) = completions(r"x + \fr", 7, None).expect("completions for \\fr");
        assert_eq!((start, end), (4, 7));
        assert_eq!(items[0].cmd, r"\frac");
        assert_eq!(brace_balance(r"\frac{a+b"), (1, 0));
        assert_eq!(preview_tex(r"\frac{a+b"), r"\frac{a+b}");
        // Tab from numerator into denominator of `\frac{a}{b}`.
        assert_eq!(next_slot(r"\frac{a}{b}", 7, false), Some(9));
        assert_eq!(next_slot(r"\frac{a}{b}", 10, false), Some(11));
    }
}
