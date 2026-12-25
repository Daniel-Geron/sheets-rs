//! Data menu tools that rewrite a range: remove duplicates, trim whitespace, randomize range and
//! split text to columns. Each is worked out here and sent as the cells it leaves (undoable).

use crate::app::App;
use crate::model::*;
use crate::ops::Op;
use serde_json::json;

/// Rows with the same values as an earlier row are removed; the rest move up and the freed rows
/// at the bottom are emptied. Returns the new rows and how many were removed.
pub fn dedupe(rows: &[Vec<Cell>]) -> (Vec<Vec<Cell>>, usize) {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Vec<Cell>> = vec![];
    for row in rows {
        let key: Vec<&str> = row.iter().map(|c| c.shown.as_str()).collect();
        if seen.insert(key) {
            out.push(row.clone());
        }
    }
    let removed = rows.len() - out.len();
    let w = rows.first().map(|r| r.len()).unwrap_or(0);
    out.extend((0..removed).map(|_| vec![Cell::default(); w]));
    (out, removed)
}

/// Spaces at either end go, and runs of spaces inside become one (Google's Trim whitespace).
pub fn trim_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for ch in s.trim().chars() {
        if ch == ' ' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(ch);
            space = false;
        }
    }
    out
}

/// The separator most of the texts have: comma, semicolon, tab, then space.
pub fn detect_sep<'a>(texts: impl Iterator<Item = &'a str> + Clone) -> &'static str {
    for sep in [",", ";", "\t", " "] {
        if texts.clone().any(|t| t.contains(sep)) {
            return sep;
        }
    }
    ","
}

/// Find and replace in one cell's text, like Google's findReplace: `whole` = only when the
/// entire cell matches. Returns the new text and how many occurrences changed.
pub fn replace_text(text: &str, find: &str, with: &str, match_case: bool, whole: bool) -> (String, usize) {
    if find.is_empty() {
        return (text.to_string(), 0);
    }
    let same = |a: char, b: char| if match_case { a == b } else { a == b || a.to_lowercase().eq(b.to_lowercase()) };
    // the byte length of the match starting at byte `i`, if any
    let at = |i: usize| -> Option<usize> {
        let mut t = text[i..].char_indices();
        for f in find.chars() {
            let (_, c) = t.next()?;
            if !same(c, f) {
                return None;
            }
        }
        Some(t.next().map(|(j, _)| j).unwrap_or(text.len() - i))
    };
    if whole {
        return match at(0) {
            Some(len) if len == text.len() => (with.to_string(), 1),
            _ => (text.to_string(), 0),
        };
    }
    let (mut out, mut n, mut i) = (String::with_capacity(text.len()), 0, 0);
    while i < text.len() {
        if let Some(len) = at(i) {
            out.push_str(with);
            n += 1;
            i += len;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    (out, n)
}

/// One shuffle of `n` rows (Fisher-Yates with a small xorshift).
pub fn shuffle(n: usize, mut seed: u64) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..n).collect();
    seed |= 1;
    for i in (1..n).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        idx.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    idx
}

impl App {
    /// The selected range for a Data tool, or a message when there's nothing to work on.
    fn cleanup_range(&mut self, what: &str) -> Option<(i64, Range, Vec<Vec<Cell>>)> {
        if !self.one_only(what) {
            return None;
        }
        let d = self.doc.as_ref()?;
        let range = d.sel_used();
        let g = d.grid()?;
        Some((d.sheet, range, crate::ops::snapshot(g, range)))
    }

    fn rewrite(&mut self, sheet: i64, range: Range, before: Vec<Vec<Cell>>, after: Vec<Vec<Cell>>) {
        self.perform(vec![Op::Restore { sheet, range, cells: after }], vec![Op::Restore { sheet, range, cells: before }], false);
    }

    pub fn remove_duplicates(&mut self) {
        let Some((sheet, range, cells)) = self.cleanup_range("Removing duplicates") else { return };
        let (after, removed) = dedupe(&cells);
        let left = cells.len() - removed;
        if removed == 0 {
            self.notify("No duplicate rows found.".into());
            return;
        }
        self.rewrite(sheet, range, cells, after);
        self.notify(format!("{removed} duplicate row{} removed. {left} unique row{} remain.", if removed == 1 { "" } else { "s" }, if left == 1 { "" } else { "s" }));
    }

    pub fn trim_whitespace(&mut self) {
        let Some((sheet, range, cells)) = self.cleanup_range("Trimming whitespace") else { return };
        let mut n = 0;
        let mut after = cells.clone();
        for c in after.iter_mut().flatten() {
            let text = if c.input.is_empty() { c.shown.clone() } else { c.input.clone() };
            if text.starts_with('=') || c.kind == Kind::Number {
                continue;
            }
            let t = trim_text(&text);
            if t != text {
                n += 1;
                c.input = t.clone();
                c.shown = t.clone();
                c.uval = Some(json!({"stringValue": t}));
                c.runs = None;
            }
        }
        if n == 0 {
            self.notify("No cells needed trimming.".into());
            return;
        }
        self.rewrite(sheet, range, cells, after);
        self.notify(format!("{n} cell{} trimmed.", if n == 1 { "" } else { "s" }));
    }

    pub fn randomize_range(&mut self) {
        let Some((sheet, range, cells)) = self.cleanup_range("Randomizing") else { return };
        if cells.len() < 2 {
            self.notify("Select at least two rows to randomize.".into());
            return;
        }
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7);
        let after = shuffle(cells.len(), seed).into_iter().map(|i| cells[i].clone()).collect();
        self.rewrite(sheet, range, cells, after);
    }

    /// Splits the text of the selected column into the columns to its right. `sep` "" = detect.
    pub fn split_text(&mut self, sep: &str) {
        let Some((_, range, cells)) = self.cleanup_range("Splitting text") else { return };
        if range.cols() != 1 {
            self.notify("Select cells in one column to split their text.".into());
            return;
        }
        let texts: Vec<String> = cells.iter().map(|r| if r[0].input.is_empty() { r[0].shown.clone() } else { r[0].input.clone() }).collect();
        let sep = if sep.is_empty() { detect_sep(texts.iter().map(|s| s.as_str())) } else { sep };
        let rows: Vec<Vec<String>> = texts.iter().map(|t| if t.starts_with('=') || !t.contains(sep) { vec![t.clone()] } else { t.split(sep).map(|p| p.trim().to_string()).collect() }).collect();
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(1);
        if w < 2 {
            self.notify("Nothing to split: no separator found.".into());
            return;
        }
        let rows = rows.into_iter().map(|mut r| {
            r.resize(w, String::new());
            r
        });
        self.set_values(range.r0, range.c0, rows.collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(s: &str) -> Cell {
        Cell { shown: s.into(), input: s.into(), ..Default::default() }
    }

    #[test]
    fn sorts_like_google() {
        let mut rows: Vec<Vec<Cell>> = ["$1,800.00", "", "pear", "$350.00", "Apple", "15%", "4200"].iter().map(|s| vec![cell(s)]).collect();
        let col = |rows: &[Vec<Cell>]| rows.iter().map(|r| r[0].shown.clone()).collect::<Vec<_>>().join("|");
        crate::app::sort_rows(&mut rows, 0, true);
        assert_eq!(col(&rows), "15%|$350.00|$1,800.00|4200|Apple|pear|");
        crate::app::sort_rows(&mut rows, 0, false);
        assert_eq!(col(&rows), "pear|Apple|4200|$1,800.00|$350.00|15%|");
    }

    #[test]
    fn find_and_replace() {
        assert_eq!(replace_text("Food and food", "food", "X", false, false), ("X and X".into(), 2));
        assert_eq!(replace_text("Food and food", "food", "X", true, false), ("Food and X".into(), 1));
        assert_eq!(replace_text("Food", "food", "X", false, true), ("X".into(), 1));
        assert_eq!(replace_text("Foods", "food", "X", false, true), ("Foods".into(), 0));
        assert_eq!(replace_text("שלום עולם", "עולם", "x", false, false), ("שלום x".into(), 1));
        assert_eq!(replace_text("abc", "", "x", false, false), ("abc".into(), 0));
    }

    #[test]
    fn duplicates_trim_split_shuffle() {
        let rows = vec![vec![cell("a"), cell("1")], vec![cell("b"), cell("2")], vec![cell("a"), cell("1")], vec![cell("a"), cell("3")]];
        let (out, n) = dedupe(&rows);
        assert_eq!(n, 1);
        let col: Vec<_> = out.iter().map(|r| r[1].shown.as_str()).collect();
        assert_eq!(col, ["1", "2", "3", ""]);
        assert_eq!(trim_text("  hello   big  world "), "hello big world");
        assert_eq!(detect_sep(["x;y", "z"].into_iter()), ";");
        assert_eq!(detect_sep(["John Smith"].into_iter()), " ");
        let mut s = shuffle(10, 42);
        s.sort();
        assert_eq!(s, (0..10).collect::<Vec<_>>());
    }
}
