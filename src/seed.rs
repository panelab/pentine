//! The pages a first run opens with, and the templates a new page can start from.

use std::rc::Rc;

use jiff::ToSpan;

use crate::geom::Rect;
use crate::{grid, kanban};
use crate::model::*;

pub fn pages() -> Vec<Page> {
    let (mut a, mut b) = (derivatives(), start());
    (a.created, b.created) = (1, 0);
    a.edited = b.edited - 1000;
    a.folder = "Calculus".into();
    vec![b, a]
}

/// A page being put together: text, with shapes set in it or laid beside it.
struct Draft { page: Page }

impl Draft {
    fn new(title: &str) -> Draft { Draft { page: Page::new(title) } }
    fn text(&mut self, t: &str) -> &mut Self {
        let n = &mut self.page.note;
        if !n.is_empty() { n.push_str("\n\n"); }
        n.push_str(t.trim());
        self
    }
    fn put(&mut self, kind: Kind, r: Rect, style: Style) -> Id {
        let s = Shape::new(kind, r.x, r.y, r.w, r.h, style);
        let id = s.id;
        self.page.shapes.push(Rc::new(s));
        id
    }
    /// Sets a shape in the text here.
    fn set(&mut self, kind: Kind, h: f32) -> Id {
        let c = self.page.column();
        let [w, h] = match &kind { Kind::Sheet { cols, cells, .. } => grid::size(cols, cells), _ => [c.text_w(), h] };
        let id = self.put(kind, Rect::new(c.text_x(), c.y, w, h), Style::default());
        self.text(&format!("[[{id}]]"));
        id
    }
    fn arrow(&mut self, from: Id, to: Id, bend: f32) {
        let r = |id| self.page.shapes.iter().find(|s| s.id == id).map_or_else(Rect::default, |s| Rect::new(s.x, s.y, s.w, s.h));
        let route = if bend == 0.0 { crate::geom::lean(r(from), r(to)) } else { Route::Curve };
        self.put(Kind::Line { arrow: true, from: Some(from), to: Some(to), bend, route, label: String::new() }, Rect::default(), ink(Ink::Grey, Size::M));
    }
    fn geo(&mut self, geo: Geo, label: &str, r: Rect, i: Ink) -> Id {
        self.put(Kind::Geo { geo, label: label.into() }, r, Style { ink: i, fill: Fill::Tint, ..Style::default() })
    }
    fn say(&mut self, t: &str, x: f32, y: f32, style: Style) -> Id { self.put(Kind::Text { src: t.into() }, at(x, y), style) }
}

fn ink(ink: Ink, size: Size) -> Style { Style { ink, size, ..Style::default() } }
fn at(x: f32, y: f32) -> Rect { Rect::new(x, y, 0.0, 0.0) }
fn plot(src: &str) -> Kind { Kind::Plot { src: src.into(), view: None } }
fn sheet(name: &str, cols: &[f32], rows: &[&[&str]]) -> Kind {
    Kind::Sheet { name: name.into(), cols: cols.to_vec(), cells: rows.iter().map(|r| (0..cols.len()).map(|i| r.get(i).copied().unwrap_or("").to_owned()).collect()).collect() }
}

/// A hand-drawn line under words.
fn underline(w: f32) -> Kind {
    Kind::Draw { pts: (0..40).map(|i| { let t = i as f32 / 39.0; [t * w, 2.5 * (t * 9.0).sin() - t * 3.0] }).collect(), marker: false }
}

fn start() -> Page {
    let mut d = Draft::new("Start here");
    d.text("Text, ink, graphs, tables and flashcards share this page. Click any words to change them, or press **/** on an empty line to add something.")
        .text("## A graph to play with")
        .text("Drag the point along the curve. Press play on a slider. Hover to read the value and the slope, and drag the background to look around.");
    d.set(plot("f(x) = a sin(b x)\ny = d(f(x))\n(c, f(c))\na = 2\nb = 1\nc = 1"), 360.0);
    d.text("## A table that works things out")
        .text("Type a number and the totals and the chart follow. Formulas start with `=`, and the corner of a cell drags to fill.");
    d.set(sheet("Study hours", &[96.0, 96.0, 96.0, 110.0], &[
        &["Day", "Maths", "Physics", "Total"], &["Mon", "2", "1.5", "=B2+C2"], &["Tue", "1", "2", "=B3+C3"], &["Wed", "3", "0.5", "=B4+C4"],
        &["Thu", "1.5", "2.5", "=B5+C5"], &["Fri", "2", "1", "=B6+C6"], &["Week", "=SUM(B2:B6)", "=SUM(C2:C6)", "=SUM(D2:D6)"],
    ]), 0.0);
    let scores = d.set(sheet("Scores", &[110.0, 96.0, 96.0], &[&["Quiz", "Me", "Class"], &["Limits", "72", "68"], &["Slopes", "81", "70"], &["Integrals", "64", "66"], &["Series", "90", "71"]]), 0.0);
    d.set(Kind::Chart { sheet: scores, look: Bars::Bar }, 280.0);
    d.text("## Math and diagrams")
        .text(r"Inline math sits in a sentence, like $e^{i\pi} + 1 = 0$. On its own line it gets room:")
        .text("$$\n\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}\n$$")
        .text("```mermaid\nflowchart LR\n  Read --> Write --> Recall --> Read\n```")
        .text("## Remember it")
        .text("Put ` :: ` between a question and its answer and the line is a flashcard. **Review** brings each one back just before I'd forget it.")
        .text("What does $\\sum_{k=1}^{n} k$ add up to? :: $\\frac{n(n+1)}{2}$")
        .text("What is the derivative of $\\sin x$? :: $\\cos x$")
        .text("- [ ] Draw on the words with **D**, then type above: the ink follows\n- [ ] Drag a guide out of a ruler\n- [ ] Cover an answer with **C**");
    d.put(underline(172.0), at(64.0, 98.0), ink(Ink::Blue, Size::L));
    d.say("The space round the page\nis for working things out.", 810.0, 64.0, ink(Ink::Ink, Size::M));
    let a = d.geo(Geo::Ellipse, "slope = 0", Rect::new(820.0, 160.0, 130.0, 70.0), Ink::Ink);
    let b = d.geo(Geo::Rect, "a peak or\na dip", Rect::new(1010.0, 155.0, 130.0, 80.0), Ink::Green);
    d.arrow(a, b, 0.0);
    d.put(Kind::Note { src: "Set **a** to 0. Where does the slope go?".into() }, Rect::new(820.0, 290.0, 240.0, 90.0), ink(Ink::Yellow, Size::M));
    d.put(Kind::Math { src: r"\frac{d}{dx}\, a \sin bx = ab \cos bx".into() }, at(820.0, 420.0), ink(Ink::Ink, Size::M));
    d.put(Kind::Cover { open: false }, Rect::new(976.0, 412.0, 150.0, 58.0), ink(Ink::Blue, Size::M));
    d.page
}

/// A page with alerts, code and lists on it.
pub fn kinds() -> Page {
    let mut d = Draft::new("Kinds of block");
    for (k, t) in [("NOTE", "The limit has to be the **same** from both sides."), ("TIP", "Draw the curve first."), ("IMPORTANT", "Units go on every line."), ("WARNING", "Dividing by $x$ loses the root at zero.\n> Check it on its own."), ("CAUTION", "Never cancel a sum.")] { d.text(&format!("> [!{k}]\n> {t}")); }
    d.text("> A plain quote sits a step back.").text("```rust\nfn slope(f: impl Fn(f64) -> f64, x: f64) -> f64 {\n    let h = 1e-6;\n    (f(x + h) - f(x - h)) / (2.0 * h)\n}\n```").text("- one\n- two\n  - inside two");
    d.page
}

fn derivatives() -> Page {
    let mut d = Draft::new("Derivatives");
    d.text("The derivative is the slope of the tangent: what the slope between two points settles on as they close up.")
        .text("$$\nf'(x) = \\lim_{h \\to 0} \\frac{f(x+h) - f(x)}{h}\n$$")
        .text("Drag the point. The red line stays tangent, and its slope is always $a$.");
    d.set(plot("f(x) = x^2 / 2\ny = f(a) + a(x - a)\n(a, f(a))\na = 1\nx = -4..4\ny = -2..5"), 340.0);
    d.text("For $f(x) = x^2$ the algebra is short:")
        .text("$$\n\\frac{(x+h)^2 - x^2}{h} = \\frac{2xh + h^2}{h} = 2x + h \\to 2x\n$$")
        .text("## Rules")
        .text("| Rule | Derivative |\n|---|---|\n| Power | $\\frac{d}{dx} x^n = n x^{n-1}$ |\n| Product | $(fg)' = f'g + fg'$ |\n| Quotient | $\\left(\\frac{f}{g}\\right)' = \\frac{f'g - fg'}{g^2}$ |\n| Chain | $(f \\circ g)' = (f' \\circ g)\\, g'$ |")
        .text("## To remember")
        .text("$\\frac{d}{dx} e^x$ :: $e^x$")
        .text("$\\frac{d}{dx} \\ln x$ :: $\\frac{1}{x}$, for $x > 0$")
        .text("$\\frac{d}{dx} \\tan x$ :: $\\sec^2 x$")
        .text("State the product rule :: $(fg)' = f'g + fg'$");
    let idea = d.geo(Geo::Rect, "Slope between\ntwo points", Rect::new(830.0, 90.0, 180.0, 80.0), Ink::Ink);
    let lim = d.geo(Geo::Diamond, "Let $h \\to 0$", Rect::new(830.0, 230.0, 180.0, 110.0), Ink::Ink);
    let slope = d.geo(Geo::Rect, "Slope at\none point", Rect::new(830.0, 400.0, 180.0, 80.0), Ink::Green);
    d.arrow(idea, lim, 0.0);
    d.arrow(lim, slope, 0.0);
    d.page
}

/// A template's name, what it's for, and how it starts.
pub type Template = (&'static str, &'static str, fn() -> Page);

pub const TEMPLATES: [Template; 9] = [
    ("Blank page", "Nothing on it yet", || Page::new("")),
    ("Lecture notes", "Ideas, questions and a summary", lecture),
    ("Cornell notes", "Ruled, with a wide margin for cues", cornell),
    ("Problem set", "Grid paper: given, find, work, answer", problems),
    ("Data and chart", "A table with totals, and its chart", data),
    ("Study plan", "A kanban board, and a flow to follow", plan),
    ("Vocabulary", "Lines that become flashcards", vocabulary),
    ("Presentation", "Slides, with a graph to drag on one", talk),
    ("Tour", "Everything the app does, on one page", start),
];

fn talk() -> Page {
    let mut d = Draft::new("How a wave adds up");
    d.text("# How a wave adds up").text("Any repeating signal is a sum of sines")
        .text("<!-- Press F5 to present. These notes show in my own window: press P. Then L for the laser. -->")
        .text("---").text("## Three things to see")
        .text("* A sine has a height, a speed and a start\n* Added together, sines make other shapes\n* Enough of them make *any* repeating shape")
        .text("<!-- One at a time: a list with stars comes in a click for each. -->")
        .text("---").text("## Add one more sine").text("Drag $n$ and $m$ to change how strong each one is.");
    d.set(plot("f(x) = sin(x)\ny = f(x) + n sin(3x) / 3 + m sin(5x) / 5\nn = 1\nm = 0.6\nx = -7..7\ny = -1.6..1.6"), 340.0);
    d.text("<!-- Let them guess the shape before I drag anything. -->")
        .text("---\nlayout: two-cols\n---").text("## The same in code").text("Each odd number adds a smaller, faster sine.").text("$$\nf(x) = \\sum_{k \\text{ odd}} \\frac{\\sin kx}{k}\n$$")
        .text("::right::").text("```python {1|3|4-5|all}\nfrom math import sin\n\ndef square(x, terms):\n    odd = range(1, 2 * terms, 2)\n    return sum(sin(k * x) / k for k in odd)\n```")
        .text("---").text("## From sound to numbers").text("```mermaid\nflowchart LR\n  A[Air moves] --> B[Microphone]\n  B --> C[Samples]\n  C --> D{Fourier}\n  D --> E[Notes]\n```")
        .text("---\nlayout: fact\n---").text("# 44,100").text("samples a second on a CD, enough for every sine a person can hear")
        .text("---").text("> Mathematics compares the most diverse phenomena and discovers the secret analogies that unite them.").text("Joseph Fourier")
        .text("---").text("# Questions?");
    d.page
}

fn lecture() -> Page {
    let mut d = Draft::new("Lecture notes");
    d.text("## Main ideas").text("- First idea").text("## In detail").text("What was shown, and why it holds.").text("## Questions").text("- [ ] What didn't I follow?")
        .text("## To remember").text("The one thing to keep :: write it here");
    d.page
}

fn cornell() -> Page {
    let mut d = Draft::new("Cornell notes");
    d.page.paper = Paper::Ruled;
    d.page.column = Some(Column { w: 860.0, left: 260.0, right: 48.0, ..Column::default() });
    d.text("## Notes").text("Write here while listening.").text("## Summary").text("Two sentences, after class, from memory.");
    d.say("Cues", 32.0, 112.0, ink(Ink::Blue, Size::M));
    d.put(Kind::Text { src: "Questions and key words, one beside each idea.".into() }, Rect::new(32.0, 146.0, 190.0, 0.0), ink(Ink::Grey, Size::S));
    d.page
}

fn problems() -> Page {
    let mut d = Draft::new("Problem set");
    d.page.paper = Paper::Grid;
    d.text("## Problem 1").text("**Given:** ").text("**Find:** ").text("**Work**").text("$$\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$");
    d.set(plot("y = a x^2 + b x + c\na = 1\nb = -1\nc = -2\nx = -5..5\ny = -4..5"), 360.0);
    d.text("**Answer:** ");
    d.page
}

fn data() -> Page {
    let mut d = Draft::new("Data and chart");
    d.text("Change a number and everything under it follows.");
    let t = d.set(sheet("Measurements", &[110.0, 100.0, 100.0, 110.0], &[
        &["Trial", "Before", "After", "Change"], &["1", "12", "15", "=C2-B2"], &["2", "14", "15.5", "=C3-B3"], &["3", "11", "16", "=C4-B4"], &["4", "13", "17", "=C5-B5"],
    ]), 0.0);
    d.set(Kind::Chart { sheet: t, look: Bars::Bar }, 280.0);
    d.text("## What it shows").text("Write what changed, and by how much.");
    d.page
}

fn plan() -> Page {
    let mut d = Draft::new("Study plan");
    let now = kanban::today();
    let task = |t: &str, days: Option<i64>, ink: Ink| Task { due: days.map(|n| now.saturating_add(n.days())), ink, ..Task::new(t) };
    let lane = |name: &str, ink, done, tasks| Lane { name: name.into(), ink, done, tasks };
    let mut read = task("Read chapter 4: series", Some(0), Ink::Violet);
    read.note = "Skip the proofs on the first pass.".into();
    let lanes = vec![
        lane("To do", Ink::Grey, false, vec![read, task("Problem set 3", Some(2), Ink::Orange), task("Ask about the ratio test", None, Ink::Ink)]),
        lane("Doing", Ink::Blue, false, vec![task(r"Integrals of $\sin^n x$", Some(1), Ink::Ink)]),
        lane("Done", Ink::Green, true, vec![task("Review limits", Some(-1), Ink::Ink)]),
    ];
    let [w, h] = kanban::size(&lanes);
    d.page.column = Some(Column { w: w + 128.0, ..Column::default() });
    d.text("Drag tasks between lanes. Click one for its date and notes. **Tasks** in the sidebar shows every board's at once.");
    d.set(Kind::Kanban { name: "This week".into(), lanes }, h);
    d.text("## How I study a chapter").text("Read it once without stopping, close the book and write down what I remember, then do the problems. The boxes beside this page are the same thing drawn.");
    let x = w + 200.0;
    let boxes: Vec<Id> = [("Read", Ink::Blue), ("Recall", Ink::Violet), ("Practise", Ink::Orange)].into_iter().enumerate()
        .map(|(i, (t, k))| d.geo(Geo::Rect, t, Rect::new(x, 60.0 + i as f32 * 130.0, 160.0, 70.0), k)).collect();
    d.arrow(boxes[0], boxes[1], 0.0);
    d.arrow(boxes[1], boxes[2], 0.0);
    d.page
}

fn vocabulary() -> Page {
    let mut d = Draft::new("Vocabulary");
    d.text("One a line, a word and what it means. Each becomes a flashcard.").text("la maison :: the house").text("le livre :: the book").text("apprendre :: to learn");
    d.page
}
