//! The command line: the same operations an agent has, for me in a terminal.

use std::io::{IsTerminal, Read};

use serde_json::{Map, Value, json};

use crate::eye::Eye;
use crate::link::call;
use crate::store::Store;
use crate::{mcp, plug};

const HELP: &str = "\
pentine                              open the app

Look
  pentine pages [words]              list my pages
  pentine show [page]                read a page: its text and every shape
  pentine see [page] -o out.png      draw a page as a picture
      --view slides|tasks|list|calendar|window   --slide 2   --shape ID   --light | --dark
  pentine find <words>               search everything, best first, with ids
      --page P   --kind note|table|board|video..   --limit 10
  pentine json [page]                a page exactly as it's saved
      --shape ID   --at /shapes/0/kind
  pentine open [page]                show it in the app (--view slides|tasks|list|calendar)
  pentine present [page]             present it, full screen (--slide 2)
  pentine slides [page] -o out.pdf   its slides as a PDF (--light | --dark)

Write and draw
  pentine new <title> [text]         a new page (--folder F, --template \"Study plan\")
  pentine write <text>               add to the page's text (--page P, --replace, --before)
  pentine flow <flow>                boxes and arrows, laid out (--page P, --right)
      pentine flow 'Read -> Recall -> ok?{Got it?}; ok? -> Done: yes; ok? -> Read: no'
  pentine add <kind> [text] [k=v..]  a shape: box note text math graph table card board ..
      pentine add web https://youtu.be/aircAruvnKk     a video, website or picture by its link
      pentine add image|video ./file                   or one of my files
      pentine add note 'Ask about $\\\\pi$' color=green
  pentine link <from> <to> [label]   an arrow between two shapes, by id or by what they say
  pentine set <id> k=v..             change a shape: text, color, x, y, w, h, fill, size ..
  pentine rm <id>..                  take shapes away
  pentine tidy                       lay the arrows and boxes out again

Files
  pentine import <file>              a PDF, a Markdown file, or a deck from Anki (.apkg, .colpkg)
  pentine cards <out.apkg>           save flashcards for Anki (--page P)

  pentine sync [folder or git url]   bring pages in step with other computers now
  pentine backup <out.zip>           every page and file in one
  pentine restore <file.zip>         bring back what's missing, and change nothing else

Tasks
  pentine tasks                      every open task (--page P, --lane L, --all)
  pentine task add <text>            --lane L  --due friday  --note N  --board B
  pentine task done|move|rm <task>   by id or words; move takes --lane L
  pentine task set <task> k=v..      text, note, due, color

Plugins
  pentine plugins                    what's there: blocks, functions, and which are on
  pentine plugin new <name>          start one as a file here (--kind block|picture|chart|functions)
  pentine plugin check <file>        run it and draw everything in it once
  pentine plugin add <file or link>  keep it, or change the one with the same name
  pentine plugin show <plugin>       its code
  pentine plugin rm <plugin>         take it away (kept in the deleted folder)
  pentine plugin guide               how to write one

  pentine delete <page> --yes        delete a page (kept in the deleted folder)
  pentine mcp                        serve my pages to an agent over MCP
  pentine mcp --config               what to paste into an agent's settings

A page is an id, or enough of its title. Without one it's the page that's open.
`-` for text reads standard input. --json prints the raw answer.
";

/// What came after the command: plain words, `k=v` pairs and `--options`.
#[derive(Default, Debug, PartialEq)]
struct Args { words: Vec<String>, with: Map<String, Value> }

const SWITCHES: [&str; 11] = ["json", "across", "replace", "before", "right", "down", "light", "dark", "all", "yes", "config"];

fn value(s: &str) -> Value {
    if s == "true" || s == "false" { return json!(s == "true"); }
    // `[[..]]` rows and numbers come through as they are, anything else is words.
    if s.starts_with('[') || s.parse::<f64>().is_ok() { serde_json::from_str(s).unwrap_or_else(|_| json!(s)) } else { json!(s) }
}

fn read(args: &[String], pairs: bool) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-o" { out.with.insert("out".into(), json!(it.next().ok_or("-o needs a file name")?)); continue; }
        if let Some(k) = a.strip_prefix("--").filter(|k| !k.is_empty()) {
            let (k, v) = match k.split_once('=') {
                Some((k, v)) => (k, json!(v)),
                None if SWITCHES.contains(&k) => (k, json!(true)),
                None => (k, json!(it.next().ok_or_else(|| format!("--{k} needs something after it"))?)),
            };
            out.with.insert(k.into(), v);
        } else if pairs && let Some((k, v)) = a.split_once('=').filter(|(k, _)| k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !k.is_empty()) {
            out.with.insert(k.into(), value(v));
        } else if a == "-" {
            let mut t = String::new();
            std::io::stdin().read_to_string(&mut t).map_err(|e| e.to_string())?;
            out.words.push(t);
        } else {
            out.words.push(a.clone());
        }
    }
    Ok(out)
}

/// Runs a command, or says there wasn't one and the app should open.
pub fn main(args: &[String]) -> Option<i32> {
    let first = args.first()?;
    match first.as_str() {
        "help" | "-h" | "--help" => { print!("{HELP}"); return Some(0); }
        "--version" | "-V" => { println!("pentine {}", env!("CARGO_PKG_VERSION")); return Some(0); }
        // Rune's own, for drawing scenes without a window.
        f if f.starts_with('-') => return None,
        _ => {}
    }
    let said = Store::open().map_err(|e| e.to_string()).and_then(|s| run(&s, first, &args[1..]));
    Some(match said {
        // A pipe that closed early has had enough.
        Ok(t) => { use std::io::Write; let _ = writeln!(std::io::stdout(), "{}", t.trim_end()); 0 }
        Err(e) => { eprintln!("pentine: {e}"); 1 }
    })
}

fn run(store: &Store, cmd: &str, rest: &[String]) -> Result<String, String> {
    let mut a = read(rest, matches!(cmd, "add" | "set" | "task" | "link"))?;
    let raw = a.with.remove("json").is_some();
    let mut words = std::mem::take(&mut a.words);
    let mut with = Value::Object(std::mem::take(&mut a.with));
    let say = |v: Value, f: fn(&Value) -> String| Ok(if raw { v.to_string() } else { f(&v) });
    let mut take = |n: &str| if words.is_empty() { Err(format!("{n} is missing. `pentine help` shows how")) } else { Ok(words.remove(0)) };
    match cmd {
        "pages" | "ls" => { if let Ok(q) = take("") { with["query"] = json!(q); } say(call(store, "list_pages", &with)?, pages) }
        "show" | "read" | "cat" => { if let Ok(p) = take("") { with["page"] = json!(p); } say(call(store, "read_page", &with)?, page) }
        "see" | "snap" => {
            if let Ok(p) = take("") { with["page"] = json!(p); }
            let out = with["out"].as_str().unwrap_or("pentine.png").to_owned();
            if let Some(id) = with["shape"].as_str() { with["shapes"] = json!(id.split(',').collect::<Vec<_>>()); }
            if with["light"] == true { with["dark"] = json!(false); }
            for k in ["x", "y", "w", "h", "width", "height"] { if let Some(n) = with[k].as_str().and_then(|s| s.parse::<f64>().ok()) { with[k] = json!(n); } }
            let seen = mcp::see(store, &mut Eye::default(), &with)?;
            std::fs::write(&out, &seen.png).map_err(|e| format!("Couldn't write {out}: {e}"))?;
            Ok(format!("{out}: {}", seen.about))
        }
        "find" | "search" => { with["query"] = json!(std::iter::once(take("What to find")?).chain(words).collect::<Vec<_>>().join(" ")); say(call(store, "search", &with)?, found) }
        "json" | "raw" => {
            if let Ok(p) = take("") { with["page"] = json!(p); }
            let v = call(store, "read_json", &with)?;
            if raw { Ok(v.to_string()) } else { serde_json::to_string_pretty(&v).map_err(|e| e.to_string()) }
        }
        "slides" => {
            if let Ok(p) = take("") { with["page"] = json!(p); }
            if with["light"] == true { with["dark"] = json!(false); }
            if crate::link::running(store) {
                call(store, "save", &json!({}))?;
                if with["page"].is_null() { with["page"] = call(store, "status", &json!({}))?["page"]["id"].clone(); }
            }
            let out = with["out"].as_str().unwrap_or("slides.pdf").to_owned();
            let (pdf, n) = Eye::default().pdf(store, &with)?;
            std::fs::write(&out, pdf).map_err(|e| format!("Couldn't write {out}: {e}"))?;
            Ok(format!("{out}: {n} slides"))
        }
        "open" | "present" => {
            if cmd == "present" { with["view"] = json!("slides"); }
            if let Ok(p) = take("") { with["page"] = json!(p); }
            let v = call(store, "open_page", &with)?;
            if v["running"] == false { start(v["page"]["id"].as_str().unwrap_or_default(), with["view"].as_str(), with["slide"].as_str())?; }
            say(v, |v| format!("Showing {}", v["page"]["title"].as_str().unwrap_or_default()))
        }
        "new" => {
            with["title"] = json!(take("A title")?);
            if let Ok(t) = take("") { with["text"] = json!(t); }
            say(call(store, "create_page", &with)?, |v| format!("{}  {}", v["id"].as_str().unwrap_or_default(), v["title"].as_str().unwrap_or_default()))
        }
        "write" => {
            with["text"] = json!(take("The text")?);
            with["how"] = json!(if with["find"].is_string() { "edit" } else if with["replace"] == true { "replace" } else if with["before"] == true { "prepend" } else { "append" });
            say(call(store, "write_text", &with)?, |v| format!("{} words on {}", v["words"], v["title"].as_str().unwrap_or_default()))
        }
        "flow" => {
            with["flow"] = json!(take("The flow")?);
            if with["right"] == true || with["across"] == true { with["direction"] = json!("right"); } else if with["down"] == true { with["direction"] = json!("down"); }
            say(call(store, "build_flow", &with)?, |v| list(&v["boxes"]).iter().map(|b| format!("{}  {}", text(b, "id"), text(b, "text").replace('\n', " "))).collect::<Vec<_>>().join("\n"))
        }
        "add" | "set" | "link" => {
            let page = with.as_object_mut().and_then(|o| o.remove("page"));
            match cmd {
                "add" => {
                    with["kind"] = json!(take("What to add")?);
                    if let Ok(t) = take("") {
                        let media = matches!(with["kind"].as_str(), Some("web" | "website" | "link" | "youtube" | "video" | "image" | "picture"));
                        // The app may be running somewhere else, so it needs the whole path.
                        let file = std::path::Path::new(&t).canonicalize().ok().filter(|_| media).map(|p| p.display().to_string());
                        with[if media { "url" } else { "text" }] = json!(file.unwrap_or(t));
                    }
                }
                "set" => with["id"] = json!(take("The shape's id")?),
                _ => {
                    (with["kind"], with["from"], with["to"]) = (json!("arrow"), json!(take("Where it starts")?), json!(take("Where it ends")?));
                    if let Ok(t) = take("") { with["text"] = json!(t); }
                }
            }
            let a = json!({ "page": page, "shapes": [with] });
            say(call(store, "draw", &a)?, |v| list(&v["shapes"]).iter().map(|s| text(s, "id")).collect::<Vec<_>>().join("\n"))
        }
        "import" => {
            let f = take("The file")?;
            with["file"] = json!(std::path::Path::new(&f).canonicalize().map_err(|e| format!("Can't read {f}: {e}"))?.display().to_string());
            say(call(store, "bring_in", &with)?, |v| if v["started"] == true { "Pentine is open and is bringing it in".into() } else {
                list(&v["pages"]).iter().map(|p| format!("{}  {}", text(p, "id"), text(p, "title"))).chain(v["said"].as_str().map(str::to_owned)).collect::<Vec<_>>().join("\n")
            })
        }
        "sync" => {
            let to = take("").ok().map(|t| crate::sync::Place::read(&t).ok_or(format!("“{t}” isn't a folder or a repository"))).transpose()?;
            if crate::link::running(store) { return say(call(store, "sync", &json!({ "to": to }))?, |_| "Pentine is open and is syncing now".into()); }
            let mut p = store.prefs();
            if to.is_some() { p.sync = to; crate::sync::afresh(store); store.save_prefs(&p).map_err(|e| e.to_string())?; }
            let at = p.sync.ok_or("Say where: pentine sync <folder or git url>")?;
            crate::sync::run(store, &at, &mut |c| crate::sync::on_disk(store, c)).map(|r| r.say())
        }
        "backup" => {
            let f = take("The file to save to")?;
            if crate::link::running(store) { call(store, "save", &json!({}))?; }
            crate::sync::backup(store, std::path::Path::new(&f)).map(|n| format!("{f}: {n} pages"))
        }
        "restore" => {
            let f = take("The backup")?;
            if crate::link::running(store) { return Err("Pentine is open. Restore from Settings, Data, or close it first".into()); }
            crate::sync::restore(store, std::path::Path::new(&f), &mut |c| crate::sync::on_disk(store, c))
        }
        "cards" => {
            let f = take("The file to save to")?;
            with["file"] = json!(std::path::absolute(&f).map_err(|e| e.to_string())?.display().to_string());
            say(call(store, "save_cards", &with)?, |v| format!("{}: {} cards", text(v, "file"), v["cards"]))
        }
        "rm" => {
            with["ids"] = json!(std::iter::once(take("The shape's id")?).chain(words).collect::<Vec<_>>());
            say(call(store, "remove", &with)?, |v| format!("Removed {}", v["removed"]))
        }
        "tidy" => { if let Ok(p) = take("") { with["page"] = json!(p); } say(call(store, "tidy", &with)?, |v| format!("Moved {}", v["moved"])) }
        "delete" => {
            let p = take("The page")?;
            if with["yes"] != true { return Err(format!("This deletes the page “{p}” and everything on it. Add --yes to do it")); }
            say(call(store, "delete_page", &json!({ "page": p }))?, |v| format!("Deleted {}. It's in {}", text(v, "deleted"), text(v, "kept_in")))
        }
        "tasks" => { if with["all"] == true { with["done"] = json!(true); } say(call(store, "list_tasks", &with)?, tasks) }
        "task" => {
            let what = take("add, done, move, set or rm")?;
            let named = take("The task")?;
            let op = if what == "add" { with["text"] = json!(named); "add_task" } else { with["task"] = json!(named); "update_task" };
            match what.as_str() {
                "add" | "set" => {}
                "done" => with["done"] = json!(true),
                "move" => if !with["lane"].is_string() { with["lane"] = json!(take("--lane, where to move it,")?); },
                "rm" => with["delete"] = json!(true),
                w => return Err(format!("“{w}” isn't something to do to a task. There's add, done, move, set and rm")),
            }
            say(call(store, op, &with)?, |v| if v["deleted"] == true { "Deleted".into() } else { format!("{}  {}", text(v, "id"), text(v, "lane")) })
        }
        "plugins" => say(call(store, "list_plugins", &with)?, plugins),
        "plugin" => {
            let what = take("new, check, add, show, rm or guide")?;
            let file = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("Can't read {p}: {e}"));
            match what.as_str() {
                "guide" => Ok(plug::GUIDE.into()),
                "new" => {
                    let name = take("Its name")?;
                    const KINDS: [&str; 4] = ["block", "picture", "chart", "functions"];
                    let kind = with["kind"].as_str().unwrap_or("block");
                    let i = KINDS.iter().position(|k| *k == kind).ok_or_else(|| format!("“{kind}” isn't a kind. There's {}", KINDS.join(", ")))?;
                    let out = format!("{}.js", plug::slug(&name));
                    // One that's there already is left as it is.
                    std::fs::File::create_new(&out).and_then(|mut f| std::io::Write::write_all(&mut f, plug::born(&name, i).as_bytes())).map_err(|e| format!("Couldn't write {out}: {e}"))?;
                    Ok(format!("{out}\nChange it, then: pentine plugin check {out}, pentine plugin add {out}"))
                }
                "check" => say(plug::check(&file(&take("The file")?)?)?, checked),
                "add" => {
                    let from = take("The file or link")?;
                    with["code"] = json!(if from.starts_with("https://") || from.starts_with("http://") { crate::web::code(&from)? } else { file(&from)? });
                    say(call(store, "save_plugin", &with)?, |v| format!("Added as {}\n{}{}", text(v, "id"), checked(v), v["warning"].as_str().map_or_else(String::new, |w| format!("\n{w}"))))
                }
                "show" => { with["plugin"] = json!(take("The plugin")?); say(call(store, "list_plugins", &with)?, |v| text(&v["plugins"][0], "code")) }
                "rm" => { with["plugin"] = json!(take("The plugin")?); say(call(store, "remove_plugin", &with)?, |v| format!("Removed {}. It's in the deleted folder", text(v, "removed"))) }
                w => Err(format!("“{w}” isn't something to do with a plugin. There's new, check, add, show, rm and guide")),
            }
        }
        "mcp" => {
            if with["config"] == true { return config(store); }
            if std::io::stdin().is_terminal() { eprintln!("Serving MCP on standard input. An agent starts this itself: `pentine mcp --config` shows what to give it."); }
            mcp::serve(store).map_err(|e| e.to_string())?;
            Ok(String::new())
        }
        c => Err(format!("“{c}” isn't a command. `pentine help` lists them")),
    }
}

/// Opens the app at a page, on its own.
fn start(id: &str, view: Option<&str>, slide: Option<&str>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let null = std::process::Stdio::null;
    std::process::Command::new(exe).env("PENTINE_OPEN", id).env("PENTINE_VIEW", view.unwrap_or("page")).env("PENTINE_SLIDE", slide.unwrap_or("1"))
        .stdin(null()).stdout(null()).stderr(null()).spawn().map(|_| ()).map_err(|e| format!("Couldn't open the app: {e}"))
}

fn config(store: &Store) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let mut one = json!({ "command": exe, "args": ["mcp"] });
    if crate::store::home_override().is_some() { one["env"] = json!({ "PENTINE_HOME": store.root() }); }
    let all = serde_json::to_string_pretty(&json!({ "mcpServers": { "pentine": one } })).map_err(|e| e.to_string())?;
    Ok(format!("{all}\n\nClaude Code: claude mcp add pentine -- {exe} mcp\nCodex:       codex mcp add pentine -- {exe} mcp"))
}

// For reading.

fn list(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }
fn text(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_owned() }

fn pages(v: &Value) -> String {
    let all = list(&v["pages"]);
    if all.is_empty() { return "No pages.".into(); }
    all.iter().map(|p| {
        let folder = if p["folder"].is_string() { format!("{} / ", text(p, "folder")) } else { String::new() };
        let tasks = p["open_tasks"].as_u64().map_or_else(String::new, |n| format!(", {n} open tasks"));
        format!("{}{}  {folder}{}  ({} words, {} shapes{tasks})", if p["open"] == true { "* " } else { "  " }, text(p, "id"), text(p, "title"), p["words"], p["shapes"])
    }).collect::<Vec<_>>().join("\n")
}

fn page(v: &Value) -> String {
    let shapes = list(&v["shapes"]);
    let name = |id: &Value| shapes.iter().find(|s| s["id"] == *id).map(|s| text(s, "text")).filter(|t| !t.is_empty()).unwrap_or_else(|| id.as_str().unwrap_or("nothing").to_owned());
    let mut out = format!("{}\n\n{}\n", text(v, "title"), text(v, "text"));
    if !shapes.is_empty() { out.push_str("\nOn the page:\n"); }
    for s in shapes {
        let what = match s["kind"].as_str() {
            Some("arrow" | "line") => format!("{} to {}{}", name(&s["from"]), name(&s["to"]), if s["text"].is_string() { format!(" ({})", text(s, "text")) } else { String::new() }),
            Some("board") => format!("{}: {}", text(s, "text"), list(&s["lanes"]).iter().map(|l| format!("{} {}", text(l, "name"), list(&l["tasks"]).len())).collect::<Vec<_>>().join(", ")),
            _ => text(s, "text"),
        };
        out.push_str(&format!("  {}  {:8} {}\n", text(s, "id"), text(s, "kind"), what.replace('\n', " / ")));
    }
    out
}

fn plugins(v: &Value) -> String {
    list(&v["plugins"]).iter().map(|p| {
        let mut out = format!("{}{}  {}\n", text(p, "id"), if p["on"] == false { " (off)" } else { "" }, p["error"].as_str().map_or_else(|| text(p, "about"), str::to_owned));
        for b in list(&p["blocks"]) { out.push_str(&format!("  {:14} {}\n", text(b, "name"), text(b, "about"))); }
        for f in list(&p["functions"]) { out.push_str(&format!("  {}  {}\n", text(f, "call"), text(f, "about"))); }
        out
    }).collect::<Vec<_>>().join("\n")
}

/// What a plugin adds, once it's been run.
fn checked(v: &Value) -> String {
    let names = |k: &str, f: fn(&Value) -> String| { let n = list(&v[k]).iter().map(f).collect::<Vec<_>>(); if n.is_empty() { String::new() } else { format!("\n  {k}: {}", n.join(", ")) } };
    format!("It runs.{}{}", names("blocks", |b| text(b, "name")), names("functions", |f| f.as_str().unwrap_or_default().to_owned()))
}

fn found(v: &Value) -> String {
    let all = list(&v["found"]);
    if all.is_empty() { return "Nothing found.".into(); }
    // The id is the shape's, for `set` and `see --shape`, or else the page's.
    all.iter().map(|h| {
        let id = h["shape"].as_str().or(h["page"].as_str()).unwrap_or_default();
        format!("{id}  {:8} {}{}", text(h, "kind"), text(h, "title"), if h["line"].is_string() { format!(": {}", text(h, "line")) } else { String::new() })
    }).collect::<Vec<_>>().join("\n")
}

fn tasks(v: &Value) -> String {
    let all = list(&v["tasks"]);
    if all.is_empty() { return "No open tasks.".into(); }
    let mut out = String::new();
    let mut last = String::new();
    for t in all {
        let head = format!("{} / {}", text(t, "page"), text(t, "lane"));
        if head != last { out.push_str(&format!("{}{head}\n", if last.is_empty() { "" } else { "\n" })); last = head; }
        let due = t["due"].as_str().map_or_else(String::new, |d| format!("  due {d}{}", if t["done"] != true && d < v["today"].as_str().unwrap_or_default() { ", late" } else { "" }));
        out.push_str(&format!("  {}  {}{due}\n", text(t, "id"), text(t, "text")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> { s.iter().map(|s| (*s).to_owned()).collect() }

    #[test]
    fn words_options_and_pairs_are_told_apart() {
        let a = read(&args(&["note", "y = a x", "color=green", "w=300", "--page", "Limits", "--right"]), true).unwrap();
        assert_eq!(a.words, ["note", "y = a x"]);
        assert_eq!(Value::Object(a.with), json!({ "color": "green", "w": 300, "page": "Limits", "right": true }));
        assert!(read(&args(&["--page"]), false).is_err());
        assert_eq!(main(&[]), None);
        assert_eq!(main(&args(&["--scene", "board"])), None);
    }
}
