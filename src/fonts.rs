//! The faces text can be set in: the ones that come with Pentine and whatever is installed, and the
//! box to pick one from, where each is shown in itself.

use rune::{El, Family, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

use crate::app::App;
use crate::store::Prefs;
use crate::theme::*;

/// Free to ship, under the licences beside them.
const FILES: [&[u8]; 9] = [
    include_bytes!("../assets/fonts/SourceSerif4.ttf"), include_bytes!("../assets/fonts/Lora.ttf"), include_bytes!("../assets/fonts/Lora-Italic.ttf"),
    include_bytes!("../assets/fonts/EBGaramond.ttf"), include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext.ttf"), include_bytes!("../assets/fonts/Nunito.ttf"),
    include_bytes!("../assets/fonts/SpaceGrotesk.ttf"), include_bytes!("../assets/fonts/Caveat.ttf"), include_bytes!("../assets/fonts/JetBrainsMono.ttf"),
];
const OURS: [(&str, &str); 9] = [
    ("Inter", "Clean"), ("Source Serif 4", "Book"), ("Lora", "Soft serif"), ("EB Garamond", "Classic"), ("Atkinson Hyperlegible Next", "Easy to read"),
    ("Nunito", "Rounded"), ("Space Grotesk", "Geometric"), ("Caveat", "Handwritten"), ("JetBrains Mono", "Code"),
];

pub fn load(tx: &mut Tx) { for f in FILES { tx.add_static_font(f); } }

pub fn family(name: &str) -> Family { Family::try_intern(name.trim()).unwrap_or_default() }

/// What a font can be chosen for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot { Words, Heads, App, Code }

impl Slot {
    pub fn get(self, p: &Prefs) -> &str { match self { Slot::Words => &p.words, Slot::Heads => &p.heads, Slot::App => &p.font, Slot::Code => &p.mono } }
    fn put(self, p: &mut Prefs) -> &mut String { match self { Slot::Words => &mut p.words, Slot::Heads => &mut p.heads, Slot::App => &mut p.font, Slot::Code => &mut p.mono } }
    /// What it's set in when nothing's chosen.
    pub fn usual(self) -> &'static str { match self { Slot::Words => "Same as the app", Slot::Heads => "Same as the text", Slot::App => "Inter", Slot::Code => "System mono" } }
    fn title(self) -> &'static str { match self { Slot::Words => "Text on the page", Slot::Heads => "Headings", Slot::App => "The app", Slot::Code => "Code" } }
}

pub struct Picker { slot: Slot, find: TextEdit, at: usize, installed: Vec<String> }

/// Every family installed, or only those where each letter is as wide.
fn installed(mono: bool) -> Vec<String> {
    let mut c = std::process::Command::new("fc-list");
    if mono { c.arg(":spacing=100"); }
    let Ok(out) = c.arg("family").output() else { return Vec::new() };
    // Not for reading: icons, emoji and scripts with a face each.
    let odd = |n: &str| ["Emoji", "Awesome", "Symbol", "Music", "Notation", "Nerd Font", "Frozen", " Var"].iter().any(|w| n.contains(w)) || n.strip_prefix("Noto ").is_some_and(|n| !["Sans", "Serif", "Sans Mono"].contains(&n));
    let mut v: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split(',').next()).map(str::trim).filter(|n| !n.is_empty() && !n.starts_with('.') && !odd(n)).map(str::to_owned).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup();
    v
}

impl Picker {
    pub fn new(slot: Slot) -> Picker { Picker { slot, find: TextEdit::default(), at: 0, installed: installed(slot == Slot::Code) } }

    /// The names that match, each with what it's like. The first is having none.
    fn list(&self) -> Vec<(String, &'static str)> {
        let q = self.find.text.trim().to_lowercase();
        let hit = |n: &str| q.is_empty() || n.to_lowercase().contains(&q);
        let code = self.slot == Slot::Code;
        let mut v: Vec<(String, &str)> = Vec::new();
        if q.is_empty() { v.push((String::new(), "")); }
        v.extend(OURS.iter().filter(|(n, k)| (!code || *k == "Code") && (hit(n) || k.to_lowercase().contains(&q))).map(|(n, k)| ((*n).to_owned(), *k)));
        v.extend(self.installed.iter().filter(|n| hit(n) && !OURS.iter().any(|o| o.0 == **n)).map(|n| (n.clone(), "Installed")));
        v.truncate(60);
        v
    }
}

pub fn open(s: &mut App, slot: Slot, tx: &mut Tx) {
    let mut p = Picker::new(slot);
    let now = slot.get(&s.prefs);
    p.at = p.list().iter().position(|f| f.0 == now).unwrap_or(0);
    s.picking = Some(p);
    tx.focus("font-find", false);
}

fn choose(s: &mut App, slot: Slot, name: &str) {
    s.prefer(|p| name.clone_into(slot.put(p)));
    s.picking = None;
    s.settling.set(3);
    s.whole.set(3);
}

fn face(slot: Slot, name: &str, size: f32) -> TextStyle {
    let t = TextStyle::new(size, if slot == Slot::Heads { 600.0 } else { 420.0 }).lh((size * 1.35).round());
    if !name.is_empty() { t.family(family(name)) } else if slot == Slot::Code { t.mono() } else { t }
}

/// The button that says what's chosen, in it.
pub fn button(s: &App, slot: Slot, l: &Look) -> El {
    let name = slot.get(&s.prefs);
    row().key(format!("font-{slot:?}")).role("button").label(format!("{} font", slot.title())).w(236.0).h(34.0).px(11.0).gap(8.0).items_center().radius(l.r(8.0)).fill(l.text.alpha(0.05)).hover(l.text.alpha(0.06)).keyboard_focus_only()
        .on_press(move |s: &mut App, tx: &mut Tx| open(s, slot, tx))
        .child(text(if name.is_empty() { slot.usual() } else { name }.to_owned()).font(face(slot, name, 14.0)).color(l.text).grow(1.0).min_w(0.0).truncate())
        .child(glyph(&DOWN, 15.0, l.muted))
}

pub fn picker(s: &App, l: &Look) -> Option<El> {
    let p = s.picking.as_ref()?;
    let (slot, now, all) = (p.slot, p.slot.get(&s.prefs), p.list());
    let sample = match slot { Slot::Code => "fn main() { 0O 1lI }", Slot::Heads => "Limits and slopes", _ => "The quick brown fox, 0123" };
    let mut list = col().key("font-list").role("listbox").label("Fonts").w_full().h(400.0).padding(6.0).scroll(ScrollSpec { stick_bottom: false });
    for (i, (name, kind)) in all.iter().enumerate() {
        let (pick, on) = (name.clone(), name == now);
        list = list.child(row().key(format!("face-{i}")).role("option").label(if name.is_empty() { slot.usual().to_owned() } else { name.clone() }).a11y_selected(on).w_full().h(46.0).px(12.0).gap(12.0).items_center().radius(l.r(7.0))
            .fill(if i == p.at { l.text.alpha(0.09) } else { rune::Color::TRANSPARENT }).hover(l.text.alpha(0.06)).on_press(move |s: &mut App| choose(s, slot, &pick))
            .child(col().grow(1.0).min_w(0.0)
                .child(text(sample).font(face(slot, name, 16.0)).color(l.text).truncate())
                .child(text(match (name.is_empty(), kind.is_empty()) { (true, _) => slot.usual().to_owned(), (_, true) => name.clone(), _ => format!("{name}, {}", kind.to_lowercase()) }).font(SMALL).color(l.muted).truncate()))
            .child(if on { glyph(&TICK, 16.0, l.accent) } else { el().size(16.0, 16.0) }));
    }
    if all.is_empty() { list = list.child(text("No font by that name is installed.").font(UI).color(l.muted).px(12.0).py(9.0)); }
    let find = text_input(&p.find, BODY).key("font-find").label("Find a font").single_line().w_full().px(18.0).py(13.0).color(l.text)
        .caret(l.accent, l.accent.alpha(0.28)).placeholder(format!("{}: find a font", slot.title()), l.muted).no_focus_ring().autofocus()
        .on_edit_opt(|s: &mut App| s.picking.as_mut().map(|p| &mut p.find))
        .on_input_change(|s: &mut App, _| if let Some(p) = &mut s.picking { p.at = 0; })
        .on_input_key(|s: &mut App, e: &KeyEvent, tx| {
            let Some(p) = &mut s.picking else { return false };
            let all = p.list();
            match e.key {
                Key::Down => p.at = (p.at + 1).min(all.len().saturating_sub(1)),
                Key::Up => p.at = p.at.saturating_sub(1),
                Key::Enter => { let slot = p.slot; if let Some((n, _)) = all.get(p.at) { choose(s, slot, n); } return true; }
                Key::Escape => { s.picking = None; return true; }
                _ => return false,
            }
            tx.scroll_center_unless_visible_in_instant("font-list", format!("face-{}", p.at));
            true
        });
    Some(crate::ui::veil(l).key("font-veil").pt(90.0).child(l.float(col().role("dialog").label("Choose a font").w(460.0).radius(l.r(12.0)))
        .modal(true, |s: &mut App| s.picking = None)
        .child(find).child(el().w_full().h(1.0).fill(l.edge)).child(list)))
}
