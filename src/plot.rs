//! The plot card's little language. One statement a line:
//!
//! ```text
//! y = a sin(b x)      a curve (the `y =` is optional)
//! f(x) = x^2          a named curve, usable in later lines
//! y = d(f(x))         the derivative of anything
//! a = 1.5             a parameter, which gets a slider
//! (1, 2)              a point; (a, f(a)) can be dragged, and moves a
//! area(f(x), 0, a)    the area under a curve, shaded and measured
//! x = -5..5           the window; the same works for y
//! y = max(x, 0)       functions of more than one thing, and any a plugin adds
//! ```

use std::collections::BTreeMap;
use std::f64::consts;

#[derive(Clone, Debug)]
enum Ex {
    Num(f64),
    X,
    Var(String),
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
    Fun(Fun, Box<Ex>),
    Two(fn(f64, f64) -> f64, Box<Ex>, Box<Ex>),
    /// One a plugin added.
    Added(String, Vec<Ex>),
    Call(String, Box<Ex>),
    Diff(Box<Ex>),
}

type Fun = fn(f64) -> f64;

fn builtin(name: &str) -> Option<Fun> {
    Some(match name {
        "sin" => f64::sin, "cos" => f64::cos, "tan" => f64::tan,
        "asin" | "arcsin" => f64::asin, "acos" | "arccos" => f64::acos, "atan" | "arctan" => f64::atan,
        "sec" => |v| 1.0 / v.cos(), "csc" | "cosec" => |v| 1.0 / v.sin(), "cot" => |v| 1.0 / v.tan(),
        "asinh" => f64::asinh, "acosh" => f64::acosh, "atanh" => f64::atanh, "cbrt" => f64::cbrt,
        "sinh" => f64::sinh, "cosh" => f64::cosh, "tanh" => f64::tanh,
        "exp" => f64::exp, "ln" => f64::ln, "log" => f64::log10,
        "sqrt" => f64::sqrt, "abs" => f64::abs, "floor" => f64::floor, "ceil" => f64::ceil,
        "sign" => |v| if v == 0.0 { 0.0 } else { v.signum() },
        _ => return None,
    })
}

/// The factorial, and what runs between whole numbers.
pub fn fact(v: f64) -> f64 {
    if v < 0.0 || v > 170.0 { return f64::NAN; }
    if v.fract() == 0.0 { return (2..=v as u64).fold(1.0, |a, b| a * b as f64); }
    // Lanczos's approximation of the gamma function.
    const G: [f64; 8] = [676.520_368_121_885_1, -1_259.139_216_722_402_8, 771.323_428_777_653_1, -176.615_029_162_140_6, 12.507_343_278_686_905, -0.138_571_095_265_720_12, 9.984_369_578_019_572e-6, 1.505_632_735_149_311_6e-7];
    let t = v + 7.5;
    (consts::TAU).sqrt() * t.powf(v + 0.5) * (-t).exp() * G.iter().enumerate().fold(0.999_999_999_999_809_9, |a, (i, g)| a + g / (v + i as f64 + 1.0))
}
pub fn choose(n: f64, k: f64) -> f64 { if k < 0.0 || k.fract() != 0.0 || k > 1000.0 { f64::NAN } else { (1..=k as u32).fold(1.0, |a, i| a * (n - k + f64::from(i)) / f64::from(i)) } }

/// Ones that are only read as functions with a bracket after them, since they were words before.
fn worded(name: &str) -> Option<Fun> {
    Some(match name { "round" => f64::round, "deg" => f64::to_degrees, "rad" => f64::to_radians, "fact" => fact, _ => return None })
}
fn two(name: &str) -> Option<fn(f64, f64) -> f64> {
    Some(match name { "min" => f64::min, "max" => f64::max, "mod" => |a, b| a - b * (a / b).floor(), "atan2" => f64::atan2, "root" => |x, n| if x < 0.0 && n % 2.0 == 1.0 { -(-x).powf(1.0 / n) } else { x.powf(1.0 / n) }, "logb" => |x, b| x.ln() / b.ln(), "choose" => choose, _ => return None })
}
fn inverse(name: &str) -> Option<Fun> { builtin(&format!("a{name}")).filter(|_| matches!(name, "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh")) }

#[derive(Clone, Debug)]
pub struct Param { pub name: String, pub value: f64, pub line: usize }

#[derive(Clone, Debug)]
pub struct Curve { pub label: String, ex: Ex }

/// A point worth reading off a graph.
#[derive(Clone, Debug)]
pub struct Mark { pub what: &'static str, pub at: [f64; 2], pub curve: usize }

/// A point, and the parameters dragging it sideways or up and down would set.
#[derive(Clone, Debug)]
pub struct Point { pub at: [f64; 2], pub moves: [Option<Param>; 2] }

#[derive(Clone, Debug)]
pub struct Shade { pub curve: Curve, pub from: f64, pub to: f64 }

#[derive(Clone, Debug, Default)]
pub struct Plot {
    pub curves: Vec<Curve>,
    pub points: Vec<Point>,
    pub areas: Vec<Shade>,
    pub params: Vec<Param>,
    pub x: Option<[f64; 2]>,
    pub y: Option<[f64; 2]>,
    pub errors: Vec<String>,
    vars: BTreeMap<String, f64>,
    funs: BTreeMap<String, Ex>,
}
