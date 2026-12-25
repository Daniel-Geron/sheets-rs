//! Filters (Google's "basic filter"): the buttons on the filter's header row, the column menu
//! (sort, filter by values), and creating / removing a filter.

use crate::app::App;
use crate::grid::G;
use crate::model::*;
use crate::ops::{Local, Op};
use crate::theme::{Pal, font, icon, on_color};
use egui::{self, Align, Align2, Button, Color32, Id, Layout, Painter, Rect, RichText, pos2, vec2};
use serde_json::{Value, json};

pub const FILTER: &str = "\u{E71C}";

/// The open menu of one filter column.
pub struct FilterMenu {
    pub sheet: i64,
    pub col: usize,
    /// every value in the column, and whether it's shown
    pub values: Vec<(String, bool)>,
    pub search: String,
}

/// Reads `basicFilter`; `row_meta` tells which rows it hides.
pub fn parse(v: &Value, range: Range, row_meta: &Value) -> Filter {
    let mut raw = v.clone();
    normalize(&mut raw);
    let hidden_rows = row_meta
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, m)| m["hiddenByFilter"].as_bool() == Some(true) && m["hiddenByUser"].as_bool() != Some(true))
        .map(|(i, m)| (i, m["pixelSize"].as_f64().filter(|h| *h > 0.0).unwrap_or(DEFAULT_ROW_H as f64) as f32))
        .collect();
    Filter { range, raw, hidden_rows }
}

/// Older files keep criteria in a map keyed by column; turn it into `filterSpecs`.
fn normalize(raw: &mut Value) {
    let Some(o) = raw.as_object_mut() else { return };
    let mut specs = o.get("filterSpecs").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    if let Some(map) = o.remove("criteria").and_then(|c| c.as_object().cloned()) {
        for (k, v) in map {
            if let Ok(col) = k.parse::<u64>()
                && !specs.iter().any(|s| s["columnIndex"].as_u64() == Some(col)) {
                    specs.push(json!({"columnIndex": col, "filterCriteria": v}));
                }
        }
    }
    o.insert("filterSpecs".into(), Value::Array(specs));
}

impl Filter {
    fn criteria(&self, col: usize) -> Option<&serde_json::Map<String, Value>> {
        self.raw["filterSpecs"]
            .as_array()?
            .iter()
            .find(|s| s["columnIndex"].as_u64() == Some(col as u64))?["filterCriteria"]
            .as_object()
    }

    pub fn hidden_values(&self, col: usize) -> Vec<String> {
        self.criteria(col)
            .and_then(|c| c.get("hiddenValues"))
            .and_then(|h| h.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default()
    }

    /// The column filters something out (shown with a filled button).
    pub fn active(&self, col: usize) -> bool {
        self.criteria(col).is_some_and(|c| c.iter().any(|(k, v)| !(k == "hiddenValues" && v.as_array().is_some_and(|a| a.is_empty()))))
    }

    /// The column has a condition / color filter (which this app keeps but can't edit).
    pub fn has_condition(&self, col: usize) -> bool {
        self.criteria(col).is_some_and(|c| c.keys().any(|k| k != "hiddenValues"))
    }

    /// `raw` with the column's hidden values replaced.
    pub fn with_hidden(&self, col: usize, hidden: Vec<String>) -> Value {
        let mut raw = self.raw.clone();
        let mut specs = raw["filterSpecs"].as_array().cloned().unwrap_or_default();
        let i = match specs.iter().position(|s| s["columnIndex"].as_u64() == Some(col as u64)) {
            Some(i) => i,
            None => {
                specs.push(json!({"columnIndex": col, "filterCriteria": {}}));
                specs.len() - 1
            }
        };
        let crit = &mut specs[i]["filterCriteria"];
        if !crit.is_object() {
            *crit = json!({});
        }
        let o = crit.as_object_mut().unwrap();
        if hidden.is_empty() {
            o.remove("hiddenValues");
        } else {
            o.insert("hiddenValues".into(), json!(hidden));
        }
        if o.is_empty() {
            specs.remove(i);
        }
        raw["filterSpecs"] = Value::Array(specs);
        raw
    }
}

/// Replaces the tab's filter on screen: shows the rows the old one hid, then hides the rows the
/// new one's value filters hide. (Google sends the exact result with the next reload.)
pub fn set_local(g: &mut Grid, new: Option<Filter>) {
    if let Some(old) = g.filter.take() {
        for (r, h) in old.hidden_rows {
            if let Some(x) = g.row_h.get_mut(r).filter(|x| **x == 0.0) {
                *x = h;
            }
        }
    }
    let Some(mut f) = new else { return };
    f.hidden_rows.clear();
    let cols: Vec<(usize, Vec<String>)> = (f.range.c0..f.range.c1).map(|c| (c, f.hidden_values(c))).filter(|(_, h)| !h.is_empty()).collect();
    if !cols.is_empty() {
        let end = f.range.r1.min(g.row_h.len());
        for r in f.range.r0 + 1..end {
            let hide = cols.iter().any(|(c, h)| {
                let v = g.get(r, *c).map(|x| x.shown.as_str()).unwrap_or("");
                h.iter().any(|x| x == v)
            });
            if hide && g.row_h[r] > 0.0 {
                f.hidden_rows.push((r, g.row_h[r]));
                g.row_h[r] = 0.0;
            }
        }
    }
    g.filter = Some(f);
}

/// The button in a filter header cell.
pub fn button_rect(cr: Rect, z: f32, rtl: bool) -> Rect {
    let s = (17.0 * z).min(cr.height() - 3.0).max(8.0);
    let x = if rtl { cr.left() + 3.0 + s / 2.0 } else { cr.right() - 3.0 - s / 2.0 };
    Rect::from_center_size(pos2(x, cr.center().y), vec2(s, s))
}

/// Draws the filter buttons in one pane of the grid.
pub fn draw_buttons(p: &Painter, geo: &G, g: &Grid, sx: bool, sy: bool, pal: &Pal) {
    let Some(f) = g.filter.as_ref() else { return };
    let r = f.range.r0;
    if !geo.vis_rows(sy).contains(&r) {
        return;
    }
    for c in geo.vis_cols(sx).filter(|c| (f.range.c0..f.range.c1).contains(c)) {
        let cr = geo.range_rect(&Range::cell(r, c), sx, sy);
        if cr.width() < 12.0 || cr.height() < 8.0 {
            continue;
        }
        let b = button_rect(cr, geo.z, geo.rtl);
        let bg = g.get(r, c).and_then(|x| x.fmt.as_ref()).and_then(|f| f.bg).or_else(|| g.band_color(r, c));
        let ink = bg.map(on_color).unwrap_or(pal.dim);
        let size = 11.0 * geo.z;
        if f.active(c) {
            // filled: this column hides something
            let fill = bg.map(on_color).unwrap_or(Color32::from_rgb(0x18, 0x80, 0x38));
            p.rect_filled(b, 3.0, fill);
            p.text(b.center(), Align2::CENTER_CENTER, FILTER, font(size), bg.unwrap_or(Color32::WHITE));
        } else {
            p.rect_filled(b, 3.0, bg.unwrap_or(pal.cell_bg));
            p.text(b.center(), Align2::CENTER_CENTER, FILTER, font(size), ink);
        }
    }
}

/// Orders values like a person would: numbers by size, then text A→Z, blanks last.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let num = |s: &str| s.trim().trim_start_matches(['$', '€', '£', '₪']).replace([',', '%'], "").parse::<f64>().ok();
    match (a.is_empty(), b.is_empty()) {
        (true, false) => return std::cmp::Ordering::Greater,
        (false, true) => return std::cmp::Ordering::Less,
        _ => {}
    }
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

/// The contiguous block of filled cells around (r, c), like Google picks for a new filter.
fn region(g: &Grid, r: usize, c: usize) -> Range {
    let filled = |r: usize, c: usize| g.get(r, c).is_some_and(|x| !x.is_empty());
    let (rows, cols) = g.used();
    let mut x = Range::cell(r, c);
    loop {
        let mut grew = false;
        let (c_lo, c_hi) = (x.c0.saturating_sub(1), (x.c1 + 1).min(cols.max(x.c1)));
        let (r_lo, r_hi) = (x.r0.saturating_sub(1), (x.r1 + 1).min(rows.max(x.r1)));
        if x.r0 > 0 && (c_lo..c_hi).any(|c| filled(x.r0 - 1, c)) {
            x.r0 -= 1;
            grew = true;
        }
        if x.r1 < rows && (c_lo..c_hi).any(|c| filled(x.r1, c)) {
            x.r1 += 1;
            grew = true;
        }
        if x.c0 > 0 && (r_lo..r_hi).any(|r| filled(r, x.c0 - 1)) {
            x.c0 -= 1;
            grew = true;
        }
        if x.c1 < cols && (r_lo..r_hi).any(|r| filled(r, x.c1)) {
            x.c1 += 1;
            grew = true;
        }
        if !grew {
            return x;
        }
    }
}

impl App {
    pub fn has_filter(&self) -> bool {
        self.doc.as_ref().and_then(|d| d.grid()).is_some_and(|g| g.filter.is_some())
    }

    /// Adds a filter to the selection (or the block of data around the selected cell).
    pub fn create_filter(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(g) = d.grid() else { return };
        if g.filter.is_some() {
            return;
        }
        let sheet = d.sheet;
        let sel = d.sel();
        let range = if sel.is_cell() { region(g, sel.r0, sel.c0) } else { d.sel_used() };
        let raw = json!({"range": range.grid(sheet), "filterSpecs": []});
        let f = Filter { range, raw: raw.clone(), hidden_rows: vec![] };
        let redo = Op::Batch { requests: vec![json!({"setBasicFilter": {"filter": raw}})], local: Local::Filter(sheet, Some(Box::new(f))) };
        let undo = Op::Batch { requests: vec![json!({"clearBasicFilter": {"sheetId": sheet}})], local: Local::Filter(sheet, None) };
        self.perform(vec![redo], vec![undo], false);
    }

    pub fn remove_filter(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let Some(f) = d.grid().and_then(|g| g.filter.clone()) else { return };
        let redo = Op::Batch { requests: vec![json!({"clearBasicFilter": {"sheetId": sheet}})], local: Local::Filter(sheet, None) };
        let undo = Op::Batch { requests: vec![json!({"setBasicFilter": {"filter": f.raw.clone()}})], local: Local::Filter(sheet, Some(Box::new(f))) };
        self.perform(vec![redo], vec![undo], false);
    }

    /// Shows only the rows whose value in `col` isn't in `hidden`.
    fn set_filter_values(&mut self, col: usize, hidden: Vec<String>) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let Some(f) = d.grid().and_then(|g| g.filter.clone()) else { return };
        if f.hidden_values(col) == hidden {
            return;
        }
        let raw = f.with_hidden(col, hidden);
        let new = Filter { range: f.range, raw: raw.clone(), hidden_rows: vec![] };
        let redo = Op::Batch { requests: vec![json!({"setBasicFilter": {"filter": raw}})], local: Local::Filter(sheet, Some(Box::new(new))) };
        let undo = Op::Batch { requests: vec![json!({"setBasicFilter": {"filter": f.raw.clone()}})], local: Local::Filter(sheet, Some(Box::new(f))) };
        self.perform(vec![redo], vec![undo], false);
    }

    /// Sorts the filter's rows (not its header) by `col`.
    fn sort_filter(&mut self, col: usize, asc: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(g) = d.grid() else { return };
        let Some(f) = g.filter.as_ref() else { return };
        let end = f.range.r1.min(g.used().0);
        let range = Range { r0: f.range.r0 + 1, r1: end.max(f.range.r0 + 1), c0: f.range.c0, c1: f.range.c1 };
        self.sort_range(range, col, asc);
    }

    pub fn open_filter_menu(&mut self, col: usize) {
        let Some(d) = self.doc.as_mut() else { return };
        let Some(g) = d.grid() else { return };
        let Some(f) = g.filter.as_ref() else { return };
        let hidden = f.hidden_values(col);
        let end = f.range.r1.min(g.used().0.max(f.range.r0 + 1));
        let mut vals: Vec<String> = (f.range.r0 + 1..end).map(|r| g.get(r, col).map(|c| c.shown.clone()).unwrap_or_default()).collect();
        vals.extend(hidden.iter().cloned());
        vals.sort_by(|a, b| natural(a, b));
        vals.dedup();
        let values = vals.into_iter().map(|v| {
            let on = !hidden.contains(&v);
            (v, on)
        });
        let menu = FilterMenu { sheet: d.sheet, col, values: values.collect(), search: String::new() };
        d.filter_menu = Some(menu);
        d.list_open = None;
    }

    /// The open column menu.
    pub fn filter_popup(&mut self, ui: &mut egui::Ui, geo: &G) {
        let pal = self.pal;
        let Some(d) = self.doc.as_mut() else { return };
        let Some(mut m) = d.filter_menu.take().filter(|m| m.sheet == d.sheet) else { return };
        let Some(f) = d.grid().and_then(|g| g.filter.clone()) else { return };
        let col = m.col;
        let b = button_rect(geo.cell_rect(f.range.r0, col), geo.z, geo.rtl);
        let (at, pivot) = if geo.rtl { (b.left_bottom(), Align2::LEFT_TOP) } else { (b.right_bottom(), Align2::RIGHT_TOP) };
        let mut keep = true;
        let mut act: crate::app::Action = None;
        let area = egui::Area::new(Id::unique("filter_menu"))
            .fixed_pos(at + vec2(0.0, 4.0))
            .pivot(pivot)
            .order(egui::Order::Foreground)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.set_width(250.0);
                    let item = |ui: &mut egui::Ui, text: &str| ui.add(Button::new(format!("{}   {text}", icon::SORT)).frame(false).min_size(vec2(230.0, 26.0))).clicked();
                    if item(ui, "Sort A → Z") {
                        act = Some(Box::new(move |a| a.sort_filter(col, true)));
                        keep = false;
                    }
                    if item(ui, "Sort Z → A") {
                        act = Some(Box::new(move |a| a.sort_filter(col, false)));
                        keep = false;
                    }
                    ui.separator();
                    ui.label(RichText::new("Filter by values").strong());
                    if f.has_condition(col) {
                        ui.label(RichText::new("This column also has a condition filter. It stays as it is (change it in the browser).").size(12.0).color(pal.dim));
                    }
                    ui.add_space(2.0);
                    let r = crate::bidi::text_edit(ui, &mut m.search, font(14.0), false, "filter_search", |t| t.hint_text("Search").desired_width(f32::INFINITY));
                    if ui.memory(|mem| mem.focused().is_none()) {
                        r.request_focus();
                    }
                    let q = m.search.to_lowercase();
                    let matches = |v: &str| q.is_empty() || v.to_lowercase().contains(&q);
                    ui.horizontal(|ui| {
                        if ui.link("Select all").clicked() {
                            m.values.iter_mut().filter(|(v, _)| matches(v)).for_each(|x| x.1 = true);
                        }
                        ui.label(RichText::new("·").color(pal.dim));
                        if ui.link("Clear").clicked() {
                            m.values.iter_mut().filter(|(v, _)| matches(v)).for_each(|x| x.1 = false);
                        }
                        let shown = m.values.iter().filter(|x| x.1).count();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{shown} of {}", m.values.len())).size(12.0).color(pal.dim));
                        });
                    });
                    egui::ScrollArea::vertical().max_height(230.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (v, on) in m.values.iter_mut().filter(|(v, _)| matches(v)) {
                            let label = if v.is_empty() { "(Blanks)".to_string() } else { v.clone() };
                            ui.checkbox(on, crate::bidi::wt(ui, label));
                        }
                    });
                    ui.add_space(6.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new(RichText::new("OK").color(pal.on_accent)).fill(pal.accent)).clicked() {
                            let hidden: Vec<String> = m.values.iter().filter(|x| !x.1).map(|x| x.0.clone()).collect();
                            act = Some(Box::new(move |a| a.set_filter_values(col, hidden)));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            });
        // a press outside the menu (but not on its own button) closes it
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !b.contains(p)));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || (outside && !area.response.contains_pointer()) {
            keep = false;
        }
        if keep
            && let Some(d) = self.doc.as_mut() {
                d.filter_menu = Some(m);
            }
        if let Some(a) = act {
            a(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criteria_and_hidden_values() {
        let raw = json!({"range": {"sheetId": 0}, "criteria": {"2": {"hiddenValues": ["a", "b"]}, "3": {"condition": {"type": "NUMBER_GREATER"}}}});
        let f = parse(&raw, Range { r0: 0, c0: 0, r1: 10, c1: 5 }, &json!([{"pixelSize": 21}, {"pixelSize": 30, "hiddenByFilter": true}]));
        assert!(f.raw.get("criteria").is_none());
        assert_eq!(f.hidden_values(2), ["a", "b"]);
        assert!(f.active(2) && f.active(3) && !f.active(1));
        assert!(f.has_condition(3) && !f.has_condition(2));
        assert_eq!(f.hidden_rows, [(1, 30.0)]);
        // clearing column 2 drops its spec; column 3 keeps its condition
        let raw = f.with_hidden(2, vec![]);
        let f2 = Filter { raw, ..f.clone() };
        assert!(!f2.active(2) && f2.active(3));
        let f3 = Filter { raw: f2.with_hidden(3, vec!["x".into()]), ..f2 };
        assert_eq!(f3.hidden_values(3), ["x"]);
        assert!(f3.has_condition(3));
    }

    #[test]
    fn local_hiding() {
        let mut g = Grid { row_h: vec![21.0; 5], ..Default::default() };
        for (r, v) in ["Head", "a", "b", "a", ""].iter().enumerate() {
            g.cells.push(vec![Cell { shown: v.to_string(), input: v.to_string(), ..Default::default() }]);
            let _ = r;
        }
        let f = Filter { range: Range { r0: 0, c0: 0, r1: 5, c1: 1 }, raw: json!({"filterSpecs": [{"columnIndex": 0, "filterCriteria": {"hiddenValues": ["a", ""]}}]}), hidden_rows: vec![] };
        set_local(&mut g, Some(f));
        assert_eq!(g.row_h, [21.0, 0.0, 21.0, 0.0, 0.0]);
        set_local(&mut g, None);
        assert_eq!(g.row_h, [21.0; 5]);
    }

    #[test]
    fn value_order() {
        let mut v = vec!["b", "", "10", "A", "9"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["9", "10", "A", "b", ""]);
    }
}

