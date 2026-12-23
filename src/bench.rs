//! How long the app takes to answer, on a page far bigger than any of mine. Run with
//! `cargo test --release bench -- --ignored --nocapture`.

use std::rc::Rc;
use std::time::Instant;

use rune::{Env, Key, KeyEvent, Mods, Runtime, WheelEvent};

use crate::app::App;
use crate::model::*;
use crate::ui;

/// 200 paragraphs and `n` shapes of every kind round them.
pub fn big(n: usize) -> Page {
    let mut p = Page::new("Big");
    p.note = (0..200).map(|i| if i % 5 == 0 { format!("## Part {i}") } else { format!("Paragraph {i} with $x^{i}$ and **bold** words, long enough to wrap onto a second line of the page.") }).collect::<Vec<_>>().join("\n\n");
    for i in 0..n {
        let at = [900.0 + (i % 40) as f32 * 220.0, (i / 40) as f32 * 170.0];
        let kind = match i % 6 {
            0 => Kind::Note { src: format!("Note **{i}**") },
            1 => Kind::Geo { geo: Geo::Rect, label: format!("Box {i}") },
            2 => Kind::Text { src: format!("Words {i}") },
            3 => Kind::Draw { pts: (0..120).map(|k| [at[0] + k as f32, at[1] + (k as f32 * 0.2).sin() * 30.0]).collect(), marker: false },
            4 => Kind::Geo { geo: Geo::Ellipse, label: String::new() },
            _ => Kind::Card { front: format!("Q{i}"), back: format!("A{i}"), sched: Default::default() },
        };
        p.shapes.push(Rc::new(Shape::new(kind, at[0], at[1], 180.0, 110.0, Style::default())));
    }
    p
}

struct Run { rt: Runtime<App> }

impl Run {
    fn new(pages: Vec<Page>) -> Run {
        let mut rt = Runtime::new(App::new(pages, None), ui::view, (1920.0, 1080.0), Env { system_dark: true, scale: 1.0 });
        // As the app does once a page's math is drawn. Until then nothing on it shows or takes focus.
        rt.state.veil.set(None);
        for _ in 0..20 { rt.frame(0.05); rt.update(|s, _| { s.settle(); }); }
        Run { rt }
    }
    /// The middle and slowest of `n` goes, each with the frame that shows it.
    fn time(&mut self, what: &str, n: usize, mut f: impl FnMut(&mut Runtime<App>, usize)) {
        let views = self.rt.state.lens.views.get();
        let mut split = [0.0; 2];
        let mut v: Vec<f64> = (0..n).map(|i| {
            let t = Instant::now();
            f(&mut self.rt, i);
            split[0] += t.elapsed().as_secs_f64() * 1000.0;
            self.rt.frame(0.0133);
            t.elapsed().as_secs_f64() * 1000.0
        }).collect();
        split[1] = v.iter().sum::<f64>() - split[0];
        v.sort_by(f64::total_cmp);
        println!("  {what:<24} p50 {:7.3}  p95 {:7.3}  best {:7.3} ms   {:.2} views a frame, handler {:.3} frame {:.3}", v[n / 2], v[n * 95 / 100], v[0], f64::from(self.rt.state.lens.views.get() - views) / n as f64, split[0] / n as f64, split[1] / n as f64);
    }
}

fn wheel(rt: &mut Runtime<App>, dx: f32, dy: f32, zoom: bool) {
    let mut e = WheelEvent::default();
    (e.x, e.y, e.dx, e.dy) = (900.0, 500.0, dx, dy);
    e.mods = Mods { ctrl: zoom, ..Mods::default() };
    rt.wheel_event(e);
}

/// Types into a paragraph, and makes sure the letters got there.
fn typing(r: &mut Run) {
    r.rt.update(|s, _| { s.sel.clear(); s.frame_page(); });
    let quiet = |r: &mut Run| for _ in 0..8 { r.rt.frame(0.05); r.rt.update(|s, _| { s.settle(); }); };
    quiet(r);
    let i = r.rt.state.blocks.iter().position(|b| b.text.starts_with(char::is_alphabetic)).expect("a paragraph");
    let (x, y) = r.rt.find(&format!("w{}", r.rt.state.blocks[i].id)).expect("it's in view");
    r.rt.pointer_move(x, y);
    r.rt.pointer_down(x, y);
    r.rt.pointer_up(x, y);
    quiet(r);
    assert!(r.rt.state.writing.is_some(), "the click didn't open it");
    let (was, id) = (r.rt.state.page().note.len(), r.rt.state.page().id);
    r.time("type a letter", 60, |rt, _| { rt.key(KeyEvent { key: Key::Text("a".into()), mods: Mods::default() }); rt.update(|s, _| { s.settle(); }); });
    assert_eq!((r.rt.state.page().id, r.rt.state.page().note.len()), (id, was + 60), "{:?}", &r.rt.state.page().note[..260]);
}

fn all(name: &str, pages: Vec<Page>) {
    println!("{name}");
    let t = Instant::now();
    let mut r = Run::new(pages);
    println!("  {:<28} {:7.3} ms", "open and settle", t.elapsed().as_secs_f64() * 1000.0);
    r.time("nothing changes", 60, |_, _| {});
    r.time("pointer moves over it", 120, |rt, i| rt.pointer_move(600.0 + i as f32 * 5.0, 400.0));
    r.time("pan", 120, |rt, i| wheel(rt, 0.0, if i < 60 { -12.0 } else { 12.0 }, false));
    r.time("zoom", 120, |rt, i| wheel(rt, 0.0, if i < 60 { -8.0 } else { 8.0 }, true));
    r.rt.update(|s, _| s.zoom_fit());
    r.time("pan, all in view", 60, |rt, i| wheel(rt, if i < 30 { 5.0 } else { -5.0 }, 0.0, false));
    r.rt.update(|s, _| { s.frame_page(); s.select_all(); s.sel.truncate(1); });
    r.time("nudge a shape", 60, |rt, _| rt.update(|s, _| s.nudge([1.0, 0.0])));
    typing(&mut r);
}

#[test]
#[ignore = "takes a while, and only means something in release"]
fn bench() {
    if std::env::var_os("PARTS").is_some() {
        for (what, f) in [("all", (|_| {}) as fn(&mut App)), ("plain paper", |s| s.page_mut().paper = Paper::Plain), ("no rulers", |s| { s.page_mut().paper = Paper::Plain; s.prefs.rulers = false; }),
            ("no sidebar", |s| { s.page_mut().paper = Paper::Plain; s.prefs.rulers = false; s.prefs.sidebar = false; }), ("no text", |s| { s.page_mut().paper = Paper::Plain; s.prefs.rulers = false; s.prefs.sidebar = false; s.blocks.clear(); s.sync_text(); }),
            ("no shapes", |s| { s.page_mut().paper = Paper::Plain; s.prefs.rulers = false; s.prefs.sidebar = false; s.page_mut().shapes.clear(); s.blocks.clear(); s.sync_text(); })] {
            println!("{what}");
            let mut r = Run::new(crate::seed::pages());
            r.rt.update(|s, _| f(s));
            for _ in 0..8 { r.rt.frame(0.05); r.rt.update(|s, _| { s.settle(); }); }
            r.time("pan", 120, |rt, i| wheel(rt, 0.0, if i < 60 { -4.0 } else { 4.0 }, false));
        }
        return;
    }
    all("The starter pages", crate::seed::pages());
    all("200 paragraphs, 2000 shapes", vec![big(2000)]);
}

/// Years of notes: how much every other page costs the one that's open, and what opening the app
/// and saving take. `cargo test --release library -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn library() {
    let pages = |n: usize| -> Vec<Page> { (0..n).map(|i| { let mut p = big(100); p.title = format!("Page {i}"); p.edited -= i as i64 * 3_600_000; if i % 3 == 0 { p.folder = format!("Folder {}", i % 12); } p }).collect() };
    for n in [1, 500] {
        println!("{n} pages of 200 paragraphs and 100 shapes");
        let mut r = Run::new(pages(n));
        r.time("nothing changes", 60, |_, _| {});
        r.time("pan", 60, |rt, i| wheel(rt, 0.0, if i < 30 { -12.0 } else { 12.0 }, false));
        r.time("move the pointer", 60, |rt, i| { rt.update(|s, _| s.pointer[0] += 1.0); rt.pointer_move(600.0 + i as f32 * 5.0, 400.0); });
        typing(&mut r);
        r.rt.update(|s, _| { s.finish_edit(); s.show_tasks(None); });
        r.time("tasks", 60, |_, _| {});
    }
    let root = std::env::temp_dir().join(format!("canvas-bench-{}", new_id()));
    let store = crate::store::Store::at(&root).unwrap();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    for p in pages(500) { store.save(&p).unwrap(); }
    let t = Instant::now();
    let n = store.load().0.len();
    println!("  open {n} pages from disk    {:7.1} ms", ms(t));
    let mut app = App::new(vec![big(10_000)], Some(store));
    app.touch();
    let t = Instant::now();
    app.save();
    println!("  save 10,000 shapes          {:7.1} ms, waiting for the disk", ms(t));
    app.touch();
    let t = Instant::now();
    app.autosave(0.0);
    app.autosave(9.0);
    println!("  the same, as I type         {:7.1} ms on the drawing thread", ms(t));
    app.settle_files();
    let cam = app.cam();
    app.set_cam(Cam { x: cam.x + 10.0, ..cam });
    let t = Instant::now();
    app.save();
    println!("  save after only panning     {:7.1} ms", ms(t));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
