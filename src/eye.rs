//! Pictures of a page or a view of the tasks, drawn without a window, for an agent to look at.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::Pixels;
use serde_json::Value;

use crate::agent::page_at;
use crate::app::App;
use crate::geom::Rect;
use crate::kanban::Mode;
use crate::model::*;
use crate::store::Store;

/// Keeps the graphics device between pictures: the first takes most of a second, the rest don't.
#[derive(Default)]
pub struct Eye { gpu: Option<Arc<rune::Gpu>> }

pub struct Seen { pub png: Vec<u8>, pub about: String }

/// How long nothing has to come in before nothing more is expected.
const QUIET: Duration = Duration::from_millis(160);

/// The most of a page one picture tries to show before it's better to look at a part.
const MOST: P = [2200.0, 2600.0];

impl Eye {
    pub fn see(&mut self, store: &Store, a: &Value) -> Result<Seen, String> {
        let mut app = crate::app_from(store)?;
        app.store = Some(store.clone());
        let view = a["view"].as_str().unwrap_or("page");
        if let Some(dark) = a["dark"].as_bool() { (app.prefs.light, app.prefs.system) = (!dark, false); }
        let mut size = [1400.0, 900.0];
        for (k, i) in [("width", 0), ("height", 1)] { if let Some(v) = a[k].as_f64() { size[i] = (v as f32).clamp(300.0, 3000.0); } }
        app.bare = true;
        if view == "slides" { return self.slides(app, a, true).map(|mut v| v.remove(0)); }
        let mode = match view { "page" => None, "tasks" => Some(Mode::Lanes), "list" => Some(Mode::List), "calendar" => Some(Mode::Month), v => return Err(format!("“view” can be page, slides, tasks, list, calendar or window, not “{v}”")) };
        let i = page_at(&app, a.get("page"))?;
        app.open(i);
        app.fit_soon = false;
        app.page_mut().cam = Cam { x: 40.0, y: 40.0, z: 1.0 };
        if let Some(m) = mode { app.show_tasks(None); if let Some(t) = &mut app.tasks { t.mode = m; } }
        let ids: Vec<Id> = a["shapes"].as_array().into_iter().flatten().filter_map(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok())).collect();
        let dark = app.dark();
        let title = crate::side::title_of(app.page()).to_owned();

        let config = HeadlessStepperConfig::default().size(size[0], size[1]).dark(dark);
        let made = crate::spec().with_state(app);
        let mut st = match &self.gpu { Some(g) => HeadlessStepper::with_gpu(made, g.clone(), config), None => HeadlessStepper::new(made, config) }.map_err(|e| format!("Couldn't draw it: {e}"))?;
        self.gpu = Some(st.gpu().clone());
        settle(&mut st)?;
        let mut about = format!("The {view} view of my tasks.");
        if mode.is_none() {
            let (r, whole) = framed(st.state(), &ids, a)?;
            // A picture as tall as what's on it, so nothing's squeezed to fit.
            if a["width"].is_null() { size[0] = (r.w + 80.0).clamp(480.0, 1800.0); }
            if a["height"].is_null() { size[1] = ((r.h + 80.0) * (size[0] / (r.w + 80.0)).min(1.0)).clamp(320.0, 2000.0); }
            st.resize((size[0], size[1]), 1.0)?;
            let z = ((size[0] - 48.0) / r.w).min((size[1] - 48.0) / r.h).clamp(0.12, if ids.is_empty() { 1.0 } else { 2.0 });
            let cam = Cam { x: size[0] / 2.0 - (r.x + r.w / 2.0) * z, y: size[1] / 2.0 - (r.y + r.h / 2.0) * z, z };
            st.update(|s, _| { s.set_cam(cam); s.whole.set(2); });
            settle(&mut st)?;
            let v = st.state().visible();
            about = format!("“{title}”, x {:.0} to {:.0} and y {:.0} to {:.0}, at {:.0}%.{}", v.x, v.right(), v.y, v.bottom(), z * 100.0,
                if whole { "" } else { " There's more of it: give shapes, or x, y, w and h, to look at another part." });
        }
        let f = st.read_rgba_buffer()?;
        let px = Pixels::from_rgba(f.width, f.height, f.bytes);
        Ok(Seen { png: px.to_png().map_err(|e| e.to_string())?, about })
    }
}

impl Eye {
    /// A page's slides as pictures: one of them, or all.
    pub fn slides(&mut self, mut app: App, a: &Value, one: bool) -> Result<Vec<Seen>, String> {
        let i = page_at(&app, a.get("page"))?;
        app.bare = true;
        app.open(i);
        app.fit_soon = false;
        app.page_mut().cam = Cam { x: 40.0, y: 40.0, z: 1.0 };
        let title = crate::side::title_of(app.page()).to_owned();
        let config = HeadlessStepperConfig::default().size(1280.0, 720.0).dark(app.dark());
        let made = crate::spec().with_state(app);
        let mut st = match &self.gpu { Some(g) => HeadlessStepper::with_gpu(made, g.clone(), config), None => HeadlessStepper::new(made, config) }.map_err(|e| format!("Couldn't draw it: {e}"))?;
        self.gpu = Some(st.gpu().clone());
        settle(&mut st)?;
        let deck = st.state().deck();
        let n = deck.len();
        if n == 0 { return Err(format!("“{title}” has nothing on it to present")); }
        let at = a["slide"].as_u64().or_else(|| a["slide"].as_str()?.parse().ok()).unwrap_or(1) as usize;
        if one && !(1..=n).contains(&at) { return Err(format!("“{title}” has slides 1 to {n}")); }
        st.resize(crate::talk::SIZE.into(), a["scale"].as_f64().unwrap_or(1.0) as f32)?;
        st.update(|s, _| s.talk = Some(crate::talk::Talk::new(deck, at - 1)));
        let mut out = Vec::new();
        for i in if one { at - 1..at } else { 0..n } {
            st.update(|s, _| s.show_slide(i, 0));
            settle(&mut st)?;
            let f = st.read_rgba_buffer()?;
            let png = Pixels::from_rgba(f.width, f.height, f.bytes).to_png().map_err(|e| e.to_string())?;
            let s = &st.state().talk.as_ref().ok_or("The slides went away")?.slides[i];
            let mut about = format!("Slide {} of {n} of “{title}”.", i + 1);
            if s.steps > 0 { about += &format!(" It comes in over {} clicks; this is all of it.", s.steps); }
            if !s.notes.is_empty() { about += &format!(" Notes: {}", s.notes); }
            out.push(Seen { png, about });
        }
        Ok(out)
    }

    /// The slides as a PDF, a picture to a page.
    pub fn pdf(&mut self, store: &Store, a: &Value) -> Result<(Vec<u8>, usize), String> {
        let mut app = crate::app_from(store)?;
        app.store = Some(store.clone());
        if let Some(dark) = a["dark"].as_bool() { (app.prefs.light, app.prefs.system) = (!dark, false); }
        let mut a = a.clone();
        a["scale"] = serde_json::json!(2.0);
        let pages = self.slides(app, &a, false)?.iter().map(|s| jpeg(&s.png)).collect::<Result<Vec<_>, _>>()?;
        Ok((bound(&pages), pages.len()))
    }
}

fn jpeg(png: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut c = Command::new("ffmpeg").args(["-v", "error", "-f", "png_pipe", "-i", "pipe:0", "-q:v", "2", "-pix_fmt", "yuvj444p", "-f", "mjpeg", "pipe:1"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| "A PDF needs ffmpeg, which isn't installed")?;
    let mut to = c.stdin.take().ok_or("ffmpeg took nothing in")?;
    let png = png.to_vec();
    let feed = std::thread::spawn(move || { let _ = to.write_all(&png); });
    let out = c.wait_with_output().map_err(|e| e.to_string())?;
    let _ = feed.join();
    if out.stdout.is_empty() { return Err("ffmpeg couldn't turn a slide into a picture".into()); }
    Ok(out.stdout)
}

/// A PDF of JPEGs, each filling a page the shape of a slide.
fn bound(pages: &[Vec<u8>]) -> Vec<u8> {
    let [w, h] = crate::talk::SIZE.map(|v| v * 0.75);
    let px = crate::talk::SIZE.map(|v| v * 2.0);
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = Vec::new();
    let mut put = |out: &mut Vec<u8>, head: String, data: Option<&[u8]>| {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{head}\n", at.len()).into_bytes());
        if let Some(d) = data { out.extend(b"stream\n"); out.extend(d); out.extend(b"\nendstream\n"); }
        out.extend(b"endobj\n");
    };
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    put(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into(), None);
    put(&mut out, format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")), None);
    for (i, p) in pages.iter().enumerate() {
        let n = 3 + i * 3;
        put(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R /Resources << /XObject << /S {} 0 R >> >> >>", n + 1, n + 2), None);
        let draw = format!("{w} 0 0 {h} 0 0 cm /S Do");
        put(&mut out, format!("<< /Length {} >>", draw.len()), Some(draw.as_bytes()));
        put(&mut out, format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>", px[0], px[1], p.len()), Some(p));
    }
    let from = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).into_bytes());
    for a in &at { out.extend(format!("{a:010} 00000 n \n").into_bytes()); }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{from}\n%%EOF\n", at.len() + 1).into_bytes());
    out
}

/// The part of the board to show, and whether that's all of it.
fn framed(s: &App, ids: &[Id], a: &Value) -> Result<(Rect, bool), String> {
    if !ids.is_empty() {
        let r = ids.iter().filter_map(|id| s.get(*id)).map(|x| s.bounds(x)).reduce(Rect::union).ok_or("None of those shapes are on the page")?;
        return Ok((r.grow(28.0), true));
    }
    let n = |k: &str| a[k].as_f64().map(|v| v as f32);
    if let (Some(x), Some(y)) = (n("x"), n("y")) { return Ok((Rect::new(x, y, n("w").unwrap_or(1200.0).clamp(40.0, 8000.0), n("h").unwrap_or(900.0).clamp(40.0, 8000.0)), true)); }
    let c = s.page().column();
    // The page's sheet runs on past its words, which needn't show.
    let end = s.tops().and_then(|t| t.last().copied()).unwrap_or(c.y + 200.0);
    let all = s.page().shapes.iter().map(|x| s.bounds(x)).fold(Rect::new(c.x, c.y, c.w, end - c.y + 24.0), Rect::union);
    let r = Rect { w: all.w.min(MOST[0]), h: all.h.min(MOST[1]), ..all };
    Ok((r, r == all))
}

/// Frames until formulas and pictures have come in and nothing moves any more.
fn settle(st: &mut HeadlessStepper<App>) -> Result<(), String> {
    // Those are drawn on threads of their own, so a page with any gets real time to wait in.
    let slow = st.state().pages.iter().filter(|p| st.state().tasks.is_some() || p.id == st.state().page().id)
        .any(|p| p.note.contains(['$', '`']) || p.shapes.iter().any(|s| matches!(s.kind, Kind::Math { .. } | Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. }) || s.text().contains('$')));
    let (begun, mut moved) = (Instant::now(), Instant::now());
    for i in 0..1200 {
        st.step_by(1.0 / 60.0)?;
        let s = st.state();
        // Behind a view of the tasks the page isn't laid out, so it never comes to rest.
        if s.settling.get() > 0 || s.tasks.is_none() && s.talk.is_none() && (s.whole.get() > 0 || s.stale.get()) { moved = Instant::now(); }
        else if i > 6 && (!slow || moved.elapsed() > QUIET) { break; }
        if begun.elapsed() > Duration::from_secs(6) { break; }
        if slow { std::thread::sleep(Duration::from_millis(3)); }
    }
    Ok(())
}
