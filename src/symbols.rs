//! Buttons that type LaTeX, each drawn as what it makes. The grid never changes size, and what a
//! button is called is said under it, so nothing covers its neighbours.

use std::borrow::Cow;

use rune::{Color, El, TextStyle, Tx, col, el, memo, row, text};
use rune_kit::math;

use crate::app::App;
use crate::board::{focus_open, md};
use crate::theme::*;

/// What the button shows, what it types with `|` for the caret, and its name.
type Sign = (&'static str, &'static str, &'static str);

const ACROSS: usize = 9;
const CELL: [f32; 2] = [38.0, 36.0];
pub const WIDE: f32 = ACROSS as f32 * CELL[0];
/// The tabs, two rows of buttons, and the line under them.
pub const TALL: f32 = 28.0 + 6.0 + CELL[1] * 2.0 + 6.0 + 18.0;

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

/// A tab's name and its buttons. Those from plugins come after mine.
type Set = (Cow<'static, str>, Vec<[Cow<'static, str>; 3]>);
fn sets() -> Vec<Set> {
    let own = SETS.iter().map(|(n, s)| ((*n).into(), s.iter().map(|x| [x.0.into(), x.1.into(), x.2.into()]).collect()));
    own.chain(crate::plug::signs().into_iter().map(|s| (s.tab.into(), s.signs.into_iter().take(ACROSS * 2).map(|x| [x.0.into(), x.1.into(), x.2.into()]).collect()))).collect()
}

pub fn palette(s: &App, l: &Look) -> El {
    let (tab, lit) = s.signs;
    let sets = sets();
    let tab = tab.min(sets.len() - 1);
    let mut tabs = row().w(WIDE).h(28.0).gap(2.0).clip_soft(0.0);
    for (i, (name, _)) in sets.iter().enumerate() {
        let on = i == tab;
        tabs = tabs.child(el().key(format!("signs-{name}")).role("tab").label(name.to_string()).checked(on).grow(1.0).h_full().center().radius(l.r(6.0)).preserve_focus_on_press(true)
            .fill(if on { l.text.alpha(0.09) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.05)).on_press(move |s: &mut App| s.signs = (i, None))
            .child(text(name.to_string()).font(SMALL).color(if on { l.text } else { l.muted })));
    }
    // Two rows of room whatever's in it, so nothing under it moves.
    let mut grid = col().w(WIDE).h(CELL[1] * 2.0);
    for (r, signs) in sets[tab].1.chunks(ACROSS).enumerate() {
        let mut line = row().w_full();
        for (c, [show, tex, name]) in signs.iter().enumerate() {
            let n = r * ACROSS + c;
            let key = format!("sign{tab}-{n}");
            let face = memo(format!("f{key}"), (l.version, crate::plug::version(), math::version(&key)), || math::collect(&key, || md(&l.plain(), &format!("${show}$"), 15.0, l.text, 1.0).build(&l.k).w_fit()));
            let tex = tex.to_string();
            line = line.child(el().key(format!("tex-{name}")).role("button").label(name.to_string()).size(CELL[0], CELL[1]).center().clip_soft(0.0).radius(l.r(6.0)).hover(l.text.alpha(0.09)).preserve_focus_on_press(true)
                .on_hover_change(move |s: &mut App, over, _| if over { s.signs.1 = Some(n); } else if s.signs.1 == Some(n) { s.signs.1 = None; })
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.insert_tex(&tex);
                    if s.editing.as_ref().is_none_or(|e| !e.back.focused) { focus_open(s, tx); }
                })
                .child(face.inert()));
        }
        grid = grid.child(line);
    }
    let said = lit.and_then(|n| sets[tab].1.get(n));
    let foot = row().w(WIDE).h(18.0).px(6.0).gap(12.0).items_center()
        .child(text(said.map_or("Point at one to see its LaTeX".to_owned(), |s| s[2].to_string())).font(SMALL).color(if said.is_some() { l.text } else { l.faint }).grow(1.0))
        .child(text(said.map_or(String::new(), |s| s[1].replace('|', "").trim().to_owned())).font(TextStyle::new(11.5, 420.0).lh(16.0).mono()).color(l.muted).truncate());
    col().key("symbols").w(WIDE).gap(6.0).child(tabs).child(grid).child(foot)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_button_types_something_whole() {
        for (set, signs) in super::sets() { for [show, tex, name] in signs {
            assert!(crate::part::closed(&tex.replacen('|', "", 1)) && crate::part::closed(&show), "{set} {name}");
        } }
    }
}
