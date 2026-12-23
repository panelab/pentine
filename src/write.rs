//! The page's text: Markdown split into blocks, each typed into where it stands while the rest
//! stays rendered. A `[[id]]` block makes room in the text for a graph, sheet, chart or image, and
//! ink drawn over words follows them when text above grows.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Color, Cx, El, Key, KeyEvent, Shape as Path, TextEdit, TextStyle, Tx, col, el, memo, row, text, text_input};
use rune_kit::math;

use crate::app::{App, Gesture, Snapshot, Tool};
use crate::board::{CODE, TABLE, TABLE_Y, far, field, inked, md, plate};
use crate::geom::Rect;
use crate::graph;
use crate::kanban;
use crate::grid::{self, Grid};
use crate::model::*;
use crate::part::{Alert, Cutout, Part, alert, closed, drawn, fence, table};
use crate::theme::*;
use crate::plug::{self, Made};
use crate::block::{self, Form, Spot};

const TOP: f32 = 52.0;
const FOOT: f32 = 140.0;
pub const GAP: f32 = 10.0;
const LEAST_H: f32 = 1040.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Block { pub id: u64, pub text: String }

impl Block { pub fn new(text: impl Into<String>) -> Block { Block { id: new_id(), text: text.into() } } }

pub struct Writing {
    pub id: u64,
    pub edit: TextEdit,
    pub before: Snapshot,
    /// Which line of the slash menu is lit.
    pub pick: usize,
    /// What of the block the field has.
    pub cut: Cutout,
    /// The block as it's drawn while it's typed: a table as it was when I came to the cell, math
    /// and diagrams as they last made sense.
    pub shown: String,
    /// The form for a plugin's block.
    pub form: Option<Form>,
    /// When what's typed gets drawn, if that's still to come.
    due: Option<Instant>,
    /// Escape put the names away for the link that starts here.
    hush: Option<usize>,
    /// How the block read and how tall it was before.
    was: (String, f32),
}

impl Writing {
    /// The whole block, with what's typed in it.
    pub fn whole(&self) -> String { self.cut.whole(&self.edit.text) }
}

/// How long math gets to render out of sight before it takes the old one's place.
const RENDER: Duration = Duration::from_millis(60);

/// The block a loose shape sits over, how far below its top, and where that last put the shape.
pub struct Anchor { block: u64, dy: f32, y: f32 }

/// The shape a `[[id]]` block makes room for. A short number is a page's name, like `[[2024]]`.
pub fn embed(text: &str) -> Option<Id> { text.trim().strip_prefix("[[")?.strip_suffix("]]")?.parse().ok().filter(|id| *id > 99_999_999) }

pub fn docks(k: &Kind) -> bool { matches!(k, Kind::Plot { .. } | Kind::Sheet { .. } | Kind::Chart { .. } | Kind::Image { .. } | Kind::Video { .. } | Kind::Web { .. } | Kind::Kanban { .. } | Kind::Sound { .. }) }

fn is_item(t: &str) -> bool { marker(t).is_some() }

/// A list line's indent and bullet, `  - [ ] ` or `3. `.
pub fn marker(t: &str) -> Option<&str> {
    let body = t.trim_start();
    let pad = t.len() - body.len();
    for b in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] { if body.starts_with(b) { return Some(&t[..pad + b.len()]); } }
    let n = body.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && body[n..].starts_with(". ")).then(|| &t[..pad + n + 2])
}

/// Markdown split into the pieces that are edited one at a time.
pub fn split(note: &str) -> Vec<String> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut kind = ' ';
    let mut lines = note.lines();
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.is_empty() { kind = ' '; continue; }
        let fence = ["```", "~~~", "$$", "<!--"].into_iter().find(|f| t.starts_with(f));
        let end = |f: &'static str| if f == "<!--" { "-->" } else { f };
        if let Some(f) = fence && !(matches!(f, "$$" | "<!--") && t.len() > 3 && t.ends_with(end(f))) {
            let mut run = vec![line];
            for l in lines.by_ref() {
                run.push(l);
                if l.trim().ends_with(end(f)) { break; }
            }
            out.push(run);
            kind = ' ';
            continue;
        }
        let k = if fence.is_some() || t.starts_with('#') || t == "---" || embed(t).is_some() || split_card(t).is_some() { '1' }
            else if t.starts_with('|') { '|' } else if t.starts_with('>') { '>' }
            else if is_item(t) || (kind == '-' && line.starts_with(' ')) { '-' } else { 'p' };
        match out.last_mut() {
            Some(run) if k == kind && k != '1' => run.push(line),
            _ => out.push(vec![line]),
        }
        kind = k;
    }
    out.into_iter().map(|r| r.join("\n")).collect()
}

/// A line of the slash menu: its name, what else finds it, and what it puts in.
pub struct Slash { name: &'static str, also: &'static str, put: Put }
enum Put { Text(&'static str), Shape(fn(&App) -> Kind), Do(fn(&mut App, &mut Tx)) }

/// `¦` marks where the caret goes.
const SLASHES: [Slash; 37] = [
    Slash { name: "Table", also: "sheet excel spreadsheet grid", put: Put::Shape(|a| grid::fresh(a.next_sheet_name())) },
    Slash { name: "Graph", also: "plot function curve", put: Put::Shape(|_| graph::fresh()) },
    Slash { name: "Kanban board", also: "tasks todo lanes project", put: Put::Shape(|_| kanban::fresh("Board")) },
    Slash { name: "Picture or video", also: "image photo upload file media film", put: Put::Do(|a, tx| a.choose_files(tx)) },
    Slash { name: "YouTube", also: "video film vimeo embed", put: Put::Do(|a, tx| a.ask(tx)) },
    Slash { name: "Website", also: "link url page bookmark embed web", put: Put::Do(|a, tx| a.ask(tx)) },
    Slash { name: "Math", also: "latex equation formula", put: Put::Text("$$\n¦\n$$") },
    Slash { name: "Diagram", also: "mermaid flowchart", put: Put::Text("```mermaid\nflowchart LR\n  A[¦Start] --> B[Next]\n```") },
    Slash { name: "Flashcard", also: "question answer review", put: Put::Text("¦ :: ") },
    Slash { name: "Link to a page", also: "wiki reference note connect", put: Put::Text("[[¦") },
    Slash { name: "Words to recall", also: "blank cloze fill in hide flashcard", put: Put::Text("The answer is {{¦here}}") },
    Slash { name: "Heading 1", also: "title h1", put: Put::Text("# ¦") },
    Slash { name: "Heading 2", also: "section h2", put: Put::Text("## ¦") },
    Slash { name: "Heading 3", also: "h3", put: Put::Text("### ¦") },
    Slash { name: "To-do", also: "task checkbox", put: Put::Text("- [ ] ¦") },
    Slash { name: "Bullet list", also: "ul", put: Put::Text("- ¦") },
    Slash { name: "Numbered list", also: "ol", put: Put::Text("1. ¦") },
    Slash { name: "Quote", also: "", put: Put::Text("> ¦") },
    Slash { name: "Note", also: "alert callout info", put: Put::Text("> [!NOTE]\n> ¦") },
    Slash { name: "Tip", also: "alert callout hint", put: Put::Text("> [!TIP]\n> ¦") },
    Slash { name: "Important", also: "alert callout", put: Put::Text("> [!IMPORTANT]\n> ¦") },
    Slash { name: "Warning", also: "alert callout careful", put: Put::Text("> [!WARNING]\n> ¦") },
    Slash { name: "Caution", also: "alert callout danger", put: Put::Text("> [!CAUTION]\n> ¦") },
    Slash { name: "Code", also: "program rust python", put: Put::Text("```python\n¦\n```") },
    Slash { name: "Sequence diagram", also: "mermaid", put: Put::Text("```mermaid\nsequenceDiagram\n  Me->>Server: ¦ask\n  Server-->>Me: answer\n```") },
    Slash { name: "Mind map", also: "mermaid tree", put: Put::Text("```mermaid\nmindmap\n  root((¦Topic))\n    One\n      Detail\n    Two\n    Three\n```") },
    Slash { name: "State diagram", also: "mermaid machine", put: Put::Text("```mermaid\nstateDiagram-v2\n  [*] --> ¦Draft\n  Draft --> Review: submit\n  Review --> Draft: changes\n  Review --> [*]: approve\n```") },
    Slash { name: "Class diagram", also: "mermaid uml types", put: Put::Text("```mermaid\nclassDiagram\n  class ¦Animal {\n    +name\n    +eat()\n  }\n  Animal <|-- Dog\n  Animal <|-- Cat\n```") },
    Slash { name: "Database tables", also: "mermaid er entity relationship", put: Put::Text("```mermaid\nerDiagram\n  USER ||--o{ POST : ¦writes\n  USER {\n    int id PK\n    string name\n  }\n  POST {\n    int id PK\n    int user_id FK\n  }\n```") },
    Slash { name: "Gantt chart", also: "mermaid schedule plan project", put: Put::Text("```mermaid\ngantt\n  dateFormat YYYY-MM-DD\n  section ¦Plan\n  Read :a, 2026-01-05, 4d\n  Practise :b, after a, 5d\n  Test :after b, 1d\n```") },
    Slash { name: "Git graph", also: "mermaid branch commit", put: Put::Text("```mermaid\ngitGraph\n  commit id: \"¦start\"\n  branch feature\n  commit\n  checkout main\n  merge feature\n```") },
    Slash { name: "Sankey diagram", also: "mermaid flow energy", put: Put::Text("```mermaid\nsankey-beta\n¦Sun,Plants,60\nPlants,Animals,20\nPlants,Heat,40\n```") },
    Slash { name: "New slide", also: "present page break divider", put: Put::Text("---\n\n## ¦") },
    Slash { name: "Slide layout", also: "present cover center two columns background transition", put: Put::Text("---\nlayout: ¦two-cols\n---") },
    Slash { name: "Speaker notes", also: "present slide comment", put: Put::Text("<!-- ¦ -->") },
    Slash { name: "Pause", also: "present slide click reveal step", put: Put::Text("+++¦") },
    Slash { name: "Divider", also: "line rule", put: Put::Text("---¦") },
];

/// The blocks at the top of the menu before anything's typed to find one.
const FIRST: usize = 8;

/// Something the slash menu can put in.
#[derive(Clone)]
pub enum Entry { Own(&'static Slash), Made(Rc<Made>), Browse, Page(String, bool) }

impl Entry {
    fn name(&self) -> &str { match self { Entry::Own(s) => s.name, Entry::Made(m) => &m.title, Entry::Browse => "Browse every block", Entry::Page(n, _) => n } }
    fn also(&self) -> &str { match self { Entry::Own(s) => s.also, Entry::Made(m) => &m.also, Entry::Browse => "plugins gallery", Entry::Page(..) => "" } }
    fn group(&self) -> &str { match self { Entry::Made(m) => &m.group, Entry::Page(_, true) => "New page", _ => "" } }
    /// How well it goes with what's typed, less being better.
    fn suits(&self, q: &str) -> Option<usize> {
        let n = self.name().to_lowercase();
        if n.starts_with(q) { Some(0) } else if n.split(' ').any(|w| w.starts_with(q)) { Some(1) } else if self.also().split(' ').any(|w| w.starts_with(q)) { Some(2) }
        else if n.contains(q) || self.also().contains(q) || self.group().to_lowercase().starts_with(q) { Some(3) } else { None }
    }
}
