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
    (".canvas-dark", "Canvas", "#050505", "#5b8dff", &[("surface", "#0d0d0d"), ("sidebar", "#090909"), ("surfaceRaised", "#161616"), ("text", "#f5f5f5"), ("textMuted", "#9a9a9a")]),
    (".midnight", "Midnight", "#0a0f1c", "#7cacff", &[]),
    (".grove", "Grove", "#0a120d", "#6fd39a", &[]),
    (".ember", "Ember", "#130d09", "#ff9a5c", &[]),
    (".plum", "Plum", "#120c18", "#cf9bff", &[]),
    (".tide", "Tide", "#071315", "#4fd3d9", &[]),
    (".catppuccin", "Catppuccin", "#161622", "#89b4fa", &[("surface", "#1e1e2e"), ("surfaceRaised", "#313244"), ("text", "#cdd6f4"), ("red", "#f38ba8"), ("yellow", "#f9e2af"), ("green", "#a6e3a1"), ("blue", "#89b4fa"), ("violet", "#cba6f7"), ("orange", "#f6b6ab")]),
    (".gruvbox", "Gruvbox", "#1e1e1e", "#7daea3", &[("surface", "#282828"), ("surfaceRaised", "#3c3836"), ("text", "#d4be98"), ("red", "#ea6962"), ("yellow", "#d8a657"), ("green", "#a9b665"), ("blue", "#7daea3"), ("violet", "#d3869b"), ("orange", "#e1875c")]),
    (".nord", "Nord", "#222730", "#81a1c1", &[("surface", "#2e3440"), ("surfaceRaised", "#3b4252"), ("text", "#d8dee9"), ("red", "#bf616a"), ("yellow", "#ebcb8b"), ("green", "#a3be8c"), ("blue", "#81a1c1"), ("violet", "#b48ead"), ("orange", "#d5967a")]),
    (".tokyo-night", "Tokyo Night", "#13141c", "#7aa2f7", &[("surface", "#1a1b26"), ("surfaceRaised", "#24283b"), ("text", "#c0caf5"), ("red", "#f7768e"), ("yellow", "#e0af68"), ("green", "#9ece6a"), ("blue", "#7aa2f7"), ("violet", "#ad8ee6"), ("orange", "#ff9e64")]),
    (".canvas-light", "Canvas", "#f1f1f2", "#2b5fe3", &[("surface", "#ffffff"), ("sidebar", "#fafafa"), ("surfaceRaised", "#ffffff"), ("text", "#171717"), ("textMuted", "#666666")]),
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
