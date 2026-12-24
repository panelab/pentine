//! Plugins. Each is one JavaScript file that adds blocks to write with, functions for graphs and
//! tables, and buttons for the maths panel. It runs in a sandbox of its own, with no files and no
//! network, and is cut off when it takes too long. What a block draws comes back as plain data,
//! which `block` turns into something on the page.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, FromJs, Function, IntoJs, Object, Persistent, Runtime, context::EvalOptions};
use serde::Deserialize;
use serde_json::{Value, json};

/// The plugins that come with Pentine, written the way anybody's are.
pub const BUILT: [(&str, &str); 8] = [
    ("maths", include_str!("../plugins/maths.js")),
    ("charts", include_str!("../plugins/charts.js")),
    ("tables", include_str!("../plugins/tables.js")),
    ("diagrams", include_str!("../plugins/diagrams.js")),
    ("functions", include_str!("../plugins/functions.js")),
    ("physics", include_str!("../plugins/physics.js")),
    ("chemistry", include_str!("../plugins/chemistry.js")),
    ("statistics", include_str!("../plugins/statistics.js")),
];
/// What a new one starts as.
pub const STARTS: [(&str, &str, &str); 4] = [
    ("A block", "Words, maths and a table, with a field to change them", include_str!("../plugins/new/block.js")),
    ("A picture to drag", "Shapes, and a point that changes them", include_str!("../plugins/new/picture.js")),
    ("A chart", "Numbers typed in cells, drawn as they're typed", include_str!("../plugins/new/chart.js")),
    ("Functions and symbols", "New ones for graphs, tables and the maths panel", include_str!("../plugins/new/functions.js")),
];
pub const GUIDE: &str = include_str!("../docs/plugins.md");
const PRELUDE: &str = include_str!("plug.js");

const LOADING: Duration = Duration::from_millis(1000);
const DRAWING: Duration = Duration::from_millis(400);
const CALLING: Duration = Duration::from_millis(30);
const MEMORY: usize = 96 << 20;

#[derive(Clone, Default, Debug, Deserialize)]
#[serde(default)]
pub struct Info { pub name: String, pub about: String, pub author: String, pub version: String }

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type { Number, Text, Choice, Toggle, Color }

#[derive(Clone, Debug, Deserialize)]
pub struct Field {
    pub key: String, pub label: String, #[serde(rename = "type")] pub is: Type, pub value: String,
    pub options: Vec<String>, pub min: Option<f64>, pub max: Option<f64>, pub step: Option<f64>, pub hint: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Deserialize)]
pub enum Body { #[default] #[serde(rename = "")] None, #[serde(rename = "text")] Text, #[serde(rename = "table")] Table }

/// One kind of block a plugin adds: a fence in the page's Markdown with its name on it.
#[derive(Clone, Debug, Deserialize)]
pub struct Made {
    pub name: String, pub title: String, pub about: String, pub also: String, pub group: String,
    pub fields: Vec<Field>, pub body: Body, pub start: String, pub label: String,
    /// The plugin it's from, and which of its blocks it is.
    #[serde(skip)] pub from: String,
    #[serde(skip)] at: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Func { pub name: String, pub sig: String, pub args: i32, pub about: String }

#[derive(Clone, Debug, Deserialize)]
pub struct Signs { pub tab: String, pub signs: Vec<(String, String, String)> }

#[derive(Deserialize)]
struct About { info: Info, symbols: Vec<Signs>, funcs: Vec<Func>, blocks: Vec<Made> }

/// A plugin's own runtime, so one that fills its memory takes none from the rest. What's kept from it
/// has to go before it does.
struct Engine { about: Persistent<Function<'static>>, draw: Persistent<Function<'static>>, drag: Persistent<Function<'static>>, act: Persistent<Function<'static>>, call: Persistent<Function<'static>>, cx: Context }

pub struct Plugin {
    /// Its file's name without the ending.
    pub id: String,
    pub info: Info,
    /// Mine, rather than one that came with Pentine.
    pub own: bool,
    pub on: bool,
    pub code: Rc<str>,
    pub blocks: Vec<Rc<Made>>,
    pub funcs: Vec<Func>,
    pub signs: Vec<Signs>,
    pub error: Option<String>,
    engine: Option<Engine>,
}

impl Made {
    /// What it's put on the page as, filled in to start from.
    pub fn fresh(&self) -> String {
        let mut t = format!("```{}\n", self.name);
        for f in &self.fields { t.push_str(&format!("{}: {}\n", f.key, f.value)); }
        if !self.start.trim().is_empty() { t.push_str(self.start.trim_matches('\n')); t.push('\n'); }
        t + "```"
    }

    /// The fields set at the top of a block's source, and the rest of it.
    pub fn split<'a>(&self, src: &'a str) -> (Vec<Option<&'a str>>, &'a str) {
        let mut set = vec![None; self.fields.len()];
        let mut from = 0;
        for l in src.split_inclusive('\n') {
            let Some(i) = self.field(l) else { if l.trim().is_empty() && from + l.len() < src.len() && set.iter().any(Option::is_some) { from += l.len(); continue; } break };
            set[i] = l.split_once(':').map(|x| x.1.trim());
            from += l.len();
        }
        (set, &src[from.min(src.len())..])
    }
    fn field(&self, line: &str) -> Option<usize> { let k = line.split_once(':')?.0.trim(); self.fields.iter().position(|f| f.key.eq_ignore_ascii_case(k)) }

    /// The source with some fields set to something else.
    pub fn with(&self, src: &str, set: &[(String, String)]) -> String {
        let (was, body) = self.split(src);
        let mut out = String::new();
        for (f, v) in self.fields.iter().zip(was) {
            let new = set.iter().rfind(|(k, _)| k.eq_ignore_ascii_case(&f.key)).map(|x| x.1.replace('\n', " "));
            if let Some(v) = new.as_deref().or(v) { out.push_str(&format!("{}: {v}\n", f.key)); }
        }
        let body = set.iter().rfind(|(k, _)| k == "body").map_or(body, |x| x.1.as_str());
        if body.is_empty() { out.pop(); }
        out + body
    }
}

/// The word on a fence, and what's inside it.
pub fn fence(t: &str) -> Option<(&str, &str)> {
    let r = t.strip_prefix("```").or_else(|| t.strip_prefix("~~~"))?;
    let (word, rest) = r.split_once('\n')?;
    let end = rest.rfind('\n').unwrap_or(0);
    let inside = if rest[end..].trim() == &t[..3] { &rest[..end] } else { rest };
    let word = word.trim();
    (!word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')).then_some((word, inside))
}

/// The kind of block a piece of the page is, and what's in it.
pub fn block(t: &str) -> Option<(Rc<Made>, &str)> {
    let (word, inside) = fence(t)?;
    if matches!(word, "mermaid" | "rust" | "python" | "js" | "text") { return None; }
    with(|p| p.block(word)).map(|m| (m, inside))
}

type Drawn = Result<Rc<Value>, String>;

#[derive(Default)]
struct Plugs {
    read: bool,
    all: Vec<Plugin>,
    until: Rc<Cell<Option<Instant>>>,
    folder: Option<PathBuf>,
    off: Vec<String>,
    /// Goes up when any of them changes, so what they drew is drawn again.
    version: u64,
    drawn: HashMap<u64, Drawn>,
    /// Functions that took too long or broke, which aren't asked again.
    dead: HashMap<String, String>,
}

thread_local! { static PLUGS: RefCell<Option<Plugs>> = const { RefCell::new(None) }; }

fn with<T>(f: impl FnOnce(&mut Plugs) -> T) -> T {
    PLUGS.with(|p| { let mut p = p.borrow_mut(); let p = p.get_or_insert_default(); if !p.read { p.load(); } f(p) })
}

/// Says where mine are and which are off. They're read when one's first needed.
pub fn set_up(folder: Option<PathBuf>, off: &[String]) {
    PLUGS.with(|p| {
        let mut p = p.borrow_mut();
        if p.as_ref().is_some_and(|p| p.folder == folder && p.off == off) { return; }
        *p = Some(Plugs { folder, off: off.to_vec(), ..Plugs::default() });
    });
}
/// Reads them all again if a file has changed. True when one had.
pub fn refresh() -> bool { with(|p| { let was: Vec<(String, Rc<str>)> = p.all.iter().filter(|x| x.own && !hidden(&x.id)).map(|x| (x.id.clone(), x.code.clone())).collect(); let now = p.files(); if now.len() == was.len() && now.iter().zip(&was).all(|(a, b)| a.0 == b.0 && *a.1 == *b.1) { return false; } p.load(); true }) }
pub fn reload() { with(Plugs::load); }
pub fn turn(id: &str, on: bool) -> Vec<String> { with(|p| { p.off.retain(|o| o != id); if !on { p.off.push(id.to_owned()); } p.load(); p.off.clone() }) }
pub fn version() -> u64 { with(|p| p.version) }
pub fn each<T>(mut f: impl FnMut(&Plugin) -> T) -> Vec<T> { with(|p| p.all.iter().map(&mut f).collect()) }
/// Every block there is to write with.
pub fn blocks() -> Vec<Rc<Made>> { with(|p| p.all.iter().filter(|x| x.on && !hidden(&x.id)).flat_map(|x| x.blocks.clone()).collect()) }
pub fn signs() -> Vec<Signs> { with(|p| p.all.iter().filter(|x| x.on && !hidden(&x.id)).flat_map(|x| x.signs.clone()).collect()) }

/// How many arguments a plugin's function takes, where -1 is any number.
pub fn func(name: &str) -> Option<i32> { with(|p| p.func(name).map(|(i, k)| p.all[i].funcs[k].args)) }

/// Works out a plugin's function. The error is one to show in a cell.
pub fn call(name: &str, args: &[f64]) -> Result<f64, String> {
    with(|p| {
        if let Some(e) = p.dead.get(name) { return Err(e.clone()); }
        let (i, k) = p.func(name).ok_or("NAME")?;
        p.start(CALLING);
        let r = p.all[i].engine.as_ref().ok_or("NAME".to_owned()).and_then(|e| e.run::<f64>(&e.call, (k as i32, args.to_vec())));
        p.until.set(None);
        if let Err(e) = &r { p.dead.insert(name.to_owned(), e.clone()); }
        r
    })
}

/// What a block draws, `width` wide.
pub fn draw(m: &Made, src: &str, width: f32, dark: bool) -> Drawn {
    with(|p| {
        let mut h = DefaultHasher::new();
        (&m.from, &m.name, src, width.to_bits(), dark, p.version).hash(&mut h);
        let id = h.finish();
        if let Some(d) = p.drawn.get(&id) { return d.clone(); }
        let r = p.ask::<String>(m, |e| &e.draw, (m.at as i32, given(m, src, width, dark))).and_then(|t| serde_json::from_str(&t).map(Rc::new).map_err(|e| e.to_string()));
        // A slider leaves one of these behind for each place it's been.
        if p.drawn.len() > 400 { p.drawn.clear(); }
        p.drawn.insert(id, r.clone());
        r
    })
}

fn pairs(t: &str) -> Vec<(String, String)> { serde_json::from_str(t).unwrap_or_default() }

/// What dragging a handle to a place in its picture sets.
pub fn drag(m: &Made, src: &str, size: (f32, bool), id: &str, x: f32, y: f32) -> Result<Vec<(String, String)>, String> {
    with(|p| p.ask::<String>(m, |e| &e.drag, (m.at as i32, given(m, src, size.0, size.1), id.to_owned(), f64::from(x), f64::from(y)))).map(|t| pairs(&t))
}
pub fn act(m: &Made, src: &str, size: (f32, bool), name: &str) -> Result<Vec<(String, String)>, String> {
    with(|p| p.ask::<String>(m, |e| &e.act, (m.at as i32, given(m, src, size.0, size.1), name.to_owned()))).map(|t| pairs(&t))
}

/// A block's source as its plugin is given it.
struct Given { values: String, body: String, width: f64, dark: bool }
fn given(m: &Made, src: &str, width: f32, dark: bool) -> Given {
    let (set, body) = m.split(src);
    Given { values: json!(set).to_string(), body: body.to_owned(), width: f64::from(width), dark }
}
impl<'js> IntoJs<'js> for Given {
    fn into_js(self, cx: &Ctx<'js>) -> rquickjs::Result<rquickjs::Value<'js>> {
        let o = Object::new(cx.clone())?;
        o.set("values", self.values)?;
        o.set("body", self.body)?;
        o.set("width", self.width)?;
        o.set("dark", self.dark)?;
        o.into_js(cx)
    }
}

/// The plugin being written, and one that's only looked at. Neither is in the menus.
pub const DRAFT: &str = "\u{7}draft";
const CHECKED: &str = "\u{7}checked";
fn hidden(id: &str) -> bool { id.starts_with('\u{7}') }

/// Runs a plugin that isn't installed and says what it has. Its blocks can be drawn like any others.
/// One that doesn't run leaves the last that did.
pub fn try_out(id: &str, code: &str) -> Result<Vec<Rc<Made>>, String> {
    with(|p| {
        let x = p.read(id, code.into(), true, true);
        if let Some(e) = x.error { return Err(e); }
        p.all.retain(|x| x.id != id);
        p.changed();
        let made = x.blocks.clone();
        p.all.push(x);
        Ok(made)
    })
}
pub fn drop_draft(id: &str) {
    let _ = PLUGS.try_with(|p| if let Ok(mut p) = p.try_borrow_mut() && let Some(p) = p.as_mut() && p.all.iter().any(|x| x.id == id) { p.all.retain(|x| x.id != id); p.changed(); });
}

/// Runs a plugin and draws everything it has once. What it adds, or what's wrong with it.
pub fn check(code: &str) -> Result<Value, String> {
    let made = try_out(CHECKED, code)?;
    let tried: Result<Vec<Value>, String> = made.iter().map(|m| {
        let t = m.fresh();
        let inside = fence(&t).map_or("", |f| f.1);
        draw(m, inside, 640.0, true).map_err(|e| format!("The block “{}” doesn't draw: {e}", m.name)).map(|_| json!({ "name": m.name, "title": m.title, "example": t }))
    }).collect();
    let (funcs, info) = with(|p| p.all.iter().find(|x| x.id == CHECKED).map(|x| (x.funcs.iter().map(|f| f.sig.clone()).collect::<Vec<_>>(), x.info.clone()))).unwrap_or_default();
    drop_draft(CHECKED);
    let tried = tried?;
    if tried.is_empty() && funcs.is_empty() && !code.contains("symbols(") { return Err("It adds nothing. Call block, func or symbols in it".into()); }
    Ok(json!({ "name": info.name, "blocks": tried, "functions": funcs }))
}

/// A file name for a plugin called this.
pub fn slug(name: &str) -> String {
    let s: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "plugin".into() } else { s.chars().take(48).collect() }
}
/// One of the ways to start, with a name of its own put in.
pub fn born(name: &str, i: usize) -> String {
    let said = |t: &str| json!(t.trim()).to_string();
    // The value after `key: ` where it's next written.
    let put = |code: String, from: &str, key: &str, v: String| {
        let Some(at) = code.find(from).and_then(|a| Some(a + code[a..].find(key)? + key.len())) else { return code };
        let Some(end) = code[at + 1..].find('\'').map(|e| at + 1 + e + 1) else { return code };
        format!("{}{v}{}", &code[..at], &code[end..])
    };
    let code = put(STARTS[i.min(STARTS.len() - 1)].2.to_owned(), "plugin(", "name: ", said(name));
    let word = slug(name);
    let word = if word.starts_with(|c: char| c.is_ascii_digit()) { format!("b-{word}") } else { word };
    put(put(code, "block(", "name: ", said(&word)), "block(", "title: ", said(name))
}
/// The name a plugin's code gives it, without running it.
pub fn named(code: &str) -> Option<String> {
    let at = code.find("plugin(")?;
    let r = &code[at..];
    let r = r[r.find("name")? + 4..].trim_start().strip_prefix(':')?.trim_start();
    let q = r.chars().next().filter(|c| matches!(c, '\'' | '"' | '`'))?;
    Some(r[1..].split(q).next()?.trim().to_owned()).filter(|n| !n.is_empty())
}

impl Engine {
    fn run<'a, R>(&self, f: &Persistent<Function<'static>>, args: impl Args2<'a>) -> Result<R, String> where R: for<'js> FromJs<'js> {
        self.cx.with(|cx| {
            let f = f.clone().restore(&cx).map_err(|e| e.to_string())?;
            args.call(&cx, &f).catch(&cx).map_err(|e| told(&e))
        })
    }
}

/// The ways Pentine calls into a plugin.
trait Args2<'a> { fn call<'js, R: FromJs<'js>>(self, cx: &Ctx<'js>, f: &Function<'js>) -> rquickjs::Result<R>; }
impl Args2<'_> for (i32, Given) { fn call<'js, R: FromJs<'js>>(self, _: &Ctx<'js>, f: &Function<'js>) -> rquickjs::Result<R> { f.call(self) } }
impl Args2<'_> for (i32, Given, String) { fn call<'js, R: FromJs<'js>>(self, _: &Ctx<'js>, f: &Function<'js>) -> rquickjs::Result<R> { f.call(self) } }
impl Args2<'_> for (i32, Given, String, f64, f64) { fn call<'js, R: FromJs<'js>>(self, _: &Ctx<'js>, f: &Function<'js>) -> rquickjs::Result<R> { f.call(self) } }
impl Args2<'_> for (i32, Vec<f64>) { fn call<'js, R: FromJs<'js>>(self, _: &Ctx<'js>, f: &Function<'js>) -> rquickjs::Result<R> { f.call(self) } }

/// What went wrong, and on which line of the plugin.
fn told(e: &CaughtError) -> String {
    match e {
        CaughtError::Exception(x) => {
            let say = x.message().unwrap_or_else(|| "Something went wrong".into());
            if say.contains("interrupted") { return "It took too long, so it was stopped".into(); }
            let line = x.stack().and_then(|s| s.split("plugin.js:").nth(1).map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>())).filter(|l| !l.is_empty());
            match line { Some(l) => format!("Line {l}: {say}"), None => say }
        }
        CaughtError::Value(v) => v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "It threw something that isn't an error".into()),
        CaughtError::Error(e) => e.to_string(),
    }
}

impl Plugs {
    fn start(&self, most: Duration) { self.until.set(Some(Instant::now() + most)); }

    /// What was drawn or called before may not hold any more.
    fn changed(&mut self) { self.version += 1; self.drawn.clear(); self.dead.clear(); }

    // The one being written comes first.
    fn func(&self, name: &str) -> Option<(usize, usize)> { self.all.iter().enumerate().rev().filter(|(_, x)| x.on).find_map(|(i, x)| x.funcs.iter().position(|f| f.name == name).map(|k| (i, k))) }
    fn block(&self, name: &str) -> Option<Rc<Made>> { self.all.iter().filter(|x| x.on && !hidden(&x.id)).find_map(|x| x.blocks.iter().find(|b| b.name == name)).cloned() }

    fn ask<'a, R>(&mut self, m: &Made, which: fn(&Engine) -> &Persistent<Function<'static>>, args: impl Args2<'a>) -> Result<R, String> where R: for<'js> FromJs<'js> {
        self.start(DRAWING);
        let e = self.all.iter().find(|x| x.id == m.from).and_then(|x| x.engine.as_ref()).ok_or("Its plugin is gone")?;
        let r = e.run(which(e), args);
        if r.is_err() { e.cx.runtime().run_gc(); }
        self.until.set(None);
        r
    }

    /// My own files, by name.
    fn files(&self) -> Vec<(String, Rc<str>)> {
        let Some(at) = &self.folder else { return Vec::new() };
        let mut v: Vec<_> = std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "js"))
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), std::fs::read_to_string(&p).unwrap_or_else(|e| format!("throw new Error({})", json!(format!("Can't read it: {e}")))).into()))).collect();
        v.sort();
        v
    }

    fn load(&mut self) {
        self.read = true;
        self.changed();
        let draft: Vec<Plugin> = std::mem::take(&mut self.all).into_iter().filter(|x| hidden(&x.id)).collect();
        let own = self.files();
        // One of mine with the same file name takes the place of one that came with Pentine.
        let built: Vec<(String, Rc<str>)> = BUILT.iter().filter(|b| own.iter().all(|o| o.0 != b.0)).map(|b| (b.0.to_owned(), b.1.into())).collect();
        for (mine, (id, code)) in own.into_iter().map(|x| (true, x)).chain(built.into_iter().map(|x| (false, x))) {
            let on = !self.off.contains(&id);
            let mut p = self.read(&id, code, mine, on);
            let taken: Vec<String> = p.blocks.iter().filter(|b| self.block(&b.name).is_some()).map(|b| b.name.clone()).collect();
            if on && mine && !taken.is_empty() { p.error = Some(format!("Another plugin already has a block called “{}”", taken.join("”, “"))); }
            p.blocks.retain(|b| !taken.contains(&b.name));
            self.all.push(p);
        }
        self.all.extend(draft);
    }

    fn read(&mut self, id: &str, code: Rc<str>, own: bool, on: bool) -> Plugin {
        let mut p = Plugin { id: id.to_owned(), info: Info { name: named(&code).unwrap_or_else(|| id.to_owned()), ..Info::default() }, own, on, code: code.clone(), blocks: Vec::new(), funcs: Vec::new(), signs: Vec::new(), error: None, engine: None };
        // One that's off is still run, to say what it would add, but nothing asks it for more.
        match self.engine(&code) {
            Ok((e, a)) => {
                p.info = Info { name: if a.info.name.trim().is_empty() { p.info.name } else { a.info.name.clone() }, ..a.info };
                p.blocks = a.blocks.into_iter().enumerate().map(|(at, m)| Rc::new(Made { from: id.to_owned(), at, ..m })).collect();
                (p.funcs, p.signs, p.engine) = (a.funcs, a.symbols, Some(e));
            }
            Err(e) => p.error = Some(e),
        }
        p
    }

    fn engine(&mut self, code: &str) -> Result<(Engine, About), String> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(MEMORY);
        rt.set_max_stack_size(400 << 10);
        let until = self.until.clone();
        rt.set_interrupt_handler(Some(Box::new(move || until.get().is_some_and(|t| Instant::now() > t))));
        let cx = Context::full(&rt).map_err(|e| e.to_string())?;
        self.start(LOADING);
        let r = cx.with(|c| {
            let api: Object = c.eval(PRELUDE).catch(&c).map_err(|e| format!("Pentine's own part broke. {}", told(&e)))?;
            let mut o = EvalOptions::default();
            o.filename = Some("plugin.js".into());
            c.eval_with_options::<rquickjs::Value, _>(code, o).catch(&c).map_err(|e| told(&e))?;
            let get = |k: &str| api.get::<_, Function>(k).map(|f| Persistent::save(&c, f)).map_err(|e| e.to_string());
            Ok::<_, String>([get("about")?, get("draw")?, get("drag")?, get("act")?, get("call")?])
        });
        let [about, draw, drag, act, call] = match r { Ok(v) => v, Err(e) => { self.until.set(None); return Err(e); } };
        let e = Engine { about, draw, drag, act, call, cx };
        let t: Result<String, String> = e.cx.with(|c| e.about.clone().restore(&c).map_err(|e| e.to_string())?.call(()).catch(&c).map_err(|e| told(&e)));
        self.until.set(None);
        let a: About = serde_json::from_str(&t?).map_err(|e| format!("It describes itself wrongly: {e}"))?;
        Ok((e, a))
    }
}

// The rest are files in my folder.

pub fn path(folder: &Path, id: &str) -> PathBuf { folder.join(format!("{id}.js")) }

/// Keeps a plugin, over the one with that id or as a new one. Gives the id.
pub fn keep(folder: &Path, id: Option<&str>, code: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(folder)?;
    let base = slug(&named(code).unwrap_or_default());
    let id = id.map_or_else(|| (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}-{i}") }).find(|i| !path(folder, i).exists()).unwrap_or(base.clone()), str::to_owned);
    let tmp = folder.join(format!(".{id}.tmp"));
    std::fs::write(&tmp, code)?;
    std::fs::rename(tmp, path(folder, &id))?;
    reload();
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(name: &str, set: &[(&str, &str)]) -> String {
        let m = blocks().into_iter().find(|m| m.name == name).unwrap();
        let t = m.fresh();
        let src = m.with(fence(&t).unwrap().1, &set.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect::<Vec<_>>());
        draw(&m, &src, 632.0, true).map_or_else(|e| format!("ERROR {e}"), |v| v.to_string().replace("\\\\", "\\"))
    }

    #[test]
    fn everything_that_comes_with_canvas_draws() {
        set_up(None, &[]);
        let odd = each(|p| p.error.clone().map(|e| (p.id.clone(), e)));
        assert!(odd.iter().all(Option::is_none), "{odd:?}");
        for m in blocks() { for w in [200.0, 632.0, 900.0] {
            let t = m.fresh();
            let (n, src) = block(&t).unwrap();
            assert_eq!(n.name, m.name);
            if let Err(e) = draw(&m, src, w, false) { panic!("{} at {w}: {e}", m.name); }
            assert!(!m.about.is_empty() && !m.group.is_empty(), "{}", m.name);
        } }
        for (name, _, code) in STARTS { if let Err(e) = check(code) { panic!("{name}: {e}"); } }
        assert!(blocks().len() > 15);
    }

    #[test]
    fn the_answers_are_right() {
        set_up(None, &[]);
        let wrong = RefCell::new(Vec::new());
        let has = |name: &str, set: &[(&str, &str)], want: &[&str]| { let t = drawn(name, set); for w in want { if !t.contains(w) { wrong.borrow_mut().push(format!("{name} {set:?} should have {w}\n{t}")); } } };
        has("equation", &[], &[r"x_{1} = -\frac{1}{2}", "x_{2} = 3"]);
        has("equation", &[("solve", "2x + 3 = 11")], &["x = 4"]);
        has("equation", &[("solve", "x^2 = 8")], &[r"2\sqrt{2}"]);
        has("equation", &[("solve", "x^2 + 4 = 0")], &["2", r"\,i"]);
        has("equation", &[("solve", "sin(x) = 1/2"), ("from", "0"), ("to", "7")], &[r"\frac{\pi}{6}", r"\frac{5\pi}{6}"]);
        has("equation", &[("solve", "x + 1 = x + 2")], &["Nothing works"]);
        has("equation", &[("solve", "3x")], &["ERROR", "has one ="]);
        has("system", &[], &["x = 5", "y = 5"]);
        has("derivative", &[], &["product rule", r"\cos"]);
        has("derivative", &[("of", "ln(x)/x"), ("graph", "false")], &["quotient rule"]);
        has("triangle", &[("a", "3"), ("b", "4"), ("c", "5"), ("angleC", "")], &["= 90", "is $6$", "perimeter is $12$"]);
        has("triangle", &[("a", "1"), ("b", "1"), ("c", "5"), ("angleC", "")], &["ERROR", "reach"]);
        has("matrix", &[], &[r"\det A &= 5"]);
        has("motion", &[], &["v = 0 + (9.81)(3) = 29.43", "s = 44.1"]);
        // Up at 20, and 15 m up: on the way up first.
        has("motion", &[("s", "15"), ("u", "20"), ("a", "-9.81"), ("t", "")], &["10.28", "0.9907", "again after 3.087"]);
        has("motion", &[("s", "50"), ("u", "20"), ("a", "-9.81"), ("t", "")], &["ERROR", "never gets that far"]);
        has("projectile", &[], &["40.77", "10.19", "2.883"]);
        has("lens", &[], &["16.67", "-0.6667", "real", "upside down"]);
        has("lens", &[("f", "-10")], &["-7.143", "virtual", "upright"]);
        has("circuit", &[], &["= 220", "0.05455"]);
        has("circuit", &[("r", "1k || 1k || 500")], &["= 250"]);
        has("reaction", &[], &[r"\mathrm{C_{3}H_{8}} + 5\mathrm{O_{2}}", r"3\mathrm{CO_{2}} + 4\mathrm{H_{2}O}"]);
        has("reaction", &[("reaction", "MnO4^- + Fe^2+ + H^+ -> Mn^2+ + Fe^3+ + H2O")], &["5", "8", r"4\mathrm{H_{2}O}"]);
        has("reaction", &[("reaction", "K4Fe(CN)6 + H2SO4 + H2O -> K2SO4 + FeSO4 + (NH4)2SO4 + CO")], &["6\\mathrm{H_{2}SO_{4}}", "3\\mathrm{(NH_{4})_{2}SO_{4}}", "6\\mathrm{CO}"]);
        has("reaction", &[("reaction", "H2 -> O2")], &["ERROR", "can't balance"]);
        has("molar-mass", &[], &["249.677"]);
        has("elements", &[("element", "copper")], &["Transition metal", "3\\mathrm{d}^{10}", "Group 11", "period 4"]);
        // 0.1 M acetic acid, half way and even: from the textbook, 4.76 and 8.73.
        has("titration", &[], &["pH 4.76", "8.73"]);
        has("summary", &[("body", "2, 4, 4, 4, 5, 5, 7, 9")], &["2.1381", "\"2\"", "4.5"]);
        has("bell", &[], &["0.6827", "68.27%"]);
        has("binomial", &[("k", "10")], &["0.1762", "0.5881"]);
        has("best-fit", &[], &["y = 4x + 47.25"]);
        // Checked against the integral of the density, done with numpy.
        has("t-test", &[], &["t &= 2.983", "10.73", "0.0128", "They differ"]);
        has("unit-circle", &[("angle", "150")], &[r"\frac{5\pi}{6}", r"\cos\theta = -\frac{\sqrt{3}}{2}", r"\sin\theta = \frac{1}{2}"]);
        assert!(wrong.borrow().is_empty(), "{}", wrong.borrow().join("\n\n"));
    }

    #[test]
    fn expressions_read_and_differentiate_as_theyre_written() {
        let code = r#"
            const same = (a, b) => { for (const x of [0.3, 1.1, 2.7]) { const p = calc(a).diff().f(x), q = calc(b).f(x); if (Math.abs(p - q) > 1e-7 * Math.max(1, Math.abs(q))) throw new Error(`d/dx ${a} gave ${calc(a).diff().text}, not ${b}`); } };
            same('x^3 - 2x', '3x^2 - 2'); same('sin(x)^2', '2 sin(x) cos(x)'); same('e^(2x)', '2 e^(2x)'); same('ln(x^2 + 1)', '2x/(x^2+1)'); same('x^x', 'x^x (ln x + 1)');
            same('sqrt(1 + x^2)', 'x / sqrt(1 + x^2)'); same('tan(3x)', '3 sec(3x)^2'); same('atan(x)/x', '1/(x(1+x^2)) - atan(x)/x^2'); same('2^x', '2^x ln(2)'); same('cbrt(x)', '1/(3 cbrt(x)^2)');
            const eq = (a, b) => { if (Math.abs(calc(a).value - b) > 1e-9) throw new Error(`${a} is ${calc(a).value}, not ${b}`); };
            eq('2+3*4^2', 50); eq('-2^2', -4); eq('2^3^2', 512); eq('|3-5|', 2); eq('5!', 120); eq('sin^2(pi/6)', 0.25); eq('6/2(3)', 9); eq('√16', 4); eq('30° ', Math.PI/6);
            for (const t of ['(x+1)(x-1)', 'x/x^2', '3(x+2) - x', '(2x)^2/4', '-(x - 1)', 'x - (x - 3)', 'sqrt(x)^2', '1/(1/x)']) for (const x of [0.7, 2.3]) if (Math.abs(calc(t).f(x) - calc(t).tidy().f(x)) > 1e-9) throw new Error(`${t} tidied is ${calc(t).tidy().text}`);
            if (calc('2x + 3x - x').tidy().text !== '4*x') throw new Error(calc('2x + 3x - x').tidy().text);
            func('one(x)', 'x');
        "#;
        if let Err(e) = try_out(DRAFT, code) { panic!("{e}"); }
    }

    #[test]
    fn a_plugin_cant_hang_reach_out_or_take_the_page_down() {
        set_up(None, &[]);
        let t = Instant::now();
        assert!(try_out(DRAFT, "for (;;) {}").unwrap_err().contains("too long"));
        assert!(check("block({ name: 'a', draw: () => { while (true); } })").unwrap_err().contains("too long"));
        assert!(t.elapsed() < Duration::from_secs(4));
        assert!(try_out(DRAFT, "const a = []; for (;;) a.push(new Array(100000).fill(1));").is_err());
        assert!(try_out(DRAFT, "const f = () => f(); f();").is_err());
        for reach in ["require('fs')", "fetch('http://x')", "std.open('x')", "os.exec(['ls'])", "import('os')"] { let r = try_out(DRAFT, &format!("{reach}; block({{ name: 'x', draw: () => 1 }})")); assert!(r.is_err() || reach.starts_with("import"), "{reach}"); }
        assert_eq!(try_out(DRAFT, "\n\nnope();").unwrap_err(), "Line 3: nope is not defined");
        assert!(try_out(DRAFT, "block({ name: 'Bad Name', draw: () => 1 })").is_err() && try_out(DRAFT, "let x = ;").unwrap_err().starts_with("Line 1"));
        // The rest carry on.
        assert!(blocks().iter().any(|m| m.name == "equation"));
        assert_eq!(call("nothere", &[1.0]).unwrap_err(), "NAME");
    }

    #[test]
    fn fields_are_read_and_written_where_they_are() {
        set_up(None, &[]);
        let m = blocks().into_iter().find(|m| m.name == "chart").unwrap();
        let src = "kind: lines\nunit: %\nDay, Read\nMon: early, 3";
        let (set, body) = m.split(src);
        assert_eq!((set[0], set[1], set[2], body), (Some("lines"), None, Some("%"), "Day, Read\nMon: early, 3"));
        assert_eq!(m.with(src, &[("title".into(), "Week".into())]), "kind: lines\ntitle: Week\nunit: %\nDay, Read\nMon: early, 3");
        assert_eq!(m.with(src, &[("body".into(), "1, 2".into())]), "kind: lines\nunit: %\n1, 2");
        assert_eq!(fence("```chart\na\n```"), Some(("chart", "a")));
        assert_eq!(fence("```chart\n```"), Some(("chart", "")));
        assert!(fence("$$\nx\n$$").is_none() && block("```rust\nx\n```").is_none());
        for m in blocks() { let t = m.fresh(); let src = fence(&t).unwrap().1; assert_eq!(m.with(src, &[]), src, "{}", m.name); }
    }
}
