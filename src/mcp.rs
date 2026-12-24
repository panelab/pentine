//! `pentine mcp`: the Model Context Protocol over standard input and output, so an agent can read,
//! see and draw on my pages.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::agent::OPS;
use crate::eye::{Eye, Seen};
use crate::link::{base64, call, unbase64};
use crate::store::Store;

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const HOW: &str = "Pentine holds my notes. Each page is a text column (Markdown, LaTeX, flashcards) on an endless board with shapes, arrows, graphs, tables and kanban boards on and around it. \
To get to something fast use search: it gives ids and places. Otherwise start with list_pages or read_page, and read_json for a page exactly as saved. To draw a workflow or diagram use build_flow, and draw for anything else or for changes. Look with see after drawing, and fix what overlaps or reads badly. \
Any page can be presented as slides (open_page or see with view slides). In its text `---` starts a slide, `layout: two-cols` (cover, center, quote, fact, full, image-left) and another `---` right after set one up, `::right::` starts the second column, `* ` bullets come in a click at a time, `+++` holds back the rest, ```lang {1|2-3} lights lines a click each, and <!-- --> is a speaker note. \
A page can also hold blocks from plugins: worked equations, trigonometry, charts, tables that add up, timelines. Each is a fence with its name, like ```unit-circle, and list_plugins shows them all with examples. When none fits, write one with save_plugin. \
Changes show in the open window at once and I can undo them. Positions are in points: x runs right, y runs down.";

fn see_tool() -> Value {
    json!({ "name": "see", "title": "See", "annotations": { "readOnlyHint": true, "openWorldHint": false },
        "description": "Look at a page or view as a picture. The whole page unless shapes or an area are given. window is exactly what's on my screen now, when Pentine is open.",
        "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
            "page": { "type": "string", "description": "Page id or title. Leave out for the open page." },
            "view": { "type": "string", "enum": ["page", "slides", "tasks", "list", "calendar", "window"], "description": "slides is the page as it's presented, one slide a picture" },
            "slide": { "type": "integer", "description": "Which slide, from 1" },
            "shapes": { "type": "array", "items": { "type": "string" }, "description": "Only the part of the page round these" },
            "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" },
            "dark": { "type": "boolean", "description": "Light or dark. My own setting otherwise." },
            "width": { "type": "number", "description": "Picture size in pixels" }, "height": { "type": "number" },
        } } })
}

fn tools() -> Value {
    let mut all = vec![see_tool()];
    all.extend(OPS.iter().map(|o| json!({ "name": o.name, "description": o.about, "inputSchema": (o.takes)(),
        "annotations": { "readOnlyHint": o.reads, "destructiveHint": matches!(o.name, "delete_page" | "remove" | "remove_plugin"), "openWorldHint": false } })));
    json!({ "tools": all })
}

/// A picture of a view, from the window when that's what's asked for.
pub fn see(store: &Store, eye: &mut Eye, a: &Value) -> Result<Seen, String> {
    if a["view"] == "window" {
        let now = call(store, "status", &json!({}))?;
        if now["running"] == false { return Err("Pentine isn't open, so there's no window to see. Look at a page instead".into()); }
        let Some(png) = call(store, "window", &json!({})).ok().and_then(|v| unbase64(v["png"].as_str()?)) else {
            // Out of sight: the same thing drawn again, from what it says it's showing.
            call(store, "save", &json!({}))?;
            let view = now["view"].as_str().filter(|v| matches!(*v, "tasks" | "list" | "calendar" | "slides")).unwrap_or("page");
            let s = eye.see(store, &json!({ "page": now["page"]["id"], "view": view, "slide": now["slide"] }))?;
            return Ok(Seen { about: format!("The window is out of sight, so this is its page drawn afresh. {} {now}", s.about), ..s });
        };
        return Ok(Seen { png, about: format!("My window now. {now}") });
    }
    // What's been typed and not saved yet should be in the picture.
    if crate::link::running(store) {
        call(store, "save", &json!({}))?;
        if a["page"].is_null() && a["view"].as_str().is_none_or(|v| v == "page") {
            let now = call(store, "status", &json!({}))?;
            let mut a = a.clone();
            a["page"] = now["page"]["id"].clone();
            return eye.see(store, &a);
        }
    }
    eye.see(store, a)
}

fn tool(store: &Store, eye: &mut Eye, name: &str, a: &Value) -> Value {
    let done = if name == "see" {
        see(store, eye, a).map(|s| json!([{ "type": "image", "data": base64(&s.png), "mimeType": "image/png" }, { "type": "text", "text": s.about }]))
    } else if OPS.iter().any(|o| o.name == name) {
        call(store, name, a).map(|v| json!([{ "type": "text", "text": v.to_string() }]))
    } else {
        Err(format!("There's no tool called {name}"))
    };
    match done { Ok(c) => json!({ "content": c }), Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }) }
}

/// The answer to one message, or nothing for a notification.
fn answer(store: &Store, eye: &mut Eye, m: &Value) -> Option<Value> {
    let id = m.get("id").filter(|v| !v.is_null())?;
    let p = &m["params"];
    let r = match m["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let asked = p["protocolVersion"].as_str().unwrap_or_default();
            Ok(json!({ "protocolVersion": VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]), "capabilities": { "tools": {} },
                "serverInfo": { "name": "pentine", "version": env!("CARGO_PKG_VERSION") }, "instructions": HOW }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools()),
        "tools/call" => {
            let none = json!({});
            Ok(tool(store, eye, p["name"].as_str().unwrap_or_default(), p.get("arguments").filter(|a| a.is_object()).unwrap_or(&none)))
        }
        other => Err(json!({ "code": -32601, "message": format!("Method not found: {other}") })),
    };
    Some(match r { Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }), Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }) })
}

pub fn serve(store: &Store) -> std::io::Result<()> {
    let mut eye = Eye::default();
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() { continue; }
        let back = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(all)) => { let r: Vec<Value> = all.iter().filter_map(|m| answer(store, &mut eye, m)).collect(); (!r.is_empty()).then_some(Value::Array(r)) }
            Ok(m) => answer(store, &mut eye, &m),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("Parse error: {e}") } })),
        };
        if let Some(b) = back { writeln!(out, "{b}")?; out.flush()?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_it_can_do_and_does_it() {
        let root = std::env::temp_dir().join(format!("pentine-mcp-{}", crate::model::new_id()));
        let (store, mut eye) = (Store::at(&root).unwrap(), Eye::default());
        let mut ask = |m: Value| answer(&store, &mut eye, &m);
        let hello = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert!(ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let all = ask(json!({ "id": 2, "method": "tools/list" })).unwrap();
        assert_eq!(all["result"]["tools"].as_array().unwrap().len(), OPS.len() + 1);

        let mut run = |name: &str, a: Value| {
            let r = ask(json!({ "id": 3, "method": "tools/call", "params": { "name": name, "arguments": a } })).unwrap()["result"].take();
            let t = r["content"][0]["text"].as_str().unwrap().to_owned();
            if r["isError"] == true { Err(t) } else { Ok(serde_json::from_str::<Value>(&t).unwrap()) }
        };
        let page = run("create_page", json!({ "title": "Cells", "text": "# Cells" })).unwrap()["id"].clone();
        let f = run("build_flow", json!({ "page": page, "flow": "Read -> Recall -> Test: 2 days" })).unwrap();
        assert_eq!((f["boxes"].as_array().unwrap().len(), f["arrows"].as_array().unwrap().len()), (3, 2));
        assert!(run("draw", json!({ "page": "Nope", "shapes": [{ "kind": "box" }] })).unwrap_err().contains("“Cells”"));
        // It's all on disk for the next run to find.
        let p = run("read_page", json!({ "page": "cells" })).unwrap();
        assert_eq!((p["shapes"].as_array().unwrap().len(), p["text"].as_str().unwrap()), (5, "# Cells"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
