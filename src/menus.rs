//! The menu bar under the title, laid out like Google Sheets: File, Edit, View, Insert, Format,
//! Data, Extensions, Help, then the spreadsheet's own Apps Script menus.
//! Only commands this app can actually do are listed.

use crate::app::{App, Modal};
use crate::model::*;
use crate::ops::FmtChange;
use crate::theme::Pal;
use egui::{self, Button, RichText};

type Act = Option<Box<dyn FnOnce(&mut App)>>;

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
    has_clip: bool,
    sel: Range,
    frozen: (usize, usize),
    has_filter: bool,
    has_validation: bool,
    merged: bool,
    show_formulas: bool,
    auto_fit: bool,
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
            has_clip: d.clip.is_some(),
            sel,
            frozen: d.cur().map(|s| (s.frozen_rows, s.frozen_cols)).unwrap_or((0, 0)),
            has_filter: g.is_some_and(|g| g.filter.is_some()),
            has_validation: g.is_some_and(|g| {
                (sel.r0..sel.r1.min(sel.r0 + 2000)).any(|r| (sel.c0..sel.c1.min(sel.c0 + 50)).any(|c| g.get(r, c).is_some_and(|x| x.validation.is_some())))
            }),
            merged: g.is_some_and(|g| g.merges.iter().any(|m| m.intersects(&sel))),
            show_formulas: self.settings.show_formulas,
            auto_fit: self.settings.auto_fit,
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

fn paste_clip(a: &mut App, values_only: bool) {
    if let Some(t) = a.doc.as_ref().and_then(|d| d.clip.as_ref()).map(|c| c.text.clone()) {
        a.paste(&t, values_only);
    }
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
        if item_if(ui, pal, s.has_clip, "Paste", "Ctrl+V") {
            *act = Some(Box::new(|a| paste_clip(a, false)));
        }
        if item_if(ui, pal, s.has_clip, "Paste values only", "Ctrl+Shift+V") {
            *act = Some(Box::new(|a| paste_clip(a, true)));
        }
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
        let rows = if sel.rows() > 1 { format!("Delete rows {} – {}", sel.r0 + 1, sel.r1) } else { format!("Delete row {}", sel.r0 + 1) };
        if item(ui, pal, &rows, "") {
            *act = Some(Box::new(move |a| a.delete_dim(true, sel.r0, sel.rows())));
        }
        let cols = if sel.cols() > 1 { format!("Delete columns {} – {}", col_name(sel.c0), col_name(sel.c1 - 1)) } else { format!("Delete column {}", col_name(sel.c0)) };
        if item(ui, pal, &cols, "") {
            *act = Some(Box::new(move |a| a.delete_dim(false, sel.c0, sel.cols())));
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
            if item(ui, pal, &format!("Insert {} above", plural(rn, "row")), "") {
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
        ui.separator();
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
        if item(ui, pal, "Data validation: dropdown…", "") {
            *act = Some(Box::new(|a| a.open_dropdown_dialog()));
        }
        if item_if(ui, pal, s.has_validation, "Remove checkboxes / dropdowns", "") {
            *act = Some(Box::new(|a| a.set_validation(crate::tools::Rule::None)));
        }
    });
}
