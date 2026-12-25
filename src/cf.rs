//! Format → Conditional formatting: the tab's rules (listed, deleted) and a dialog to add one.
//! A new rule shows at once on cells it can be checked on here; Google's colors replace these
//! when the sheet next loads (custom formulas are only worked out by Google).

use crate::api;
use crate::app::{App, Modal};
use crate::model::*;
use crate::ops::{Local, Op};
use crate::theme::{Pal, bold, font};
use egui::{self, Button, Color32, RichText, vec2};
use serde_json::{Value, json};

/// (Google's condition type, label, how many values it takes)
pub const CONDITIONS: [(&str, &str, u8); 16] = [
    ("NOT_BLANK", "Is not empty", 0),
    ("BLANK", "Is empty", 0),
    ("TEXT_CONTAINS", "Text contains", 1),
    ("TEXT_NOT_CONTAINS", "Text does not contain", 1),
    ("TEXT_STARTS_WITH", "Text starts with", 1),
    ("TEXT_ENDS_WITH", "Text ends with", 1),
    ("TEXT_EQ", "Text is exactly", 1),
    ("NUMBER_GREATER", "Greater than", 1),
    ("NUMBER_GREATER_THAN_EQ", "Greater than or equal to", 1),
    ("NUMBER_LESS", "Less than", 1),
    ("NUMBER_LESS_THAN_EQ", "Less than or equal to", 1),
    ("NUMBER_EQ", "Is equal to", 1),
    ("NUMBER_NOT_EQ", "Is not equal to", 1),
    ("NUMBER_BETWEEN", "Is between", 2),
    ("NUMBER_NOT_BETWEEN", "Is not between", 2),
    ("CUSTOM_FORMULA", "Custom formula is", 1),
];

#[derive(Clone)]
pub struct CfEdit {
    pub range: String,
    pub cond: usize,
    pub v1: String,
    pub v2: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
}

/// Does the cell meet the condition? None = can't tell here (custom formulas).
pub fn matches(cell: Option<&Cell>, kind: &str, v1: &str, v2: &str) -> Option<bool> {
    let text = cell.map(|c| c.shown.as_str()).unwrap_or("");
    let lt = text.to_lowercase();
    let n = cell.and_then(crate::visuals::cell_number);
    let num = |s: &str| s.trim().replace(',', "").parse::<f64>().ok();
    let cmp = |f: fn(f64, f64) -> bool| Some(matches!((n, num(v1)), (Some(a), Some(b)) if f(a, b)));
    let between = || match (n, num(v1), num(v2)) {
        (Some(a), Some(x), Some(y)) => a >= x.min(y) && a <= x.max(y),
        _ => false,
    };
    let v = v1.to_lowercase();
    match kind {
        "BLANK" => Some(text.is_empty()),
        "NOT_BLANK" => Some(!text.is_empty()),
        "TEXT_CONTAINS" => Some(lt.contains(&v)),
        "TEXT_NOT_CONTAINS" => Some(!lt.contains(&v)),
        "TEXT_STARTS_WITH" => Some(lt.starts_with(&v)),
        "TEXT_ENDS_WITH" => Some(lt.ends_with(&v)),
        "TEXT_EQ" => Some(lt == v),
        "NUMBER_GREATER" => cmp(|a, b| a > b),
        "NUMBER_GREATER_THAN_EQ" => cmp(|a, b| a >= b),
        "NUMBER_LESS" => cmp(|a, b| a < b),
        "NUMBER_LESS_THAN_EQ" => cmp(|a, b| a <= b),
        "NUMBER_EQ" => match (n, num(v1)) {
            (Some(a), Some(b)) => Some(a == b),
            _ => Some(lt == v && !text.is_empty()),
        },
        "NUMBER_NOT_EQ" => match (n, num(v1)) {
            (Some(a), Some(b)) => Some(a != b),
            _ => Some(lt != v),
        },
        "NUMBER_BETWEEN" => Some(between()),
        "NUMBER_NOT_BETWEEN" => Some(n.is_some() && !between()),
        _ => None,
    }
}

/// One line describing a rule, for the list: (range, what it checks, fill, text color).
pub fn describe(rule: &Value, rows: usize, cols: usize) -> (String, String, Option<Color32>, Option<Color32>) {
    let ranges: Vec<String> = rule["ranges"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let rg = Range {
                r0: r["startRowIndex"].as_u64().unwrap_or(0) as usize,
                c0: r["startColumnIndex"].as_u64().unwrap_or(0) as usize,
                r1: r["endRowIndex"].as_u64().map(|x| x as usize).unwrap_or(rows),
                c1: r["endColumnIndex"].as_u64().map(|x| x as usize).unwrap_or(cols),
            };
            rg.a1()
        })
        .collect();
    let b = &rule["booleanRule"];
    if b.is_object() {
        let kind = b["condition"]["type"].as_str().unwrap_or("");
        let label = CONDITIONS.iter().find(|c| c.0 == kind).map(|c| c.1.to_string()).unwrap_or_else(|| kind.to_lowercase().replace('_', " "));
        let vals: Vec<&str> = b["condition"]["values"].as_array().into_iter().flatten().filter_map(|v| v["userEnteredValue"].as_str()).collect();
        let what = if vals.is_empty() { label } else { format!("{label} {}", vals.join(" and ")) };
        let f = &b["format"];
        let col = |a: &Value| a["rgbColor"].as_object().map(|_| api::parse_rgb(&a["rgbColor"]));
        (ranges.join(", "), what, col(&f["backgroundColorStyle"]).or_else(|| f["backgroundColor"].as_object().map(|_| api::parse_rgb(&f["backgroundColor"]))), col(&f["textFormat"]["foregroundColorStyle"]))
    } else {
        (ranges.join(", "), "Color scale".into(), None, None)
    }
}

impl App {
    pub fn open_cf_dialog(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let range = d.sel_used();
        self.modal = Some(Modal::Cf(CfEdit {
            range: range.a1(),
            cond: 0,
            v1: String::new(),
            v2: String::new(),
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            fg: None,
            bg: Some(Color32::from_rgb(0xb7, 0xe1, 0xcd)),
        }, None));
    }

    /// Adds the rule at the top of the tab's list (Google checks rules in order).
    pub fn add_cf_rule(&mut self, e: &CfEdit) -> Result<(), String> {
        let d = self.doc.as_ref().ok_or("")?;
        let sheet = d.sheet;
        let range = parse_range(e.range.trim().trim_start_matches('=')).ok_or("Enter a range like A1:B10.")?;
        let (kind, _, nvals) = CONDITIONS[e.cond];
        if nvals >= 1 && e.v1.trim().is_empty() {
            return Err("Enter a value.".into());
        }
        if nvals == 2 && e.v2.trim().is_empty() {
            return Err("Enter both values.".into());
        }
        let mut values = vec![];
        if nvals >= 1 {
            values.push(json!({"userEnteredValue": e.v1.trim()}));
        }
        if nvals == 2 {
            values.push(json!({"userEnteredValue": e.v2.trim()}));
        }
        let mut tf = json!({});
        for (on, k) in [(e.bold, "bold"), (e.italic, "italic"), (e.strike, "strikethrough"), (e.underline, "underline")] {
            if on {
                tf[k] = json!(true);
            }
        }
        if let Some(c) = e.fg {
            tf["foregroundColorStyle"] = json!({"rgbColor": api::color_json(c)});
        }
        let mut format = json!({"textFormat": tf});
        if let Some(c) = e.bg {
            format["backgroundColorStyle"] = json!({"rgbColor": api::color_json(c)});
        }
        let mut cond = json!({"type": kind});
        if !values.is_empty() {
            cond["values"] = json!(values);
        }
        let rule = json!({"ranges": [range.grid(sheet)], "booleanRule": {"condition": cond, "format": format}});
        // the look it gives, on the cells it can be checked on here
        let g = d.grid().ok_or("")?;
        let part = d.used_part(range);
        let before = crate::ops::snapshot(g, part);
        let mut after = before.clone();
        for (i, row) in after.iter_mut().enumerate() {
            for (j, c) in row.iter_mut().enumerate() {
                if matches(g.get(part.r0 + i, part.c0 + j), kind, &e.v1, &e.v2) == Some(true) {
                    let mut f = c.fmt.take().map(|b| *b).unwrap_or_default();
                    if let Some(bg) = e.bg {
                        f.bg = Some(bg);
                    }
                    if let Some(fg) = e.fg {
                        f.fg = Some(fg);
                    }
                    f.bold |= e.bold;
                    f.italic |= e.italic;
                    f.strike |= e.strike;
                    f.underline |= e.underline;
                    c.fmt = Some(Box::new(f));
                }
            }
        }
        let mut rules = g.cf_rules.clone();
        let old = rules.clone();
        rules.insert(0, rule.clone());
        let add = Op::Batch {
            requests: vec![json!({"addConditionalFormatRule": {"rule": rule, "index": 0}})],
            local: Local::Many(vec![Local::Cf(sheet, rules), Local::Looks(sheet, part, after)]),
        };
        let undo = Op::Batch {
            requests: vec![json!({"deleteConditionalFormatRule": {"sheetId": sheet, "index": 0}})],
            local: Local::Many(vec![Local::Cf(sheet, old), Local::Looks(sheet, part, before)]),
        };
        self.perform(vec![add], vec![undo], false);
        Ok(())
    }

    pub fn delete_cf_rule(&mut self, index: usize) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let Some(rules) = d.grid().map(|g| g.cf_rules.clone()) else { return };
        let Some(rule) = rules.get(index).cloned() else { return };
        let mut after = rules.clone();
        after.remove(index);
        let del = Op::Batch { requests: vec![json!({"deleteConditionalFormatRule": {"sheetId": sheet, "index": index}})], local: Local::Cf(sheet, after) };
        let undo = Op::Batch { requests: vec![json!({"addConditionalFormatRule": {"rule": rule, "index": index}})], local: Local::Cf(sheet, rules) };
        self.perform(vec![del], vec![undo], false);
        // the colors it gave come back right from Google
        if !self.demo {
            self.reload();
        }
    }
}

/// The dialog's body. Returns an action for the app when a button was pressed.
pub fn cf_ui(ui: &mut egui::Ui, pal: Pal, e: &mut CfEdit, rules: &[Value], dims: (usize, usize), custom: &mut Vec<u32>, err: &mut Option<String>) -> Option<CfAction> {
    let mut out = None;
    ui.set_width(420.0);
    ui.label(RichText::new("Conditional format rules").font(bold(18.0)));
    ui.add_space(6.0);
    if !rules.is_empty() {
        egui::ScrollArea::vertical().max_height(150.0).id_salt("cf_rules").show(ui, |ui| {
            for (i, r) in rules.iter().enumerate() {
                let (range, what, bg, fg) = describe(r, dims.0, dims.1);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(26.0, 20.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 3.0, bg.unwrap_or(pal.bg));
                    ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "123", font(10.0), fg.unwrap_or(pal.text));
                    ui.vertical(|ui| {
                        crate::bidi::label(ui, RichText::new(what).size(13.0));
                        crate::bidi::label(ui, RichText::new(range).size(12.0).color(pal.dim));
                    });
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new(RichText::new(crate::theme::icon::DELETE).size(13.0)).frame(false)).on_hover_text("Remove rule").clicked() {
                            out = Some(CfAction::Delete(i));
                        }
                    });
                });
                ui.separator();
            }
        });
        ui.add_space(4.0);
    }
    ui.label(RichText::new("Add a rule").font(bold(14.0)));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Apply to range");
        ui.add(egui::TextEdit::singleline(&mut e.range).desired_width(160.0));
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Format cells if…");
        egui::ComboBox::from_id_salt("cf_cond").width(220.0).selected_text(CONDITIONS[e.cond].1).show_ui(ui, |ui| {
            for (i, c) in CONDITIONS.iter().enumerate() {
                ui.selectable_value(&mut e.cond, i, c.1);
            }
        });
    });
    let n = CONDITIONS[e.cond].2;
    if n >= 1 {
        ui.horizontal(|ui| {
            let hint = if CONDITIONS[e.cond].0 == "CUSTOM_FORMULA" { "=B2>100" } else { "Value or formula" };
            crate::bidi::text_edit(ui, &mut e.v1, font(14.0), false, "cf_v1", |t| t.desired_width(if n == 2 { 150.0 } else { 320.0 }).hint_text(hint));
            if n == 2 {
                ui.label("and");
                crate::bidi::text_edit(ui, &mut e.v2, font(14.0), false, "cf_v2", |t| t.desired_width(150.0));
            }
        });
    }
    ui.add_space(6.0);
    ui.label(RichText::new("Formatting style").color(pal.dim));
    ui.horizontal(|ui| {
        ui.toggle_value(&mut e.bold, RichText::new("B").font(bold(14.0)));
        ui.toggle_value(&mut e.italic, RichText::new("I").italics());
        ui.toggle_value(&mut e.underline, RichText::new("U").underline());
        ui.toggle_value(&mut e.strike, RichText::new("S").strikethrough());
        let r = ui.menu_button(RichText::new("A").font(bold(14.0)).color(e.fg.unwrap_or(pal.text)), |ui| {
            if let Some(c) = crate::chrome::palette(ui, "None", custom) {
                e.fg = c;
                ui.close();
            }
        });
        r.response.on_hover_text("Text color");
        let r = ui.menu_button(RichText::new(crate::theme::icon::FILL).color(e.bg.unwrap_or(pal.text)), |ui| {
            if let Some(c) = crate::chrome::palette(ui, "None", custom) {
                e.bg = c;
                ui.close();
            }
        });
        r.response.on_hover_text("Fill color");
        // preview
        let (rect, _) = ui.allocate_exact_size(vec2(90.0, 24.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 3.0, e.bg.unwrap_or(Color32::WHITE));
        ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
        let mut job = egui::text::LayoutJob::default();
        let mut tf = egui::TextFormat::simple(if e.bold { bold(13.0) } else { font(13.0) }, e.fg.unwrap_or(Color32::BLACK));
        tf.italics = e.italic;
        if e.underline {
            tf.underline = egui::Stroke::new(1.0, tf.color);
        }
        if e.strike {
            tf.strikethrough = egui::Stroke::new(1.0, tf.color);
        }
        job.append("Preview", 0.0, tf);
        let gal = ui.painter().layout_job(job);
        ui.painter().galley(rect.center() - gal.size() / 2.0, gal, Color32::BLACK);
    });
    if let Some(m) = err.as_ref() {
        ui.add_space(4.0);
        ui.label(RichText::new(m).color(pal.danger));
    }
    ui.add_space(12.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.add(Button::new(RichText::new("Add rule").color(pal.on_accent)).fill(pal.accent)).clicked() {
            out = Some(CfAction::Add);
        }
        if ui.button("Done").clicked() {
            out = Some(CfAction::Close);
        }
    });
    out
}

pub enum CfAction {
    Add,
    Delete(usize),
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions() {
        let num = Cell { shown: "250".into(), kind: Kind::Number, ..Default::default() };
        let txt = Cell { shown: "Food".into(), kind: Kind::Text, ..Default::default() };
        assert_eq!(matches(Some(&num), "NUMBER_GREATER", "200", ""), Some(true));
        assert_eq!(matches(Some(&num), "NUMBER_LESS", "200", ""), Some(false));
        assert_eq!(matches(Some(&num), "NUMBER_BETWEEN", "300", "100", ), Some(true));
        assert_eq!(matches(Some(&txt), "TEXT_CONTAINS", "oo", ""), Some(true));
        assert_eq!(matches(Some(&txt), "TEXT_EQ", "food", ""), Some(true));
        assert_eq!(matches(None, "BLANK", "", ""), Some(true));
        assert_eq!(matches(Some(&txt), "CUSTOM_FORMULA", "=A1", ""), None);
    }
}
