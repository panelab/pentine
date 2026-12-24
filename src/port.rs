//! Pages in and out as Markdown files, the way Obsidian and most other apps keep them.

use std::path::{Path, PathBuf};

use rune::{FileDialogOptions, Tx};

use crate::app::App;
use crate::model::*;
use crate::write::embed;

/// A page's text for any other app: tables, graphs and the rest that sit in it are written out.
pub fn markdown(p: &Page) -> String {
    let mut out: Vec<String> = Vec::new();
    if !p.title.trim().is_empty() { out.push(format!("# {}", p.title.trim())); }
    for b in crate::write::split(&p.note) {
        let Some(id) = embed(&b) else { out.push(b); continue };
        let Some(s) = p.shapes.iter().find(|s| s.id == id) else { continue };
        out.extend(shape(s));
    }
    // What's only on the board comes after, from the top down.
    let set: Vec<Id> = p.note.lines().filter_map(embed).collect();
    let mut loose: Vec<&Shape> = p.shapes.iter().map(|s| &**s).filter(|s| !set.contains(&s.id)).collect();
    loose.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal));
    let loose: Vec<String> = loose.into_iter().filter_map(shape).collect();
    if !loose.is_empty() { out.push("---".into()); out.extend(loose); }
    out.join("\n\n") + "\n"
}

fn shape(s: &Shape) -> Option<String> {
    let said = |t: &str| (!t.trim().is_empty()).then(|| t.trim().to_owned());
    match &s.kind {
        Kind::Text { src } => said(src),
        Kind::Note { src } => said(src).map(|t| format!("> {}", t.replace('\n', "\n> "))),
        Kind::Geo { label, .. } => said(label),
        Kind::Math { src } => said(src).map(|t| format!("$$\n{t}\n$$")),
        Kind::Plot { src, .. } => said(src).map(|t| format!("```graph\n{t}\n```")),
        Kind::Card { front, back, .. } => said(front).map(|f| format!("{} :: {}", f.replace('\n', " "), back.replace('\n', " "))),
        Kind::Mark { words, .. } => said(words).map(|t| format!("> {}", t.replace('\n', "\n> "))),
        Kind::Web { url, title, .. } => Some(format!("[{}]({url})", said(title).unwrap_or_else(|| url.clone()))),
        Kind::Kanban { name, lanes } => Some(format!("**{name}**\n\n{}", lanes.iter().map(|l| format!("- {}{}", l.name, l.tasks.iter().map(|t| format!("\n  - [{}] {}", if l.done { "x" } else { " " }, t.text)).collect::<String>())).collect::<Vec<_>>().join("\n"))),
        Kind::Sheet { cells, .. } => {
            let used = cells.iter().rposition(|r| r.iter().any(|c| !c.trim().is_empty()))? + 1;
            let wide = cells.iter().filter_map(|r| r.iter().rposition(|c| !c.trim().is_empty())).max()? + 1;
            let line = |r: &Vec<String>| format!("| {} |", (0..wide).map(|c| r.get(c).map_or("", String::as_str).replace('|', "\\|")).collect::<Vec<_>>().join(" | "));
            let mut v = vec![line(&cells[0]), format!("|{}", " --- |".repeat(wide))];
            v.extend(cells[1..used].iter().map(line));
            Some(v.join("\n"))
        }
        _ => None,
    }
}

/// A Markdown file as a page, named after the file unless it starts with its own title.
pub fn page(name: &str, t: &str) -> Page {
    let t = t.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut t = t.trim_start();
    // Notes from other apps can start with a few settings of theirs.
    if let Some(rest) = t.strip_prefix("---\n") && let Some(n) = rest.find("\n---") && rest[..n].lines().all(|l| l.trim().is_empty() || l.contains(':') || l.starts_with([' ', '-', '#'])) && !rest[..n].contains("layout:") {
        t = rest[n + 4..].trim_start();
    }
    let mut p = Page::new(name);
    if let Some(head) = t.strip_prefix("# ") {
        let (title, rest) = head.split_once('\n').unwrap_or((head, ""));
        // Links go by the file's name, so that stays unless it's the same but for its letters.
        if title.trim().eq_ignore_ascii_case(name) || name.is_empty() { title.trim().clone_into(&mut p.title); t = rest.trim_start(); }
    }
    t.trim_end().clone_into(&mut p.note);
    p
}

fn free(dir: &Path, name: &str) -> PathBuf {
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
    let name = if name.trim().is_empty() { "Untitled" } else { name.trim() };
    (1..).map(|n| dir.join(if n == 1 { format!("{name}.md") } else { format!("{name} {n}.md") })).find(|p| !p.exists()).unwrap_or_default()
}

pub fn downloads() -> Option<PathBuf> { let home = std::env::var_os("HOME").map(PathBuf::from)?; Some(Some(home.join("Downloads")).filter(|d| d.is_dir()).unwrap_or(home)) }

impl App {
    pub fn save_markdown(&mut self, every: bool) {
        self.finish_edit();
        let Some(mut dir) = downloads() else { return };
        if every {
            dir = (1..).map(|n| dir.join(if n == 1 { "Pentine pages".to_owned() } else { format!("Pentine pages {n}") })).find(|p| !p.exists()).unwrap_or_default();
        }
        let write = |p: &Page| -> std::io::Result<PathBuf> {
            let at = if every && !p.folder.is_empty() { dir.join(p.folder.replace(['/', '\\'], " ").trim_matches(['.', ' '])) } else { dir.clone() };
            std::fs::create_dir_all(&at)?;
            let to = free(&at, &crate::side::called(p));
            std::fs::write(&to, markdown(p)).map(|()| to)
        };
        let done = if every { self.pages.iter().try_for_each(|p| write(p).map(drop)).map(|()| dir.clone()) } else { write(self.page()) };
        match done { Ok(to) => self.tell_me(format!("Saved to {}", to.display())), Err(e) => self.problem = Some(format!("Couldn't save it: {e}")) }
    }

    /// Makes a page of each Markdown file, and opens the last. A name that's taken gets a number.
    pub fn bring_pages(&mut self, files: &[PathBuf]) {
        let mut n = 0;
        for f in files {
            let t = match std::fs::read_to_string(f) { Ok(t) => t, Err(e) => { self.problem = Some(format!("Couldn't read {}: {e}", f.display())); continue } };
            let mut p = page(&f.file_stem().unwrap_or_default().to_string_lossy(), &t);
            let name = p.title.clone();
            for k in 2.. { if self.page_called(&p.title).is_none() { break; } p.title = format!("{name} {k}"); }
            self.add_page(p);
            n += 1;
        }
        if n > 0 { self.tell_me(if n == 1 { "Brought in 1 page".to_owned() } else { format!("Brought in {n} pages") }); }
    }

    pub fn choose_pages(&mut self, tx: &mut Tx) {
        self.finish_edit();
        tx.open_files(FileDialogOptions { title: "Bring in Markdown files".into(), filters: vec![("Markdown".into(), vec!["md".into(), "markdown".into(), "txt".into()])], ..Default::default() },
            |s: &mut App, r: Result<Option<Vec<PathBuf>>, rune::FileDialogError>, _: &mut Tx| match r {
                Ok(Some(p)) => s.bring_pages(&p),
                Ok(None) => {}
                Err(e) => s.problem = Some(format!("Couldn't open the file picker: {e}. Dropping files on the page works too")),
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn a_page_goes_out_as_markdown_and_comes_back() {
        let mut p = Page::new("Rates");
        let t = Shape::new(Kind::Sheet { name: "T".into(), cols: vec![90.0; 3], cells: vec![vec!["x".into(), "y".into(), String::new()], vec!["1".into(), "a|b".into(), String::new()], vec![String::new(); 3]] }, 0.0, 0.0, 1.0, 1.0, Style::default());
        p.note = format!("One [[Two]].\n\n[[{}]]\n\nEnd.", t.id);
        p.shapes = vec![Rc::new(t), Rc::new(Shape::new(Kind::Note { src: "aside\nmore".into() }, 9.0, 9.0, 1.0, 1.0, Style::default()))];
        let md = markdown(&p);
        assert_eq!(md, "# Rates\n\nOne [[Two]].\n\n| x | y |\n| --- | --- |\n| 1 | a\\|b |\n\nEnd.\n\n---\n\n> aside\n> more\n");
        let back = page("rates", &md);
        assert!(back.title == "Rates" && back.note.starts_with("One [[Two]]."), "{} {}", back.title, back.note);
        assert_eq!(page("File", "---\ntags: [a]\n---\n# Other\nHi").note, "# Other\nHi", "links go by the file's name");
        assert_eq!(page("Deck", "---\nlayout: cover\n---\nHi").note, "---\nlayout: cover\n---\nHi", "a slide's settings are its own");
    }
}
