//! The line between the app on screen and anything outside it. The app listens on a socket in its
//! data folder, so a change made from a terminal or by an agent shows straight away. With no app
//! running, the files are changed where they are.

use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::{OnceLock, mpsc::channel};
use std::time::Duration;

use rune::{AppHandle, Pixels, Tx};
use serde_json::{Value, json};

use crate::agent::{self, Res};
use crate::app::App;
use crate::store::Store;

/// The way into the app from another thread. It works with the window covered, when no frame is
/// drawn and `poll` isn't called.
pub static APP: OnceLock<AppHandle<App>> = OnceLock::new();

/// In the data folder, or somewhere shorter when that's deeper than a socket's name can be long.
#[cfg(unix)]
fn path(store: &Store) -> PathBuf {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let at = store.root().join("app.sock");
    if at.as_os_str().len() < 100 { return at; }
    let mut h = DefaultHasher::new();
    std::path::absolute(store.root()).unwrap_or_else(|_| store.root().to_owned()).hash(&mut h);
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("canvas-{:x}.sock", h.finish()))
}

fn told(r: Res) -> Value { match r { Ok(v) => json!({ "ok": v }), Err(e) => json!({ "error": e }) } }

/// Starts listening, unless another window has these pages already.
#[cfg(unix)]
pub fn listen(store: &Store) -> Option<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    let app = APP.get()?;
    let at = path(store);
    if UnixStream::connect(&at).is_ok() { return None; }
    // Left behind by a run that was killed.
    let _ = std::fs::remove_file(&at);
    let l = UnixListener::bind(&at).ok()?;
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).ok()?;
    std::thread::spawn(move || for s in l.incoming().flatten() {
        std::thread::spawn(move || {
            let Ok(mut out) = s.try_clone() else { return };
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                let answer = match serde_json::from_str::<Value>(&line) {
                    Ok(v) => {
                        let (back, got) = channel();
                        // A window that's out of sight isn't drawn, so it may never have a picture to give.
                        let wait = if v["op"] == "window" { 1500 } else { 8000 };
                        app.update_if(move |s, tx| s.answer(&v, move |r| { let _ = back.send(r); }, tx));
                        got.recv_timeout(Duration::from_millis(wait)).unwrap_or_else(|_| Err("Pentine is open but didn't answer".into()))
                    }
                    Err(e) => Err(format!("That isn't JSON: {e}")),
                };
                if writeln!(out, "{}", told(answer)).is_err() { return; }
            }
        });
    });
    Some(())
}

#[cfg(not(unix))]
pub fn listen(_: &Store) -> Option<()> { None }

/// Asks the app on screen. Nothing when there isn't one.
#[cfg(unix)]
fn ask(store: &Store, op: &str, with: &Value) -> Option<Res> {
    let mut s = std::os::unix::net::UnixStream::connect(path(store)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    writeln!(s, "{}", json!({ "op": op, "with": with })).ok()?;
    let mut line = String::new();
    let read = BufReader::new(s).read_line(&mut line);
    if !matches!(read, Ok(n) if n > 0) { return Some(Err("Pentine is open but didn't answer".into())); }
    let mut v: Value = serde_json::from_str(&line).unwrap_or_default();
    Some(match v.get("error").and_then(Value::as_str) { Some(e) => Err(e.to_owned()), None => Ok(v["ok"].take()) })
}

#[cfg(not(unix))]
fn ask(_: &Store, _: &str, _: &Value) -> Option<Res> { None }

pub fn running(store: &Store) -> bool { ask(store, "status", &json!({})).is_some_and(|r| r.is_ok()) }

/// Runs an operation in the app when it's open, and on the files when it isn't.
pub fn call(store: &Store, op: &str, with: &Value) -> Res {
    if let Some(r) = ask(store, op, with) { return r; }
    let mut app = crate::app_from(store)?;
    let r = agent::run(&mut app, op, with)?;
    if !app.dirty.is_empty() {
        app.read_links();
        // A page that couldn't be read is a different matter from one that couldn't be saved.
        app.problem = None;
        app.save();
        if let Some(p) = app.problem.take() { return Err(p); }
    }
    let mut r = r;
    if matches!(op, "open_page" | "status") { r["running"] = json!(false); }
    Ok(r)
}

impl App {
    /// Answers one thing asked over the socket. True when it changed what's on screen.
    fn answer(&mut self, v: &Value, back: impl FnOnce(Res) + Send + 'static, tx: &mut Tx) -> bool {
        let op = v["op"].as_str().unwrap_or_default();
        if op == "window" {
            tx.capture_subtree("root", move |_: &mut App, px: Result<Pixels, String>, _: &mut Tx| {
                back(px.and_then(|p| p.to_png().map_err(|e| e.to_string())).map(|p| json!({ "png": base64(&p), "view": "window" })));
            });
            return true;
        }
        let r = agent::run(self, op, &v["with"]);
        let changed = !matches!(op, "status" | "save") && !agent::OPS.iter().any(|o| o.name == op && o.reads);
        if changed {
            // The next frame may be a long way off, and saving waits for one.
            if !self.dirty.is_empty() { self.save(); }
            // Links it brought are read now, not when the window is next in sight.
            self.roll_on(tx);
            tx.instant();
        }
        back(r);
        changed
    }
}

pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 { out.push(if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' }); }
    }
    out
}

pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None };
        (n, bits) = (n << 6 | u32::from(v), bits + 6);
        if bits >= 8 { bits -= 8; out.push((n >> bits) as u8); }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
        let b: Vec<u8> = (0..=255).collect();
        assert_eq!(unbase64(&base64(&b)).unwrap(), b);
    }
}
