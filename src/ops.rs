//! Edits: each one is applied to the local copy right away (so typing feels instant), sent to
//! Google in order on a writer thread, and paired with its inverse for undo.

use crate::api::{self, Api};
use crate::model::*;
use egui::Color32;
use serde_json::{Value, json};

/// A formatting change applied to every cell of a range.
#[derive(Clone, Debug, PartialEq)]
pub enum FmtChange {
    Bold(bool),
    Italic(bool),
    Strike(bool),
    Underline(bool),
    Fg(Option<Color32>),
    Bg(Option<Color32>),
    HAlign(HAlign),
    VAlign(VAlign),
    Wrap(Wrap),
    Size(f32),
    /// fontFamily ("" = Arial)
    Font(String),
    /// numberFormat type + pattern ("" = automatic)
    Number(String, String),
    /// Remove all formatting.
    Clear,
}

impl FmtChange {
    /// (userEnteredFormat JSON, fields mask)
    fn request(&self) -> (Value, &'static str) {
        match self {
            FmtChange::Bold(b) => (json!({"textFormat": {"bold": b}}), "userEnteredFormat.textFormat.bold"),
            FmtChange::Italic(b) => (json!({"textFormat": {"italic": b}}), "userEnteredFormat.textFormat.italic"),
            FmtChange::Strike(b) => (json!({"textFormat": {"strikethrough": b}}), "userEnteredFormat.textFormat.strikethrough"),
            FmtChange::Underline(b) => (json!({"textFormat": {"underline": b}}), "userEnteredFormat.textFormat.underline"),
            FmtChange::Fg(c) => (
                json!({"textFormat": {"foregroundColorStyle": c.map(|c| json!({"rgbColor": api::color_json(c)}))}}),
                "userEnteredFormat.textFormat.foregroundColorStyle",
            ),
            FmtChange::Bg(c) => (
                json!({"backgroundColorStyle": c.map(|c| json!({"rgbColor": api::color_json(c)}))}),
                "userEnteredFormat.backgroundColorStyle",
            ),
            FmtChange::HAlign(a) => (
                json!({"horizontalAlignment": match a { HAlign::Left => "LEFT", HAlign::Center => "CENTER", HAlign::Right => "RIGHT" }}),
                "userEnteredFormat.horizontalAlignment",
            ),
            FmtChange::VAlign(a) => (
                json!({"verticalAlignment": match a { VAlign::Top => "TOP", VAlign::Middle => "MIDDLE", VAlign::Bottom => "BOTTOM" }}),
                "userEnteredFormat.verticalAlignment",
            ),
            FmtChange::Wrap(w) => (
                json!({"wrapStrategy": match w { Wrap::Overflow => "OVERFLOW_CELL", Wrap::Clip => "CLIP", Wrap::Wrap => "WRAP" }}),
                "userEnteredFormat.wrapStrategy",
            ),
            FmtChange::Size(s) => (json!({"textFormat": {"fontSize": s}}), "userEnteredFormat.textFormat.fontSize"),
            FmtChange::Font(f) => (json!({"textFormat": {"fontFamily": if f.is_empty() { "Arial" } else { f.as_str() }}}), "userEnteredFormat.textFormat.fontFamily"),
            FmtChange::Number(t, p) if t.is_empty() => (json!({}), "userEnteredFormat.numberFormat"),
            FmtChange::Number(t, p) => (json!({"numberFormat": {"type": t, "pattern": p}}), "userEnteredFormat.numberFormat"),
            FmtChange::Clear => (json!({}), "userEnteredFormat"),
        }
    }

    pub fn apply_local(&self, f: &mut Fmt) {
        match self {
            FmtChange::Bold(b) => f.bold = *b,
            FmtChange::Italic(b) => f.italic = *b,
            FmtChange::Strike(b) => f.strike = *b,
            FmtChange::Underline(b) => f.underline = *b,
            FmtChange::Fg(c) => f.fg = *c,
            FmtChange::Bg(c) => f.bg = *c,
            FmtChange::HAlign(a) => f.halign = Some(*a),
            FmtChange::VAlign(a) => f.valign = *a,
            FmtChange::Wrap(w) => f.wrap = *w,
            FmtChange::Size(s) => f.size = *s,
            FmtChange::Font(n) => f.family = if n.eq_ignore_ascii_case("arial") { String::new() } else { n.clone() },
            FmtChange::Number(t, p) => {
                f.num_type = t.clone();
                f.num_pattern = p.clone();
            }
            FmtChange::Clear => *f = Fmt::default(),
        }
    }
}

/// Local (optimistic) effect of a structural request.
#[derive(Clone, Debug)]
pub enum Local {
    None,
    Format(i64, Range, FmtChange),
    ClearValues(i64, Range),
    InsertRows(i64, usize, usize),
    DeleteRows(i64, usize, usize),
    InsertCols(i64, usize, usize),
    DeleteCols(i64, usize, usize),
    ColWidth(i64, usize, usize, f32),
    RowHeight(i64, usize, usize, f32),
    Freeze(i64, Option<usize>, Option<usize>),
    Merge(i64, Range),
    Unmerge(i64, Range),
    /// copy displayed cells from one range to another (copy/paste, fill)
    Copy(i64, Range, Range, bool),
    /// the fill handle: like Copy, but number series continue (1, 2 → 3, 4) as Google's autoFill does
    Fill(i64, Range, Range),
    /// hidden rows (true) / columns in start..end show again at the default size (rows a
    /// filter hides stay hidden)
    Unhide(i64, bool, usize, usize),
    /// set or remove the tab's filter, hiding / showing its rows
    Filter(i64, Option<Box<Filter>>),
    /// the look of these cells, repeated over a range (paint format)
    Looks(i64, Range, Vec<Vec<Cell>>),
    /// several at once, in order
    Many(Vec<Local>),
    /// rows (true) or columns [start, end) moved to before `dest` (Google's moveDimension)
    MoveDim(i64, bool, usize, usize, usize),
    /// the tab's conditional format rules, as they now are
    Cf(i64, Vec<Value>),
    /// alternating colors added (Some) or removed (by id)
    Band(i64, Option<Band>, i64),
    /// a tab's hideGridlines
    Gridlines(i64, bool),
    /// insertRange / deleteRange: (sheet, range, rows = shift down/up, insert)
    Shift(i64, Range, bool, bool),
    /// updateBorders: which lines (BORDER_* bits) of the range get this border (None = cleared)
    Borders(i64, Range, u8, Option<Border>),
}

pub const BORDER_TOP: u8 = 1;
pub const BORDER_BOTTOM: u8 = 2;
pub const BORDER_LEFT: u8 = 4;
pub const BORDER_RIGHT: u8 = 8;
pub const BORDER_INNER_H: u8 = 16;
pub const BORDER_INNER_V: u8 = 32;

/// Sets one side (0 top, 1 bottom, 2 left, 3 right) of a cell's border.
fn set_side(g: &mut Grid, r: usize, c: usize, side: usize, b: Option<Border>) {
    let cell = g.get_mut(r, c);
    let mut f = cell.fmt.take().map(|b| *b).unwrap_or_default();
    f.borders[side] = b;
    cell.fmt = if f == Fmt::default() { None } else { Some(Box::new(f)) };
}

/// A line between two cells: kept on the first one, taken off the neighbor so it isn't drawn twice
/// (or left behind when cleared).
fn set_edge(g: &mut Grid, (r, c): (usize, usize), side: usize, b: Option<Border>) {
    set_side(g, r, c, side, b);
    let n = match side {
        0 if r > 0 => Some((r - 1, c, 1)),
        1 => Some((r + 1, c, 0)),
        2 if c > 0 => Some((r, c - 1, 3)),
        3 => Some((r, c + 1, 2)),
        _ => None,
    };
    if let Some((nr, nc, ns)) = n
        && g.get(nr, nc).and_then(|x| x.fmt.as_ref()).is_some_and(|f| f.borders[ns].is_some()) {
            set_side(g, nr, nc, ns, None);
        }
}

#[derive(Clone, Debug)]
pub enum Op {
    /// Values as if typed, top-left at (r0, c0).
    Values { sheet: i64, r0: usize, c0: usize, rows: Vec<Vec<String>> },
    /// Puts back exact cell contents and formats (undo).
    Restore { sheet: i64, range: Range, cells: Vec<Vec<Cell>> },
    /// Raw batchUpdate requests.
    Batch { requests: Vec<Value>, local: Local },
}

/// The `userEnteredValue` Google would most likely store for typed text (used for local undo
/// snapshots before Google has answered).
pub fn guess_value(s: &str) -> Option<Value> {
    if s.is_empty() {
        None
    } else if s.starts_with('=') {
        Some(json!({ "formulaValue": s }))
    } else if let Ok(n) = s.trim().replace(',', "").parse::<f64>() {
        Some(json!({ "numberValue": n }))
    } else if s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false") {
        Some(json!({ "boolValue": s.eq_ignore_ascii_case("true") }))
    } else {
        Some(json!({ "stringValue": s }))
    }
}

/// Cells of `range` as they are now, for undo.
pub fn snapshot(grid: &Grid, range: Range) -> Vec<Vec<Cell>> {
    (range.r0..range.r1)
        .map(|r| (range.c0..range.c1).map(|c| grid.get(r, c).cloned().unwrap_or_default()).collect())
        .collect()
}

/// A number cell's value: what was typed, or else read back from what it shows (not for dates
/// and times, whose text isn't the number).
fn cell_value(cell: &Cell, shown_type: &str) -> Option<f64> {
    if cell.kind != Kind::Number {
        return None;
    }
    if let Some(n) = cell.uval.as_ref().and_then(|v| v["numberValue"].as_f64()) {
        return Some(n);
    }
    if matches!(shown_type, "DATE" | "TIME" | "DATE_TIME" | "SCIENTIFIC") {
        return None;
    }
    crate::visuals::cell_number(cell)
}

/// Currency, percent and date text Google turns into numbers when typed.
fn looks_numeric(s: &str) -> bool {
    let t = s.trim();
    let t = t.strip_prefix('-').unwrap_or(t);
    let num = |x: &str| !x.is_empty() && x.replace(',', "").parse::<f64>().is_ok();
    if let Some(x) = t.strip_prefix('$').or_else(|| t.strip_prefix('€')).or_else(|| t.strip_prefix('£')).or_else(|| t.strip_prefix('₪')) {
        return num(x.trim());
    }
    if let Some(x) = t.strip_suffix('%') {
        return num(x.trim());
    }
    // m/d/yyyy or yyyy-mm-dd
    let parts: Vec<&str> = t.split(['/', '-']).collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit())) && parts.iter().any(|p| p.len() == 4)
}

/// Google's fill-handle series: two or more numbers continue along their best-fit line
/// (1, 2 → 3, 4; 10, 20, 30 → 40). A single number is just repeated, so None.
/// Returns (value at index 0, step).
pub fn fill_trend(v: &[f64]) -> Option<(f64, f64)> {
    if v.len() < 2 {
        return None;
    }
    let n = v.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = v.iter().sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (i, y) in v.iter().enumerate() {
        let dx = i as f64 - mx;
        sxy += dx * (y - my);
        sxx += dx * dx;
    }
    let b = sxy / sxx;
    Some((my - b * mx, b))
}

/// A number as typed text, without float noise (0.1 + 0.2 → "0.3").
pub fn plain_number(x: f64) -> String {
    let r = (x * 1e10).round() / 1e10;
    let s = format!("{r}");
    if s == "-0" { "0".into() } else { s }
}

fn set_typed(cell: &mut Cell, s: &str) {
    cell.input = s.to_string();
    cell.uval = guess_value(s);
    cell.pending = true;
    cell.runs = None;
    if s.starts_with('=') {
        // keep the old result until Google computes the new one
        if cell.shown.is_empty() {
            cell.shown = "Loading…".into();
        }
        cell.kind = Kind::Text;
    } else if s.is_empty() {
        cell.shown.clear();
        cell.kind = Kind::Empty;
    } else if let Ok(n) = s.trim().replace(',', "").parse::<f64>() {
        // typed into a formatted cell: shown in its format, as Google does
        cell.shown = cell
            .fmt
            .as_deref()
            .filter(|f| !f.num_type.is_empty())
            .and_then(|f| crate::numfmt::format(n, &f.num_type, &f.num_pattern))
            .unwrap_or_else(|| s.to_string());
        cell.kind = Kind::Number;
    } else if looks_numeric(s) {
        // $1,200 / 15% / 3/15/2023: Google reads these as numbers (right-aligned)
        cell.shown = s.trim().to_string();
        cell.kind = Kind::Number;
    } else if s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false") {
        cell.shown = s.to_uppercase();
        cell.kind = Kind::Bool;
    } else {
        cell.shown = s.to_string();
        cell.kind = Kind::Text;
    }
}

impl Op {
    /// Applies the edit to the local copy of the book.
    pub fn apply_local(&self, book: &mut Book) {
        match self {
            Op::Values { sheet, r0, c0, rows } => {
                let Some(g) = book.sheet_mut(*sheet).and_then(|s| s.grid.as_mut()) else { return };
                for (i, row) in rows.iter().enumerate() {
                    for (j, v) in row.iter().enumerate() {
                        set_typed(g.get_mut(r0 + i, c0 + j), v);
                    }
                }
            }
            Op::Restore { sheet, range, cells } => {
                let Some(g) = book.sheet_mut(*sheet).and_then(|s| s.grid.as_mut()) else { return };
                for (i, row) in cells.iter().enumerate() {
                    for (j, c) in row.iter().enumerate() {
                        let r = range.r0 + i;
                        let col = range.c0 + j;
                        if c.is_empty() && c.fmt.is_none() && g.get(r, col).is_none() {
                            continue;
                        }
                        let mut c = c.clone();
                        c.pending = true;
                        *g.get_mut(r, col) = c;
                    }
                }
            }
            Op::Batch { local, .. } => apply_struct(book, local),
        }
    }

    /// True if sending it twice leaves the same result as sending it once (safe to retry
    /// after a network error that may have happened after Google applied it).
    pub fn idempotent(&self) -> bool {
        const SAFE: [&str; 14] = [
            "clearBasicFilter",
            "repeatCell",
            "updateCells",
            "updateBorders",
            "mergeCells",
            "unmergeCells",
            "setDataValidation",
            "updateDimensionProperties",
            "updateSheetProperties",
            "updateSpreadsheetProperties",
            "copyPaste",
            "autoResizeDimensions",
            "sortRange",
            "setBasicFilter",
        ];
        match self {
            Op::Batch { requests, .. } => requests
                .iter()
                .all(|r| r.as_object().and_then(|o| o.keys().next()).is_some_and(|k| SAFE.contains(&k.as_str()))),
            Op::Values { .. } | Op::Restore { .. } => true,
        }
    }

    /// Sends the edit to Google.
    pub fn send(&self, api: &Api, book: &str, titles: &[(i64, String)]) -> Result<(), String> {
        match self {
            Op::Values { sheet, r0, c0, rows } => {
                let title = titles.iter().find(|t| t.0 == *sheet).map(|t| t.1.as_str()).ok_or("That tab no longer exists.")?;
                let range = format!("{}!{}{}", quote_sheet(title), col_name(*c0), r0 + 1);
                api.write_values(book, &[(range, rows.clone())])
            }
            Op::Restore { sheet, range, cells } => {
                let rows: Vec<Value> = cells
                    .iter()
                    .map(|row| json!({ "values": row.iter().map(|c| api::restore_cell_json(Some(c))).collect::<Vec<_>>() }))
                    .collect();
                api.batch(
                    book,
                    vec![json!({ "updateCells": {
                        "range": range.grid(*sheet),
                        "rows": rows,
                        "fields": "userEnteredValue,userEnteredFormat,note,dataValidation,textFormatRuns",
                    }})],
                )
                .map(|_| ())
            }
            // a local-only step (like showing a filter's rows again) has nothing to send
            Op::Batch { requests, .. } if requests.is_empty() => Ok(()),
            Op::Batch { requests, .. } => api.batch(book, requests.clone()).map(|_| ()),
        }
    }
}

fn apply_struct(book: &mut Book, local: &Local) {
    match local {
        Local::None => {}
        Local::Many(all) => all.iter().for_each(|l| apply_struct(book, l)),
        Local::Looks(id, dst, src) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            let mut budget = 50_000usize; // whole columns: the reload does the rest
            for r in dst.r0..dst.r1 {
                for c in dst.c0..dst.c1 {
                    if budget == 0 {
                        return;
                    }
                    budget -= 1;
                    let row = &src[(r - dst.r0) % src.len()];
                    let s = &row[(c - dst.c0) % row.len()];
                    if s.fmt.is_none() && g.get(r, c).is_none() {
                        continue;
                    }
                    let cell = g.get_mut(r, c);
                    cell.fmt = s.fmt.clone();
                    cell.ufmt = s.ufmt.clone();
                    cell.pending = true;
                }
            }
        }
        Local::Filter(id, f) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            crate::filter::set_local(g, f.as_deref().cloned());
        }
        Local::Format(id, range, ch) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            // whole-column/sheet selections: format what's on screen soon; the reload does the rest
            let mut budget = 50_000usize;
            'rows: for r in range.r0..range.r1 {
                for c in range.c0..range.c1 {
                    if budget == 0 {
                        break 'rows;
                    }
                    budget -= 1;
                    let cell = g.get_mut(r, c);
                    let mut f = cell.fmt.take().map(|b| *b).unwrap_or_default();
                    let old_type = f.num_type.clone();
                    ch.apply_local(&mut f);
                    // a new number format shows at once, as in Google
                    if let FmtChange::Number(t, p) = ch
                        && let Some(n) = cell_value(cell, &old_type)
                        && let Some(s) = crate::numfmt::format(n, t, p) {
                            cell.shown = s;
                        }
                    cell.fmt = if f == Fmt::default() { None } else { Some(Box::new(f)) };
                    cell.pending = true;
                }
            }
        }
        Local::Borders(id, range, mask, b) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            // whole columns / the whole sheet: up to what holds data (the reload does the rest)
            let (ur, uc) = g.used();
            let r1 = if range.r1 - range.r0 > 2000 { ur.max(range.r0 + 1).min(range.r1) } else { range.r1 };
            let c1 = if range.c1 - range.c0 > 200 { uc.max(range.c0 + 1).min(range.c1) } else { range.c1 };
            for r in range.r0..r1 {
                for c in range.c0..c1 {
                    let on = |bit: u8| mask & bit != 0;
                    if r == range.r0 && on(BORDER_TOP) {
                        set_edge(g, (r, c), 0, *b);
                    }
                    if r + 1 == r1 && on(BORDER_BOTTOM) {
                        set_edge(g, (r, c), 1, *b);
                    }
                    if c == range.c0 && on(BORDER_LEFT) {
                        set_edge(g, (r, c), 2, *b);
                    }
                    if c + 1 == c1 && on(BORDER_RIGHT) {
                        set_edge(g, (r, c), 3, *b);
                    }
                    if r + 1 < r1 && on(BORDER_INNER_H) {
                        set_edge(g, (r, c), 1, *b);
                    }
                    if c + 1 < c1 && on(BORDER_INNER_V) {
                        set_edge(g, (r, c), 3, *b);
                    }
                    g.get_mut(r, c).pending = true;
                }
            }
        }
        Local::ClearValues(id, range) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            for r in range.r0..range.r1.min(g.cells.len()) {
                let row = &mut g.cells[r];
                for c in range.c0..range.c1.min(row.len()) {
                    let cell = &mut row[c];
                    if cell.validation == Some(Validation::Checkbox) {
                        cell.shown = "FALSE".into();
                        cell.kind = Kind::Bool;
                    } else {
                        cell.shown.clear();
                        cell.kind = Kind::Empty;
                    }
                    cell.input.clear();
                    cell.uval = None;
                    cell.pending = true;
                }
            }
        }
        Local::InsertRows(id, at, n) => {
            if let Some(s) = book.sheet_mut(*id) {
                s.rows += n;
                if let Some(g) = s.grid.as_mut() {
                    g.insert_rows(*at, *n);
                    shift_merges(&mut g.merges, true, *at, *n as isize);
                }
            }
        }
        Local::DeleteRows(id, at, n) => {
            if let Some(s) = book.sheet_mut(*id) {
                s.rows = s.rows.saturating_sub(*n).max(1);
                if let Some(g) = s.grid.as_mut() {
                    g.delete_rows(*at, *n);
                    shift_merges(&mut g.merges, true, *at, -(*n as isize));
                }
            }
        }
        Local::InsertCols(id, at, n) => {
            if let Some(s) = book.sheet_mut(*id) {
                s.cols += n;
                if let Some(g) = s.grid.as_mut() {
                    g.insert_cols(*at, *n);
                    shift_merges(&mut g.merges, false, *at, *n as isize);
                }
            }
        }
        Local::DeleteCols(id, at, n) => {
            if let Some(s) = book.sheet_mut(*id) {
                s.cols = s.cols.saturating_sub(*n).max(1);
                if let Some(g) = s.grid.as_mut() {
                    g.delete_cols(*at, *n);
                    shift_merges(&mut g.merges, false, *at, -(*n as isize));
                }
            }
        }
        Local::ColWidth(id, c0, c1, w) => {
            if let Some(s) = book.sheet_mut(*id) {
                let cols = s.cols;
                if let Some(g) = s.grid.as_mut() {
                    if g.col_w.len() < cols {
                        g.col_w.resize(cols, DEFAULT_COL_W);
                    }
                    for c in *c0..(*c1).min(g.col_w.len()) {
                        if *w == 0.0 && g.col_w[c] > 0.0 {
                            g.hidden_px.insert((false, c), g.col_w[c]);
                        }
                        g.col_w[c] = *w;
                    }
                }
            }
        }
        Local::RowHeight(id, r0, r1, h) => {
            if let Some(s) = book.sheet_mut(*id) {
                let rows = s.rows;
                if let Some(g) = s.grid.as_mut() {
                    if g.row_h.len() < rows {
                        g.row_h.resize(rows, DEFAULT_ROW_H);
                    }
                    for r in *r0..(*r1).min(g.row_h.len()) {
                        if *h == 0.0 && g.row_h[r] > 0.0 {
                            g.hidden_px.insert((true, r), g.row_h[r]);
                        }
                        g.row_h[r] = *h;
                    }
                }
            }
        }
        Local::Shift(id, range, rows, insert) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            shift_cells(g, *range, *rows, *insert);
        }
        Local::Cf(id, rules) => {
            if let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) {
                g.cf_rules = rules.clone();
            }
        }
        Local::Band(id, add, remove) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            g.bands.retain(|b| b.id != *remove);
            if let Some(b) = add {
                g.bands.push(b.clone());
            }
        }
        Local::Gridlines(id, hide) => {
            if let Some(s) = book.sheet_mut(*id) {
                s.hide_grid = *hide;
            }
        }
        Local::Freeze(id, rows, cols) => {
            if let Some(s) = book.sheet_mut(*id) {
                if let Some(r) = rows {
                    s.frozen_rows = *r;
                }
                if let Some(c) = cols {
                    s.frozen_cols = *c;
                }
            }
        }
        Local::Merge(id, range) => {
            if let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) {
                g.merges.retain(|m| !m.intersects(range));
                g.merges.push(*range);
            }
        }
        Local::Unmerge(id, range) => {
            if let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) {
                g.merges.retain(|m| !m.intersects(range));
            }
        }
        Local::MoveDim(id, rows, a, b, dest) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            let (a, b, dest) = (*a, *b, *dest);
            let far = b.max(dest);
            if *rows {
                if g.cells.len() > a.min(dest) {
                    g.cells.resize(g.cells.len().max(far), vec![]);
                    move_block(&mut g.cells, a, b, dest);
                }
                if g.row_h.len() > a.min(dest) {
                    g.row_h.resize(g.row_h.len().max(far), DEFAULT_ROW_H);
                    move_block(&mut g.row_h, a, b, dest);
                }
            } else {
                for row in g.cells.iter_mut().filter(|r| r.len() > a.min(dest)) {
                    row.resize(row.len().max(far), Cell::default());
                    move_block(row, a, b, dest);
                }
                if g.col_w.len() > a.min(dest) {
                    g.col_w.resize(g.col_w.len().max(far), DEFAULT_COL_W);
                    move_block(&mut g.col_w, a, b, dest);
                }
            }
            for m in &mut g.merges {
                let (m0, m1) = if *rows { (&mut m.r0, &mut m.r1) } else { (&mut m.c0, &mut m.c1) };
                // merges inside the moved block or clear of it move along; ones cut in two stay
                let inside = a <= *m0 && *m1 <= b;
                let (lo, hi) = (a.min(dest), b.max(dest));
                if inside || *m1 <= lo || *m0 >= hi || (*m0 >= b && *m1 <= dest) || (*m0 >= dest && *m1 <= a) {
                    let w = *m1 - *m0;
                    *m0 = moved_index(*m0, a, b, dest);
                    *m1 = *m0 + w;
                }
            }
        }
        Local::Unhide(id, rows, start, end) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            let filtered: Vec<usize> = g.filter.as_ref().map(|f| f.hidden_rows.iter().map(|h| h.0).collect()).unwrap_or_default();
            let (sizes, def) = if *rows { (&mut g.row_h, DEFAULT_ROW_H) } else { (&mut g.col_w, DEFAULT_COL_W) };
            let end = (*end).min(sizes.len());
            for (i, px) in sizes.iter_mut().enumerate().take(end).skip(*start) {
                if *px == 0.0 && !(*rows && filtered.contains(&i)) {
                    *px = g.hidden_px.remove(&(*rows, i)).unwrap_or(def);
                }
            }
        }
        Local::Fill(id, src, dst) => {
            apply_struct(book, &Local::Copy(*id, *src, *dst, false));
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            let down = dst.rows() != src.rows();
            // each column (filling down/up) or row (filling right/left) of the source on its own
            let lines = if down { src.c0..src.c1 } else { src.r0..src.r1 };
            for line in lines {
                let at = |i: usize| if down { (src.r0 + i, line) } else { (line, src.c0 + i) };
                let n = if down { src.rows() } else { src.cols() };
                let nums: Option<Vec<f64>> = (0..n)
                    .map(|i| {
                        let (r, c) = at(i);
                        let s = g.get(r, c)?.input.trim().replace(',', "");
                        if s.starts_with('=') { None } else { s.parse::<f64>().ok() }
                    })
                    .collect();
                let Some(trend) = nums.and_then(|v| fill_trend(&v)) else { continue };
                let (start, end, first) = if down { (dst.r0, dst.r1, src.r0) } else { (dst.c0, dst.c1, src.c0) };
                for p in start..end {
                    let i = p as f64 - first as f64;
                    if i >= 0.0 && i < n as f64 {
                        continue; // the source itself
                    }
                    let (r, c) = if down { (p, line) } else { (line, p) };
                    set_typed(g.get_mut(r, c), &plain_number(trend.0 + trend.1 * i));
                }
            }
        }
        Local::Copy(id, src, dst, cut) => {
            let Some(g) = book.sheet_mut(*id).and_then(|s| s.grid.as_mut()) else { return };
            let snap = snapshot(g, *src);
            if *cut {
                for r in src.r0..src.r1 {
                    for c in src.c0..src.c1 {
                        if g.get(r, c).is_some() {
                            *g.get_mut(r, c) = Cell::default();
                        }
                    }
                }
            }
            for r in dst.r0..dst.r1 {
                for c in dst.c0..dst.c1 {
                    let s = &snap[(r - dst.r0) % src.rows()][(c - dst.c0) % src.cols()];
                    if s.is_empty() && s.fmt.is_none() && g.get(r, c).is_none() {
                        continue;
                    }
                    let mut s = s.clone();
                    s.pending = true;
                    *g.get_mut(r, c) = s;
                }
            }
        }
    }
}

/// Moves `v[a..b]` to before index `dest` (an index from before the move, outside a..=b).
fn move_block<T>(v: &mut [T], a: usize, b: usize, dest: usize) {
    if dest > b {
        v[a..dest].rotate_left(b - a);
    } else if dest < a {
        v[dest..b].rotate_right(b - a);
    }
}

/// Where row / column `i` ends up after moving [a, b) to before `dest`.
pub fn moved_index(i: usize, a: usize, b: usize, dest: usize) -> usize {
    let n = b - a;
    if (a..b).contains(&i) {
        if dest > b { i - a + dest - n } else { i - a + dest }
    } else if dest > b && (b..dest).contains(&i) {
        i - n
    } else if dest < a && (dest..a).contains(&i) {
        i + n
    } else {
        i
    }
}

fn shift_merges(merges: &mut Vec<Range>, rows: bool, at: usize, n: isize) {
    merges.retain_mut(|m| {
        let (a, b) = if rows { (&mut m.r0, &mut m.r1) } else { (&mut m.c0, &mut m.c1) };
        let shift = |x: usize| -> usize {
            if x >= at { (x as isize + n).max(at as isize) as usize } else { x }
        };
        *a = shift(*a);
        *b = shift(*b);
        a < b
    });
}

// ------------------------------------------------------------------ request builders

/// Several batch edits as one request, so they succeed or fail together.
pub fn together(ops: Vec<Op>) -> Op {
    let (mut requests, mut locals) = (vec![], vec![]);
    for op in ops {
        if let Op::Batch { requests: r, local } = op {
            requests.extend(r);
            locals.push(local);
        }
    }
    Op::Batch { requests, local: Local::Many(locals) }
}

/// Copies only the look of `src` onto `dst`. `keep` = the target's own dropdowns and checkboxes
/// (range, cells), put back because Google's format paste would replace them too.
pub fn paste_format(sheet: i64, src_sheet: i64, src: Range, dst: Range, looks: Vec<Vec<Cell>>, keep: Option<(Range, Vec<Vec<Cell>>)>) -> Op {
    let mut requests = vec![json!({ "copyPaste": { "source": src.grid(src_sheet), "destination": dst.grid(sheet), "pasteType": "PASTE_FORMAT" } })];
    if let Some((range, cells)) = keep {
        let rows: Vec<Value> = cells
            .iter()
            .map(|row| json!({ "values": row.iter().map(|c| c.udv.as_ref().map_or(json!({}), |v| json!({ "dataValidation": v }))).collect::<Vec<_>>() }))
            .collect();
        requests.push(json!({ "updateCells": { "range": range.grid(sheet), "rows": rows, "fields": "dataValidation" } }));
    }
    Op::Batch { requests, local: Local::Looks(sheet, dst, looks) }
}

pub fn dim_range(sheet: i64, rows: bool, start: usize, end: usize) -> Value {
    json!({ "sheetId": sheet, "dimension": if rows { "ROWS" } else { "COLUMNS" }, "startIndex": start, "endIndex": end })
}

pub fn format_request(sheet: i64, range: Range, ch: &FmtChange) -> Value {
    let (fmt, fields) = ch.request();
    json!({ "repeatCell": { "range": range.grid(sheet), "cell": { "userEnteredFormat": fmt }, "fields": fields } })
}

pub fn insert_dim(sheet: i64, rows: bool, at: usize, n: usize) -> Op {
    Op::Batch {
        requests: vec![json!({ "insertDimension": { "range": dim_range(sheet, rows, at, at + n), "inheritFromBefore": at > 0 } })],
        local: if rows { Local::InsertRows(sheet, at, n) } else { Local::InsertCols(sheet, at, n) },
    }
}

pub fn delete_dim(sheet: i64, rows: bool, at: usize, n: usize) -> Op {
    Op::Batch {
        requests: vec![json!({ "deleteDimension": { "range": dim_range(sheet, rows, at, at + n) } })],
        local: if rows { Local::DeleteRows(sheet, at, n) } else { Local::DeleteCols(sheet, at, n) },
    }
}

/// Moves rows or columns [a, b) to before `dest`; the undo is another move.
pub fn move_dim(sheet: i64, rows: bool, a: usize, b: usize, dest: usize) -> Op {
    Op::Batch {
        requests: vec![json!({ "moveDimension": { "source": dim_range(sheet, rows, a, b), "destinationIndex": dest } })],
        local: Local::MoveDim(sheet, rows, a, b, dest),
    }
}

/// The move that puts [a, b) back after `move_dim(.., a, b, dest)`.
pub fn unmove_dim(sheet: i64, rows: bool, a: usize, b: usize, dest: usize) -> Op {
    let n = b - a;
    if dest > b { move_dim(sheet, rows, dest - n, dest, a) } else { move_dim(sheet, rows, dest, dest + n, b) }
}

pub fn resize_dim(sheet: i64, rows: bool, start: usize, end: usize, px: f32) -> Op {
    Op::Batch {
        requests: vec![json!({ "updateDimensionProperties": {
            "range": dim_range(sheet, rows, start, end),
            "properties": { "pixelSize": px.round() as i64 },
            "fields": "pixelSize",
        }})],
        local: if rows { Local::RowHeight(sheet, start, end, px) } else { Local::ColWidth(sheet, start, end, px) },
    }
}

pub fn hide_dim(sheet: i64, rows: bool, start: usize, end: usize, hide: bool) -> Op {
    Op::Batch {
        requests: vec![json!({ "updateDimensionProperties": {
            "range": dim_range(sheet, rows, start, end),
            "properties": { "hiddenByUser": hide },
            "fields": "hiddenByUser",
        }})],
        local: if hide {
            if rows { Local::RowHeight(sheet, start, end, 0.0) } else { Local::ColWidth(sheet, start, end, 0.0) }
        } else {
            Local::Unhide(sheet, rows, start, end)
        },
    }
}

pub fn freeze(sheet: i64, rows: Option<usize>, cols: Option<usize>) -> Op {
    let mut gp = serde_json::Map::new();
    let mut fields = vec![];
    if let Some(r) = rows {
        gp.insert("frozenRowCount".into(), json!(r));
        fields.push("gridProperties.frozenRowCount");
    }
    if let Some(c) = cols {
        gp.insert("frozenColumnCount".into(), json!(c));
        fields.push("gridProperties.frozenColumnCount");
    }
    Op::Batch {
        requests: vec![json!({ "updateSheetProperties": {
            "properties": { "sheetId": sheet, "gridProperties": gp },
            "fields": fields.join(","),
        }})],
        local: Local::Freeze(sheet, rows, cols),
    }
}

/// Cells below (rows) or to the right of `range` move to make room for it, or into its place.
fn shift_cells(g: &mut Grid, range: Range, rows: bool, insert: bool) {
    let (ur, uc) = g.used();
    let take = |g: &mut Grid, r: usize, c: usize| if g.get(r, c).is_some() { std::mem::take(g.get_mut(r, c)) } else { Cell::default() };
    if rows {
        let n = range.rows();
        let end = ur.max(range.r1);
        for c in range.c0..range.c1.min(uc.max(range.c0 + 1)) {
            let col: Vec<Cell> = (range.r0..end).map(|r| take(g, r, c)).collect();
            let col: Vec<Cell> = if insert { std::iter::repeat_with(Cell::default).take(n).chain(col).collect() } else { col.into_iter().skip(n).collect() };
            for (i, cell) in col.into_iter().enumerate() {
                if !cell.is_empty() || cell.fmt.is_some() {
                    *g.get_mut(range.r0 + i, c) = cell;
                }
            }
        }
    } else {
        let n = range.cols();
        let end = uc.max(range.c1);
        for r in range.r0..range.r1.min(ur.max(range.r0 + 1)) {
            let row: Vec<Cell> = (range.c0..end).map(|c| take(g, r, c)).collect();
            let row: Vec<Cell> = if insert { std::iter::repeat_with(Cell::default).take(n).chain(row).collect() } else { row.into_iter().skip(n).collect() };
            for (i, cell) in row.into_iter().enumerate() {
                if !cell.is_empty() || cell.fmt.is_some() {
                    *g.get_mut(r, range.c0 + i) = cell;
                }
            }
        }
    }
}

/// Google's insertRange / deleteRange (Insert → Cells, Edit → Delete → cells and shift).
pub fn shift_range(sheet: i64, range: Range, rows: bool, insert: bool) -> Op {
    let dim = if rows { "ROWS" } else { "COLUMNS" };
    let req = if insert {
        json!({"insertRange": {"range": range.grid(sheet), "shiftDimension": dim}})
    } else {
        json!({"deleteRange": {"range": range.grid(sheet), "shiftDimension": dim}})
    };
    Op::Batch { requests: vec![req], local: Local::Shift(sheet, range, rows, insert) }
}

/// Format → Alternating colors: adds a banded range (header row + two alternating colors).
pub fn add_band(sheet: i64, b: &Band) -> Op {
    let c = |c: Option<Color32>| c.map(|c| json!({"rgbColor": api::color_json(c)}));
    let mut props = json!({ "firstBandColorStyle": c(b.first), "secondBandColorStyle": c(b.second) });
    if b.header.is_some() {
        props["headerColorStyle"] = c(b.header).unwrap();
    }
    Op::Batch {
        requests: vec![json!({"addBanding": {"bandedRange": {"bandedRangeId": b.id, "range": b.range.grid(sheet), "rowProperties": props}}})],
        local: Local::Band(sheet, Some(b.clone()), -1),
    }
}

pub fn remove_band(sheet: i64, id: i64) -> Op {
    Op::Batch { requests: vec![json!({"deleteBanding": {"bandedRangeId": id}})], local: Local::Band(sheet, None, id) }
}

pub fn gridlines(sheet: i64, hide: bool) -> Op {
    Op::Batch {
        requests: vec![json!({ "updateSheetProperties": {
            "properties": { "sheetId": sheet, "gridProperties": { "hideGridlines": hide } },
            "fields": "gridProperties.hideGridlines",
        }})],
        local: Local::Gridlines(sheet, hide),
    }
}

/// Pastes cells copied inside the app (keeps formulas and formats, like Google does).
pub fn copy_paste(sheet: i64, src_sheet: i64, src: Range, dst: Range, cut: bool, values_only: bool) -> Op {
    let paste_type = if values_only { "PASTE_VALUES" } else { "PASTE_NORMAL" };
    let req = if cut {
        json!({ "cutPaste": {
            "source": src.grid(src_sheet),
            "destination": { "sheetId": sheet, "rowIndex": dst.r0, "columnIndex": dst.c0 },
            "pasteType": paste_type,
        }})
    } else {
        json!({ "copyPaste": { "source": src.grid(src_sheet), "destination": dst.grid(sheet), "pasteType": paste_type } })
    };
    Op::Batch {
        requests: vec![req],
        local: if src_sheet == sheet { Local::Copy(sheet, src, dst, cut) } else { Local::None },
    }
}

/// Splits clipboard text (tab-separated, Excel/Sheets style quoting) into rows of cells.
pub fn parse_tsv(s: &str) -> Vec<Vec<String>> {
    let s = s.strip_suffix('\n').unwrap_or(s);
    let mut rows = vec![];
    let mut row = vec![];
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    let mut at_start = true;
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut cur));
                at_start = true;
            }
            '\n' => {
                row.push(std::mem::take(&mut cur));
                rows.push(std::mem::take(&mut row));
                at_start = true;
            }
            '\r' => {}
            c => {
                cur.push(c);
                at_start = false;
            }
        }
    }
    row.push(cur);
    rows.push(row);
    rows
}

/// Cells as tab-separated text for the clipboard.
pub fn to_tsv(rows: &[Vec<String>]) -> String {
    let field = |s: &String| {
        if s.contains(['\t', '\n', '"']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.clone() }
    };
    rows.iter().map(|r| r.iter().map(field).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
}

/// Adds or removes one decimal place in a number format pattern.
pub fn adjust_decimals(pattern: &str, shown: &str, more: bool) -> String {
    let base = if pattern.is_empty() {
        let dec = shown.rsplit_once('.').map(|(_, d)| d.chars().take_while(|c| c.is_ascii_digit()).count()).unwrap_or(0);
        let int = if shown.contains(',') { "#,##0" } else { "0" };
        if dec > 0 { format!("{int}.{}", "0".repeat(dec)) } else { int.to_string() }
    } else {
        pattern.to_string()
    };
    // work on the first section of the pattern (before ';')
    let (first, rest) = match base.split_once(';') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (base.clone(), None),
    };
    let fix = |sec: &str| -> String {
        if let Some(dot) = sec.find('.') {
            let after = &sec[dot + 1..];
            let zeros = after.chars().take_while(|c| *c == '0' || *c == '#').count();
            let tail = &after[zeros..];
            let n = if more { zeros + 1 } else { zeros.saturating_sub(1) };
            if n == 0 { format!("{}{tail}", &sec[..dot]) } else { format!("{}.{}{tail}", &sec[..dot], "0".repeat(n)) }
        } else if more {
            match sec.rfind(['0', '#']) {
                Some(i) => format!("{}.0{}", &sec[..=i], &sec[i + 1..]),
                None => format!("{sec}0.0"),
            }
        } else {
            sec.to_string()
        }
    };
    let mut out = fix(&first);
    if let Some(r) = rest {
        out.push(';');
        out.push_str(&r.split(';').map(fix).collect::<Vec<_>>().join(";"));
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn shift_cells_both_ways() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        Op::Values { sheet: 1, r0: 0, c0: 0, rows: vec![vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]] }.apply_local(&mut book);
        shift_range(1, Range::cell(0, 0), true, true).apply_local(&mut book);
        let shown = |b: &Book, r, c| b.sheets[0].grid.as_ref().unwrap().get(r, c).map(|x| x.shown.clone()).unwrap_or_default();
        assert_eq!((shown(&book, 0, 0), shown(&book, 1, 0), shown(&book, 2, 0), shown(&book, 0, 1)), ("".into(), "a".into(), "c".into(), "b".into()));
        shift_range(1, Range::cell(0, 0), true, false).apply_local(&mut book);
        assert_eq!((shown(&book, 0, 0), shown(&book, 1, 0), shown(&book, 2, 0)), ("a".into(), "c".into(), "".into()));
        shift_range(1, Range::cell(0, 0), false, false).apply_local(&mut book);
        assert_eq!((shown(&book, 0, 0), shown(&book, 0, 1)), ("b".into(), "".into()));
    }

    #[test]
    fn borders_show_locally() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        Op::Values { sheet: 1, r0: 0, c0: 0, rows: vec![vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]] }.apply_local(&mut book);
        let b = Some(Border { color: Color32::BLACK, width: 1.0, dashed: false, double: false });
        let all = Range { r0: 0, c0: 0, r1: 2, c1: 2 };
        Op::Batch { requests: vec![], local: Local::Borders(1, all, 63, b) }.apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        let f = |r, c| g.get(r, c).unwrap().fmt.as_ref().map(|f| f.borders).unwrap_or_default();
        assert!(f(0, 0)[0].is_some() && f(0, 0)[1].is_some() && f(0, 0)[2].is_some() && f(0, 0)[3].is_some());
        assert!(f(1, 1)[1].is_some() && f(1, 1)[3].is_some());
        Op::Batch { requests: vec![], local: Local::Borders(1, all, 63, None) }.apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        for r in 0..2 {
            for c in 0..2 {
                assert!(g.get(r, c).unwrap().fmt.as_ref().is_none_or(|f| f.borders.iter().all(|b| b.is_none())));
            }
        }
    }
    use super::*;

    #[test]
    fn tsv_roundtrip() {
        let rows = vec![vec!["a".to_string(), "b\tc".into()], vec!["line1\nline2".into(), "say \"hi\"".into()]];
        assert_eq!(parse_tsv(&to_tsv(&rows)), rows);
        assert_eq!(parse_tsv("1\t2\n3\t4\n"), vec![vec!["1", "2"], vec!["3", "4"]]);
        assert_eq!(parse_tsv("שלום"), vec![vec!["שלום"]]);
    }

    #[test]
    fn decimals() {
        assert_eq!(adjust_decimals("", "12", true), "0.0");
        assert_eq!(adjust_decimals("", "1,234.5", true), "#,##0.00");
        assert_eq!(adjust_decimals("0.00", "", false), "0.0");
        assert_eq!(adjust_decimals("0.0", "", false), "0");
        assert_eq!(adjust_decimals("0.00%", "", true), "0.000%");
        assert_eq!(adjust_decimals("[$$]#,##0.00", "", false), "[$$]#,##0.0");
        assert_eq!(adjust_decimals("0%", "", true), "0.0%");
    }

    #[test]
    fn painted_format_keeps_values() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        Op::Values { sheet: 1, r0: 0, c0: 0, rows: vec![vec!["a".into(), "b".into(), "c".into()]] }.apply_local(&mut book);
        together(vec![
            Op::Batch { requests: vec![], local: Local::Format(1, Range::cell(0, 0), FmtChange::Bold(true)) },
            Op::Batch { requests: vec![], local: Local::Format(1, Range::cell(0, 1), FmtChange::Italic(true)) },
        ])
        .apply_local(&mut book);
        let src = Range::cell(0, 0);
        let looks = snapshot(book.sheets[0].grid.as_ref().unwrap(), src);
        paste_format(1, 1, src, Range { r0: 0, c0: 1, r1: 1, c1: 3 }, looks, None).apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        for (c, v) in [(1, "b"), (2, "c")] {
            let x = g.get(0, c).unwrap();
            let f = x.fmt.as_ref().unwrap();
            assert_eq!((x.shown.as_str(), f.bold, f.italic), (v, true, false));
        }
    }

    #[test]
    fn local_edits() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        Op::Values { sheet: 1, r0: 1, c0: 1, rows: vec![vec!["5".into(), "=A1".into(), "hi".into()]] }.apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        assert_eq!(g.get(1, 1).unwrap().kind, Kind::Number);
        assert_eq!(g.get(1, 2).unwrap().input, "=A1");
        assert_eq!(g.get(1, 3).unwrap().shown, "hi");
        let snap = snapshot(g, Range { r0: 1, c0: 1, r1: 2, c1: 4 });
        Op::Batch { requests: vec![], local: Local::InsertRows(1, 0, 2) }.apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        assert_eq!(g.get(3, 3).unwrap().shown, "hi");
        assert_eq!(book.sheets[0].rows, 12);
        Op::Restore { sheet: 1, range: Range { r0: 0, c0: 1, r1: 1, c1: 4 }, cells: snap }.apply_local(&mut book);
        assert_eq!(book.sheets[0].grid.as_ref().unwrap().get(0, 1).unwrap().shown, "5");
    }

    #[test]
    fn fill_handle_series() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        // column A: 1, 2 (a series); column B: 7 then text (just repeated)
        Op::Values { sheet: 1, r0: 0, c0: 0, rows: vec![vec!["1".into(), "7".into()], vec!["2".into(), "x".into()]] }.apply_local(&mut book);
        let src = Range { r0: 0, c0: 0, r1: 2, c1: 2 };
        Op::Batch { requests: vec![], local: Local::Fill(1, src, Range { r1: 5, ..src }) }.apply_local(&mut book);
        let col = |c: usize| (0..5).map(|r| book.sheets[0].grid.as_ref().unwrap().get(r, c).map(|c| c.shown.clone()).unwrap_or_default()).collect::<Vec<_>>().join(",");
        assert_eq!(col(0), "1,2,3,4,5");
        assert_eq!(col(1), "7,x,7,x,7");
        assert_eq!(fill_trend(&[10.0, 20.0, 30.0]), Some((10.0, 10.0)));
        assert_eq!(fill_trend(&[5.0]), None);
        assert_eq!(plain_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn move_rows_and_back() {
        let mut book = Book { sheets: vec![Sheet { id: 1, rows: 10, cols: 5, grid: Some(Grid::default()), ..Default::default() }], ..Default::default() };
        let col = |book: &Book| (0..6).map(|r| book.sheets[0].grid.as_ref().unwrap().get(r, 0).map(|c| c.shown.clone()).unwrap_or_default()).collect::<Vec<_>>().join(",");
        Op::Values { sheet: 1, r0: 0, c0: 0, rows: ["a", "b", "c", "d", "e"].iter().map(|s| vec![s.to_string()]).collect() }.apply_local(&mut book);
        // rows 2-3 (b, c) down to before row 5 (e)
        move_dim(1, true, 1, 3, 4).apply_local(&mut book);
        assert_eq!(col(&book), "a,d,b,c,e,");
        unmove_dim(1, true, 1, 3, 4).apply_local(&mut book);
        assert_eq!(col(&book), "a,b,c,d,e,");
        // d up to the top, then back
        move_dim(1, true, 3, 4, 0).apply_local(&mut book);
        assert_eq!(col(&book), "d,a,b,c,e,");
        unmove_dim(1, true, 3, 4, 0).apply_local(&mut book);
        assert_eq!(col(&book), "a,b,c,d,e,");
        // past the end of the data
        move_dim(1, true, 0, 1, 7).apply_local(&mut book);
        assert_eq!(col(&book), "b,c,d,e,,");
        assert_eq!(book.sheets[0].grid.as_ref().unwrap().get(6, 0).unwrap().shown, "a");
        assert_eq!(moved_index(6, 0, 1, 7), 5);
        // columns
        move_dim(1, false, 0, 1, 2).apply_local(&mut book);
        let g = book.sheets[0].grid.as_ref().unwrap();
        assert_eq!(g.get(0, 1).unwrap().shown, "b");
        assert!(g.get(0, 0).unwrap().shown.is_empty());
    }
}
