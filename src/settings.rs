//! Settings: how the app looks, what a new page starts with, the keys, and where it all is on disk.
//! Themes are picked, made up, brought in and tuned here, with the whole app wearing the one in hand.

use std::f32::consts::FRAC_PI_2;
use std::path::Path;

use rune::color::hex;
use rune::{Color, Drag, El, FileDialogOptions, Icon, ScrollSpec, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
use rune_kit::{Button, ButtonVariant, SegmentedControl, Slider, Switch, math};

use crate::app::App;
use crate::board::md;
use crate::model::*;
use crate::paper::{Unit, WIDTHS, swatch};
use crate::store::Prefs;
use crate::theme::*;
use crate::ui::{Edges, TOOLS};
use crate::fonts::{self, Slot};
use crate::{graph, grid};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tab { #[default] Looks, Pages, Review, Plugins, Keys, Data }

const TABS: [(Tab, &Icon, &str); 6] = [(Tab::Looks, &PALETTE, "Appearance"), (Tab::Pages, &PAGE, "Pages"), (Tab::Review, &CARD, "Review"), (Tab::Plugins, &BLOCKS, "Plugins"), (Tab::Keys, &KEYS, "Shortcuts"), (Tab::Data, &DISK, "Data")];

#[derive(Default)]
pub struct Settings {
    pub tab: Tab,
    pub draft: Option<Draft>,
    pub studio: Option<crate::studio::Studio>,
    /// Pages that were deleted: when, which and what they're called.
    pub gone: Vec<(i64, Id, String)>,
    /// How the last thing asked for went.
    pub said: Option<String>,
}

/// A theme being made or changed.
pub struct Draft {
    pub theme: Theme,
    /// The one of mine it replaces when it's kept.
    was: Option<String>,
    name: TextEdit,
    code: TextEdit,
    /// Which of [`ROLES`] the sliders move, and where they are. Kept, since a grey forgets its hue.
    role: usize,
    lch: Lch,
    how: Harmony,
    before: Vec<Theme>,
}

/// How far each slider goes.
const REACH: Lch = [1.0, 0.26, 360.0];
const W: f32 = 312.0;

pub fn open(s: &mut App, tx: &mut Tx) {
    s.finish_edit();
    tx.blur();
    s.read_desktop();
    s.settings = Some(Settings::default());
    s.read_gone();
}

/// Opens the maker on something new.
pub fn make(s: &mut App, tx: &mut Tx) {
    if s.settings.is_none() { open(s, tx); }
    s.draft(s.theme().clone());
    s.shuffle(None);
}

/// Out of the maker, or out of settings.
pub fn back(s: &mut App) {
    match &mut s.settings {
        Some(Settings { draft: d @ Some(_), .. }) => *d = None,
        Some(Settings { studio: Some(_), .. }) => { crate::studio::leave(s); }
        _ => s.settings = None,
    }
}

impl App {
    pub fn read_gone(&mut self) {
        let gone = self.store.as_ref().map(|s| s.deleted().into_iter().map(|(t, p)| (t, p.id, crate::side::called(&p))).collect()).unwrap_or_default();
        if let Some(s) = &mut self.settings { s.gone = gone; }
    }

    pub fn say(&mut self, t: impl Into<String>) { if let Some(s) = &mut self.settings { s.said = Some(t.into()); } }

    /// Starts on a theme: one of mine to change it, any other to make one from it.
    pub fn draft(&mut self, t: Theme) {
        let was = (!t.id.is_empty() && !t.built_in() && !t.id.contains('#')).then(|| t.id.clone());
        let mut theme = Theme { id: String::new(), ..t };
        if was.is_none() { theme.name = format!("{} copy", theme.name); }
        let name = TextEdit::new(theme.name.clone());
        let s = self.settings.get_or_insert_default();
        s.said = None;
        s.draft = Some(Draft { theme, was, name, code: TextEdit::default(), role: 1, lch: [0.0; 3], how: Harmony::Near, before: Vec::new() });
        self.aim_role(1);
    }

    fn drafted(&mut self) -> Option<&mut Draft> { self.settings.as_mut().and_then(|s| s.draft.as_mut()) }

    fn aim_role(&mut self, i: usize) {
        let c = self.look().role(ROLES[i].0);
        let Some(d) = self.drafted() else { return };
        // A colour that had to move to be read still shows as it was set.
        let c = d.theme.own(ROLES[i].0).unwrap_or(c);
        (d.role, d.lch, d.code) = (i, lch(c), TextEdit::new(hex6(c)));
    }

    fn tune(&mut self, to: Lch) {
        let Some(d) = self.drafted() else { return };
        d.lch = to;
        let c = from_lch(to);
        d.theme.put(ROLES[d.role].0, c);
        d.code = TextEdit::new(hex6(c));
    }

    fn put_in(&mut self, t: Theme) {
        let Some(d) = self.drafted() else { return };
        d.name = TextEdit::new(t.name.clone());
        d.before.push(std::mem::replace(&mut d.theme, t));
        if d.before.len() > 50 { d.before.remove(0); }
        self.aim_role(1);
    }

    /// Makes one up, keeping to the side and harmony chosen.
    pub fn shuffle(&mut self, seed: Option<u64>) {
        let Some(d) = self.drafted() else { return };
        let t = dream(&mut Dice(seed.unwrap_or_else(new_id)), d.theme.dark(), d.how);
        self.put_in(t);
    }

    /// The same accent, on the other side.
    fn turn_over(&mut self, dark: bool) {
        let Some(d) = self.drafted() else { return };
        if d.theme.dark() == dark { return; }
        let of = |t: &Theme, r: &str| t.own(r).map_or([0.5, 0.0, 0.0], lch);
        let (b, a) = (of(&d.theme, "canvas"), of(&d.theme, "accent"));
        let mut t = Theme { colors: Default::default(), ..d.theme.clone() };
        t.put("canvas", from_lch([if dark { 0.16 } else { 0.95 }, b[1].min(if dark { 0.034 } else { 0.02 }), b[2]]));
        t.put("accent", from_lch([if dark { 0.78 } else { 0.5 }, a[1], a[2]]));
        self.put_in(t);
    }

    fn picture(&mut self, path: &Path) {
        let Some(dark) = self.drafted().map(|d| d.theme.dark()) else { return };
        let got = std::fs::read(path).map_err(|e| e.to_string())
            .and_then(|b| rune::image::raster_rgba_cover(&b, 96, rune::ImageLimits::default()).map_err(|e| e.to_string()))
            .and_then(|px| from_picture(&px, dark).ok_or_else(|| "there's nothing in it".into()));
        match got {
            Ok(t) => { let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Picture").to_owned(); self.put_in(Theme { name, ..t }); }
            Err(e) => self.say(format!("Can't take colours from {}: {e}", path.display())),
        }
    }

    /// Writes a theme to disk under an id of its own, or over the one it was.
    fn keep(&mut self, mut t: Theme, was: Option<String>) -> Option<String> {
        if t.name.trim().is_empty() { t.name = "Untitled".into(); }
        let slug: String = t.name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let slug = match slug.trim_matches('-') { "" => "theme", s => s };
        t.id = was.unwrap_or_else(|| (1..).map(|i| if i == 1 { slug.to_owned() } else { format!("{slug}-{i}") }).find(|id| self.themed(id).is_none()).unwrap_or_default());
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.save_theme(&t)) { self.say(format!("Couldn't save the theme: {e}")); return None; }
        let id = t.id.clone();
        self.themes.retain(|x| x.id != id);
        self.themes.push(t);
        self.themes.sort_by_key(|t| t.name.to_lowercase());
        Some(id)
    }

    fn keep_draft(&mut self) {
        let Some(d) = self.drafted() else { return };
        let (t, was) = (Theme { name: d.name.text.trim().to_owned(), ..d.theme.clone() }, d.was.clone());
        if let Some(id) = self.keep(t, was) {
            if let Some(s) = &mut self.settings { s.draft = None; }
            self.wear(&id);
            let name = self.themed(&id).map(|t| t.name.clone()).unwrap_or_default();
            self.say(format!("{name} is saved and in use."));
        }
    }

    fn drop_theme(&mut self, id: &str) {
        let Some(name) = self.themed(id).map(|t| t.name.clone()) else { return };
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.delete_theme(id)) { self.say(format!("Couldn't delete {name}: {e}")); return; }
        self.themes.retain(|t| t.id != id && !t.id.starts_with(&format!("{id}#")));
        self.prefer(|p| {
            if p.night == id { p.night = DARK.into(); }
            if p.day == id { p.day = LIGHT.into(); }
        });
        self.say(format!("{name} moved to the deleted folder."));
    }

    pub fn bring_in(&mut self, src: &str, name: &str) {
        match Theme::read(src, name) {
            Ok(v) => {
                let names: Vec<String> = v.iter().map(|t| t.name.clone()).collect();
                let ids: Vec<String> = v.into_iter().filter_map(|t| self.keep(t, None)).collect();
                for id in ids.iter().rev() { self.wear(id); }
                if !ids.is_empty() { self.say(format!("Added {}.", names.join(" and "))); }
            }
            Err(e) => self.say(format!("That isn't a theme: {e}.")),
        }
    }
}

// Pieces.

const H1: TextStyle = TextStyle::new(22.0, 650.0).lh(30.0).tracking(-0.3);
pub const H2: TextStyle = TextStyle::new(14.0, 620.0).lh(20.0);

pub fn head(t: &str, about: &str, l: &Look) -> El {
    let v = col().w_full().pt(26.0).pb(8.0).gap(2.0).child(text(t.to_owned()).font(H2).color(l.text));
    if about.is_empty() { v } else { v.child(text(about.to_owned()).font(TextStyle::new(13.0, 420.0).lh(18.0)).color(l.muted).wrap()) }
}

/// A setting: what it is, what it does, and its control.
pub fn set(t: &str, about: &str, control: El, l: &Look) -> El {
    row().w_full().min_h(58.0).py(10.0).gap(24.0).items_center().border_bottom(l.edge)
        .child(col().grow(1.0).min_w(0.0).gap(1.0).child(text(t.to_owned()).font(UI).color(l.text)).child(text(about.to_owned()).font(SMALL).color(l.muted).wrap()))
        .child(control)
}

fn pick<T: Copy + PartialEq + 'static>(key: &str, name: &str, all: &[(T, &str)], now: T, wide: bool, l: &Look, f: impl Fn(&mut App, T) + Clone + 'static) -> El {
    let (vals, names): (Vec<T>, Vec<&str>) = all.iter().copied().unzip();
    // The maker's fill its column, so they line up.
    let c = SegmentedControl::new(&names, vals.iter().position(|v| *v == now)).key(key).label(name);
    if wide { c.width(Some(W)) } else { c.fit() }
        .on_pick(move |s: &mut App, i, _: &mut Tx| f(s, vals[i])).build(&l.k)
}

pub fn button(key: &str, i: &'static Icon, name: &str, l: &Look) -> El {
    row().key(key.to_owned()).role("button").label(name.to_owned()).h(32.0).px(11.0).gap(7.0).items_center().radius(l.r(7.0)).fill(l.text.alpha(0.06)).hover(l.text.alpha(0.08))
        .press_scale(0.98).keyboard_focus_only().child(glyph(i, 16.0, l.muted)).child(text(name.to_owned()).font(UI).color(l.text))
}

fn mini(key: String, i: &'static Icon, name: &str, l: &Look) -> El {
    el().key(key).role("button").label(name.to_owned()).help(name.to_owned()).size(26.0, 26.0).center().radius(l.r(6.0)).fill(l.panel).border(1.0, l.edge).hover(l.text.alpha(0.10)).keyboard_focus_only()
        .child(glyph(i, 15.0, l.text))
}

/// A theme at a glance: its board, sidebar, page and inks.
fn thumb(t: &Theme) -> El {
    let l = &Look::new(t, Shapes::default());
    let bar = |w: f32, h: f32, c: Color| el().size(w, h).radius(h / 2.0).fill(c);
    let mut dots = row().gap(4.0).pt(3.0);
    for i in [Ink::Blue, Ink::Green, Ink::Orange, Ink::Red, Ink::Violet] { dots = dots.child(bar(7.0, 7.0, l.ink(i))); }
    row().w_full().h_full().fill(l.board)
        .child(col().w(38.0).h_full().fill(l.bar).border_right(l.edge).px(7.0).pt(11.0).gap(6.0).child(bar(20.0, 3.0, l.text)).child(bar(24.0, 3.0, l.muted)).child(bar(16.0, 3.0, l.muted)))
        .child(col().grow(1.0).h_full().px(9.0).pt(10.0).child(col().w_full().h_full().radius(3.0).fill(l.sheet).px(9.0).pt(9.0).gap(6.0)
            .child(bar(46.0, 5.0, l.text)).child(bar(72.0, 3.0, l.muted)).child(row().gap(5.0).child(bar(34.0, 3.0, l.accent)).child(bar(26.0, 3.0, l.muted))).child(dots)))
}

fn choice(s: &App, t: &Theme, l: &Look) -> El {
    let id = t.id.clone();
    let on = s.theme_for(t.dark()).id == id;
    let used = on && s.dark() == t.dark();
    let (a, b, c, d) = (id.clone(), id.clone(), t.clone(), t.clone());
    let mine = !t.built_in() && !id.contains('#');
    let mut acts = row().pin(None, Some(6.0), Some(6.0), None).gap(4.0).group_opacity(0.0, 1.0)
        .child(mini(format!("tune-{id}"), if mine { &EDIT } else { &PLUS }, if mine { "Change it" } else { "Make one from it" }, l).on_press(move |s: &mut App| s.draft(c.clone())))
        .child(mini(format!("copy-{id}"), &COPY, "Copy as JSON", l).on_press(move |s: &mut App, tx: &mut Tx| { tx.copy(d.json()); s.say(format!("{} is on the clipboard.", d.name)); }));
    if mine { acts = acts.child(mini(format!("drop-{id}"), &TRASH, "Delete", l).on_press(move |s: &mut App| s.drop_theme(&b))); }
    let seen = t.clone();
    let face = memo(format!("thumb-{id}"), format!("{}{:?}{}{}", t.canvas, t.colors, t.accent, t.contrast), move || thumb(&seen));
    col().key(format!("theme-{id}")).role("radio").label(t.name.clone()).checked(on).w(164.0).gap(6.0).hover_group().keyboard_focus_only()
        .on_press(move |s: &mut App| { s.wear(&a); s.say(""); })
        .child(el().w_full().h(98.0).padding(3.0).radius(l.r(10.0)).border(if on { 2.0 } else { 1.0 }, if on { l.accent } else { l.edge })
            .child(el().w_full().h_full().radius(l.r(7.0)).clip_rounded(l.r(7.0)).child(face)).child(acts))
        .child(row().w_full().px(3.0).gap(6.0).items_center().child(text(t.name.clone()).font(UI).color(if on { l.text } else { l.muted }).truncate())
            .child(text(if used { "in use" } else { "" }).font(SMALL).color(l.accent)))
}

fn looks(s: &App, l: &Look) -> El {
    let p = &s.prefs;
    let side = if p.system { 0 } else if p.light { 1 } else { 2 };
    let mut v = col().w_full()
        .child(set("Light or dark", "Follow the system, or stay on one side.", pick("mode", "Light or dark", &[(0, "System"), (1, "Light"), (2, "Dark")], side, false, l, |s, m| {
            let dark = s.dark();
            s.prefer(|p| { p.system = m == 0; p.light = if m == 0 { !dark } else { m == 1 }; });
        }), l));
    let tools = row().w_full().pt(22.0).gap(8.0).flex_wrap()
        .child(button("make-theme", &DICE, "Make a theme", l).on_press(make))
        .child(button("import-theme", &IMPORT, "Import file", l).on_press(|_: &mut App, tx: &mut Tx| {
            let o = FileDialogOptions { title: "Open a theme".into(), filters: vec![("Themes".into(), vec!["json".into(), "toml".into()])], ..Default::default() };
            tx.open_file(o, |s: &mut App, got, _: &mut Tx| match got {
                Ok(Some(path)) => {
                    let stem = |p: &Path| p.file_stem().and_then(|n| n.to_str()).unwrap_or("Theme").to_owned();
                    // Omarchy's are all called colors.toml, in a folder with the theme's name.
                    let name = if stem(&path) == "colors" { path.parent().map_or_else(|| stem(&path), stem) } else { stem(&path) };
                    match std::fs::read_to_string(&path) { Ok(t) => s.bring_in(&t, &name), Err(e) => s.say(format!("Can't read {}: {e}", path.display())) }
                }
                Ok(None) => {}
                Err(e) => s.say(format!("Can't open files here: {e}")),
            });
        }))
        .child(button("paste-theme", &COPY, "Paste", l).help("A theme's JSON from here or T3 Code, or an Omarchy colors.toml").on_press(|_: &mut App, tx: &mut Tx| tx.read_clipboard(|s: &mut App, c, _| s.bring_in(c.text(), "Pasted"))));
    v = v.child(tools);
    for (dark, name) in [(true, "Dark themes"), (false, "Light themes")] {
        let mut grid = row().w_full().flex_wrap().gap(14.0).pt(4.0);
        for t in s.desktop.iter().chain(&s.themes).chain(built()).filter(|t| t.dark() == dark) { grid = grid.child(choice(s, t, l)); }
        v = v.child(head(name, if dark { "The one picked is worn whenever Pentine is dark." } else { "The one picked is worn whenever Pentine is light." }, l)).child(grid);
    }
    v.child(head("Type", "Each font is shown in itself. Nine come with Pentine, and any installed here can be used.", l))
        .child(set("Text on the page", "What notes are read in.", fonts::button(s, Slot::Words, l), l))
        .child(set("Headings", "On the page and in slides.", fonts::button(s, Slot::Heads, l), l))
        .child(set("The app", "Menus, bars and labels on the board.", fonts::button(s, Slot::App, l), l))
        .child(set("Code", "Code, LaTeX source and numbers.", fonts::button(s, Slot::Code, l), l))
        .child(set("Text size", "Of what's written on the page.", pick("size", "Text size", &[(13.0, "Tiny"), (14.0, "Small"), (15.0, "Normal"), (17.0, "Large"), (19.0, "Larger"), (22.0, "Huge")], p.size, false, l, |s, z| { s.prefer(|p| p.size = z); s.settling.set(3); }), l))
        .child(set("Line spacing", "How much air there is between lines.", pick("lead", "Line spacing", &[(1.35, "Tight"), (1.5, "Normal"), (1.7, "Open"), (2.0, "Double")], p.lead, false, l, |s, z| { s.prefer(|p| p.lead = z); s.settling.set(3); }), l))
        .child(head("Shape", "", l))
        .child(set("Corners", "How round panels, buttons and notes are.", pick("round", "Corners", &[(0.0, "Square"), (1.0, "Soft"), (1.7, "Round")], p.round, false, l, |s, r| s.prefer(|p| p.round = r)), l))
        .child(set("Boxes round graphs and tables", "Off, they sit straight on the page like everything else.", Switch::new(p.boxed).label("Boxes round graphs and tables").hide_label().key("boxed").on_toggle(|s: &mut App| s.prefer(|p| p.boxed = !p.boxed)).build(&l.k), l))
        .child(set("Window size", "Everything in it, bars and buttons too.", pick("scale", "Window size", &[(0.8, "80%"), (0.9, "90%"), (1.0, "100%"), (1.1, "110%"), (1.25, "125%"), (1.5, "150%")], p.scale, false, l, |s, z| s.prefer(|p| p.scale = z)), l))
}

fn pages(s: &App, l: &Look) -> El {
    let p = &s.prefs;
    let mut papers = row().gap(8.0);
    for q in Paper::ALL {
        let on = p.paper == q;
        papers = papers.child(col().key(format!("new-{}", q.name())).role("radio").label(q.name()).checked(on).w(74.0).gap(4.0).items_center().keyboard_focus_only().on_press(move |s: &mut App| s.prefer(|p| p.paper = q))
            .child(el().w_full().h(52.0).radius(l.r(6.0)).fill(l.sheet).border(if on { 1.5 } else { 1.0 }, if on { l.accent } else { l.edge }).clip_rounded(l.r(6.0)).shape(swatch(q, l)))
            .child(text(q.name()).font(SMALL).color(if on { l.text } else { l.muted })));
    }
    let widths: Vec<([f32; 2], &str)> = WIDTHS.iter().map(|(n, w, m)| ([*w, *m], *n)).collect();
    let flag = |key: &str, name: &str, on: bool, f: fn(&mut Prefs)| Switch::new(on).label(name).hide_label().key(key).on_toggle(move |s: &mut App| s.prefer(f)).build(&l.k);
    col().w_full()
        .child(set("Paper for new pages", "A page's own can change from its header.", papers, l))
        .child(set("Width for new pages", "With margins to suit.", pick("new-width", "Width for new pages", &widths, p.page, false, l, |s, w| s.prefer(|p| p.page = w)), l))
        .child(set("Rulers", "Along the top and left. Margins and guides are dragged from them.", flag("set-rulers", "Rulers", p.rulers, |p| p.rulers = !p.rulers), l))
        .child(set("Measure in", "What the rulers count.", pick("set-unit", "Measure in", &[(Unit::Cm, "cm"), (Unit::In, "in"), (Unit::Px, "px")], p.unit, false, l, |s, u| s.prefer(|p| p.unit = u)), l))
        .child(set("Headings in the sidebar", "The open page's, to jump between.", flag("set-outline", "Headings in the sidebar", p.outline, |p| p.outline = !p.outline), l))
}

fn review(s: &App, l: &Look) -> El {
    let (all, mine) = (crate::srs::telling(&crate::store::histories(&s.reviews)), !s.prefs.recall.is_empty());
    let about = if all < crate::srs::ENOUGH {
        format!("How fast I forget is worked out from my own answers once there are enough. {all} of the {} needed so far, counting cards seen again after a day or more.", crate::srs::ENOUGH)
    } else if mine { format!("It's fitted to my own answers. There are {all} to go on now.") } else { format!("Works out how fast I forget from my own {all} answers, in place of what's usual. It's kept only if it guesses answers it hasn't seen better.") };
    let mut fit = row().gap(8.0);
    if mine { fit = fit.child(button("fit-usual", &UNDO, "Use the usual", l).on_press(|s: &mut App| { s.prefer(|p| p.recall.clear()); s.say("Back to what's usual."); })); }
    if all >= crate::srs::ENOUGH { fit = fit.child(button("fit-me", &DICE, "Fit to me", l).on_press(|s: &mut App| s.fit_memory())); }
    let keep = (s.prefs.keep * 100.0).round() as u32;
    let much = [(80, "80%"), (85, "85%"), (90, "90%"), (93, "93%"), (95, "95%"), (97, "97%")];
    col().w_full()
        .child(set("How much to remember", "The share of cards I still know when they come round. 97% takes about three times the reviews of 90%.", pick("keep", "How much to remember", &much, keep, false, l, |s, v| s.prefer(|p| p.keep = v as f32 / 100.0)), l))
        .child(set("New cards a day", "How many never seen before come up when every page is reviewed. A page on its own always brings all of its cards.", pick("fresh", "New cards a day", &[(5, "5"), (10, "10"), (20, "20"), (50, "50"), (100, "100"), (0, "All")], s.prefs.fresh, false, l, |s, v| s.prefer(|p| p.fresh = v)), l))
        .child(set("Fitted to me", &about, fit, l))
        .child(set("Anki", "Cards come in from its .apkg and .colpkg files and go out as one, with pictures, due dates and past answers.", row().gap(8.0)
            .child(button("anki-in", &PLUS, "Bring in", l).on_press(|s: &mut App, tx: &mut Tx| { s.settings = None; s.choose_anki(tx); }))
            .child(button("anki-out", &DOWN, "Save all", l).on_press(|s: &mut App| { s.settings = None; s.keep_anki(true); })), l))
        .child(text("Cards are timed with FSRS. A change here is used from each card's next answer on.").font(SMALL).color(l.muted).pt(10.0))
}

impl App {
    /// Fits the timing of cards to my answers, on the side.
    fn fit_memory(&mut self) {
        let all = crate::store::histories(&self.reviews);
        self.say("Working it out");
        self.links.wire.aside(move |say| say(crate::web::News::Fitted(crate::srs::fit(&all))));
    }

    pub fn fitted(&mut self, f: Option<crate::srs::Fit>) {
        let t = match f {
            Some(f) => { self.prefer(|p| p.recall = f.w.to_vec()); format!("Fitted. It guesses {:.1}% better on cards it was tested on.", (1.0 - f.mine / f.usual) * 100.0) }
            None => "What's usual already guesses my answers at least as well, so that stays.".to_owned(),
        };
        if self.settings.is_some() { self.say(t) } else { self.tell_me(t) }
    }
}

const KEY_LIST: [(&str, &[(&str, &str)]); 6] = [
    ("Text", &[("Pick words, across paragraphs too", "Drag"), ("A word, a paragraph", "Click 2, click 3"), ("This block, then the whole page", "Ctrl A"), ("Block by block", "Shift click, Shift Up/Down"), ("Bold, italic, code", "Ctrl B  I  E"), ("Move a block", "Alt Up/Down"), ("Find and replace", "Ctrl F, Ctrl H"), ("Link to a page", "[["), ("Next cell of a table", "Tab"), ("The cell below", "Enter")]),
    ("Anywhere", &[("Search, or do anything by name", "Ctrl K"), ("New page", "Ctrl N"), ("Settings", "Ctrl ,"), ("Blocks: maths, charts, tables, diagrams", "B"), ("Sidebar", "Ctrl B"), ("Map of linked pages", "G"), ("Record sound, or stop", "J"), ("Back from a link", "Alt Left"), ("Undo", "Ctrl Z"), ("Redo", "Ctrl Shift Z"), ("Save now", "Ctrl S")]),
    ("Getting about", &[("Zoom", "Ctrl wheel, Ctrl + and -"), ("Zoom to 100%", "Ctrl 0"), ("Whole window bigger or smaller", "Ctrl Alt + and -"), ("Everything in view", "Shift 1"), ("Back to the page", "Home"), ("Pan", "Space drag"), ("Rulers", "Shift R")]),
    ("Presenting", &[("Present the page", "F5"), ("From what's in view", "Shift F5"), ("Next, back", "Space, arrows"), ("Laser", "L"), ("Draw on the slide", "D"), ("Notes, next slide, clock", "P"), ("Every slide", "O"), ("Black or white screen", "B, W")]),
    ("Videos, pictures and websites", &[("Add one", "U"), ("Play or pause", "Space, K"), ("Five seconds back or on", "Left, Right"), ("Ten seconds back or on", "J, L"), ("Louder, quieter, mute", "Up, Down, M"), ("Full screen", "F"), ("A frame at a time", ",  ."), ("Slower, faster", "<  >"), ("To a tenth of the way", "0 to 9"), ("Paste a link as words", "Ctrl Shift V")]),
    ("With something picked", &[("Edit it", "Enter"), ("Duplicate", "Ctrl D"), ("Group", "Ctrl G"), ("To the front, to the back", "]  ["), ("Nudge", "Arrows"), ("Workflow, or text into one", "Shift F"), ("Tidy up the workflow", "Shift T"), ("Insert into the text", "/")]),
];

fn keys(l: &Look) -> El {
    let line = |name: &str, key: &str| row().w_full().h(34.0).items_center().border_bottom(l.edge).child(text(name.to_owned()).font(UI).color(l.text).grow(1.0)).child(text(key.to_owned()).font(SMALL.mono()).color(l.muted));
    let mut v = col().w_full();
    for (name, all) in KEY_LIST {
        v = v.child(text(name).font(H2).color(l.text).pt(24.0).pb(4.0));
        for (n, k) in all { v = v.child(line(n, k)); }
    }
    v = v.child(text("Tools").font(H2).color(l.text).pt(24.0).pb(4.0));
    for (_, _, t) in TOOLS { if let Some((n, k)) = t.split_once("  ") { v = v.child(line(n, k)); } }
    v
}

fn data(s: &App, l: &Look) -> El {
    let Some(root) = s.store.as_ref().map(|s| s.root().to_owned()) else { return text("Nothing is being saved in this run.").font(UI).color(l.muted) };
    let show = |key: &str, sub: &'static str| button(key, &FOLDER, "Open folder", l).on_press({
        let at = root.join(sub);
        move |s: &mut App, tx: &mut Tx| if let Err(e) = tx.open_path(&at) { s.say(format!("Can't open {}: {e}", at.display())) }
    });
    let (n, c) = (s.pages.len(), s.scheds(None).len());
    let (films, bytes) = s.store.as_ref().map_or((0, 0), |s| s.films_size());
    // Read from disk, so only when the list opens or something goes back.
    let gone = s.settings.as_ref().map(|x| x.gone.clone()).unwrap_or_default();
    let mut bin = col().w_full().pb(8.0);
    for (when, id, name) in gone.iter().take(30) {
        let id = *id;
        bin = bin.child(row().w_full().h(38.0).pl(12.0).gap(12.0).items_center().child(text(name.clone()).font(UI).color(l.text).grow(1.0).min_w(0.0).truncate())
            .child(text(crate::side::ago(*when, now_ms())).font(SMALL).color(l.muted)).child(button(&format!("undelete-{id}"), &UNDO, "Bring back", l).on_press(move |s: &mut App| { s.undelete(id); s.read_gone(); })));
    }
    if gone.len() > 30 { bin = bin.child(text(format!("{} more in the folder", gone.len() - 30)).font(SMALL).color(l.muted).pl(12.0)); }
    col().w_full().child(crate::sync::settings(s, l))
        .child(set("Pages", &format!("{n} pages with {c} flashcards, a JSON file each, saved half a second after a change. In {}", root.display()), show("open-root", ""), l))
        .child(set("Themes", "A theme file dropped in here shows up the next time Pentine starts.", show("open-themes", "themes"), l))
        .child(set("Videos from the web", "How sharp they are. Each is copied in while it plays, so it can be jumped about in and plays again at once.",
            pick("film-lines", "Quality", &crate::film::LINES.map(|n| (n, match n { 1080 => "1080p", 720 => "720p", 480 => "480p", _ => "360p" })), s.prefs.film, false, l, |s, n| s.prefer(|p| p.film = n)), l))
        .child(set("Copies of videos", &format!("{films} {}, {:.1} GB. Past 6 GB the ones watched longest ago go.", if films == 1 { "copy" } else { "copies" }, bytes as f64 / f64::from(1 << 30)),
            button("clear-films", &TRASH, "Clear", l).on_press(|s: &mut App| { if let Some(st) = &s.store { st.clear_films(); } s.say("The copies are gone. They come back when a video is played."); }), l))
        .child(set("Markdown", "Bring in notes from Obsidian or any other app, or save every page as a file for one.", row().gap(8.0)
            .child(button("md-in", &PLUS, "Bring in", l).on_press(|s: &mut App, tx: &mut Tx| { s.settings = None; s.choose_pages(tx); }))
            .child(button("md-out", &DOWN, "Save all", l).on_press(|s: &mut App| { s.save_markdown(true); if let Some((t, _)) = s.said.take() { s.say(t); } })), l))
        .child(set("Deleted", "Deleted pages and themes are moved here and stay until I clear them out.", show("open-deleted", "deleted"), l)).child(bin)
        .child(set("Agents", "Lets Claude Code read, see and draw on these pages. Paste the command in a terminal. `pentine mcp --config` has it for others.", button("copy-mcp", &COPY, "Copy command", l).on_press(|s: &mut App, tx: &mut Tx| match std::env::current_exe() {
            Ok(exe) => { tx.copy(format!("claude mcp add pentine -- '{}' mcp", exe.display())); s.say("The command is copied."); }
            Err(e) => s.say(format!("Can't find where Pentine is: {e}")),
        }), l))
}

// The maker.

/// A slider over the colours it goes through.
fn slide(key: &'static str, name: &str, i: usize, now: Lch, l: &Look) -> El {
    let at = |v: f32| { let mut c = now; c[i] = v * REACH[i]; from_lch(c) };
    let stops: Vec<(f32, Color)> = (0..=16).map(|k| k as f32 / 16.0).map(|v| (v, at(v))).collect();
    let v = (now[i] / REACH[i]).clamp(0.0, 1.0);
    let said = match i { 0 => format!("{:.0}%", now[0] * 100.0), 1 => format!("{:.0}%", v * 100.0), _ => format!("{:.0}\u{b0}", now[2]) };
    col().w(W).gap(3.0).child(row().w_full().child(text(name.to_owned()).font(SMALL).color(l.muted).grow(1.0)).child(text(said).font(SMALL).color(l.muted)))
        .child(el().key(key).role("slider").label(name.to_owned()).size(W, 20.0).on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let Some(mut c) = s.drafted().map(|d| d.lch) else { return };
            c[i] = (d.x / W).clamp(0.0, 1.0) * REACH[i];
            s.tune(c);
            tx.instant();
        })
            .child(el().absolute(0.0, 5.0).size(W, 10.0).radius(5.0).linear_gradient(FRAC_PI_2, stops).border(1.0, l.edge))
            .child(el().absolute(v * (W - 16.0), 2.0).size(16.0, 16.0).radius(8.0).fill(from_lch(now)).border(2.5, Color::WHITE).shadow(1.0, 4.0, Color::BLACK.alpha(0.45))))
}

fn maker(d: &Draft, said: &str, l: &Look, trail: f32) -> El {
    let t = &d.theme;
    let small = |t: &str| text(t.to_owned()).font(SMALL).color(l.muted);
    let mut swatches = row().w(W).flex_wrap().gap(2.0);
    for (i, (role, name)) in ROLES.iter().enumerate() {
        let (on, own) = (d.role == i, i < 2 || t.colors.contains_key(*role));
        swatches = swatches.child(row().key(format!("role-{role}")).role("radio").label(*name).checked(on).w(102.0).h(30.0).px(6.0).gap(7.0).items_center().radius(l.r(6.0)).keyboard_focus_only()
            .fill(if on { l.text.alpha(0.10) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.06)).on_press(move |s: &mut App| s.aim_role(i))
            .child(el().size(16.0, 16.0).radius(8.0).fill(l.role(role)).border(1.0, l.text.alpha(0.25)))
            .child(text(*name).font(SMALL).color(if own { l.text } else { l.muted }).truncate()));
    }
    let role = ROLES[d.role].0;
    let mut code = row().w(W).gap(8.0).items_center()
        .child(text_input(&d.code, MONO).key("colour-code").label("Colour code").single_line().w(110.0).h(32.0).px(10.0).py(6.0).radius(l.r(7.0)).fill(l.text.alpha(0.06)).color(l.text).caret(l.accent, l.accent.alpha(0.28))
            .on_edit_opt(|s: &mut App| s.drafted().map(|d| &mut d.code))
            .on_input_change(|s: &mut App, _| if let Some(d) = s.drafted() {
                let t = d.code.text.trim();
                if let Some(c) = hex(t).or_else(|| hex(&format!("#{t}"))) { d.theme.put(ROLES[d.role].0, c); d.lch = lch(c); }
            }));
    if d.role > 1 {
        code = code.child(if t.colors.contains_key(role) {
            button("role-reset", &UNDO, "Work it out", l).on_press(|s: &mut App| if let Some(d) = s.drafted() { let i = d.role; d.theme.colors.remove(ROLES[i].0); s.aim_role(i); })
        } else { small("Worked out from the board and accent") });
    }
    let amount = |key: &'static str, name: &str, v: f32, most: f32, f: fn(&mut Theme, f32)| row().w(W).items_center().child(text(name.to_owned()).font(UI).color(l.text).grow(1.0))
        .child(Slider::new(key, v / most).label(name).hide_label().on_change(move |s: &mut App, v: f32, _| { if let Some(d) = s.drafted() { f(&mut d.theme, v * most); } }).build(&l.k));

    let mut again = row().w(W).gap(8.0).child(row().key("shuffle").role("button").label("Shuffle").h(36.0).grow(1.0).gap(8.0).center().radius(l.r(8.0)).fill(l.accent).hover(l.on_accent.alpha(0.12)).press_scale(0.98).keyboard_focus_only()
        .on_press(|s: &mut App| s.shuffle(None)).child(glyph(&DICE, 17.0, l.on_accent)).child(text("Shuffle").font(TextStyle::new(13.0, 600.0).lh(18.0)).color(l.on_accent)));
    if !d.before.is_empty() {
        again = again.child(el().key("shuffle-back").role("button").label("The one before").help("The one before").size(36.0, 36.0).center().radius(l.r(8.0)).fill(l.text.alpha(0.06)).hover(l.text.alpha(0.08)).keyboard_focus_only().child(glyph(&UNDO, 17.0, l.text))
            .on_press(|s: &mut App| { if let Some(d) = s.drafted() && let Some(t) = d.before.pop() { d.name = TextEdit::new(t.name.clone()); d.theme = t; } s.aim_role(1); }));
    }
    let controls = col().w(W).gap(12.0).pb(28.0)
        .child(again)
        .child(pick("draft-side", "Light or dark", &[(true, "Dark"), (false, "Light")], t.dark(), true, l, |s, d| s.turn_over(d)))
        .child(pick("harmony", "How the hues go together", &Harmony::ALL.map(|h| (h, h.name())), d.how, true, l, |s, h| { if let Some(d) = s.drafted() { d.how = h; } s.shuffle(None); }))
        .child(button("from-picture", &PICTURE, "Take colours from a picture", l).on_press(|_: &mut App, tx: &mut Tx| {
            let o = FileDialogOptions { title: "Take colours from a picture".into(), filters: vec![("Pictures".into(), ["png", "jpg", "jpeg", "webp", "gif", "bmp"].map(String::from).to_vec())], ..Default::default() };
            tx.open_file(o, |s: &mut App, got, _: &mut Tx| match got { Ok(Some(p)) => s.picture(&p), Ok(None) => {}, Err(e) => s.say(format!("Can't open files here: {e}")) });
        }))
        .child(text("Colours").font(H2).color(l.text).pt(8.0)).child(swatches)
        .child(slide("hue", "Hue", 2, d.lch, l)).child(slide("chroma", "Colour", 1, d.lch, l)).child(slide("light", "Lightness", 0, d.lch, l)).child(code)
        .child(text("Strength").font(H2).color(l.text).pt(8.0))
        .child(amount("contrast", "Contrast", t.contrast, 1.0, |t, v| t.contrast = v)).child(amount("vivid", "Inks", t.vivid, 1.6, |t, v| t.vivid = v));
    let top = row().w_full().h(56.0).pl(20.0).pr(20.0 + trail).gap(8.0).items_center().border_bottom(l.edge).window_drag()
        .child(text_input(&d.name, H2).key("theme-name").label("Theme name").single_line().w(260.0).h(34.0).px(10.0).py(7.0).radius(l.r(7.0)).fill(l.text.alpha(0.05)).color(l.text).caret(l.accent, l.accent.alpha(0.28)).placeholder("Name it", l.faint)
            .on_edit_opt(|s: &mut App| s.drafted().map(|d| &mut d.name)))
        .child(text(said.to_owned()).font(SMALL).color(l.muted).grow(1.0).min_w(0.0).truncate())
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(back).build(&l.k).key("draft-cancel"))
        .child(Button::new(if d.was.is_some() { "Save" } else { "Save theme" }).variant(ButtonVariant::Contrast).on_press(|s: &mut App| s.keep_draft()).build(&l.k).key("draft-save"));
    let scroll = |key: &str| col().key(key.to_owned()).h_full().min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
    col().h_full().grow(1.0).min_w(0.0).fill(l.board).child(top).child(row().w_full().grow(1.0).min_h(0.0)
        .child(scroll("maker").w(W + 44.0).pl(20.0).pt(18.0).child(controls))
        .child(scroll("maker-page").grow(1.0).min_w(0.0).px(20.0).pt(18.0).child(sample(l))))
}

/// A page with a bit of everything on it, to see a theme by.
fn sample(l: &Look) -> El {
    memo("sample", (l.version, math::version("sample")), || math::collect("sample", || {
        let plot = Shape::new(Kind::Plot { src: "y = 2 sin(x)\ny = x^2 / 4 - 2\narea(2 sin(x), 0, 3.14)\n(a, 2 sin(a))\na = 1".into(), view: None }, 0.0, 0.0, 460.0, 290.0, Style::default());
        let rows = [["Topic", "Hours", "Done"], ["Limits", "4", "100%"], ["Series", "6.5", "40%"], ["Total", "=SUM(B2:B3)", ""]];
        let cells: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| (*c).to_owned()).collect()).collect();
        let cols = vec![120.0, 100.0, 100.0];
        let [w, h] = grid::size(&cols, &cells);
        let table = Shape::new(Kind::Sheet { name: "Hours".into(), cols, cells }, 0.0, 0.0, w, h, Style::default());
        let note = |i: Ink, t: &str| col().w(148.0).padding(12.0).radius(l.r(6.0)).fill(l.tint(i)).child(md(l, t, 14.0, l.text, 1.0).build(&l.k));
        let words = "The slope of $x^2$ at a point is $2x$. **Bold**, *italic*, `code` and [a link](https://example.com) read like this.\n\n> A quote sits a step back.";
        col().w_full().max_w(620.0).radius(l.r(8.0)).fill(l.sheet).border(1.0, l.edge).px(44.0).py(34.0).gap(12.0)
            .child(text("How it reads").font(TextStyle::new(28.0, 680.0).lh(36.0).tracking(-0.5)).color(l.text))
            .child(md(l, words, l.shapes.size, l.text, 1.0).build(&l.k))
            .child(graph::draw(l, &plot))
            .child(row().gap(10.0).child(note(Ink::Yellow, "A note in yellow")).child(note(Ink::Blue, "One in blue")).child(note(Ink::Violet, "And violet")))
            .child(grid::draw(l, &table))
    }))
}

pub fn view(s: &App, l: &Look, wide: f32, insets: rune::ChromeInsets) -> Option<El> {
    let st = s.settings.as_ref()?;
    let said = st.said.clone().unwrap_or_default();
    let lead = if insets.leading > 0.0 { insets.leading + 4.0 } else { 0.0 };
    let mut nav = col().w(s.prefs.width.min(260.0)).h_full().fill(l.bar).border_right(l.edge).px(8.0).gap(1.0)
        .child(row().w_full().h(BAR).pl(lead).items_center().window_drag().child(row().key("settings-back").role("button").label("Back").h(30.0).pl(4.0).pr(10.0).gap(4.0).items_center().radius(l.r(6.0)).hover(l.text.alpha(0.06)).keyboard_focus_only()
            .on_press(|s: &mut App| if crate::studio::leave(s) { s.settings = None; }).child(glyph(&BACK, 17.0, l.muted)).child(text("Back").font(UI).color(l.muted))));
    for (t, i, name) in TABS {
        let on = st.tab == t;
        nav = nav.child(row().key(format!("tab-{name}")).role("tab").label(name).checked(on).w_full().h(32.0).px(8.0).gap(9.0).items_center().radius(l.r(6.0)).keyboard_focus_only()
            .fill(if on { l.text.alpha(0.08) } else { Color::TRANSPARENT }).hover(l.text.alpha(0.05))
            .on_press(move |s: &mut App| if crate::studio::leave(s) && let Some(s) = &mut s.settings { s.tab = t; s.draft = None; s.said = None; })
            .child(glyph(i, 16.0, if on { l.text } else { l.muted })).child(text(name).font(UI).color(if on { l.text } else { l.text.alpha(0.82) })));
    }
    let root = row().key("settings").w_full().h_full().child(nav);
    if let Some(d) = &st.draft { return Some(root.child(maker(d, &said, l, insets.trailing))); }
    if let Some(d) = &st.studio { return Some(root.child(crate::studio::view(s, d, &said, l, wide - s.prefs.width.min(260.0), insets.trailing))); }
    let name = TABS.iter().find(|t| t.0 == st.tab).map_or("", |t| t.2);
    let body = match st.tab { Tab::Looks => looks(s, l), Tab::Pages => pages(s, l), Tab::Review => review(s, l), Tab::Plugins => crate::studio::list(s, l), Tab::Keys => keys(l), Tab::Data => data(s, l) };
    Some(root.child(col().key(format!("settings-{name}")).h_full().grow(1.0).min_w(0.0).fill(l.board).scroll(ScrollSpec { stick_bottom: false }).items_center().px(32.0)
        .child(col().w_full().max_w(700.0).pt(34.0).pb(60.0)
            .child(row().w_full().pb(10.0).gap(16.0).items_center().child(text(name).font(H1).color(l.text)).child(text(said).font(UI).color(l.muted).grow(1.0).min_w(0.0).truncate()))
            .child(body))))
}
