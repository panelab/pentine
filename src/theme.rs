//! Themes. Two colours, the board's and the accent, are enough for one: the rest is worked out from
//! them in OKLab and held to a contrast that reads. Any of it can be set by hand instead.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;

use rune::color::hex;
use rune::{Color, El, Family, Icon, TextStyle, icon};
use rune_kit::{Kit, PaletteSeed, legible, legible_on_all};
use serde::{Deserialize, Serialize};

use crate::model::{Fill, Ink};

/// A theme as it's kept on disk. The names are the ones T3 Code uses, so its themes open here.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Its file's name. Built-in ones start with a dot, which no file of mine does.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// Written for T3 Code to read. Here the board's own lightness says which it is.
    pub appearance: String,
    pub canvas: String,
    pub accent: String,
    /// How far text and lines stand out, from 0 to 1.
    pub contrast: f32,
    /// How strong the inks are: 0 is grey, 1 is usual.
    pub vivid: f32,
    pub colors: BTreeMap<String, String>,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme { id: String::new(), name: "Untitled".into(), appearance: "dark".into(), canvas: "#050505".into(), accent: "#5b8dff".into(), contrast: 0.5, vivid: 1.0, colors: BTreeMap::new() }
    }
}

/// What can be set by hand: the name in the file, and what it's called on screen.
pub const ROLES: [(&str, &str); 15] = [
    ("canvas", "Board"), ("accent", "Accent"), ("surface", "Page"), ("sidebar", "Sidebar"), ("surfaceRaised", "Panels"),
    ("text", "Text"), ("textMuted", "Quiet text"), ("border", "Lines"),
    ("blue", "Blue"), ("green", "Green"), ("red", "Red"), ("orange", "Orange"), ("violet", "Violet"), ("yellow", "Yellow"), ("grey", "Grey"),
];

/// A built-in theme: its id, name, board, accent, and what isn't left to be worked out.
type Built = (&'static str, &'static str, &'static str, &'static str, &'static [(&'static str, &'static str)]);

const BUILT: [Built; 18] = [
    (".canvas-dark", "Pentine", "#050505", "#5b8dff", &[("surface", "#0d0d0d"), ("sidebar", "#090909"), ("surfaceRaised", "#161616"), ("text", "#f5f5f5"), ("textMuted", "#9a9a9a")]),
    (".midnight", "Midnight", "#0a0f1c", "#7cacff", &[]),
    (".grove", "Grove", "#0a120d", "#6fd39a", &[]),
    (".ember", "Ember", "#130d09", "#ff9a5c", &[]),
    (".plum", "Plum", "#120c18", "#cf9bff", &[]),
    (".tide", "Tide", "#071315", "#4fd3d9", &[]),
    (".catppuccin", "Catppuccin", "#161622", "#89b4fa", &[("surface", "#1e1e2e"), ("surfaceRaised", "#313244"), ("text", "#cdd6f4"), ("red", "#f38ba8"), ("yellow", "#f9e2af"), ("green", "#a6e3a1"), ("blue", "#89b4fa"), ("violet", "#cba6f7"), ("orange", "#f6b6ab")]),
    (".gruvbox", "Gruvbox", "#1e1e1e", "#7daea3", &[("surface", "#282828"), ("surfaceRaised", "#3c3836"), ("text", "#d4be98"), ("red", "#ea6962"), ("yellow", "#d8a657"), ("green", "#a9b665"), ("blue", "#7daea3"), ("violet", "#d3869b"), ("orange", "#e1875c")]),
    (".nord", "Nord", "#222730", "#81a1c1", &[("surface", "#2e3440"), ("surfaceRaised", "#3b4252"), ("text", "#d8dee9"), ("red", "#bf616a"), ("yellow", "#ebcb8b"), ("green", "#a3be8c"), ("blue", "#81a1c1"), ("violet", "#b48ead"), ("orange", "#d5967a")]),
    (".tokyo-night", "Tokyo Night", "#13141c", "#7aa2f7", &[("surface", "#1a1b26"), ("surfaceRaised", "#24283b"), ("text", "#c0caf5"), ("red", "#f7768e"), ("yellow", "#e0af68"), ("green", "#9ece6a"), ("blue", "#7aa2f7"), ("violet", "#ad8ee6"), ("orange", "#ff9e64")]),
    (".canvas-light", "Pentine", "#f1f1f2", "#2b5fe3", &[("surface", "#ffffff"), ("sidebar", "#fafafa"), ("surfaceRaised", "#ffffff"), ("text", "#171717"), ("textMuted", "#666666")]),
    (".paper", "Paper", "#f3efe6", "#a8501f", &[]),
    (".sage", "Sage", "#eaf0ea", "#23714a", &[]),
    (".sky", "Sky", "#e9eff6", "#1f62b5", &[]),
    (".blush", "Blush", "#f7edf0", "#b02a63", &[]),
    (".latte", "Catppuccin Latte", "#e3e4e8", "#1e66f5", &[("surface", "#eff1f5"), ("text", "#4c4f69"), ("red", "#d20f39"), ("yellow", "#df8e1d"), ("green", "#40a02b"), ("blue", "#1e66f5"), ("violet", "#8839ef"), ("orange", "#d84e2b")]),
    (".flexoki", "Flexoki Light", "#f2efe4", "#205ea6", &[("surface", "#fffcf0"), ("text", "#100f0f"), ("red", "#d14d41"), ("yellow", "#d0a215"), ("green", "#879a39"), ("blue", "#205ea6"), ("violet", "#ce5d97"), ("orange", "#d0772b")]),
    (".rose-pine", "Rosé Pine Dawn", "#ede7e1", "#56949f", &[("surface", "#faf4ed"), ("text", "#575279"), ("red", "#b4637a"), ("yellow", "#ea9d34"), ("green", "#286983"), ("blue", "#56949f"), ("violet", "#907aa9"), ("orange", "#cf8057")]),
];

pub const DARK: &str = ".canvas-dark";
pub const LIGHT: &str = ".canvas-light";
/// The theme the rest of this desktop wears.
pub const DESKTOP: &str = ".desktop";

pub fn built() -> &'static [Theme] {
    static ALL: OnceLock<Vec<Theme>> = OnceLock::new();
    ALL.get_or_init(|| BUILT.iter().map(|(id, name, canvas, accent, set)| Theme {
        id: (*id).into(), name: (*name).into(), canvas: (*canvas).into(), accent: (*accent).into(),
        colors: set.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), ..Theme::default()
    }).collect())
}

/// Lightness, chroma and hue in degrees.
pub type Lch = [f32; 3];

pub fn lch(c: Color) -> Lch {
    let [l, a, b, _] = c.to_oklab();
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0)]
}
pub fn from_lch([l, c, h]: Lch) -> Color {
    let (s, k) = h.to_radians().sin_cos();
    Color::from_oklab_mapped([l, c * k, c * s, 1.0])
}
/// Part of the way from one colour to another, as the eye has it.
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab_mapped([0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t))
}
pub fn hex6(c: Color) -> String { c.hex()[..7].to_owned() }

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
    if a > b { a / b } else { b / a }
}

impl Theme {
    pub fn built_in(&self) -> bool { self.id.starts_with('.') }
    fn board(&self) -> Color { hex(&self.canvas).unwrap_or(Color::BLACK) }
    pub fn dark(&self) -> bool { lch(self.board())[0] < 0.6 }

    /// A colour set by hand.
    pub fn own(&self, role: &str) -> Option<Color> {
        match role {
            "canvas" => hex(&self.canvas),
            "accent" => hex(&self.accent),
            _ => self.colors.get(role).and_then(|v| hex(v)),
        }
    }

    pub fn put(&mut self, role: &str, c: Color) {
        let v = hex6(c);
        match role {
            "canvas" => self.canvas = v,
            "accent" => self.accent = v,
            _ => { self.colors.insert(role.to_owned(), v); }
        }
        self.appearance = if self.dark() { "dark" } else { "light" }.into();
    }

    pub fn json(&self) -> String { serde_json::to_string_pretty(self).unwrap_or_default() }

    /// Reads a theme from its JSON, mine or T3 Code's, or from an Omarchy `colors.toml`. A file with
    /// both a light and a dark side gives two.
    pub fn read(src: &str, name: &str) -> Result<Vec<Theme>, String> {
        let usable = |t: &Theme| if hex(&t.canvas).is_none() || hex(&t.accent).is_none() { Err("its canvas and accent have to be colours like #1a2b3c".to_owned()) } else { Ok(()) };
        if !src.trim_start().starts_with('{') {
            let t = from_toml(src, name).ok_or("it's neither theme JSON nor a colors.toml")?;
            usable(&t)?;
            return Ok(vec![t]);
        }
        let v: serde_json::Value = serde_json::from_str(src).map_err(|e| e.to_string())?;
        let mut all = Vec::new();
        let mut take = |v: &serde_json::Value, side: &str| -> Result<(), String> {
            if v.get("canvas").is_none() { return Err("it has no canvas colour".into()); }
            let mut t: Theme = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            if v.get("name").is_none() { t.name = name.to_owned(); }
            if !side.is_empty() { t.name = format!("{} {side}", t.name); }
            t.contrast = t.contrast.clamp(0.0, 1.0);
            t.vivid = t.vivid.clamp(0.0, 1.6);
            t.appearance = if t.dark() { "dark" } else { "light" }.into();
            usable(&t)?;
            all.push(t);
            Ok(())
        };
        take(&v, "")?;
        if let Some(serde_json::Value::Object(o)) = v.get("variants") {
            for (side, w) in o {
                let mut w = w.clone();
                if let (Some(w), Some(n)) = (w.as_object_mut(), v.get("name")) { w.entry("name").or_insert(n.clone()); }
                // A side that only changes a few roles has no canvas of its own.
                let _ = take(&w, side);
            }
        }
        Ok(all)
    }
}

fn from_toml(src: &str, name: &str) -> Option<Theme> {
    let set: BTreeMap<&str, &str> = src.lines().filter_map(|l| {
        let (k, v) = l.split_once('=')?;
        Some((k.trim(), v.trim().strip_prefix('"')?.split_once('"')?.0))
    }).collect();
    let get = |keys: &[&str]| keys.iter().find_map(|k| set.get(k)).map(|v| (*v).to_owned());
    let page = get(&["background"])?;
    // Their background is what's read on, which is the page here. The board goes a step under it.
    let mut t = Theme { name: name.to_owned(), canvas: get(&["dark_background"]).unwrap_or_else(|| page.clone()), accent: get(&["accent", "blue", "color4"])?, ..Theme::default() };
    let pairs: [(&str, &[&str]); 8] = [
        ("text", &["foreground"]), ("surfaceRaised", &["lighter_background"]), ("red", &["red", "color1"]), ("green", &["green", "color2"]),
        ("yellow", &["yellow", "color3"]), ("blue", &["blue", "color4"]), ("violet", &["magenta", "color5"]), ("orange", &["orange"]),
    ];
    t.colors.insert("surface".into(), page);
    for (role, keys) in pairs { if let Some(v) = get(keys) { t.colors.insert(role.into(), v); } }
    // Light themes there have a darker "lighter" background, for lists. Panels here stay bright.
    if !t.dark() { t.colors.remove("surfaceRaised"); }
    t.appearance = if t.dark() { "dark" } else { "light" }.into();
    Some(t)
}

/// How the hues of a made-up theme go together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Harmony { Grey, Same, Near, Opposite }

impl Harmony {
    pub const ALL: [Harmony; 4] = [Harmony::Grey, Harmony::Same, Harmony::Near, Harmony::Opposite];
    pub fn name(self) -> &'static str { ["Grey", "One hue", "Near", "Across"][self as usize] }
}

/// Enough chance for picking colours.
pub struct Dice(pub u64);
impl Dice {
    fn roll(&mut self, from: f32, to: f32) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        from + (to - from) * ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

const HUES: [(f32, &str); 12] = [
    (15.0, "Rose"), (35.0, "Coral"), (60.0, "Amber"), (90.0, "Honey"), (115.0, "Olive"), (145.0, "Fern"),
    (175.0, "Jade"), (205.0, "Lagoon"), (240.0, "Sky"), (270.0, "Cobalt"), (300.0, "Iris"), (335.0, "Orchid"),
];
fn named(hue: f32) -> &'static str {
    let off = |a: f32| { let d = (a - hue).rem_euclid(360.0); d.min(360.0 - d) };
    HUES.iter().min_by(|a, b| off(a.0).total_cmp(&off(b.0))).map_or("Plain", |h| h.1)
}

/// A theme out of thin air.
pub fn dream(dice: &mut Dice, dark: bool, how: Harmony) -> Theme {
    let hue = dice.roll(0.0, 360.0);
    let turn = match how { Harmony::Grey | Harmony::Same => 0.0, Harmony::Near => dice.roll(28.0, 60.0) * if dice.roll(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 }, Harmony::Opposite => dice.roll(165.0, 195.0) };
    let tint = if how == Harmony::Grey { 0.0 } else { 1.0 };
    let board = if dark { [dice.roll(0.12, 0.23), dice.roll(0.012, 0.034) * tint, hue + turn] } else { [dice.roll(0.93, 0.965), dice.roll(0.008, 0.022) * tint, hue + turn] };
    let accent = if dark { [dice.roll(0.70, 0.84), dice.roll(0.10, 0.17), hue] } else { [dice.roll(0.44, 0.56), dice.roll(0.11, 0.18), hue] };
    let mood = match (dark, board[0]) { (true, l) if l < 0.17 => "Deep", (true, _) => "Dusk", (false, l) if l < 0.95 => "Soft", _ => "Pale" };
    let mut t = Theme { name: format!("{mood} {}", named(hue)), contrast: (dice.roll(0.35, 0.8) * 20.0).round() / 20.0, ..Theme::default() };
    t.put("canvas", from_lch(board));
    t.put("accent", from_lch(accent));
    t
}

/// A theme from a picture's own colours, given as RGBA bytes.
pub fn from_picture(rgba: &[u8], dark: bool) -> Option<Theme> {
    // Colours gathered by hue, each pixel counting for as much as it's coloured.
    let mut bins = [[0.0f32; 4]; 24];
    let (mut a, mut b, mut n) = (0.0, 0.0, 0.0f32);
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128) {
        let c = Color::srgb_u8(p[0], p[1], p[2]);
        let [l, x, y, _] = c.to_oklab();
        (a, b, n) = (a + x, b + y, n + 1.0);
        let ch = x.hypot(y);
        if ch < 0.03 || !(0.2..0.95).contains(&l) { continue; }
        let bin = &mut bins[(lch(c)[2] / 15.0) as usize % 24];
        for (s, v) in bin.iter_mut().zip([x * ch, y * ch, ch * ch, ch]) { *s += v; }
    }
    if n == 0.0 { return None; }
    let best = bins.iter().max_by(|p, q| p[2].total_cmp(&q[2]))?;
    // The board takes the picture's overall cast, held down to a tint.
    let cast = (a / n).hypot(b / n);
    let turn = |x: f32, y: f32| y.atan2(x).to_degrees().rem_euclid(360.0);
    let board = [if dark { 0.16 } else { 0.95 }, cast.min(if dark { 0.032 } else { 0.018 }), turn(a, b)];
    let accent = if best[3] > 0.0 { [if dark { 0.78 } else { 0.5 }, (best[2] / best[3] * 1.15).clamp(0.06, 0.17), turn(best[0], best[1])] } else { [if dark { 0.85 } else { 0.35 }, 0.0, 0.0] };
    let mut t = Theme::default();
    t.put("canvas", from_lch(board));
    t.put("accent", from_lch(accent));
    Some(t)
}

/// How everything's drawn, whichever theme colours it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shapes {
    pub round: f32,
    pub boxed: bool,
    /// How big the page's words are, how far apart their lines are, and what they're set in.
    pub size: f32,
    pub lead: f32,
    pub words: Family,
    pub heads: Family,
}

impl Shapes {
    pub fn body(&self) -> TextStyle { self.of(self.size, 1.0) }
    /// The page's type at another size.
    pub fn of(&self, size: f32, lead: f32) -> TextStyle { TextStyle::new(size, 400.0).lh((size * self.lead * lead).round()).family(self.words) }
    pub fn head(&self, n: usize) -> TextStyle {
        let size = self.size * [1.6, 1.3, 1.1][n.clamp(1, 3) - 1];
        TextStyle::new(size.round(), 650.0).lh((size * 1.3).round()).family(self.heads)
    }
}

impl Default for Shapes { fn default() -> Shapes { Shapes { round: 1.0, boxed: false, size: 15.0, lead: 1.5, words: Family::Sans, heads: Family::Sans } } }

pub struct Look {
    pub k: Kit,
    /// Changes with anything that changes how things draw.
    pub version: u64,
    pub shapes: Shapes,
    /// The board under everything, the page lying on it, and what's printed on both.
    pub board: Color,
    pub sheet: Color,
    pub rule: Color,
    /// Bars along the window's edges.
    pub bar: Color,
    /// Panels floating over the board.
    pub panel: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub guide: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    inks: [Color; 7],
    /// Pictures in words are drawn from here.
    pub pics: std::rc::Rc<crate::pics::Pics>,
}

impl Look {
    pub fn new(t: &Theme, shapes: Shapes) -> Look {
        let board = t.board();
        let [bl, ba, bb, _] = board.to_oklab();
        let (dark, k) = (t.dark(), t.contrast);
        let tone = |l: f32, tint: f32| Color::from_oklab_mapped([l.clamp(0.0, 1.0), ba * tint, bb * tint, 1.0]);
        let sheet = t.own("surface").unwrap_or_else(|| if dark { tone(bl + 0.035, 1.0) } else { tone(bl + 0.04, 0.45) });
        let bar = t.own("sidebar").or_else(|| t.own("chrome")).unwrap_or_else(|| board.mix(sheet, 0.5));
        let panel = t.own("surfaceRaised").unwrap_or_else(|| if dark { tone(lch(sheet)[0] + 0.05, 1.1) } else { sheet });
        let fills = [board, sheet, bar, panel];
        let text = legible_on_all(t.own("text").unwrap_or_else(|| tone(if dark { 0.90 + 0.10 * k } else { 0.32 - 0.24 * k }, if dark { 0.35 } else { 0.9 })), &fills, 4.5);
        // Quieter words lie between the text and what they're on.
        let toward = |f: f32| { let (a, b) = (text.to_oklab(), sheet.to_oklab()); Color::from_oklab_mapped(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)) };
        let muted = t.own("textMuted").unwrap_or_else(|| legible_on_all(toward(0.42 - 0.14 * k), &fills, 4.5));
        let faint = legible_on_all(toward(0.62 - 0.16 * k), &fills, 3.0);
        let accent = legible_on_all(hex(&t.accent).unwrap_or(text), &fills, 3.0);
        let on_accent = [Color::WHITE, tone(0.12, 0.5)].into_iter().max_by(|a, b| contrast(*a, accent).total_cmp(&contrast(*b, accent))).unwrap_or(Color::WHITE);
        let ink = |role: &str, light: u32, night: u32| {
            if let Some(c) = t.own(role) { return legible(c, sheet, 2.0); }
            let [l, c, h] = lch(Color::srgb(if dark { night } else { light }));
            legible(from_lch([l, c * t.vivid, h]), sheet, 3.0)
        };
        let inks = [
            ink("grey", 0x737373, 0x8F8F8F), ink("blue", 0x2563EB, 0x6FA5FF), ink("green", 0x15803D, 0x4ADE80), ink("red", 0xDC2626, 0xF87171),
            ink("orange", 0xC2570C, 0xFB9A4B), ink("violet", 0x7C3AED, 0xB197FC), ink("yellow", 0xA16207, 0xFACC15),
        ];
        let mut kit = Kit::from_palette(PaletteSeed { bg: sheet, fg: text, accent });
        // A switch's knob is white on either side.
        (kit.c.knob, kit.c.knob_on) = (Color::WHITE, Color::WHITE);
        let r = &mut kit.radius;
        for v in [&mut r.xs, &mut r.sm, &mut r.md, &mut r.lg, &mut r.xl] { *v *= shapes.round; }
        let mut h = DefaultHasher::new();
        (board, sheet, bar, panel, text, muted, accent).hash(&mut h);
        (inks, t.contrast.to_bits(), t.own("border"), shapes.round.to_bits(), shapes.boxed, shapes.size.to_bits()).hash(&mut h);
        (shapes.lead.to_bits(), shapes.words, shapes.heads).hash(&mut h);
        Look {
            pics: Default::default(),
            k: kit, version: h.finish(), shapes, board, sheet, bar, panel, text, muted, faint, accent, on_accent, inks,
            rule: text.alpha((if dark { 0.13 } else { 0.17 }) * (0.6 + 0.8 * k)),
            edge: t.own("border").unwrap_or_else(|| text.alpha((if dark { 0.09 } else { 0.11 }) * (0.5 + k))),
            guide: legible(Color::srgb(if dark { 0x2DD4D4 } else { 0x0E9AA7 }), sheet, 3.0),
        }
    }

    pub fn dark(&self) -> bool { self.k.dark }

    /// The same look with the app's own type.
    pub fn plain(&self) -> Look { Look { k: self.k.clone(), shapes: Shapes { words: Family::Sans, heads: Family::Sans, lead: 1.5, ..self.shapes }, pics: self.pics.clone(), ..*self } }

    /// A corner of `v` points, as round as I like them.
    pub fn r(&self, v: f32) -> f32 { v * self.shapes.round }

    pub fn ink(&self, i: Ink) -> Color {
        match i {
            Ink::Ink => self.text,
            Ink::Grey => self.inks[0],
            Ink::Blue => self.inks[1],
            Ink::Green => self.inks[2],
            Ink::Red => self.inks[3],
            Ink::Orange => self.inks[4],
            Ink::Violet => self.inks[5],
            Ink::Yellow => self.inks[6],
        }
    }

    /// What a role has come out as.
    pub fn role(&self, role: &str) -> Color {
        match role {
            "canvas" => self.board,
            "accent" => self.accent,
            "surface" => self.sheet,
            "sidebar" => self.bar,
            "surfaceRaised" => self.panel,
            "text" => self.text,
            "textMuted" => self.muted,
            "border" => self.sheet.mix(self.edge.alpha(1.0), self.edge.a),
            "blue" => self.ink(Ink::Blue),
            "green" => self.ink(Ink::Green),
            "red" => self.ink(Ink::Red),
            "orange" => self.ink(Ink::Orange),
            "violet" => self.ink(Ink::Violet),
            "yellow" => self.ink(Ink::Yellow),
            _ => self.ink(Ink::Grey),
        }
    }

    /// The page's lightness, a step along, in the ink's hue.
    pub fn tint(&self, i: Ink) -> Color {
        let ([l, ..], [_, c, h]) = (lch(self.sheet), lch(self.ink(i)));
        let (l, most) = if self.dark() { (l + 0.09, 0.05) } else { (l - 0.035, 0.055) };
        // Yellow has to be brighter to look like yellow.
        let (l, h) = if i == Ink::Yellow { (l + 0.015, 95.0) } else { (l, h) };
        from_lch([l, (c * 0.4).min(most), h])
    }

    pub fn fill(&self, f: Fill, i: Ink) -> Option<Color> {
        match f {
            Fill::None => None,
            Fill::Tint => Some(self.tint(i)),
            Fill::Solid => Some(self.ink(i)),
        }
    }

    /// Text over a shape with this fill.
    pub fn on_fill(&self, f: Fill, i: Ink) -> Color {
        match (f, i) {
            (Fill::Solid, _) => self.sheet,
            (Fill::Tint, Ink::Ink | Ink::Grey) => self.text,
            (Fill::Tint, _) => blend(self.ink(i), self.text, 0.35),
            (Fill::None, _) => self.ink(i),
        }
    }

    /// The line round one. A tint has only a quiet edge.
    pub fn rim(&self, f: Fill, i: Ink) -> Color {
        match (f, i) {
            (Fill::Tint, Ink::Ink | Ink::Grey) => blend(self.sheet, self.text, 0.26),
            (Fill::Tint, _) => blend(self.sheet, self.ink(i), 0.6),
            _ => self.ink(i),
        }
    }

    pub fn float(&self, e: El) -> El {
        e.fill(self.panel).border(1.0, self.edge).shadow(8.0, 28.0, Color::BLACK.alpha(if self.dark() { 0.55 } else { 0.12 }))
    }

    /// What a graph, chart or table sits in: nothing, unless I've asked for boxes.
    pub fn block(&self, e: El) -> El {
        if self.shapes.boxed { e.radius(self.r(8.0)).fill(self.panel).border(1.0, self.edge).clip_rounded(self.r(8.0)) } else { e }
    }
    /// What's behind the inside of one.
    pub fn under(&self) -> Color { if self.shapes.boxed { self.panel } else { self.sheet } }
}

pub const TITLE: TextStyle = TextStyle::new(18.0, 650.0).lh(28.0).tracking(-0.2);
pub const HEADING: TextStyle = TextStyle::new(15.0, 650.0).lh(22.0).tracking(-0.1);
pub const BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(24.0);
pub const UI: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
pub const SMALL: TextStyle = TextStyle::new(12.0, 450.0).lh(16.0);
pub const MONO: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0).mono();

/// Names in the sidebar.
pub const SIDE: TextStyle = TextStyle::new(14.0, 480.0).lh(19.0);

/// How tall the bar along the top is.
pub const BAR: f32 = 46.0;

/// A 20 point line icon.
pub fn glyph(i: &'static Icon, size: f32, c: Color) -> El { icon(i, size).color(c) }

macro_rules! icons {
    ($($name:ident $id:literal $body:literal;)*) => {
        $(pub static $name: Icon = Icon {
            name: $id, view: 20.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>"),
        };)*
    };
}

icons! {
    SELECT "c-select" r#"<path d="M5 3.5L15.5 10L10.5 11.2L8 16Z"/>"#;
    HAND "c-hand" r#"<path d="M6.5 10V5.2a1.2 1.2 0 0 1 2.4 0V9M8.9 9V3.9a1.2 1.2 0 0 1 2.4 0V9M11.3 9V4.9a1.2 1.2 0 0 1 2.4 0V10.5M13.7 8.2a1.2 1.2 0 0 1 2.4 0V12c0 3-2 5-5 5c-2.600 0-3.800-1.200-5-3.200L3.700 10.800a1.200 1.200 0 0 1 2-1.300L6.500 10.600"/>"#;
    PEN "c-pen" r#"<path d="M4 16l.8-3.4L13.600 3.800a1.500 1.500 0 0 1 2.200 0l.4.4a1.500 1.500 0 0 1 0 2.200L7.400 15.200Z"/><path d="M12 5.500l2.500 2.500"/>"#;
    MARKER "c-marker" r#"<path d="M7 12L13.500 4L16.500 6.500L10 14.300L7.200 14.500Z"/><path d="M4 17h12"/>"#;
    ERASER "c-eraser" r#"<path d="M8.500 16L3.800 11.300a1 1 0 0 1 0-1.400L10.400 3.300a1 1 0 0 1 1.400 0L16.200 7.700a1 1 0 0 1 0 1.400L9.300 16Z"/><path d="M7 6.700L12.800 12.500M8.500 16H16.500"/>"#;
    SQUARE "c-square" r#"<rect x="3.500" y="4.500" width="13" height="11" rx="1"/>"#;
    CIRCLE "c-circle" r#"<ellipse cx="10" cy="10" rx="6.800" ry="6"/>"#;
    PILL "c-pill" r#"<rect x="3" y="6" width="14" height="8" rx="4"/>"#;
    HEXAGON "c-hexagon" r#"<path d="M6 5h8l3 5l-3 5H6l-3-5Z"/>"#;
    ELBOW "c-elbow" r#"<path d="M4 4.500v4a2 2 0 0 0 2 2h7a2 2 0 0 1 2 2v3M12.500 13.500l2.500 2.500l2.500-2.500"/>"#;
    DIAMOND "c-diamond" r#"<path d="M10 3L17 10L10 17L3 10Z"/>"#;
    TRIANGLE "c-triangle" r#"<path d="M10 4L17 16H3Z"/>"#;
    ARROW "c-arrow" r#"<path d="M4 16L16 4M9 4h7v7"/>"#;
    LINE "c-line" r#"<path d="M4 16L16 4"/>"#;
    TEXT "c-text" r#"<path d="M4.500 6V4h11v2M10 4v12M8 16h4"/>"#;
    NOTE "c-note" r#"<path d="M4 4h12v8l-4 4H4ZM16 12h-4v4"/><path d="M7 7.500h6M7 10.500h3"/>"#;
    MATH "c-math" r#"<path d="M14.500 6V4H5.500l5 6l-5 6h9v-2"/>"#;
    PLOT "c-plot" r#"<path d="M3.500 3.500v13h13"/><path d="M5.500 13c2.500 0 2.500-7 5-7s2.500 5 6 5"/>"#;
    CARD "c-card" r#"<rect x="3" y="6.500" width="11.500" height="9.500" rx="1.500"/><path d="M6 4h9.500a1.500 1.500 0 0 1 1.500 1.500V12.500"/>"#;
    SIDEBAR "c-sidebar" r#"<rect x="3" y="4" width="14" height="12" rx="1.500"/><path d="M7.500 4v12"/>"#;
    LINK "c-link" r#"<path d="M8.500 11.500a3 3 0 0 0 4.300 0l2.300-2.300a3 3 0 0 0-4.300-4.300l-1 1M11.500 8.500a3 3 0 0 0-4.300 0L4.900 10.800a3 3 0 0 0 4.300 4.300l1-1"/>"#;
    CLOCK "c-clock" r#"<circle cx="10" cy="10" r="6.500"/><path d="M10 6.200V10l2.600 1.600"/>"#;
    CHART "c-chart" r#"<path d="M3.500 16.500h13M5 13l3.500-4l3 2.500L15.500 6"/>"#;
    SEARCH "c-search" r#"<circle cx="9" cy="9" r="5"/><path d="M12.700 12.700L16.500 16.500"/>"#;
    PLUS "c-plus" r#"<path d="M10 4.500v11M4.500 10h11"/>"#;
    MINUS "c-minus" r#"<path d="M4.500 10h11"/>"#;
    TRASH "c-trash" r#"<path d="M4 6h12M8 6V4h4v2M5.500 6l.7 10h7.600l.7-10"/>"#;
    SUN "c-sun" r#"<circle cx="10" cy="10" r="3"/><path d="M10 3v1.500M10 15.500V17M3 10h1.500M15.500 10H17M5 5l1 1M14 14l1 1M15 5l-1 1M6 14l-1 1"/>"#;
    MOON "c-moon" r#"<path d="M16 11.500A6.500 6.500 0 1 1 8.500 4a5 5 0 0 0 7.500 7.500Z"/>"#;
    UNDO "c-undo" r#"<path d="M7 4L3.500 7.500L7 11"/><path d="M3.500 7.500H12a4 4 0 0 1 0 8H8"/>"#;
    REDO "c-redo" r#"<path d="M13 4l3.500 3.500L13 11"/><path d="M16.500 7.500H8a4 4 0 0 0 0 8h4"/>"#;
    FIT "c-fit" r#"<path d="M3.500 7V3.500H7M13 3.500h3.500V7M16.500 13v3.500H13M7 16.500H3.500V13"/>"#;
    CLOSE "c-close" r#"<path d="M5 5l10 10M15 5L5 15"/>"#;
    SHEET "c-sheet" r#"<rect x="3" y="4" width="14" height="12" rx="1.5"/><path d="M3 8h14M3 12h14M8 4v12"/>"#;
    BARS "c-bars" r#"<path d="M4 16.5h12M5.5 14V9.500M10 14V4.500M14.500 14V7.500"/>"#;
    COVER "c-cover" r#"<path d="M3.500 10S6 5.500 10 5.500c1 0 1.900.3 2.700.7M16.500 10s-2.500 4.500-6.500 4.500c-1 0-1.900-.3-2.700-.7M4 16L16 4"/>"#;
    MIC "c-mic" r#"<rect x="7.250" y="2.500" width="5.500" height="9.500" rx="2.750"/><path d="M4.500 9.500a5.500 5.500 0 0 0 11 0M10 15v2.500"/>"#;
    MAP "c-map" r#"<circle cx="5.500" cy="6" r="2"/><circle cx="14.500" cy="5" r="1.600"/><circle cx="12" cy="14" r="2.400"/><path d="M7.400 5.800l5.500-.6M6.800 7.500l3.600 4.600M14.100 6.600l-1.300 5"/>"#;
    HIDE "c-hide" r#"<rect x="3" y="4" width="14" height="12" rx="1.500"/><rect x="6" y="6.700" width="8" height="2.600" rx="0.600" fill="currentColor"/><path d="M6 12.500h5"/>"#;
    PLAY "c-play" r#"<path d="M6.500 4.500L15 10l-8.500 5.500Z"/>"#;
    PAUSE "c-pause" r#"<path d="M7 5v10M13 5v10"/>"#;
    UP "c-up" r#"<path d="M6 12l4-4l4 4"/>"#;
    DOWN "c-down" r#"<path d="M6 8l4 4l4-4"/>"#;
    RIGHT "c-right" r#"<path d="M8 6l4 4l-4 4"/>"#;
    FOLDER "c-folder" r#"<path d="M3 6a1.500 1.500 0 0 1 1.500-1.500H7.500L9.500 6.500H15.500A1.500 1.500 0 0 1 17 8v6a1.500 1.500 0 0 1-1.500 1.500h-11A1.500 1.500 0 0 1 3 14Z"/>"#;
    PIN "c-pin" r#"<path d="M7 3.500h6M8 3.500v5l-2.500 3h9l-2.500-3v-5M10 11.500V17"/>"#;
    MORE "c-more" r#"<path d="M5 10h.01M10 10h.01M15 10h.01" stroke-width="2.200"/>"#;
    RULER "c-ruler" r#"<rect x="2.500" y="6.500" width="15" height="7" rx="1"/><path d="M5.500 6.500v2.500M8.500 6.500v3.500M11.500 6.500v2.500M14.500 6.500v3.500"/>"#;
    PAGE "c-page" r#"<path d="M5 3.500h6.500L15 7v9.500H5ZM11.500 3.500V7H15"/>"#;
    EDIT "c-edit" r#"<path d="M10 4H5A1.500 1.500 0 0 0 3.500 5.500V15A1.500 1.500 0 0 0 5 16.500h9.500A1.500 1.500 0 0 0 16 15v-5"/><path d="M8 12l.5-2.500L15 3l2 2l-6.500 6.500Z"/>"#;
    BACK "c-back" r#"<path d="M11.500 5L6.500 10l5 5"/>"#;
    GEAR "c-gear" r#"<path d="M3.500 6h6M13.500 6h3M3.500 14h3M10.500 14h6"/><circle cx="11.500" cy="6" r="2"/><circle cx="8.500" cy="14" r="2"/>"#;
    PALETTE "c-palette" r#"<path d="M10 3.500a6.500 6.500 0 1 0 0 13c1.200 0 1.600-.8 1.300-1.700c-.4-1.200.3-2.300 1.700-2.300h1.500a2 2 0 0 0 2-2C16.500 6.500 13.500 3.500 10 3.500Z"/><path d="M7 8.500h.01M10 6.700h.01M13 8.500h.01M6.500 12h.01" stroke-width="2"/>"#;
    KEYS "c-keys" r#"<rect x="2.500" y="5.500" width="15" height="9" rx="1.500"/><path d="M5.500 8.500h.01M8.500 8.500h.01M11.500 8.500h.01M14.500 8.500h.01M7 11.500h6"/>"#;
    DISK "c-disk" r#"<ellipse cx="10" cy="5.500" rx="6" ry="2.200"/><path d="M4 5.500v9c0 1.200 2.700 2.200 6 2.200s6-1 6-2.200v-9M4 10c0 1.200 2.700 2.200 6 2.200s6-1 6-2.200"/>"#;
    DICE "c-dice" r#"<rect x="3.500" y="3.500" width="13" height="13" rx="2.500"/><path d="M7 7h.01M13 7h.01M10 10h.01M7 13h.01M13 13h.01" stroke-width="2"/>"#;
    PICTURE "c-picture" r#"<rect x="3" y="4" width="14" height="12" rx="1.500"/><circle cx="7.500" cy="8" r="1.300"/><path d="M3.500 14.500l4-3.500l2.500 2l3-3l3.500 3.500"/>"#;
    PLAY_ON "c-play-on" r#"<path d="M6.500 4.500L15 10l-8.500 5.500Z" fill="currentColor"/>"#;
    VOLUME "c-volume" r#"<path d="M4 8v4h2.500L10 15V5L6.500 8ZM12.500 7.500a3.500 3.500 0 0 1 0 5M14.500 5.500a6.300 6.300 0 0 1 0 9"/>"#;
    BACK_TEN "c-back-ten" r#"<path d="M6.500 5.500A6 6 0 1 1 4 10M6.500 2.500v3.500H10"/><path d="M10 8v4l2 1.200"/>"#;
    ON_TEN "c-on-ten" r#"<path d="M13.500 5.500A6 6 0 1 0 16 10M13.500 2.500v3.500H10"/><path d="M10 8v4l2 1.200"/>"#;
    SHRINK "c-shrink" r#"<path d="M8 3.500V8H3.500M12 3.500V8h4.500M8 16.500V12H3.500M12 16.500V12h4.500"/>"#;
    MUTED "c-muted" r#"<path d="M4 8v4h2.500L10 15V5L6.500 8ZM13 8l4 4M17 8l-4 4"/>"#;
    COPY "c-copy" r#"<rect x="7" y="7" width="9.500" height="9.500" rx="1.500"/><path d="M13 7V5A1.500 1.500 0 0 0 11.500 3.500H5A1.500 1.500 0 0 0 3.500 5v6.500A1.500 1.500 0 0 0 5 13h2"/>"#;
    OPEN "c-open" r#"<path d="M11.500 3.500h5v5M16.500 3.500L10.500 9.500M8.500 3.500H5A1.500 1.500 0 0 0 3.500 5v10A1.500 1.500 0 0 0 5 16.500h10a1.500 1.500 0 0 0 1.500-1.500v-3.500"/>"#;
    CALENDAR "c-calendar" r#"<rect x="3.500" y="4.500" width="13" height="12" rx="1.500"/><path d="M3.500 8.500h13M7 3v3M13 3v3"/>"#;
    TICK "c-tick" r#"<path d="M5 10.500l3.500 3.500L15 6.500" stroke-width="2.200"/>"#;
    BLOCKS "c-blocks" r#"<rect x="3.500" y="3.500" width="5.500" height="5.500" rx="1"/><rect x="3.500" y="11" width="5.500" height="5.500" rx="1"/><rect x="11" y="11" width="5.500" height="5.500" rx="1"/><path d="M13.750 3.300v5.900M10.800 6.250h5.900"/>"#;
    CODE_ICON "c-code" r#"<path d="M7 6l-4 4l4 4M13 6l4 4l-4 4"/>"#;
    KANBAN "c-kanban" r#"<rect x="3" y="4" width="3.800" height="12" rx="1"/><rect x="8.100" y="4" width="3.800" height="7.500" rx="1"/><rect x="13.200" y="4" width="3.800" height="10" rx="1"/>"#;
    FLOW "c-flow" r#"<rect x="3" y="3.500" width="6" height="4.500" rx="1"/><rect x="11" y="12" width="6" height="4.500" rx="1"/><path d="M6 8v4.200a2 2 0 0 0 2 2h3"/>"#;
    LASER "c-laser" r#"<path d="M4 16l6-6"/><circle cx="12.200" cy="7.800" r="1.600" fill="currentColor"/><path d="M12.200 2.800v1.700M17.200 7.800h-1.700M15.700 4.300l-1.200 1.200M15.700 11.300l-1.200-1.200"/>"#;
    PRESENT "c-present" r#"<rect x="3" y="4" width="14" height="9.500" rx="1.500"/><path d="M8.700 6.700v4l3.300-2ZM10 13.500v3M7 16.500h6"/>"#;
    GRID "c-grid" r#"<rect x="3.500" y="3.500" width="5.300" height="5.300" rx="1"/><rect x="11.200" y="3.500" width="5.300" height="5.300" rx="1"/><rect x="3.500" y="11.200" width="5.300" height="5.300" rx="1"/><rect x="11.200" y="11.200" width="5.300" height="5.300" rx="1"/>"#;
    PRESENTER "c-presenter" r#"<rect x="3" y="4" width="14" height="12" rx="1.500"/><path d="M11.500 4v12M13.700 7.500h1.300M13.700 10h1.300M13.700 12.500h1.300"/>"#;
    INFO "c-info" r#"<circle cx="10" cy="10" r="6.800"/><path d="M10 9.300v4M10 6.700v.01"/>"#;
    BULB "c-bulb" r#"<path d="M7.600 13.500c0-1.500-2.300-2.500-2.300-5.300a4.700 4.700 0 0 1 9.400 0c0 2.800-2.300 3.800-2.300 5.300ZM8 16.500h4"/>"#;
    FLAG "c-flag" r#"<path d="M5 17V3.800M5 4.500h9.500l-2 3.300l2 3.200H5"/>"#;
    WARN "c-warn" r#"<path d="M10 3.500L17.200 16H2.800ZM10 8.200v3.600M10 13.800v.01"/>"#;
    STOP "c-stop" r#"<path d="M7.200 3.200h5.600l4 4v5.600l-4 4H7.200l-4-4V7.200ZM10 6.800v3.800M10 13.200v.01"/>"#;
    IMPORT "c-import" r#"<path d="M10 3.500v9M6.500 9.500L10 13l3.500-3.500M4 16.500h12"/>"#;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(t: &Theme) {
        let l = Look::new(t, Shapes::default());
        assert_eq!(l.dark(), t.dark(), "{}", t.name);
        for (what, c, least) in [("text", l.text, 4.4), ("muted", l.muted, 3.6), ("faint", l.faint, 2.9), ("accent", l.accent, 2.9)] {
            assert!(contrast(c, l.sheet) >= least, "{} {what}: {:.2}", t.name, contrast(c, l.sheet));
        }
        assert!(contrast(l.on_accent, l.accent) >= 4.0, "{} on accent", t.name);
    }

    #[test]
    fn every_theme_built_in_or_made_up_can_be_read() {
        for t in built() { reads(t); }
        let mut dice = Dice(7);
        for i in 0..200 { reads(&dream(&mut dice, i % 2 == 0, Harmony::ALL[i % 4])); }
    }

    #[test]
    fn themes_open_from_t3_code_and_from_omarchy() {
        let t3 = r##"{"name":"Mine","appearance":"dark","canvas":"#101010","accent":"#e0e0e0","colors":{"border":"#282828","sidebarBorder":"#1a1a1a"},"variants":{"light":{"canvas":"#fafafa","accent":"#222222"}}}"##;
        let v = Theme::read(t3, "x").unwrap();
        assert_eq!(v.iter().map(|t| (t.name.as_str(), t.dark())).collect::<Vec<_>>(), [("Mine", true), ("Mine light", false)]);
        assert_eq!(v[0].colors["border"], "#282828");
        assert_eq!(Theme::read(&v[0].json(), "x").unwrap()[0].colors, v[0].colors, "what it doesn't use is kept");

        let toml = "mode = \"dark\"\naccent = \"#81a1c1\" # blue\nbackground = \"#2e3440\"\nforeground = \"#d8dee9\"\ncolor1 = \"#bf616a\"\n";
        let t = &Theme::read(toml, "nord").unwrap()[0];
        assert_eq!((t.name.as_str(), t.accent.as_str(), t.colors["surface"].as_str(), t.colors["red"].as_str()), ("nord", "#81a1c1", "#2e3440", "#bf616a"));
        for bad in ["", "{}", "hello", r##"{"canvas":"red","accent":"#fff"}"##] { assert!(Theme::read(bad, "x").is_err(), "{bad}"); }
    }

    #[test]
    fn a_picture_gives_its_own_colours() {
        // Mostly grey blue, with some orange in it.
        let px: Vec<u8> = (0..400).flat_map(|i| if i % 5 == 0 { [240, 130, 30, 255] } else { [60, 70, 90, 255] }).collect();
        let t = from_picture(&px, true).unwrap();
        let hue = lch(hex(&t.accent).unwrap())[2];
        assert!(t.dark() && (40.0..80.0).contains(&hue), "{t:?} {hue}");
        assert!(from_picture(&[], true).is_none());
    }
}
