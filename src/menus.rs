//! The menu bar under the title, laid out like Google Sheets: File, Edit, View, Insert, Format,
//! Data, Extensions, Help, then the spreadsheet's own Apps Script menus.
//! Only commands this app can actually do are listed.

use crate::app::{App, Modal};
use crate::model::*;
use crate::ops::FmtChange;
use crate::theme::Pal;
use egui::{self, Button, RichText};

type Act = crate::app::Action;

/// A top-level menu title ("File", "Edit", …).
pub fn bar_menu(ui: &mut egui::Ui, pal: Pal, title: &str, content: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    // like Google: no box until hovered or open
    let b = Button::new(RichText::new(title).size(14.0).color(pal.text)).frame(true).frame_when_inactive(false).min_size(egui::vec2(0.0, 24.0));
    egui::containers::menu::MenuButton::from_button(b)
        .ui(ui, |ui| {
            ui.set_min_width(240.0);
            content(ui)
        })
        .0
}

/// A menu row with its keyboard shortcut on the right; true when clicked.
fn item(ui: &mut egui::Ui, pal: Pal, label: &str, key: &str) -> bool {
    item_if(ui, pal, true, label, key)
}

fn item_if(ui: &mut egui::Ui, pal: Pal, enabled: bool, label: &str, key: &str) -> bool {
    let r = ui.add_enabled(enabled, Button::new(label).shortcut_text(RichText::new(key).color(pal.dim)));
    if r.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// A row shown highlighted when `on` (the current choice).
fn check(ui: &mut egui::Ui, pal: Pal, on: bool, label: &str, key: &str) -> bool {
    let r = ui.add(Button::selectable(on, label).shortcut_text(RichText::new(key).color(pal.dim)));
    if r.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// The number formats of Format → Number and the toolbar's "123" menu.
pub fn number_formats(ui: &mut egui::Ui, pal: Pal) -> Option<FmtChange> {
    ui.set_min_width(240.0);
    let items: [(&str, &str, &str, &str, &str); 11] = [
        ("Automatic", "", "", "", ""),
        ("Plain text", "TEXT", "", "", ""),
        ("Number", "NUMBER", "#,##0.00", "1,000.12", "Ctrl+Shift+1"),
        ("Percent", "PERCENT", "0.00%", "10.12%", "Ctrl+Shift+5"),
        ("Scientific", "SCIENTIFIC", "0.00E+00", "1.01E+03", ""),
        ("Accounting", "NUMBER", "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)", "$ (1,000.12)", ""),
        ("Currency", "CURRENCY", "", "$1,000.12", "Ctrl+Shift+4"),
        ("Currency rounded", "CURRENCY", "\"$\"#,##0", "$1,000", ""),
        ("Date", "DATE", "", "9/26/2008", "Ctrl+Shift+3"),
        ("Time", "TIME", "", "3:59:00 PM", ""),
        ("Date time", "DATE_TIME", "", "9/26/2008 15:59:00", ""),
    ];
    let mut out = None;
    for (label, t, p, ex, _) in items {
        if ui.add(Button::new(label).shortcut_text(RichText::new(ex).color(pal.dim))).clicked() {
            out = Some(FmtChange::Number(t.into(), p.into()));
            ui.close();
        }
    }
    ui.separator();
    if ui.button("Duration").clicked() {
        out = Some(FmtChange::Number("TIME".into(), "[h]:mm:ss".into()));
        ui.close();
    }
    if ui.button("Custom number format").clicked() {
        out = Some(FmtChange::Number("CUSTOM".into(), String::new()));
        ui.close();
    }
    out
}

/// What the menus need to know, read before drawing so the menus don't borrow the app.
struct Snap {
    pal: Pal,
    demo: bool,
    id: String,
    title: String,
    url: String,
    can_undo: bool,
    can_redo: bool,
    sel: Range,
    multi: bool,
    frozen: (usize, usize),
    has_filter: bool,
    has_validation: bool,
    merged: bool,
    show_formulas: bool,
    auto_fit: bool,
    hide_grid: bool,
    hide_bar: bool,
    zoom: f32,
    fmt: Fmt,
    is_start: bool,
}

impl App {
    fn menu_snap(&self) -> Option<Snap> {
        let d = self.doc.as_ref()?;
        let sel = d.sel();
        let g = d.grid();
        Some(Snap {
            pal: self.pal,
            demo: self.demo,
            id: d.book.id.clone(),
            title: d.book.title.clone(),
            url: d.book.url.clone(),
            can_undo: !d.undo.is_empty(),
            can_redo: !d.redo.is_empty(),
            sel,
            multi: d.multi(),
            frozen: d.cur().map(|s| (s.frozen_rows, s.frozen_cols)).unwrap_or((0, 0)),
            has_filter: g.is_some_and(|g| g.filter.is_some()),
            has_validation: g.is_some_and(|g| {
                (sel.r0..sel.r1.min(sel.r0 + 2000)).any(|r| (sel.c0..sel.c1.min(sel.c0 + 50)).any(|c| g.get(r, c).is_some_and(|x| x.validation.is_some())))
            }),
            merged: g.is_some_and(|g| g.merges.iter().any(|m| m.intersects(&sel))),
            show_formulas: self.settings.show_formulas,
            auto_fit: self.settings.auto_fit,
            hide_grid: d.cur().is_some_and(|s| s.hide_grid),
            hide_bar: self.settings.hide_formula_bar,
            zoom: self.settings.zoom,
            fmt: self.active_fmt(),
            is_start: matches!(&self.settings.start, crate::config::StartWith::Book(x, _) if *x == d.book.id),
        })
    }

    /// File … Data; Extensions, Help and the script's menus are added by `script_menus`.
    pub fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.menu_snap() else { return };
        let mut act: Act = None;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().button_padding = egui::vec2(7.0, 2.0);
        file_menu(ui, &s, &mut act);
        edit_menu(ui, &s, &mut act);
        view_menu(ui, &s, &mut act);
        insert_menu(ui, &s, &mut act);
        format_menu(ui, &s, &mut act);
        data_menu(ui, &s, &mut act);
        if let Some(a) = act {
            a(self);
        }
        self.script_menus(ui);
    }

    pub fn help_menu(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut act: Act = None;
        bar_menu(ui, pal, "Help", |ui| {
            if item(ui, pal, "Search the menus", "Alt+/") {
                act = Some(Box::new(|a| a.modal = Some(Modal::Commands(String::new(), 0))));
            }
            if item(ui, pal, "Keyboard shortcuts", "Ctrl+/") {
                act = Some(Box::new(|a| a.modal = Some(Modal::Help)));
            }
            if item(ui, pal, "Google Sheets help (web)", "") {
                let _ = open::that_detached("https://support.google.com/docs/topic/9054603");
            }
        });
        if let Some(a) = act {
            a(self);
        }
    }
}

fn file_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    bar_menu(ui, pal, "File", |ui| {
        if item(ui, pal, "New spreadsheet", "") {
            *act = Some(Box::new(|a| a.create_book()));
        }
        if item(ui, pal, "Open (all spreadsheets)", "Ctrl+O") {
            *act = Some(Box::new(|a| a.close_book()));
        }
        ui.separator();
        if item(ui, pal, "Rename", "") {
            let t = s.title.clone();
            *act = Some(Box::new(move |a| a.modal = Some(Modal::RenameBook(t))));
        }
        ui.menu_button("Download", |ui| {
            for (label, fmt, ext, this_sheet) in crate::tools::FORMATS {
                if ui.button(label).clicked() {
                    *act = Some(Box::new(move |a| a.download(fmt, ext, this_sheet)));
                    ui.close();
                }
            }
        });
        ui.separator();
        if item_if(ui, pal, !s.url.is_empty(), "Share / open in browser", "") {
            let _ = open::that_detached(&s.url);
        }
        if item(ui, pal, "Copy link", "") {
            ui.ctx().copy_text(format!("https://docs.google.com/spreadsheets/d/{}/edit", s.id));
        }
        if item(ui, pal, "Create desktop shortcut", "") {
            let (id, title) = (s.id.clone(), s.title.clone());
            *act = Some(Box::new(move |a| match crate::extensions::create_shortcut(&id, &title) {
                Ok(m) | Err(m) => a.notify(m),
            }));
        }
        if check(ui, pal, s.is_start, "Open when the app starts", "") {
            let (on, id, title) = (!s.is_start, s.id.clone(), s.title.clone());
            *act = Some(Box::new(move |a| {
                a.settings.start = if on { crate::config::StartWith::Book(id, title) } else { crate::config::StartWith::Home };
                a.settings.save();
            }));
        }
        ui.separator();
        if item(ui, pal, "Settings", "") {
            *act = Some(Box::new(|a| a.modal = Some(Modal::Settings)));
        }
    });
}

fn edit_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    let sel = s.sel;
    bar_menu(ui, pal, "Edit", |ui| {
        if item_if(ui, pal, s.can_undo, "Undo", "Ctrl+Z") {
            *act = Some(Box::new(|a| a.undo(false)));
        }
        if item_if(ui, pal, s.can_redo, "Redo", "Ctrl+Y") {
            *act = Some(Box::new(|a| a.undo(true)));
        }
        ui.separator();
        if item(ui, pal, "Cut", "Ctrl+X") {
            *act = Some(Box::new(|a| a.copy(true)));
        }
        if item(ui, pal, "Copy", "Ctrl+C") {
            *act = Some(Box::new(|a| a.copy(false)));
        }
        if item(ui, pal, "Paste", "Ctrl+V") {
            *act = Some(Box::new(|a| a.menu_paste(false)));
        }
        ui.menu_button("Paste special", |ui| {
            ui.set_min_width(220.0);
            if item(ui, pal, "Values only", "Ctrl+Shift+V") {
                *act = Some(Box::new(|a| a.menu_paste(true)));
            }
            if item(ui, pal, "Format only", "Ctrl+Alt+V") {
                *act = Some(Box::new(|a| a.paste_format_only()));
            }
        });
        ui.separator();
        ui.menu_button("Move", |ui| {
            ui.set_min_width(200.0);
            let (r, c) = (if sel.rows() > 1 { "Rows" } else { "Row" }, if sel.cols() > 1 { "Columns" } else { "Column" });
            if item_if(ui, pal, sel.r0 > 0, &format!("{r} up"), "") {
                *act = Some(Box::new(|a| a.move_sel_dims(true, false)));
            }
            if item(ui, pal, &format!("{r} down"), "") {
                *act = Some(Box::new(|a| a.move_sel_dims(true, true)));
            }
            ui.separator();
            if item_if(ui, pal, sel.c0 > 0, &format!("{c} left"), "") {
                *act = Some(Box::new(|a| a.move_sel_dims(false, false)));
            }
            if item(ui, pal, &format!("{c} right"), "") {
                *act = Some(Box::new(|a| a.move_sel_dims(false, true)));
            }
        });
        ui.separator();
        if item(ui, pal, "Find", "Ctrl+F") {
            *act = Some(Box::new(|a| a.open_find()));
        }
        if item(ui, pal, "Find and replace", "Ctrl+H") {
            *act = Some(Box::new(|a| {
                a.modal = Some(Modal::Replace { find: String::new(), replace: String::new(), match_case: false, whole: false, formulas: false })
            }));
        }
        ui.separator();
        if item(ui, pal, "Delete values", "Delete") {
            *act = Some(Box::new(|a| a.clear_values()));
        }
        let rows = if s.multi { "Delete selected rows".into() } else if sel.rows() > 1 { format!("Delete rows {} – {}", sel.r0 + 1, sel.r1) } else { format!("Delete row {}", sel.r0 + 1) };
        if item(ui, pal, &rows, "Ctrl+Alt+−") {
            *act = Some(Box::new(|a| a.delete_dims(true)));
        }
        let cols = if s.multi { "Delete selected columns".into() } else if sel.cols() > 1 { format!("Delete columns {} – {}", col_name(sel.c0), col_name(sel.c1 - 1)) } else { format!("Delete column {}", col_name(sel.c0)) };
        if item(ui, pal, &cols, "") {
            *act = Some(Box::new(|a| a.delete_dims(false)));
        }
        if item(ui, pal, "Delete cells and shift up", "") {
            *act = Some(Box::new(|a| a.shift_cells(true, false)));
        }
        if item(ui, pal, "Delete cells and shift left", "") {
            *act = Some(Box::new(|a| a.shift_cells(false, false)));
        }
    });
}

fn view_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    let sel = s.sel;
    bar_menu(ui, pal, "View", |ui| {
        ui.menu_button("Show", |ui| {
            ui.set_min_width(200.0);
            if check(ui, pal, s.show_formulas, "Formulas", "Ctrl+`") {
                *act = Some(Box::new(|a| {
                    a.settings.show_formulas = !a.settings.show_formulas;
                    a.settings.save();
                }));
            }
            if check(ui, pal, !s.hide_grid, "Gridlines", "") {
                *act = Some(Box::new(|a| a.toggle_gridlines()));
            }
            if check(ui, pal, !s.hide_bar, "Formula bar", "") {
                *act = Some(Box::new(|a| {
                    a.settings.hide_formula_bar = !a.settings.hide_formula_bar;
                    a.settings.save();
                }));
            }
            if check(ui, pal, s.auto_fit, "Fit cells to text", "") {
                *act = Some(Box::new(|a| {
                    a.settings.auto_fit = !a.settings.auto_fit;
                    a.settings.save();
                }));
            }
        });
        ui.menu_button("Freeze", |ui| {
            ui.set_min_width(200.0);
            let (fr, fc) = s.frozen;
            let last_row = sel.r1;
            for (n, label) in [(0, "No rows".to_string()), (1, "1 row".into()), (2, "2 rows".into()), (last_row, format!("Up to row {last_row}"))] {
                if (n != last_row || n > 2) && check(ui, pal, fr == n, &label, "") {
                    *act = Some(Box::new(move |a| a.freeze(Some(n), None)));
                }
            }
            ui.separator();
            let last_col = sel.c1;
            for (n, label) in [(0, "No columns".to_string()), (1, "1 column".into()), (2, "2 columns".into()), (last_col, format!("Up to column {}", col_name(last_col - 1)))] {
                if (n != last_col || n > 2) && check(ui, pal, fc == n, &label, "") {
                    *act = Some(Box::new(move |a| a.freeze(None, Some(n))));
                }
            }
        });
        ui.menu_button("Zoom", |ui| {
            ui.set_min_width(160.0);
            for v in [50, 75, 90, 100, 125, 150, 200] {
                if check(ui, pal, (s.zoom * 100.0).round() as i32 == v, &format!("{v}%"), "") {
                    *act = Some(Box::new(move |a| {
                        a.settings.zoom = v as f32 / 100.0;
                        a.settings.save();
                    }));
                }
            }
        });
        ui.separator();
        if item_if(ui, pal, !s.demo, "Reload from Google", "F5") {
            *act = Some(Box::new(|a| a.reload()));
        }
    });
}

fn insert_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    let sel = s.sel;
    let (rn, cn) = (sel.rows(), sel.cols());
    let plural = |n: usize, one: &str| if n > 1 { format!("{n} {one}s") } else { format!("1 {one}") };
    bar_menu(ui, pal, "Insert", |ui| {
        ui.menu_button("Rows", |ui| {
            ui.set_min_width(200.0);
            if item(ui, pal, &format!("Insert {} above", plural(rn, "row")), "Ctrl+Alt+=") {
                *act = Some(Box::new(move |a| a.insert_dim(true, sel.r0, rn)));
            }
            if item(ui, pal, &format!("Insert {} below", plural(rn, "row")), "") {
                *act = Some(Box::new(move |a| a.insert_dim(true, sel.r1, rn)));
            }
        });
        ui.menu_button("Columns", |ui| {
            ui.set_min_width(200.0);
            if item(ui, pal, &format!("Insert {} left", plural(cn, "column")), "") {
                *act = Some(Box::new(move |a| a.insert_dim(false, sel.c0, cn)));
            }
            if item(ui, pal, &format!("Insert {} right", plural(cn, "column")), "") {
                *act = Some(Box::new(move |a| a.insert_dim(false, sel.c1, cn)));
            }
        });
        ui.menu_button("Cells", |ui| {
            ui.set_min_width(220.0);
            if item(ui, pal, "Insert cells and shift right", "") {
                *act = Some(Box::new(|a| a.shift_cells(false, true)));
            }
            if item(ui, pal, "Insert cells and shift down", "") {
                *act = Some(Box::new(|a| a.shift_cells(true, true)));
            }
        });
        if item(ui, pal, "Sheet", "Shift+F11") {
            *act = Some(Box::new(|a| a.add_sheet()));
        }
        ui.separator();
        ui.menu_button("Function", |ui| {
            ui.set_min_width(160.0);
            for f in ["SUM", "AVERAGE", "COUNT", "MAX", "MIN"] {
                if item(ui, pal, f, "") {
                    *act = Some(Box::new(move |a| a.insert_function(f)));
                }
            }
        });
        ui.separator();
        if item(ui, pal, "Link", "Ctrl+K") {
            *act = Some(Box::new(|a| a.open_link_dialog()));
        }
        if item(ui, pal, "Checkbox", "") {
            *act = Some(Box::new(|a| a.set_validation(crate::tools::Rule::Checkbox)));
        }
        if item(ui, pal, "Dropdown", "") {
            *act = Some(Box::new(|a| a.open_dropdown_dialog()));
        }
        ui.separator();
        if item(ui, pal, "Note", "Shift+F2") {
            *act = Some(Box::new(|a| a.open_note_dialog()));
        }
        if item(ui, pal, "Date", "Ctrl+;") {
            *act = Some(Box::new(|a| a.insert_now(false)));
        }
        if item(ui, pal, "Time", "Ctrl+Shift+;") {
            *act = Some(Box::new(|a| a.insert_now(true)));
        }
    });
}

fn format_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    let f = &s.fmt;
    let mut change: Option<FmtChange> = None;
    bar_menu(ui, pal, "Format", |ui| {
        ui.menu_button("Number", |ui| {
            if let Some(c) = number_formats(ui, pal) {
                change = Some(c);
            }
        });
        ui.menu_button("Text", |ui| {
            ui.set_min_width(220.0);
            if check(ui, pal, f.bold, "Bold", "Ctrl+B") {
                change = Some(FmtChange::Bold(!f.bold));
            }
            if check(ui, pal, f.italic, "Italic", "Ctrl+I") {
                change = Some(FmtChange::Italic(!f.italic));
            }
            if check(ui, pal, f.underline, "Underline", "Ctrl+U") {
                change = Some(FmtChange::Underline(!f.underline));
            }
            if check(ui, pal, f.strike, "Strikethrough", "Alt+Shift+5") {
                change = Some(FmtChange::Strike(!f.strike));
            }
        });
        ui.menu_button("Alignment", |ui| {
            ui.set_min_width(220.0);
            for (a, l, k) in [(HAlign::Left, "Left", "Ctrl+Shift+L"), (HAlign::Center, "Center", "Ctrl+Shift+E"), (HAlign::Right, "Right", "Ctrl+Shift+R")] {
                if check(ui, pal, f.halign == Some(a), l, k) {
                    change = Some(FmtChange::HAlign(a));
                }
            }
            ui.separator();
            for (a, l) in [(VAlign::Top, "Top"), (VAlign::Middle, "Middle"), (VAlign::Bottom, "Bottom")] {
                if check(ui, pal, f.valign == a, l, "") {
                    change = Some(FmtChange::VAlign(a));
                }
            }
        });
        ui.menu_button("Wrapping", |ui| {
            ui.set_min_width(160.0);
            for (w, l) in [(Wrap::Overflow, "Overflow"), (Wrap::Wrap, "Wrap"), (Wrap::Clip, "Clip")] {
                if check(ui, pal, f.wrap == w, l, "") {
                    change = Some(FmtChange::Wrap(w));
                }
            }
        });
        ui.menu_button("Font size", |ui| {
            ui.set_min_width(120.0);
            for sz in [6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 18.0, 24.0, 36.0] {
                if check(ui, pal, f.size == sz, &format!("{sz}"), "") {
                    change = Some(FmtChange::Size(sz));
                }
            }
        });
        ui.menu_button("Merge cells", |ui| {
            ui.set_min_width(200.0);
            let multi = !s.sel.is_cell();
            for (k, l) in [("MERGE_ALL", "Merge all"), ("MERGE_ROWS", "Merge horizontally"), ("MERGE_COLUMNS", "Merge vertically")] {
                if item_if(ui, pal, multi, l, "") {
                    *act = Some(Box::new(move |a| a.merge(k)));
                }
            }
            if item_if(ui, pal, s.merged, "Unmerge", "") {
                *act = Some(Box::new(|a| a.unmerge()));
            }
        });
        if item(ui, pal, "Conditional formatting", "") {
            *act = Some(Box::new(|a| a.open_cf_dialog()));
        }
        ui.menu_button("Alternating colors", |ui| {
            ui.set_min_width(220.0);
            ui.label(RichText::new("Default styles").color(pal.dim));
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(220.0);
                for st in ALT_STYLES {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(40.0, 34.0), egui::Sense::click());
                    let hex = |v: u32| egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
                    let p = ui.painter();
                    let rr = rect.shrink(3.0);
                    let h = rr.height() / 4.0;
                    for (i, c) in [st.0, st.1, st.2, st.1].into_iter().enumerate() {
                        p.rect_filled(egui::Rect::from_min_size(egui::pos2(rr.left(), rr.top() + h * i as f32), egui::vec2(rr.width(), h)), 0.0, hex(c));
                    }
                    p.rect_stroke(rr, 2.0, egui::Stroke::new(if r.hovered() { 2.0 } else { 1.0 }, if r.hovered() { pal.accent } else { pal.line }), egui::StrokeKind::Outside);
                    if r.clicked() {
                        *act = Some(Box::new(move |a| a.alternate_colors(st)));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if item(ui, pal, "Remove alternating colors", "") {
                *act = Some(Box::new(|a| a.remove_alternating()));
            }
        });
        ui.separator();
        if item(ui, pal, "Paint format", "") {
            *act = Some(Box::new(|a| a.toggle_paint()));
        }
        if item(ui, pal, "Clear formatting", "Ctrl+\\") {
            change = Some(FmtChange::Clear);
        }
    });
    if let Some(c) = change {
        *act = Some(Box::new(move |a| a.format(c)));
    }
}

fn data_menu(ui: &mut egui::Ui, s: &Snap, act: &mut Act) {
    let pal = s.pal;
    let sel = s.sel;
    bar_menu(ui, pal, "Data", |ui| {
        let col = col_name(sel.c0);
        if item(ui, pal, &format!("Sort sheet by column {col} (A to Z)"), "") {
            *act = Some(Box::new(move |a| a.sort(sel.c0, true, true)));
        }
        if item(ui, pal, &format!("Sort sheet by column {col} (Z to A)"), "") {
            *act = Some(Box::new(move |a| a.sort(sel.c0, false, true)));
        }
        if !sel.is_cell() {
            ui.menu_button("Sort range", |ui| {
                ui.set_min_width(220.0);
                if item(ui, pal, &format!("By column {col} (A to Z)"), "") {
                    *act = Some(Box::new(move |a| a.sort(sel.c0, true, false)));
                }
                if item(ui, pal, &format!("By column {col} (Z to A)"), "") {
                    *act = Some(Box::new(move |a| a.sort(sel.c0, false, false)));
                }
            });
        }
        ui.separator();
        if s.has_filter {
            if item(ui, pal, "Remove filter", "") {
                *act = Some(Box::new(|a| a.remove_filter()));
            }
        } else if item(ui, pal, "Create a filter", "") {
            *act = Some(Box::new(|a| a.create_filter()));
        }
        ui.separator();
        if item(ui, pal, "Randomize range", "") {
            *act = Some(Box::new(|a| a.randomize_range()));
        }
        ui.menu_button("Data cleanup", |ui| {
            ui.set_min_width(200.0);
            if item(ui, pal, "Remove duplicates", "") {
                *act = Some(Box::new(|a| a.remove_duplicates()));
            }
            if item(ui, pal, "Trim whitespace", "") {
                *act = Some(Box::new(|a| a.trim_whitespace()));
            }
        });
        ui.menu_button("Split text to columns", |ui| {
            ui.set_min_width(200.0);
            for (l, sep) in [("Detect automatically", ""), ("Comma", ","), ("Semicolon", ";"), ("Period", "."), ("Space", " ")] {
                if item(ui, pal, l, "") {
                    *act = Some(Box::new(move |a| a.split_text(sep)));
                }
            }
        });
        ui.separator();
        if item(ui, pal, "Data validation: dropdown…", "") {
            *act = Some(Box::new(|a| a.open_dropdown_dialog()));
        }
        if item_if(ui, pal, s.has_validation, "Remove checkboxes / dropdowns", "") {
            *act = Some(Box::new(|a| a.set_validation(crate::tools::Rule::None)));
        }
    });
}

/// Google's default alternating color styles: (header, first, second).
pub const ALT_STYLES: [(u32, u32, u32); 6] = [
    (0xbdbdbd, 0xffffff, 0xf3f3f3),
    (0x5b95f9, 0xffffff, 0xe8f0fe),
    (0x57bb8a, 0xffffff, 0xe7f9ef),
    (0xf7cb4d, 0xffffff, 0xfef8e3),
    (0xf46524, 0xffffff, 0xffe6dd),
    (0x46bdc6, 0xffffff, 0xe4f7fb),
];

type Cmd = (&'static str, &'static str, fn(&mut App));

/// Everything "Search the menus" (Alt+/) can find: (name, shortcut, what it does).
pub fn commands() -> Vec<Cmd> {
    vec![
        ("Undo", "Ctrl+Z", |a| a.undo(false)),
        ("Redo", "Ctrl+Y", |a| a.undo(true)),
        ("Cut", "Ctrl+X", |a| a.copy(true)),
        ("Copy", "Ctrl+C", |a| a.copy(false)),
        ("Paste", "Ctrl+V", |a| a.menu_paste(false)),
        ("Paste values only", "Ctrl+Shift+V", |a| a.menu_paste(true)),
        ("Paste format only", "Ctrl+Alt+V", |a| a.paste_format_only()),
        ("Find", "Ctrl+F", |a| a.open_find()),
        ("Find and replace", "Ctrl+H", |a| a.modal = Some(Modal::Replace { find: String::new(), replace: String::new(), match_case: false, whole: false, formulas: false })),
        ("Move rows up", "", |a| a.move_sel_dims(true, false)),
        ("Move rows down", "", |a| a.move_sel_dims(true, true)),
        ("Move columns left", "", |a| a.move_sel_dims(false, false)),
        ("Move columns right", "", |a| a.move_sel_dims(false, true)),
        ("Delete values", "Delete", |a| a.clear_values()),
        ("Delete rows", "Ctrl+Alt+−", |a| a.delete_dims(true)),
        ("Delete columns", "", |a| a.delete_dims(false)),
        ("Delete cells and shift up", "", |a| a.shift_cells(true, false)),
        ("Delete cells and shift left", "", |a| a.shift_cells(false, false)),
        ("Insert row above", "Ctrl+Alt+=", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.insert_dim(true, s.r0, s.rows());
        }),
        ("Insert row below", "", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.insert_dim(true, s.r1, s.rows());
        }),
        ("Insert column left", "", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.insert_dim(false, s.c0, s.cols());
        }),
        ("Insert column right", "", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.insert_dim(false, s.c1, s.cols());
        }),
        ("Insert cells and shift right", "", |a| a.shift_cells(false, true)),
        ("Insert cells and shift down", "", |a| a.shift_cells(true, true)),
        ("Insert sheet", "Shift+F11", |a| a.add_sheet()),
        ("Insert link", "Ctrl+K", |a| a.open_link_dialog()),
        ("Insert note", "Shift+F2", |a| a.open_note_dialog()),
        ("Insert checkbox", "", |a| a.set_validation(crate::tools::Rule::Checkbox)),
        ("Insert dropdown", "", |a| a.open_dropdown_dialog()),
        ("Insert date", "Ctrl+;", |a| a.insert_now(false)),
        ("Insert time", "Ctrl+Shift+;", |a| a.insert_now(true)),
        ("Insert function SUM", "", |a| a.insert_function("SUM")),
        ("Insert function AVERAGE", "", |a| a.insert_function("AVERAGE")),
        ("Bold", "Ctrl+B", |a| {
            let b = a.active_fmt().bold;
            a.format(FmtChange::Bold(!b));
        }),
        ("Italic", "Ctrl+I", |a| {
            let b = a.active_fmt().italic;
            a.format(FmtChange::Italic(!b));
        }),
        ("Underline", "Ctrl+U", |a| {
            let b = a.active_fmt().underline;
            a.format(FmtChange::Underline(!b));
        }),
        ("Strikethrough", "Alt+Shift+5", |a| {
            let b = a.active_fmt().strike;
            a.format(FmtChange::Strike(!b));
        }),
        ("Align left", "Ctrl+Shift+L", |a| a.format(FmtChange::HAlign(HAlign::Left))),
        ("Align center", "Ctrl+Shift+E", |a| a.format(FmtChange::HAlign(HAlign::Center))),
        ("Align right", "Ctrl+Shift+R", |a| a.format(FmtChange::HAlign(HAlign::Right))),
        ("Align top", "", |a| a.format(FmtChange::VAlign(VAlign::Top))),
        ("Align middle", "", |a| a.format(FmtChange::VAlign(VAlign::Middle))),
        ("Align bottom", "", |a| a.format(FmtChange::VAlign(VAlign::Bottom))),
        ("Wrapping: wrap", "", |a| a.format(FmtChange::Wrap(Wrap::Wrap))),
        ("Wrapping: overflow", "", |a| a.format(FmtChange::Wrap(Wrap::Overflow))),
        ("Wrapping: clip", "", |a| a.format(FmtChange::Wrap(Wrap::Clip))),
        ("Conditional formatting", "", |a| a.open_cf_dialog()),
        ("Alternating colors", "", |a| a.alternate_colors(ALT_STYLES[0])),
        ("Remove alternating colors", "", |a| a.remove_alternating()),
        ("Merge all", "", |a| a.merge("MERGE_ALL")),
        ("Merge horizontally", "", |a| a.merge("MERGE_ROWS")),
        ("Merge vertically", "", |a| a.merge("MERGE_COLUMNS")),
        ("Unmerge", "", |a| a.unmerge()),
        ("Clear formatting", "Ctrl+\\", |a| a.format(FmtChange::Clear)),
        ("Paint format", "", |a| a.toggle_paint()),
        ("Number format: automatic", "", |a| a.format(FmtChange::Number(String::new(), String::new()))),
        ("Number format: plain text", "", |a| a.format(FmtChange::Number("TEXT".into(), String::new()))),
        ("Number format: number", "Ctrl+Shift+1", |a| a.format(FmtChange::Number("NUMBER".into(), "#,##0.00".into()))),
        ("Number format: percent", "Ctrl+Shift+5", |a| a.format(FmtChange::Number("PERCENT".into(), "0.00%".into()))),
        ("Number format: scientific", "Ctrl+Shift+6", |a| a.format(FmtChange::Number("SCIENTIFIC".into(), "0.00E+00".into()))),
        ("Number format: currency", "Ctrl+Shift+4", |a| a.format(FmtChange::Number("CURRENCY".into(), String::new()))),
        ("Number format: date", "Ctrl+Shift+3", |a| a.format(FmtChange::Number("DATE".into(), String::new()))),
        ("Number format: time", "Ctrl+Shift+2", |a| a.format(FmtChange::Number("TIME".into(), String::new()))),
        ("Custom number format", "", |a| a.format(FmtChange::Number("CUSTOM".into(), String::new()))),
        ("All borders", "", |a| a.borders("all")),
        ("Outer borders", "Ctrl+Shift+7", |a| a.borders("outer")),
        ("Clear borders", "Alt+Shift+6", |a| a.borders("none")),
        ("Sort sheet A to Z", "", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.sort(s.c0, true, true);
        }),
        ("Sort sheet Z to A", "", |a| {
            let s = a.doc.as_ref().map(|d| d.sel()).unwrap_or(Range::cell(0, 0));
            a.sort(s.c0, false, true);
        }),
        ("Create a filter", "", |a| a.create_filter()),
        ("Remove filter", "", |a| a.remove_filter()),
        ("Randomize range", "", |a| a.randomize_range()),
        ("Remove duplicates", "", |a| a.remove_duplicates()),
        ("Trim whitespace", "", |a| a.trim_whitespace()),
        ("Split text to columns", "", |a| a.split_text("")),
        ("Freeze 1 row", "", |a| a.freeze(Some(1), None)),
        ("Freeze no rows", "", |a| a.freeze(Some(0), None)),
        ("Freeze 1 column", "", |a| a.freeze(None, Some(1))),
        ("Freeze no columns", "", |a| a.freeze(None, Some(0))),
        ("Show formulas", "Ctrl+`", |a| {
            a.settings.show_formulas = !a.settings.show_formulas;
            a.settings.save();
        }),
        ("Show gridlines", "", |a| a.toggle_gridlines()),
        ("Show formula bar", "", |a| {
            a.settings.hide_formula_bar = !a.settings.hide_formula_bar;
            a.settings.save();
        }),
        ("Zoom in", "Ctrl++", |a| a.settings.zoom = (a.settings.zoom + 0.1).min(2.0)),
        ("Zoom out", "Ctrl+−", |a| a.settings.zoom = (a.settings.zoom - 0.1).max(0.5)),
        ("Zoom 100%", "Ctrl+0", |a| a.settings.zoom = 1.0),
        ("Hide rows", "", |a| a.hide(true)),
        ("Hide columns", "", |a| a.hide(false)),
        ("Unhide all rows", "", |a| a.unhide_all(true)),
        ("Unhide all columns", "", |a| a.unhide_all(false)),
        ("Resize rows", "", |a| a.modal = Some(Modal::Resize { rows: true, px: "21".into() })),
        ("Resize columns", "", |a| a.modal = Some(Modal::Resize { rows: false, px: "100".into() })),
        ("Fit rows to data", "", |a| a.fit_selected(true)),
        ("Fit columns to data", "", |a| a.fit_selected(false)),
        ("Rename spreadsheet", "", |a| {
            let t = a.doc.as_ref().map(|d| d.book.title.clone()).unwrap_or_default();
            a.modal = Some(Modal::RenameBook(t));
        }),
        ("Reload from Google", "F5", |a| a.reload()),
        ("Keyboard shortcuts", "Ctrl+/", |a| a.modal = Some(Modal::Help)),
        ("Settings", "", |a| a.modal = Some(Modal::Settings)),
        ("Open (all spreadsheets)", "Ctrl+O", |a| a.close_book()),
    ]
}

/// The commands matching a search, best first: names that start with it, then any word that
/// does, then anywhere.
pub fn search_commands(q: &str) -> Vec<Cmd> {
    let q = q.trim().to_lowercase();
    let mut all: Vec<(u8, Cmd)> = commands()
        .into_iter()
        .filter_map(|c| {
            let l = c.0.to_lowercase();
            if q.is_empty() {
                return Some((0, c));
            }
            let rank = if l.starts_with(&q) {
                0
            } else if l.split([' ', ':']).any(|w| w.starts_with(&q)) {
                1
            } else if q.split_whitespace().all(|w| l.contains(w)) {
                2
            } else {
                return None;
            };
            Some((rank, c))
        })
        .collect();
    all.sort_by_key(|(r, _)| *r);
    all.into_iter().map(|(_, c)| c).collect()
}
