//! Sheets: a spreadsheet that sits on the page. Cells are picked, typed into, filled and pasted the
//! way they are in Excel, and `calc` works out the formulas.

use rune::{Color, Cursor, El, Key, KeyEvent, LineCap, Shape as Path, TextEdit, Tx, el, row, text, text_input};

use crate::app::{App, Gesture, Snapshot, Tool};
use crate::calc::{Calc, Cell, Val, cell_name, col_name, filled, number, refs, respaced, shifted};
use crate::geom::Rect;
use crate::model::*;
use crate::theme::*;

pub const HEAD: f32 = 32.0;
const COLS_H: f32 = 22.0;
const ROW_H: f32 = 26.0;
const SIDE: f32 = 36.0;
const ADD: f32 = 22.0;
const MOST: usize = 200;

pub struct Grid {
    pub id: Id,
    /// Where the pick started, and the corner it was stretched to.
    pub a: Cell,
    pub b: Cell,
    pub edit: Option<CellEdit>,
}

pub struct CellEdit {
    pub edit: TextEdit,
    before: Snapshot,
    /// The reference being pointed at: its first cell, and where it stands in the formula.
    aim: Option<(Cell, usize, usize)>,
}

/// A sheet's shape, its column widths and its cells.
type Parts<'a> = (&'a Shape, &'a Vec<f32>, &'a Vec<Vec<String>>);

pub enum Hold { Pick, Aim, Width { col: usize, was: f32, from: f32 }, Fill { to: Cell }, Idle }

impl Grid {
    pub fn at(id: Id, c: Cell) -> Grid { Grid { id, a: c, b: c, edit: None } }
    fn span(&self) -> (Cell, Cell) {
        ((self.a.0.min(self.b.0), self.a.1.min(self.b.1)), (self.a.0.max(self.b.0), self.a.1.max(self.b.1)))
    }
}

pub fn fresh(name: String) -> Kind { Kind::Sheet { name, cols: vec![104.0; 5], cells: vec![vec![String::new(); 5]; 6] } }

pub fn size(cols: &[f32], cells: &[Vec<String>]) -> P {
    [SIDE + cols.iter().sum::<f32>() + ADD, HEAD + COLS_H + cells.len() as f32 * ROW_H + ADD]
}

fn left(cols: &[f32], c: usize) -> f32 { SIDE + cols.iter().take(c).sum::<f32>() }
fn cells_rect(cols: &[f32], (a, b): (Cell, Cell)) -> Rect {
    let x = left(cols, a.1);
    Rect::new(x, HEAD + COLS_H + a.0 as f32 * ROW_H, left(cols, b.1 + 1) - x, (b.0 - a.0 + 1) as f32 * ROW_H)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot { Head, Chart, Corner, Cell(Cell), Col(usize), Edge(usize), Row(usize), AddCol, AddRow }

fn spot(cols: &[f32], rows: usize, w: f32, p: P) -> Spot {
    if p[1] < HEAD { return if p[0] > w - 64.0 { Spot::Chart } else { Spot::Head }; }
    let end = left(cols, cols.len());
    let col = (0..cols.len()).find(|c| p[0] < left(cols, c + 1));
    let r = (p[1] - HEAD - COLS_H) / ROW_H;
    if p[1] < HEAD + COLS_H {
        if let Some(c) = (0..cols.len()).find(|c| (p[0] - left(cols, c + 1)).abs() < 5.0) { return Spot::Edge(c); }
        return if p[0] < SIDE { Spot::Corner } else { col.map_or(Spot::AddCol, Spot::Col) };
    }
    if r >= rows as f32 { return Spot::AddRow; }
    if p[0] > end { return Spot::AddCol; }
    if p[0] < SIDE { return Spot::Row(r as usize); }
    Spot::Cell((r as usize, col.unwrap_or(0)))
}

impl App {
    fn cells(&self, id: Id) -> Option<Parts<'_>> {
        let s = self.get(id)?;
        if let Kind::Sheet { cols, cells, .. } = &s.kind { Some((s, cols, cells)) } else { None }
    }

    pub fn next_sheet_name(&self) -> String {
        let n = self.page().shapes.iter().filter(|s| matches!(s.kind, Kind::Sheet { .. })).count();
        format!("Table {}", n + 1)
    }

    /// Changes a sheet's columns and cells, and sizes its shape to match.
    fn sheet(&mut self, id: Id, f: impl FnOnce(&mut Vec<f32>, &mut Vec<Vec<String>>)) {
        self.modify(id, |s| if let Kind::Sheet { cols, cells, .. } = &mut s.kind {
            f(cols, cells);
            for r in cells.iter_mut() { r.resize(cols.len(), String::new()); }
            [s.w, s.h] = size(cols, cells);
        });
        // A chart shows what the sheet holds, so it redraws too.
        let charts: Vec<Id> = self.page().shapes.iter().filter(|s| matches!(s.kind, Kind::Chart { sheet, .. } if sheet == id)).map(|s| s.id).collect();
        for c in charts { self.modify(c, |_| {}); }
        self.settling.set(3);
    }

    pub fn fit_grid(&mut self, id: Id) { if self.cells(id).is_some() { self.sheet(id, |_, _| {}); } }

    /// Dragging a sheet's corner gives it more columns and rows, or takes empty ones away.
    pub fn resize_grid(&mut self, was: &Shape, r: Rect) {
        let Kind::Sheet { cols, cells, .. } = &was.kind else { return };
        let n = |used: usize, want: f32| (want.max(1.0) as usize).clamp(used.max(1), MOST);
        let used_r = cells.iter().rposition(|r| r.iter().any(|c| !c.is_empty())).map_or(0, |i| i + 1);
        let used_c = (0..cols.len()).rev().find(|&c| cells.iter().any(|r| r.get(c).is_some_and(|t| !t.is_empty()))).map_or(0, |i| i + 1);
        let rows = n(used_r, ((r.h - HEAD - COLS_H - ADD) / ROW_H).round());
        let (mut c, mut w) = (cols.clone(), r.w - SIDE - ADD - cols.iter().sum::<f32>());
        while w > 52.0 && c.len() < 52 { c.push(104.0); w -= 104.0; }
        while w < -52.0 && c.len() > used_c.max(1) { w += c.pop().unwrap_or(0.0); }
        let cells = cells.clone();
        self.sheet(was.id, |to, all| { *to = c; *all = cells; all.resize(rows, Vec::new()); });
    }

    fn spot_at(&self, id: Id, w: P) -> Option<Spot> {
        let (s, cols, cells) = self.cells(id)?;
        Some(spot(cols, cells.len(), s.w, [w[0] - s.x, w[1] - s.y]))
    }

    pub fn grid_cursor(&self, s: &Shape, w: P) -> Option<Cursor> {
        if let Some(r) = self.fill_dot(s) && r.grow(4.0).contains(w) { return Some(Cursor::Crosshair); }
        Some(match self.spot_at(s.id, w)? {
            Spot::Head => return None,
            Spot::Edge(_) => Cursor::ResizeEw,
            Spot::Cell(_) => Cursor::Default,
            _ => Cursor::Pointer,
        })
    }

    fn fill_dot(&self, s: &Shape) -> Option<Rect> {
        let g = self.grid.as_ref().filter(|g| g.id == s.id && g.edit.is_none())?;
        let Kind::Sheet { cols, .. } = &s.kind else { return None };
        let r = cells_rect(cols, g.span());
        Some(Rect::new(s.x + r.right() - 3.5, s.y + r.bottom() - 3.5, 7.0, 7.0))
    }

    pub fn down_grid(&mut self, id: Id, w: P, clicks: u32, shift: bool) -> bool {
        let Some(at) = self.spot_at(id, w) else { return false };
        let Some(shape) = self.get(id).cloned() else { return false };
        let Kind::Sheet { cols, cells, .. } = &shape.kind else { return false };
        let (rows, n) = (cells.len(), cols.len());
        let before = self.snapshot();
        if self.fill_dot(&shape).is_some_and(|r| r.grow(4.0).contains(w)) {
            let to = self.grid.as_ref().map_or((0, 0), |g| g.span().1);
            self.gesture_before = Some(before);
            self.gesture = Gesture::Grid(Hold::Fill { to });
            return true;
        }
        let hold = match at {
            Spot::Head => return false,
            Spot::Chart => {
                let i = self.embedded(id);
                let kind = Kind::Chart { sheet: id, look: Bars::Bar };
                match i {
                    Some(i) => self.put_shape(i + 1, kind),
                    None => {
                        let s = Shape::new(kind, shape.x + shape.w + 24.0, shape.y, 420.0, 280.0, Style::default());
                        self.change(|a| a.add(vec![std::rc::Rc::new(s)]));
                    }
                }
                return true;
            }
            Spot::AddCol => { self.change(|a| a.sheet(id, |c, _| if c.len() < 52 { c.push(104.0) })); self.grid = Some(Grid::at(id, (0, n))); Hold::Idle }
            Spot::AddRow => { self.change(|a| a.sheet(id, |_, r| if r.len() < MOST { r.push(Vec::new()) })); self.grid = Some(Grid::at(id, (rows, 0))); Hold::Idle }
            Spot::Edge(col) => { self.gesture_before = Some(before); Hold::Width { col, was: cols[col], from: w[0] } }
            Spot::Corner => { self.grid = Some(Grid { id, a: (0, 0), b: (rows - 1, n - 1), edit: None }); Hold::Idle }
            Spot::Col(c) => { self.grid = Some(Grid { id, a: (0, c), b: (rows - 1, c), edit: None }); Hold::Pick }
            Spot::Row(r) => { self.grid = Some(Grid { id, a: (r, 0), b: (r, n - 1), edit: None }); Hold::Pick }
            Spot::Cell(c) => {
                match &mut self.grid {
                    Some(g) if shift && g.id == id => g.b = c,
                    g => *g = Some(Grid::at(id, c)),
                }
                if clicks == 2 { self.edit_cell(None); }
                Hold::Pick
            }
        };
        self.sel = vec![id];
        // The last row and column that were just added stay in range of what's picked.
        if let Some((_, cols, cells)) = self.cells(id) {
            let most = (cells.len() - 1, cols.len() - 1);
            if let Some(g) = &mut self.grid { for c in [&mut g.a, &mut g.b] { *c = (c.0.min(most.0), c.1.min(most.1)); } }
        }
        self.gesture = Gesture::Grid(hold);
        true
    }

    pub fn drag_grid(&mut self, h: Hold, w: P) -> Hold {
        let Some(id) = self.grid.as_ref().map(|g| g.id).or(self.sel.first().copied()) else { return h };
        let Some((s, cols, cells)) = self.cells(id) else { return h };
        let p = [(w[0] - s.x).clamp(SIDE, left(cols, cols.len()) - 0.5), (w[1] - s.y).clamp(HEAD + COLS_H, HEAD + COLS_H + cells.len() as f32 * ROW_H - 0.5)];
        let Spot::Cell(c) = spot(cols, cells.len(), s.w, p) else { return h };
        match h {
            Hold::Pick => {
                let (whole_col, whole_row) = self.grid.as_ref().map_or((false, false), |g| (g.a.0 == 0 && g.b.0 == cells.len() - 1 && w[1] < s.y + HEAD + COLS_H, w[0] < s.x + SIDE));
                let (last_r, last_c) = (cells.len() - 1, cols.len() - 1);
                if let Some(g) = &mut self.grid && g.edit.is_none() { g.b = if whole_col { (last_r, c.1) } else if whole_row { (c.0, last_c) } else { c }; }
                Hold::Pick
            }
            Hold::Aim => { self.aim(c, true); Hold::Aim }
            Hold::Width { col, was, from } => { self.sheet(id, |c, _| c[col] = (was + w[0] - from).clamp(32.0, 600.0)); Hold::Width { col, was, from } }
            Hold::Fill { .. } => {
                // Fills along whichever way it was dragged further.
                let Some((_, b)) = self.grid.as_ref().map(Grid::span) else { return h };
                let down = c.0.saturating_sub(b.0);
                let across = c.1.saturating_sub(b.1);
                Hold::Fill { to: if down >= across { (b.0 + down, b.1) } else { (b.0, b.1 + across) } }
            }
            Hold::Idle => h,
        }
    }

    pub fn up_grid(&mut self, h: Hold) {
        let Hold::Fill { to } = h else { return };
        let Some((id, (a, b))) = self.grid.as_ref().map(|g| (g.id, g.span())) else { return };
        self.sheet(id, |_, cells| {
            if to.0 > b.0 {
                for c in a.1..=b.1 {
                    let from: Vec<String> = cells[a.0..=b.0].iter().map(|r| r[c].clone()).collect();
                    for (n, r) in cells[b.0 + 1..=to.0].iter_mut().enumerate() { r[c] = filled(&from, n, true); }
                }
            } else {
                for r in cells.iter_mut().take(b.0 + 1).skip(a.0) {
                    let from: Vec<String> = r[a.1..=b.1].to_vec();
                    for n in 0..to.1 - b.1 { r[b.1 + 1 + n] = filled(&from, n, false); }
                }
            }
        });
        if let Some(g) = &mut self.grid { (g.a, g.b) = (a, to); }
    }

    // Typing in cells.

    /// Opens the picked cell, holding `with` instead of what was there if it's given.
    pub fn edit_cell(&mut self, with: Option<&str>) {
        let before = self.snapshot();
        let Some((id, at)) = self.grid.as_ref().map(|g| (g.id, g.a)) else { return };
        let Some((_, _, cells)) = self.cells(id) else { return };
        let mut edit = TextEdit::new(with.map_or_else(|| cells[at.0][at.1].clone(), str::to_owned));
        edit.set_caret(edit.text.len());
        if let Some(g) = &mut self.grid { g.b = at; g.edit = Some(CellEdit { edit, before, aim: None }); }
    }

    pub fn finish_cell(&mut self, keep: bool) {
        let Some(g) = &mut self.grid else { return };
        let Some(e) = g.edit.take() else { return };
        let (id, at, t) = (g.id, g.a, e.edit.text.trim_end().to_owned());
        if !keep || self.cells(id).is_none_or(|(_, _, c)| c[at.0][at.1] == t) { return; }
        self.sheet(id, |_, cells| cells[at.0][at.1] = t);
        self.commit(e.before);
    }

    /// Takes a press on a cell as pointing at it, when a formula is waiting for one.
    pub fn point_ref(&mut self, w: P) -> bool {
        let Some(g) = &self.grid else { return false };
        let Some(e) = &g.edit else { return false };
        let Some(Spot::Cell(c)) = (self.hit(w) == Some(g.id)).then(|| self.spot_at(g.id, w)).flatten() else { return false };
        let t = &e.edit.text[..e.edit.range().0];
        let ready = e.edit.text.starts_with('=') && (e.aim.is_some() || t.trim_end().ends_with(['=', '+', '-', '*', '/', '(', ',', ':', '^', '<', '>', '&', ';']));
        if !ready || c == g.a { return false; }
        self.aim(c, false);
        self.gesture = Gesture::Grid(Hold::Aim);
        true
    }

    fn aim(&mut self, c: Cell, stretch: bool) {
        let Some(e) = self.grid.as_mut().and_then(|g| g.edit.as_mut()) else { return };
        let (first, from, to) = match e.aim { Some((f, a, b)) => (if stretch { f } else { c }, a, b), None => { let (a, b) = e.edit.range(); (c, a, b) } };
        let (a, b) = ((first.0.min(c.0), first.1.min(c.1)), (first.0.max(c.0), first.1.max(c.1)));
        let name = if a == b { cell_name(a) } else { format!("{}:{}", cell_name(a), cell_name(b)) };
        let mut t = e.edit.text.clone();
        t.replace_range(from..to, &name);
        e.edit.replace_text(t);
        e.edit.set_caret(from + name.len());
        e.aim = Some((first, from, from + name.len()));
    }

    fn step(&mut self, down: isize, across: isize, stretch: bool) {
        let Some((id, a, b)) = self.grid.as_ref().map(|g| (g.id, g.a, g.b)) else { return };
        let Some((_, cols, cells)) = self.cells(id) else { return };
        let (rows, n) = (cells.len(), cols.len());
        let from = if stretch { b } else { a };
        // Going down off the end of a table being filled in adds the next row.
        if down > 0 && !stretch && from.0 + 1 == rows && rows < MOST && cells[from.0].iter().any(|c| !c.is_empty()) {
            self.change(|a| a.sheet(id, |_, r| r.push(Vec::new())));
        }
        let rows = self.cells(id).map_or(rows, |c| c.2.len());
        let to = (from.0.saturating_add_signed(down).min(rows - 1), from.1.saturating_add_signed(across).min(n - 1));
        if let Some(g) = &mut self.grid { if stretch { g.b = to } else { (g.a, g.b) = (to, to) } }
    }

    fn put_cells(&mut self, at: Cell, rows: &[Vec<String>]) {
        let Some(id) = self.grid.as_ref().map(|g| g.id) else { return };
        let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
        if wide == 0 { return; }
        self.change(|a| a.sheet(id, |cols, cells| {
            while cols.len() < (at.1 + wide).min(52) { cols.push(104.0); }
            while cells.len() < (at.0 + rows.len()).min(MOST) { cells.push(Vec::new()); }
            for r in cells.iter_mut() { r.resize(cols.len(), String::new()); }
            for (i, r) in rows.iter().enumerate() {
                for (j, t) in r.iter().enumerate() {
                    if let Some(c) = cells.get_mut(at.0 + i).and_then(|r| r.get_mut(at.1 + j)) { *c = t.clone(); }
                }
            }
        }));
        let most = self.cells(id).map_or((0, 0), |(_, c, r)| (r.len() - 1, c.len() - 1));
        if let Some(g) = &mut self.grid { g.a = at; g.b = ((at.0 + rows.len() - 1).min(most.0), (at.1 + wide - 1).min(most.1)); }
    }

    /// The picked cells as tab separated text, which Excel and Google Sheets paste as cells.
    pub fn copy_cells(&mut self) -> Option<String> {
        let g = self.grid.as_ref().filter(|g| g.edit.is_none())?;
        let (_, _, cells) = self.cells(g.id)?;
        let (a, b) = g.span();
        let t = (a.0..=b.0).map(|r| cells[r][a.1..=b.1].join("\t")).collect::<Vec<_>>().join("\n");
        self.copied = Some((t.clone(), a));
        Some(t)
    }

    pub fn paste_cells(&mut self, t: &str) -> bool {
        let Some(at) = self.grid.as_ref().filter(|g| g.edit.is_none()).map(|g| g.span().0) else { return false };
        // Copied from a sheet here, formulas keep pointing the same way from their new place.
        let by = self.copied.as_ref().filter(|(was, _)| was == t).map_or((0, 0), |(_, f)| (at.0 as isize - f.0 as isize, at.1 as isize - f.1 as isize));
        let rows: Vec<Vec<String>> = t.trim_end_matches(['\n', '\r']).lines().map(|l| l.split('\t').map(|c| shifted(c.trim(), by.0, by.1)).collect()).collect();
        self.put_cells(at, &rows);
        true
    }

    /// Text with tabs in it, set down as a sheet of its own.
    pub fn paste_sheet(&mut self, t: &str) -> bool {
        let cells: Vec<Vec<String>> = t.trim_end_matches(['\n', '\r']).lines().take(MOST).map(|l| l.split('\t').take(52).map(|c| c.trim().to_owned()).collect()).collect();
        let n = cells.iter().map(Vec::len).max().unwrap_or(0);
        if n < 2 { return false; }
        let at = if self.visible().contains(self.pointer) { self.pointer } else { self.visible().center() };
        let s = Shape::new(Kind::Sheet { name: self.next_sheet_name(), cols: vec![104.0; n], cells }, at[0], at[1], 0.0, 0.0, Style::default());
        let id = s.id;
        self.change(|a| { a.add(vec![std::rc::Rc::new(s)]); a.fit_grid(id); a.dock(); });
        true
    }

    /// A right-click in a sheet is about the cell under it, unless that's already picked.
    pub fn menu_cell(&mut self, w: P) {
        let id = self.hit(w).filter(|id| self.cells(*id).is_some());
        let Some(id) = id else { self.grid = None; return };
        let Some((_, cols, cells)) = self.cells(id) else { return };
        let (rows, n) = (cells.len(), cols.len());
        let (a, b) = match self.spot_at(id, w) {
            Some(Spot::Cell(c)) => (c, c),
            Some(Spot::Row(r)) => ((r, 0), (r, n - 1)),
            Some(Spot::Col(c) | Spot::Edge(c)) => ((0, c), (rows - 1, c)),
            _ => { self.grid = None; return; }
        };
        let within = self.grid.as_ref().is_some_and(|g| { let (p, q) = g.span(); g.id == id && a.0 >= p.0 && a.1 >= p.1 && b.0 <= q.0 && b.1 <= q.1 });
        if !within { self.grid = Some(Grid { id, a, b, edit: None }); }
        self.sel = vec![id];
    }

    pub fn clear_cells(&mut self) {
        let Some((id, (a, b))) = self.grid.as_ref().map(|g| (g.id, g.span())) else { return };
        self.change(|s| s.sheet(id, |_, cells| for r in &mut cells[a.0..=b.0] { for c in &mut r[a.1..=b.1] { c.clear(); } }));
    }

    /// Puts a row or column in before the picked one, or takes the picked ones out. Formulas follow.
    pub fn respace(&mut self, rows: bool, add: bool) {
        let Some((id, (a, b))) = self.grid.as_ref().map(|g| (g.id, g.span())) else { return };
        let (at, n) = if rows { (a.0, b.0 - a.0 + 1) } else { (a.1, b.1 - a.1 + 1) };
        self.change(|s| s.sheet(id, |cols, cells| for _ in 0..if add { 1 } else { n } {
            let len = if rows { cells.len() } else { cols.len() };
            if (!add && len == 1) || (add && len >= if rows { MOST } else { 52 }) { break; }
            for t in cells.iter_mut().flatten() { if t.starts_with('=') { *t = respaced(t, rows, at, if add { 1 } else { -1 }); } }
            match (rows, add) {
                (true, true) => cells.insert(at, vec![String::new(); cols.len()]),
                (true, false) => { cells.remove(at); }
                (false, true) => { cols.insert(at, 104.0); for r in cells.iter_mut() { r.insert(at, String::new()); } }
                (false, false) => { cols.remove(at); for r in cells.iter_mut() { r.remove(at); } }
            }
        }));
        let Some((_, cols, cells)) = self.cells(id) else { return };
        let c = (a.0.min(cells.len() - 1), a.1.min(cols.len() - 1));
        self.grid = Some(Grid::at(id, c));
    }

    /// Keys while a cell is picked or being typed in.
    pub fn grid_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(g) = &self.grid else { return false };
        let shift = e.mods.shift;
        if g.edit.is_some() {
            let (down, across) = match e.key {
                Key::Enter => (if shift { -1 } else { 1 }, 0),
                Key::Tab => (0, if shift { -1 } else { 1 }),
                Key::Escape => { self.finish_cell(false); tx.blur(); return true; }
                _ => { if let Some(e) = self.grid.as_mut().and_then(|g| g.edit.as_mut()) { e.aim = None; } return false; }
            };
            self.finish_cell(true);
            tx.blur();
            self.step(down, across, false);
            return true;
        }
        let far = if e.mods.cmd { MOST as isize } else { 1 };
        match &e.key {
            Key::Up => self.step(-far, 0, shift),
            Key::Down if e.mods.cmd => { let n = self.cells(g.id).map_or(0, |c| c.2.len()); if let Some(g) = &mut self.grid { g.b.0 = n - 1; if !shift { g.a = g.b; } } }
            Key::Down => self.step(1, 0, shift),
            Key::Left => self.step(0, -far, shift),
            Key::Right => self.step(0, far, shift),
            Key::Tab => self.step(0, if shift { -1 } else { 1 }, false),
            Key::Enter => { self.edit_cell(None); tx.focus("cell-edit", false); }
            Key::Delete | Key::Backspace => self.clear_cells(),
            Key::Escape => self.grid = None,
            Key::Command('a' | 'A') => if let Some((_, cols, cells)) = self.cells(g.id) {
                let end = (cells.len() - 1, cols.len() - 1);
                if let Some(g) = &mut self.grid { (g.a, g.b) = ((0, 0), end); }
            },
            Key::Text(t) if !e.mods.cmd && !e.mods.alt => { let t = t.to_string(); self.edit_cell(Some(&t)); tx.focus("cell-edit", false); }
            _ => return false,
        }
        true
    }
}

const TEXT: rune::TextStyle = rune::TextStyle::new(13.0, 420.0).lh(18.0);

/// The sheet itself, without what's picked in it.
pub fn draw(l: &Look, s: &Shape) -> El {
    let Kind::Sheet { cols, cells, .. } = &s.kind else { return el() };
    let calc = Calc::new(cells);
    let (w, h) = (s.w, s.h);
    let (end, foot) = (left(cols, cols.len()), h - ADD);
    // A first row of words over numbers is a heading, and gets a firmer line under it.
    let titled = cells.first().is_some_and(|r| r.iter().any(|t| !t.is_empty())) && (0..cols.len()).all(|c| matches!(calc.get((0, c)), Val::Text(_) | Val::Empty));
    let mut g = Path::new();
    for r in 0..=cells.len() {
        let y = HEAD + COLS_H + r as f32 * ROW_H;
        g = g.line([SIDE, y], [end, y], 1.0, LineCap::Butt, l.text.alpha(if titled && r == 1 { 0.34 } else { 0.11 }));
    }
    for c in 1..cols.len() { let x = left(cols, c); g = g.line([x, HEAD + COLS_H], [x, foot], 1.0, LineCap::Butt, l.text.alpha(0.055)); }
    let mut e = l.block(el().size(w, h)).child(el().absolute(0.0, 0.0).size(w, h).shape(g));
    let label = |t: String, x: f32, y: f32, w: f32, h: f32| row().absolute(x, y).size(w, h).center().child(text(t).font(SMALL).color(l.faint));
    for (c, cw) in cols.iter().enumerate() { e = e.child(label(col_name(c), left(cols, c), HEAD, *cw, COLS_H)); }
    for r in 0..cells.len() { e = e.child(label((r + 1).to_string(), 0.0, HEAD + COLS_H + r as f32 * ROW_H, SIDE, ROW_H)); }
    for (r, cs) in cells.iter().enumerate() {
        for (c, raw) in cs.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
            let v = calc.get((r, c));
            let (x, y, cw) = (left(cols, c), HEAD + COLS_H + r as f32 * ROW_H, cols[c]);
            let at = row().absolute(x, y).size(cw, ROW_H).px(8.0).items_center().clip_soft(0.0);
            let strong = titled && r == 0 && matches!(v, Val::Text(_));
            let shown = if raw.trim_end().ends_with('%') && !raw.starts_with('=') { raw.clone() } else { v.show() };
            let t = if raw.contains('$') && matches!(v, Val::Text(_)) && !raw.starts_with('=') {
                crate::board::words(l, raw, 13.0, l.text, 1.0, false, false)
            } else {
                text(shown).font(if strong { rune::TextStyle::new(13.0, 620.0).lh(18.0) } else { TEXT })
                    .color(match v { Val::Bad(_) => l.ink(Ink::Red), _ => l.text }).truncate()
            };
            e = e.child(if matches!(v, Val::Num(_)) { at.justify_end() } else { at }.child(t));
        }
    }
    e
}

/// What's picked, what's being typed, and the bar along the top that says so.
pub fn overlay(s: &App, shape: &Shape, l: &Look) -> El {
    let Kind::Sheet { name, cols, cells } = &shape.kind else { return el() };
    let mut o = el().absolute(0.0, 0.0).size(shape.w, shape.h);
    let mut bar = row().absolute(0.0, 0.0).size(shape.w, HEAD).pl(if l.shapes.boxed { 10.0 } else { 0.0 }).pr(10.0).gap(10.0).items_center();
    let g = s.grid.as_ref().filter(|g| g.id == shape.id);
    let mut p = Path::new();
    let frame = |p: Path, r: Rect, w: f32, c: Color| p.stroke(crate::geom::outline(Geo::Rect, r), w, c);
    if let Some(g) = g {
        let (a, b) = g.span();
        let r = cells_rect(cols, (a, b));
        let raw = g.edit.as_ref().map_or(cells[g.a.0][g.a.1].as_str(), |e| e.edit.text.as_str());
        bar = bar.child(text(cell_name(g.a)).font(SMALL.mono()).color(l.accent)).child(text(raw.to_owned()).font(SMALL.mono()).color(l.text).truncate().grow(1.0).min_w(0.0));
        if a != b {
            let calc = Calc::new(cells);
            let v: Vec<f64> = (a.0..=b.0).flat_map(|r| (a.1..=b.1).map(move |c| (r, c))).filter_map(|c| calc.get(c).num()).collect();
            if v.len() > 1 {
                let sum: f64 = v.iter().sum();
                bar = bar.child(text(format!("Sum {}   Avg {}", number(sum), number(sum / v.len() as f64))).font(SMALL).color(l.muted));
            }
            p = p.rect([r.x, r.y, r.w, r.h], l.accent.alpha(0.12));
        }
        p = p.rect([r.x, HEAD, r.w, COLS_H], l.accent.alpha(0.16)).rect([0.0, r.y, SIDE, r.h], l.accent.alpha(0.16));
        p = frame(p, r, 1.8, l.accent);
        if let Gesture::Grid(Hold::Fill { to }) = &s.gesture { p = frame(p, cells_rect(cols, (a, *to)), 1.2, l.accent.alpha(0.7)); }
        if g.edit.is_none() { p = p.rounded_rect([r.right() - 4.0, r.bottom() - 4.0, 8.0, 8.0], 1.5, l.under()).rounded_rect([r.right() - 3.0, r.bottom() - 3.0, 6.0, 6.0], 1.0, l.accent); }
        // Each range a formula reads, in a colour of its own.
        for (i, (x, y)) in refs(raw).into_iter().enumerate() {
            let (x, y) = ((x.0.min(y.0), x.1.min(y.1)), (x.0.max(y.0), x.1.max(y.1)));
            if y.0 >= cells.len() || y.1 >= cols.len() { continue; }
            let c = l.ink([Ink::Green, Ink::Orange, Ink::Violet, Ink::Red, Ink::Yellow][i % 5]);
            let r = cells_rect(cols, (x, y));
            p = frame(p.rect([r.x, r.y, r.w, r.h], c.alpha(0.08)), r, 1.4, c);
        }
    } else {
        bar = bar.child(text(name.clone()).font(UI).color(l.text).grow(1.0).min_w(0.0).truncate());
    }
    if crate::graph::live(s, shape.id) {
        bar = bar.child(row().gap(4.0).items_center().child(glyph(&BARS, 15.0, l.muted)).child(text("Chart").font(SMALL).color(l.muted)));
        o = o.child(row().absolute(left(cols, cols.len()), HEAD).size(ADD, COLS_H).center().child(glyph(&PLUS, 13.0, l.muted)))
            .child(row().absolute(0.0, shape.h - ADD).size(SIDE, ADD).center().child(glyph(&PLUS, 13.0, l.muted)));
    }
    o = o.child(el().absolute(0.0, 0.0).size(shape.w, shape.h).shape(p)).child(bar);
    if let Some(e) = g.and_then(|g| g.edit.as_ref().map(|e| (g.a, e))) {
        let r = cells_rect(cols, (e.0, e.0));
        o = o.child(el().absolute(r.x, r.y).min_w(r.w).h(r.h).fill(l.panel).border(1.8, l.accent).px(7.0).py(4.0).raise()
            .child(text_input(&e.1.edit, TEXT).key("cell-edit").label(cell_name(e.0)).single_line().min_w(r.w - 14.0).w_fit().color(l.text)
                .caret(l.accent, l.accent.alpha(0.28)).no_focus_ring()
                .on_edit_opt(|s: &mut App| s.grid.as_mut().and_then(|g| g.edit.as_mut()).map(|e| &mut e.edit))));
    }
    o
}

impl App {
    /// What the pointer would do inside a graph, chart or sheet.
    pub fn inner_cursor(&self, s: &Shape, w: P) -> Option<Cursor> {
        if self.tool != Tool::Select { return None; }
        match s.kind {
            Kind::Sheet { .. } => self.grid_cursor(s, w),
            Kind::Plot { .. } | Kind::Chart { .. } => self.graph_cursor(s, w),
            Kind::Cover { .. } | Kind::Hide { .. } => Some(Cursor::Pointer),
            _ => None,
        }
    }
}
