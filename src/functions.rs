//! Formula help while typing: function-name suggestions and the argument hint for the
//! function the cursor is in (like Google's autocomplete and formula help).

/// name | arguments | what it does
const CATALOG: &str = "\
ABS|value|Absolute value of a number
ADDRESS|row, column, [absolute_relative_mode], [use_a1_notation], [sheet]|Cell reference as text
AND|logical_expression1, [logical_expression2, …]|TRUE if all arguments are true
ARRAYFORMULA|array_formula|Runs a formula over whole ranges
AVERAGE|value1, [value2, …]|Average of the numbers
AVERAGEIF|criteria_range, criterion, [average_range]|Average of cells that match a condition
AVERAGEIFS|average_range, criteria_range1, criterion1, [criteria_range2, criterion2, …]|Average with several conditions
BYCOL|array_or_range, LAMBDA|Applies a LAMBDA to each column
BYROW|array_or_range, LAMBDA|Applies a LAMBDA to each row
CEILING|value, [factor]|Rounds up to a multiple of factor
CELL|info_type, reference|Information about a cell
CHAR|table_number|The character for a number
CHOOSE|index, choice1, [choice2, …]|Picks a value by position
CHOOSECOLS|array, col_num1, [col_num2, …]|Picks columns from a range
CHOOSEROWS|array, row_num1, [row_num2, …]|Picks rows from a range
CLEAN|text|Removes non-printable characters
CODE|string|Number of the first character
COLUMN|[cell_reference]|Column number of a cell
COLUMNS|range|Number of columns
CONCAT|value1, value2|Joins two values
CONCATENATE|string1, [string2, …]|Joins text
COUNT|value1, [value2, …]|Counts numbers
COUNTA|value1, [value2, …]|Counts non-empty cells
COUNTBLANK|range|Counts empty cells
COUNTIF|range, criterion|Counts cells that match a condition
COUNTIFS|criteria_range1, criterion1, [criteria_range2, criterion2, …]|Counts with several conditions
COUNTUNIQUE|value1, [value2, …]|Counts distinct values
DATE|year, month, day|A date from its parts
DATEDIF|start_date, end_date, unit|Difference between dates in days, months or years
DATEVALUE|date_string|Converts text to a date
DAY|date|Day of the month
DAYS|end_date, start_date|Days between two dates
EDATE|start_date, months|Date a number of months away
EOMONTH|start_date, months|Last day of a month
EXACT|string1, string2|TRUE if the texts are identical
FILTER|range, condition1, [condition2, …]|Rows or columns that meet conditions
FIND|search_for, text_to_search, [starting_at]|Position of text (case-sensitive)
FLATTEN|range1, [range2, …]|Puts all values in one column
FLOOR|value, [factor]|Rounds down to a multiple of factor
GOOGLEFINANCE|ticker, [attribute], [start_date], [end_date|num_days], [interval]|Stock and currency data
GOOGLETRANSLATE|text, [source_language], [target_language]|Translates text
HLOOKUP|search_key, range, index, [is_sorted]|Looks up a value in the first row
HOUR|time|Hour of a time
HSTACK|range1, [range2, …]|Puts ranges side by side
HYPERLINK|url, [link_label]|A clickable link
IF|logical_expression, value_if_true, value_if_false|One value if true, another if false
IFERROR|value, [value_if_error]|A fallback when there's an error
IFNA|value, value_if_na|A fallback for #N/A
IFS|condition1, value1, [condition2, value2, …]|The value of the first true condition
IMAGE|url, [mode], [height], [width]|Shows an image in the cell
IMPORTDATA|url|Imports a CSV or TSV file
IMPORTHTML|url, query, index|Imports a table or list from a web page
IMPORTRANGE|spreadsheet_url, range_string|Imports a range from another spreadsheet
IMPORTXML|url, xpath_query|Imports data from XML or HTML
INDEX|reference, [row], [column]|The cell at a row and column
INDIRECT|cell_reference_as_string, [is_A1_notation]|A reference from text
INT|value|Rounds down to an integer
ISBLANK|value|TRUE if empty
ISDATE|value|TRUE if a date
ISERROR|value|TRUE if any error
ISNUMBER|value|TRUE if a number
ISTEXT|value|TRUE if text
JOIN|delimiter, value_or_array1, [value_or_array2, …]|Joins values with a delimiter
LAMBDA|[name, …], formula_expression|A custom function
LARGE|data, n|The nth largest value
LEFT|string, [number_of_characters]|Characters from the start
LEN|text|Length of text
LET|name1, value_expression1, [name2, …], formula_expression|Names values inside a formula
LOOKUP|search_key, search_range|search_result_array, [result_range]|Looks up a value
LOWER|text|Lowercase
MAP|array1, [array2, …], LAMBDA|Applies a LAMBDA to each value
MATCH|search_key, range, [search_type]|Position of a value in a range
MAX|value1, [value2, …]|Largest number
MAXIFS|range, criteria_range1, criterion1, [criteria_range2, criterion2, …]|Largest value that matches conditions
MEDIAN|value1, [value2, …]|Median
MID|string, starting_at, extract_length|Characters from the middle
MIN|value1, [value2, …]|Smallest number
MINIFS|range, criteria_range1, criterion1, [criteria_range2, criterion2, …]|Smallest value that matches conditions
MINUTE|time|Minute of a time
MOD|dividend, divisor|Remainder of a division
MONTH|date|Month of a date
NETWORKDAYS|start_date, end_date, [holidays]|Working days between dates
NOT|logical_expression|Opposite of a logical value
NOW||Current date and time
OFFSET|cell_reference, offset_rows, offset_columns, [height], [width]|A range shifted from a cell
OR|logical_expression1, [logical_expression2, …]|TRUE if any argument is true
PMT|rate, number_of_periods, present_value, [future_value], [end_or_beginning]|Loan payment
POWER|base, exponent|A number raised to a power
PRODUCT|factor1, [factor2, …]|Multiplies numbers
PROPER|text_to_capitalize|Capitalizes each word
QUERY|data, query, [headers]|Runs a query (SQL-like) on data
RAND||Random number between 0 and 1
RANDBETWEEN|low, high|Random integer in a range
RANK|value, data, [is_ascending]|Rank of a value
REDUCE|initial_value, array_or_range, LAMBDA|Reduces a range to one value
REGEXEXTRACT|text, regular_expression|Extracts the matching text
REGEXMATCH|text, regular_expression|TRUE if the text matches
REGEXREPLACE|text, regular_expression, replacement|Replaces matching text
REPLACE|text, position, length, new_text|Replaces part of a text
REPT|text_to_repeat, number_of_repetitions|Repeats text
RIGHT|string, [number_of_characters]|Characters from the end
ROUND|value, [places]|Rounds a number
ROUNDDOWN|value, [places]|Rounds toward zero
ROUNDUP|value, [places]|Rounds away from zero
ROW|[cell_reference]|Row number of a cell
ROWS|range|Number of rows
SEARCH|search_for, text_to_search, [starting_at]|Position of text (any case)
SECOND|time|Second of a time
SEQUENCE|rows, [columns], [start], [step]|A sequence of numbers
SORT|range, sort_column, is_ascending, [sort_column2, is_ascending2, …]|Sorts rows
SORTN|range, [n], [display_ties_mode], [sort_column, is_ascending, …]|The first n rows after sorting
SPARKLINE|data, [options]|A small chart in the cell
SPLIT|text, delimiter, [split_by_each], [remove_empty_text]|Splits text into cells
SQRT|value|Square root
STDEV|value1, [value2, …]|Standard deviation of a sample
SUBSTITUTE|search_text, search_for, replace_with, [occurrence_number]|Replaces text
SUBTOTAL|function_code, range1, [range2, …]|Subtotal that skips hidden rows
SUM|value1, [value2, …]|Adds numbers
SUMIF|range, criterion, [sum_range]|Adds cells that match a condition
SUMIFS|sum_range, criteria_range1, criterion1, [criteria_range2, criterion2, …]|Adds with several conditions
SUMPRODUCT|array1, [array2, …]|Sum of products of ranges
SWITCH|expression, case1, value1, [default or case2, value2], …|Value for the first matching case
TEXT|number, format|Formats a number as text
TEXTJOIN|delimiter, ignore_empty, text1, [text2, …]|Joins text with a delimiter
TIME|hour, minute, second|A time from its parts
TO_DATE|value|Shows a number as a date
TODAY||Today's date
TOCOL|array_or_range, [ignore], [scan_by_column]|Puts values in one column
TOROW|array_or_range, [ignore], [scan_by_column]|Puts values in one row
TRANSPOSE|array_or_range|Swaps rows and columns
TRIM|text|Removes extra spaces
TRUNC|value, [places]|Cuts off decimals
UNIQUE|range, [by_column], [exactly_once]|Distinct rows
UPPER|text|Uppercase
VALUE|text|Converts text to a number
VLOOKUP|search_key, range, index, [is_sorted]|Looks up a value in the first column
VSTACK|range1, [range2, …]|Stacks ranges vertically
WEEKDAY|date, [type]|Day of the week as a number
WEEKNUM|date, [type]|Week of the year
WORKDAY|start_date, num_days, [holidays]|Date a number of working days away
XLOOKUP|search_key, lookup_range, result_range, [missing_value], [match_mode], [search_mode]|Looks up a value and returns the match
XOR|logical_expression1, [logical_expression2, …]|TRUE if an odd number of arguments are true
YEAR|date|Year of a date
";

#[derive(Clone, Debug, PartialEq)]
pub struct FnInfo {
    pub name: String,
    pub args: String,
    pub desc: String,
}

pub fn catalog() -> &'static [FnInfo] {
    static C: std::sync::OnceLock<Vec<FnInfo>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        CATALOG
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, '|');
                let name = p.next()?.to_string();
                let rest = format!("{}|{}", p.next()?, p.next()?);
                // the description is after the last '|' (argument lists may contain '|')
                let (args, desc) = rest.rsplit_once('|')?;
                Some(FnInfo { name, args: args.to_string(), desc: desc.to_string() })
            })
            .collect()
    })
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.'
}

/// Inside a "…" string literal at byte `pos`?
fn in_string(text: &str, pos: usize) -> bool {
    text[..pos].matches('"').count() % 2 == 1
}

/// The function name being typed at the cursor: (byte start, the word).
pub fn word_at(text: &str, cursor: usize) -> Option<(usize, String)> {
    if !text.starts_with('=') || cursor > text.len() || !text.is_char_boundary(cursor) || in_string(text, cursor) {
        return None;
    }
    let start = text[..cursor].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i)?;
    let word = &text[start..cursor];
    // must start with a letter, and not be a cell reference like A1 or a sheet name before '!'
    if !word.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || crate::model::parse_cell(word).is_some() {
        return None;
    }
    let before = text[..start].chars().last().unwrap_or('=');
    if !matches!(before, '=' | '(' | ',' | '+' | '-' | '*' | '/' | '^' | '&' | '<' | '>' | ' ' | ';' | '{') {
        return None;
    }
    Some((start, word.to_string()))
}

/// Up to `n` suggestions for the word (built-in functions plus the script's custom functions).
pub fn suggest(word: &str, custom: &[String], n: usize) -> Vec<FnInfo> {
    let w = word.to_ascii_uppercase();
    let mut out: Vec<FnInfo> = custom
        .iter()
        .filter(|c| c.to_ascii_uppercase().starts_with(&w))
        .map(|c| FnInfo { name: c.to_ascii_uppercase(), args: "…".into(), desc: "Custom function (Apps Script)".into() })
        .collect();
    out.extend(catalog().iter().filter(|f| f.name.starts_with(&w)).cloned());
    // an exact, complete name needs no suggestion
    if out.len() == 1 && out[0].name == w {
        return vec![];
    }
    out.truncate(n);
    out
}

/// The function whose parentheses the cursor is in, and which argument (0-based).
pub fn call_at(text: &str, cursor: usize) -> Option<(String, usize)> {
    if !text.starts_with('=') || cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    // stack of (function name, argument index)
    let mut stack: Vec<(String, usize)> = vec![];
    let mut quoted = false;
    let s = &text[..cursor];
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => {
                let name: String = s[..i].chars().rev().take_while(|c| is_word(*c)).collect::<Vec<_>>().into_iter().rev().collect();
                stack.push((name.to_ascii_uppercase(), 0));
            }
            ')' => {
                stack.pop();
            }
            ',' => {
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
            }
            _ => {}
        }
    }
    stack.into_iter().rev().find(|(n, _)| !n.is_empty())
}

pub fn lookup(name: &str) -> Option<&'static FnInfo> {
    catalog().iter().find(|f| f.name == name)
}

/// Splits an argument list for display, marking the argument `idx` (repeating arguments
/// written as "…" keep the last one highlighted).
pub fn split_args(args: &str, idx: usize) -> Vec<(String, bool)> {
    // split on commas outside [optional] brackets
    let mut parts: Vec<&str> = vec![];
    let (mut depth, mut from) = (0i32, 0usize);
    for (i, ch) in args.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(args[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(args[from..].trim());
    let n = parts.len();
    let mut hi = idx.min(n.saturating_sub(1));
    if idx >= n && parts.last().is_some_and(|p| p.contains('…')) {
        hi = n - 1;
    }
    parts.iter().enumerate().map(|(i, p)| (p.to_string(), i == hi)).collect()
}

// ---------------------------------------------------------------------------------- UI

use crate::app::{Doc, EditFocus};
use crate::theme::{Pal, bold, font};
use egui::{Color32, RichText, text::LayoutJob, TextFormat};

/// Byte position of the cursor in the active editor (end of text if unknown).
pub fn cursor_byte(ctx: &egui::Context, d: &Doc) -> usize {
    let Some(e) = d.edit.as_ref() else { return 0 };
    let id = if e.focus == EditFocus::Bar { d.bar_edit_id } else { d.cell_edit_id };
    let chars = id
        .and_then(|id| egui::TextEdit::load_state(ctx, id))
        .and_then(|s| s.cursor.char_range())
        .map(|r| r.primary.index.0);
    match chars {
        Some(n) => e.text.char_indices().nth(n).map(|(b, _)| b).unwrap_or(e.text.len()),
        None => e.text.len(),
    }
}

fn custom_names(d: &Doc) -> Vec<String> {
    match &d.script {
        crate::extensions::ScriptState::Ready(s) => s.funcs.iter().filter(|f| f.custom).map(|f| f.name.clone()).collect(),
        _ => vec![],
    }
}

/// Suggestions to show now: (word start, word, list). Empty when dismissed or nothing matches.
pub fn current(ctx: &egui::Context, d: &Doc) -> Option<(usize, String, Vec<FnInfo>)> {
    let e = d.edit.as_ref()?;
    if e.ac_off.as_deref() == Some(e.text.as_str()) {
        return None;
    }
    let cur = cursor_byte(ctx, d);
    let (start, word) = word_at(&e.text, cur)?;
    let list = suggest(&word, &custom_names(d), 8);
    (!list.is_empty()).then_some((start, word, list))
}

/// AutoComplete: while text (not a formula) is typed into a cell, the one longer text in the
/// same column that starts with it (any case), like Excel and Google do. None if there are several.
pub fn value_hint(d: &Doc) -> Option<String> {
    let e = d.edit.as_ref()?;
    if !e.vs_grew || e.sheet != d.sheet || e.text.starts_with('=') || e.text.contains('\n') || e.vs_off.as_deref() == Some(e.text.as_str()) {
        return None;
    }
    let typed = e.text.to_lowercase();
    if typed.trim().is_empty() || typed.trim().parse::<f64>().is_ok() {
        return None;
    }
    let g = d.grid()?;
    let mut found: Option<&str> = None;
    for (r, row) in g.cells.iter().enumerate().take(20_000) {
        let Some(c) = row.get(e.c).filter(|_| r != e.r) else { continue };
        if c.kind != crate::model::Kind::Text || c.input.starts_with('=') || c.shown.len() <= e.text.len() || c.shown.contains('\n') {
            continue;
        }
        let low = c.shown.to_lowercase();
        if !low.starts_with(&typed) {
            continue;
        }
        match found {
            None => found = Some(&c.shown),
            Some(f) if f.to_lowercase() == low => {}
            Some(_) => return None,
        }
    }
    found.map(str::to_string)
}

/// Replaces the typed word with the chosen function name and an opening parenthesis.
pub fn accept(ctx: &egui::Context, d: &mut Doc, start: usize, word: &str, name: &str) {
    let ids = (d.cell_edit_id, d.bar_edit_id);
    let Some(e) = d.edit.as_mut() else { return };
    let end = start + word.len();
    let has_paren = e.text[end..].starts_with('(');
    let ins = if has_paren { name.to_string() } else { format!("{name}(") };
    e.text.replace_range(start..end, &ins);
    e.ac_sel = 0;
    e.ref_span = None;
    let pos = e.text[..start + ins.len() + usize::from(has_paren)].chars().count();
    let id = if e.focus == EditFocus::Bar { ids.1 } else { ids.0 };
    if let Some(id) = id {
        crate::grid::set_cursor_end(ctx, id, pos);
    }
}

/// The suggestion list or the argument hint, below `at`.
pub fn help_ui(ui: &mut egui::Ui, d: &mut Doc, at: egui::Pos2, pal: Pal) {
    let ctx = ui.ctx().clone();
    let Some(e) = d.edit.as_ref() else { return };
    if !e.text.starts_with('=') {
        return;
    }
    let sugg = current(&ctx, d);
    let cur = cursor_byte(&ctx, d);
    let call = if sugg.is_none() { call_at(&e.text, cur) } else { None };
    if sugg.is_none() && call.is_none() {
        return;
    }
    let sel = e.ac_sel;
    let mut picked: Option<(usize, String, String)> = None;
    egui::Area::new(egui::Id::unique("formula_help"))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(460.0);
                if let Some((start, word, list)) = &sugg {
                    let sel = sel.min(list.len() - 1);
                    for (i, f) in list.iter().enumerate() {
                        let mut job = LayoutJob::default();
                        job.append(&f.name, 0.0, TextFormat { font_id: bold(13.0), color: pal.text, ..Default::default() });
                        job.append(&format!("({})", f.args), 0.0, TextFormat { font_id: font(12.0), color: pal.dim, ..Default::default() });
                        job.wrap.max_rows = 1;
                        job.wrap.max_width = 440.0;
                        let r = ui.add(egui::Button::selectable(i == sel, job).min_size(egui::vec2(300.0, 0.0)));
                        if r.clicked() {
                            picked = Some((*start, word.clone(), f.name.clone()));
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new(&list[sel].desc).size(12.0).color(pal.dim));
                    ui.label(RichText::new("Tab or Enter to insert · Esc to hide").size(11.0).color(pal.dim));
                } else if let Some((name, idx)) = &call {
                    let (args, desc) = match lookup(name) {
                        Some(f) => (f.args.clone(), f.desc.clone()),
                        None if custom_names(d).iter().any(|c| c.eq_ignore_ascii_case(name)) => ("…".into(), "Custom function (Apps Script)".into()),
                        None => return,
                    };
                    let mut job = LayoutJob::default();
                    let plain = TextFormat { font_id: font(13.0), color: pal.text, ..Default::default() };
                    job.append(&format!("{name}("), 0.0, plain.clone());
                    let parts = split_args(&args, *idx);
                    for (i, (a, hi)) in parts.iter().enumerate() {
                        if i > 0 {
                            job.append(", ", 0.0, plain.clone());
                        }
                        let fmt = if *hi {
                            TextFormat { font_id: bold(13.0), color: pal.accent, background: Color32::TRANSPARENT, ..Default::default() }
                        } else {
                            plain.clone()
                        };
                        job.append(a, 0.0, fmt);
                    }
                    job.append(")", 0.0, plain);
                    job.wrap.max_width = 440.0;
                    ui.label(job);
                    ui.label(RichText::new(desc).size(12.0).color(pal.dim));
                }
            });
        });
    if let Some((start, word, name)) = picked {
        accept(&ctx, d, start, &word, &name);
        if let Some(e) = d.edit.as_mut() {
            e.hold = 3; // the click moved focus off the editor: take it back
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_parses() {
        assert!(catalog().len() > 120);
        let l = lookup("LOOKUP").unwrap();
        assert_eq!(l.args, "search_key, search_range|search_result_array, [result_range]");
        assert_eq!(lookup("NOW").unwrap().args, "");
    }

    #[test]
    fn words() {
        assert_eq!(word_at("=su", 3), Some((1, "su".into())));
        assert_eq!(word_at("=A1+vlo", 7), Some((4, "vlo".into())));
        assert_eq!(word_at("=A1", 3), None, "a cell reference");
        assert_eq!(word_at("=\"sum", 5), None, "in a string");
        assert_eq!(word_at("sum", 3), None, "not a formula");
        assert_eq!(word_at("=Sheet1!A", 9), None);
        let s = suggest("vl", &[], 8);
        assert_eq!(s[0].name, "VLOOKUP");
        assert!(suggest("SUM", &[], 8).len() > 1);
        assert!(suggest("TODAY", &[], 8).is_empty());
        assert_eq!(suggest("to_u", &["TO_USD".into()], 8)[0].name, "TO_USD");
    }

    #[test]
    fn calls() {
        assert_eq!(call_at("=SUM(A1", 7), Some(("SUM".into(), 0)));
        assert_eq!(call_at("=IF(A1>2, vlookup(B1, C:D", 25), Some(("VLOOKUP".into(), 1)));
        assert_eq!(call_at("=IF(A1, \"a,b\", ", 15), Some(("IF".into(), 2)));
        assert_eq!(call_at("=SUM(A1)", 8), None);
        assert_eq!(call_at("=(1+2", 5), None);
        let a = split_args("value1, [value2, …]", 4);
        assert!(a[1].1);
    }
}
