//! Spreadsheet data as the app keeps it in memory: files, tabs, cells and their formats.

use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A spreadsheet in Google Drive (home screen list).
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    /// RFC 3339
    pub modified: String,
    pub viewed: Option<String>,
    pub owner: String,
    pub owned_by_me: bool,
    pub starred: bool,
}

/// Half-open cell range: rows r0..r1, columns c0..c1.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Range {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

impl Range {
    pub fn cell(r: usize, c: usize) -> Self {
        Self { r0: r, c0: c, r1: r + 1, c1: c + 1 }
    }
    /// Range spanning two corner cells (in any order).
    pub fn span(a: (usize, usize), b: (usize, usize)) -> Self {
        Self { r0: a.0.min(b.0), c0: a.1.min(b.1), r1: a.0.max(b.0) + 1, c1: a.1.max(b.1) + 1 }
    }
    pub fn contains(&self, r: usize, c: usize) -> bool {
        r >= self.r0 && r < self.r1 && c >= self.c0 && c < self.c1
    }
    pub fn rows(&self) -> usize {
        self.r1 - self.r0
    }
    pub fn cols(&self) -> usize {
        self.c1 - self.c0
    }
    pub fn is_cell(&self) -> bool {
        self.rows() == 1 && self.cols() == 1
    }
    pub fn union(&self, o: &Range) -> Range {
        Range { r0: self.r0.min(o.r0), c0: self.c0.min(o.c0), r1: self.r1.max(o.r1), c1: self.c1.max(o.c1) }
    }
    pub fn intersects(&self, o: &Range) -> bool {
        self.r0 < o.r1 && o.r0 < self.r1 && self.c0 < o.c1 && o.c0 < self.c1
    }
    /// "A1" or "A1:C4"
    pub fn a1(&self) -> String {
        let a = format!("{}{}", col_name(self.c0), self.r0 + 1);
        if self.is_cell() { a } else { format!("{a}:{}{}", col_name(self.c1 - 1), self.r1) }
    }
    /// GridRange JSON for batchUpdate requests.
    pub fn area(&self) -> usize {
        (self.r1 - self.r0) * (self.c1 - self.c0)
    }
    pub fn grid(&self, sheet_id: i64) -> Value {
        serde_json::json!({
            "sheetId": sheet_id,
            "startRowIndex": self.r0, "endRowIndex": self.r1,
            "startColumnIndex": self.c0, "endColumnIndex": self.c1,
        })
    }
}

/// The rows (or columns) these ranges cover, as sorted (start, end) runs that don't touch.
pub fn spans(ranges: &[Range], rows: bool) -> Vec<(usize, usize)> {
    let mut all: Vec<_> = ranges.iter().map(|r| if rows { (r.r0, r.r1) } else { (r.c0, r.c1) }).collect();
    all.sort_unstable();
    let mut out: Vec<(usize, usize)> = vec![];
    for (a, b) in all {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// 0 → "A", 25 → "Z", 26 → "AA"
pub fn col_name(mut c: usize) -> String {
    let mut s = vec![];
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// "B12" → (11, 1); "$B$12" works too.
pub fn parse_cell(s: &str) -> Option<(usize, usize)> {
    let s = s.trim().replace('$', "").to_ascii_uppercase();
    let split = s.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = s.split_at(split);
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let mut c = 0usize;
    for ch in letters.chars() {
        c = c * 26 + (ch as usize - 'A' as usize + 1);
    }
    let r: usize = digits.parse().ok()?;
    if r == 0 {
        return None;
    }
    Some((r - 1, c - 1))
}

/// "B2" or "B2:D9" → range.
pub fn parse_range(s: &str) -> Option<Range> {
    match s.split_once(':') {
        Some((a, b)) => Some(Range::span(parse_cell(a)?, parse_cell(b)?)),
        None => parse_cell(s).map(|(r, c)| Range::cell(r, c)),
    }
}

/// Sheet name quoted for A1 notation: 'My sheet'!A1
pub fn quote_sheet(title: &str) -> String {
    format!("'{}'", title.replace('\'', "''"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Empty,
    Number,
    Text,
    Bool,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VAlign {
    Top,
    Middle,
    #[default]
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[allow(clippy::enum_variant_names)] // Google's names: OVERFLOW_CELL, CLIP, WRAP
pub enum Wrap {
    #[default]
    Overflow,
    Clip,
    Wrap,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Border {
    pub color: Color32,
    pub width: f32,
    pub dashed: bool,
    pub double: bool,
}

/// How a cell looks (Google's `effectiveFormat`, which includes conditional formatting).
#[derive(Clone, PartialEq, Debug)]
pub struct Fmt {
    pub bg: Option<Color32>,
    pub fg: Option<Color32>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    /// points
    pub size: f32,
    /// fontFamily ("" = the default, Arial)
    pub family: String,
    pub halign: Option<HAlign>,
    pub valign: VAlign,
    pub wrap: Wrap,
    /// top, bottom, left, right
    pub borders: [Option<Border>; 4],
    /// numberFormat.type (DATE, PERCENT, CURRENCY...)
    pub num_type: String,
    /// numberFormat.pattern ("" = the type's default)
    pub num_pattern: String,
}

impl Default for Fmt {
    fn default() -> Self {
        Self {
            bg: None,
            fg: None,
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            size: 10.0,
            family: String::new(),
            halign: None,
            valign: VAlign::Bottom,
            wrap: Wrap::Overflow,
            borders: [None; 4],
            num_type: String::new(),
            num_pattern: String::new(),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Validation {
    Checkbox,
    List(Vec<String>),
    /// dropdown of the values in a range, e.g. "=Lists!A2:A20"
    Range(String),
}

impl Validation {
    pub fn is_dropdown(&self) -> bool {
        matches!(self, Validation::List(_) | Validation::Range(_))
    }
}

/// Splits "=Sheet 1!$A$2:$A" / "='My sheet'!A2:A9" / "=A2:A9" into (sheet title, range text).
pub fn split_ref(s: &str) -> (Option<String>, String) {
    let s = s.trim().trim_start_matches('=').replace('$', "");
    match s.rsplit_once('!') {
        Some((sheet, r)) => {
            let sheet = sheet.trim();
            let sheet = if sheet.len() >= 2 && sheet.starts_with('\'') && sheet.ends_with('\'') {
                sheet[1..sheet.len() - 1].replace("''", "'")
            } else {
                sheet.to_string()
            };
            (Some(sheet), r.trim().to_string())
        }
        None => (None, s.trim().to_string()),
    }
}

/// Parses a range that may be open-ended ("A2:A", "A:A"), ending at `rows`.
pub fn parse_open_range(s: &str, rows: usize) -> Option<Range> {
    if let Some(r) = parse_range(s) {
        return Some(r);
    }
    let (a, b) = s.split_once(':')?;
    let col_of = |x: &str| -> Option<usize> {
        let letters: String = x.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        parse_cell(&format!("{letters}1")).map(|p| p.1)
    };
    let r0 = parse_cell(a).map(|p| p.0).unwrap_or(0);
    let (c0, c1) = (col_of(a)?, col_of(b)?);
    Some(Range { r0, c0: c0.min(c1), r1: rows.max(r0 + 1), c1: c0.max(c1) + 1 })
}

#[derive(Clone, Default, Debug)]
pub struct Cell {
    /// What the cell shows (Google's formattedValue).
    pub shown: String,
    /// What the formula bar shows and editing starts from (formula or typed value).
    pub input: String,
    pub kind: Kind,
    pub fmt: Option<Box<Fmt>>,
    /// Raw `userEnteredValue` / `userEnteredFormat`, kept so undo can restore them exactly.
    pub uval: Option<Value>,
    pub ufmt: Option<Value>,
    pub note: Option<String>,
    pub link: Option<String>,
    pub validation: Option<Validation>,
    /// Raw `dataValidation`, kept so undo can restore it.
    pub udv: Option<Value>,
    /// Typed locally, not confirmed by Google yet.
    pub pending: bool,
    /// Rich text: parts of the text formatted differently (Google's `textFormatRuns`).
    pub runs: Option<Box<Runs>>,
}

/// Formatting that changes partway through a cell's text.
#[derive(Clone, Debug, Default)]
pub struct Runs {
    pub runs: Vec<Run>,
    /// Raw `textFormatRuns`, kept so undo can restore them.
    pub raw: Value,
}

/// One part of a rich-text cell: from `start` (UTF-16 index, as Google counts) to the next run.
/// `None` = same as the cell's own format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub start: usize,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<bool>,
    pub color: Option<Color32>,
    pub size: Option<f32>,
    pub family: Option<String>,
    pub link: Option<String>,
}

impl Runs {
    /// The runs as byte ranges of `text`.
    pub fn spans<'a>(&'a self, text: &str) -> Vec<(std::ops::Range<usize>, &'a Run)> {
        // UTF-16 index -> byte offset
        let mut map = Vec::with_capacity(text.len() + 1);
        for (b, ch) in text.char_indices() {
            for _ in 0..ch.len_utf16() {
                map.push(b);
            }
        }
        map.push(text.len());
        let at = |u: usize| map.get(u).copied().unwrap_or(text.len());
        let mut out = vec![];
        for (i, r) in self.runs.iter().enumerate() {
            let a = at(r.start);
            let b = self.runs.get(i + 1).map(|n| at(n.start)).unwrap_or(text.len());
            if b > a {
                out.push((a..b, r));
            }
        }
        out
    }
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty() && self.input.is_empty() && self.validation.is_none()
    }
    pub fn checked(&self) -> bool {
        self.kind == Kind::Bool && self.shown.eq_ignore_ascii_case("TRUE")
    }
}

#[derive(Clone, Debug)]
pub struct Band {
    /// Google's bandedRangeId
    pub id: i64,
    pub range: Range,
    pub header: Option<Color32>,
    pub first: Option<Color32>,
    pub second: Option<Color32>,
    pub footer: Option<Color32>,
}

/// The cells of one tab.
#[derive(Clone, Default)]
pub struct Grid {
    /// rows of cells; a row may be shorter than the sheet is wide
    pub cells: Vec<Vec<Cell>>,
    /// pixel sizes (0 = hidden) for every row / column of the sheet
    pub row_h: Vec<f32>,
    pub col_w: Vec<f32>,
    pub merges: Vec<Range>,
    pub bands: Vec<Band>,
    pub filter: Option<Filter>,
    /// What the text needs (auto fit), worked out when the grid is drawn; None = not yet / changed.
    pub fit: Option<Fit>,
    /// charts placed on this tab (not drawn here; the browser shows them)
    pub charts: usize,
    /// conditional format rules, raw (Google's ConditionalFormatRule), in order
    pub cf_rules: Vec<serde_json::Value>,
    /// the size hidden rows (true) / columns had, so showing them again brings it back
    pub hidden_px: std::collections::HashMap<(bool, usize), f32>,
}

/// Sizes the content of a tab needs, at 100 % zoom.
#[derive(Clone, Default)]
pub struct Fit {
    pub w: Vec<f32>,
    pub h: Vec<f32>,
    pub formulas: bool,
}

/// The tab's filter (Google's "basic filter"). The first row of `range` holds the buttons.
#[derive(Clone, Debug)]
pub struct Filter {
    pub range: Range,
    /// Google's `basicFilter`, with the criteria as `filterSpecs`
    pub raw: Value,
    /// rows the filter hides, with their normal heights (to show them again)
    pub hidden_rows: Vec<(usize, f32)>,
}

pub const DEFAULT_ROW_H: f32 = 21.0;
pub const DEFAULT_COL_W: f32 = 100.0;

impl Grid {
    pub fn get(&self, r: usize, c: usize) -> Option<&Cell> {
        self.cells.get(r)?.get(c)
    }
    pub fn get_mut(&mut self, r: usize, c: usize) -> &mut Cell {
        if self.cells.len() <= r {
            self.cells.resize_with(r + 1, Vec::new);
        }
        let row = &mut self.cells[r];
        if row.len() <= c {
            row.resize_with(c + 1, Cell::default);
        }
        &mut row[c]
    }
    pub fn is_blank(&self, r: usize, c: usize) -> bool {
        self.get(r, c).is_none_or(|x| x.is_empty())
    }
    pub fn row_h(&self, r: usize) -> f32 {
        self.row_h.get(r).copied().unwrap_or(DEFAULT_ROW_H)
    }
    pub fn col_w(&self, c: usize) -> f32 {
        self.col_w.get(c).copied().unwrap_or(DEFAULT_COL_W)
    }
    /// Width on screen: the saved width, stretched to fit the text unless `fixed` (sized by hand).
    pub fn shown_col_w(&self, c: usize, fixed: bool) -> f32 {
        let w = self.col_w(c);
        if w == 0.0 || fixed {
            return w;
        }
        self.fit.as_ref().and_then(|f| f.w.get(c)).map_or(w, |&a| w.max(a))
    }
    /// Height on screen: the saved height, stretched to fit the text unless `fixed`.
    pub fn shown_row_h(&self, r: usize, fixed: bool) -> f32 {
        let h = self.row_h(r);
        if h == 0.0 || fixed {
            return h;
        }
        self.fit.as_ref().and_then(|f| f.h.get(r)).map_or(h, |&a| h.max(a))
    }
    /// The merge that covers (r, c), if any.
    pub fn merge_at(&self, r: usize, c: usize) -> Option<Range> {
        self.merges.iter().find(|m| m.contains(r, c)).copied()
    }
    /// Last row / column holding any value.
    pub fn used(&self) -> (usize, usize) {
        let mut rows = 0;
        let mut cols = 0;
        for (r, row) in self.cells.iter().enumerate() {
            if let Some(c) = row.iter().rposition(|x| !x.is_empty()) {
                rows = r + 1;
                cols = cols.max(c + 1);
            }
        }
        (rows, cols)
    }
    /// Band color for a cell (alternating colors), if any.
    pub fn band_color(&self, r: usize, c: usize) -> Option<Color32> {
        for b in &self.bands {
            if !b.range.contains(r, c) {
                continue;
            }
            let i = r - b.range.r0;
            if i == 0 && b.header.is_some() {
                return b.header;
            }
            if r + 1 == b.range.r1 && b.footer.is_some() {
                return b.footer;
            }
            let k = if b.header.is_some() { i - 1 } else { i };
            return if k % 2 == 0 { b.first } else { b.second.or(b.first) };
        }
        None
    }

    pub fn insert_rows(&mut self, at: usize, n: usize) {
        let at_c = at.min(self.cells.len());
        for _ in 0..n {
            self.cells.insert(at_c, vec![]);
        }
        let at_h = at.min(self.row_h.len());
        for _ in 0..n {
            self.row_h.insert(at_h, DEFAULT_ROW_H);
        }
    }
    pub fn delete_rows(&mut self, at: usize, n: usize) {
        let end = (at + n).min(self.cells.len());
        if at < end {
            self.cells.drain(at..end);
        }
        let end = (at + n).min(self.row_h.len());
        if at < end {
            self.row_h.drain(at..end);
        }
    }
    pub fn insert_cols(&mut self, at: usize, n: usize) {
        for row in &mut self.cells {
            if row.len() > at {
                for _ in 0..n {
                    row.insert(at, Cell::default());
                }
            }
        }
        let at_w = at.min(self.col_w.len());
        for _ in 0..n {
            self.col_w.insert(at_w, DEFAULT_COL_W);
        }
    }
    pub fn delete_cols(&mut self, at: usize, n: usize) {
        for row in &mut self.cells {
            let end = (at + n).min(row.len());
            if at < end {
                row.drain(at..end);
            }
        }
        let end = (at + n).min(self.col_w.len());
        if at < end {
            self.col_w.drain(at..end);
        }
    }
}

/// One tab of a spreadsheet.
#[derive(Clone, Default)]
pub struct Sheet {
    pub id: i64,
    pub title: String,
    pub index: i64,
    pub hidden: bool,
    pub rtl: bool,
    pub rows: usize,
    pub cols: usize,
    pub frozen_rows: usize,
    pub frozen_cols: usize,
    pub hide_grid: bool,
    pub tab_color: Option<Color32>,
    /// "GRID" for normal tabs; charts sheets etc. can't be shown here.
    pub kind: String,
    pub grid: Option<Grid>,
}

/// An open spreadsheet.
#[derive(Clone, Default)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub sheets: Vec<Sheet>,
    pub url: String,
}

impl Book {
    pub fn sheet(&self, id: i64) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.id == id)
    }
    pub fn sheet_mut(&mut self, id: i64) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.id == id)
    }
}

/// Plain-text formatting of a number the way Sheets shows it in the formula bar.
pub fn plain_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n}");
        if s.contains('e') { format!("{n:.10}").trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_text_spans() {
        let runs = Runs {
            runs: vec![Run { start: 0, ..Default::default() }, Run { start: 2, bold: Some(true), ..Default::default() }, Run { start: 6, ..Default::default() }],
            raw: Value::Null,
        };
        // "😀" is two UTF-16 units, as Google counts
        let t = "😀ab😀c";
        let s: Vec<_> = runs.spans(t).into_iter().map(|(r, _)| &t[r]).collect();
        assert_eq!(s, ["😀", "ab😀", "c"]);
    }

    #[test]
    fn a1() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(701), "ZZ");
        assert_eq!(col_name(702), "AAA");
        assert_eq!(parse_cell("b12"), Some((11, 1)));
        assert_eq!(parse_cell("$AA$1"), Some((0, 26)));
        assert_eq!(parse_cell("A0"), None);
        assert_eq!(parse_cell("12"), None);
        assert_eq!(parse_range("C3:A1"), Some(Range { r0: 0, c0: 0, r1: 3, c1: 3 }));
        assert_eq!(Range { r0: 0, c0: 0, r1: 3, c1: 3 }.a1(), "A1:C3");
        assert_eq!(quote_sheet("Bob's"), "'Bob''s'");
    }

    #[test]
    fn numbers() {
        assert_eq!(plain_number(3.0), "3");
        assert_eq!(plain_number(-2.5), "-2.5");
        assert_eq!(plain_number(0.1 + 0.2), "0.30000000000000004");
    }

    #[test]
    fn bands() {
        let g = Grid {
            bands: vec![Band {
            id: 1,
                range: Range { r0: 0, c0: 0, r1: 5, c1: 2 },
                header: Some(Color32::RED),
                first: Some(Color32::WHITE),
                second: Some(Color32::GRAY),
                footer: None,
            }],
            ..Default::default()
        };
        assert_eq!(g.band_color(0, 0), Some(Color32::RED));
        assert_eq!(g.band_color(1, 1), Some(Color32::WHITE));
        assert_eq!(g.band_color(2, 1), Some(Color32::GRAY));
        assert_eq!(g.band_color(2, 2), None);
    }
}
