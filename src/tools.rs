//! Smaller features: checkboxes and dropdowns (data validation), downloading the spreadsheet
//! as a file, and inserting today's date / the time.

use crate::app::{App, Modal, Msg};
use crate::model::*;
use crate::ops::{Local, Op};
use crate::theme::bold;
use egui::{self, RichText};
use serde_json::json;

pub enum Rule {
    Checkbox,
    List(Vec<String>),
    /// "=Sheet!A2:A20"
    Range(String),
    None,
}

/// Export formats: (label, Google's format name, file extension, current tab only).
pub const FORMATS: [(&str, &str, &str, bool); 5] = [
    ("Microsoft Excel (.xlsx)", "xlsx", "xlsx", false),
    ("PDF (.pdf)", "pdf", "pdf", false),
    ("OpenDocument (.ods)", "ods", "ods", false),
    ("Comma-separated values (.csv, this sheet)", "csv", "csv", true),
    ("Tab-separated values (.tsv, this sheet)", "tsv", "tsv", true),
];

impl App {
    /// Puts checkboxes / a dropdown on the selected cells, or removes them.
    pub fn set_validation(&mut self, rule: Rule) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        // whole columns: cover the sheet's rows, but keep undo snapshots reasonable
        let ranges: Vec<Range> = d.ranges().into_iter().map(|r| if r.area() > 20_000 { d.used_part(r) } else { r }).collect();
        let (validation, udv) = match &rule {
            Rule::Checkbox => (Some(Validation::Checkbox), Some(json!({"condition": {"type": "BOOLEAN"}}))),
            Rule::List(items) => (
                Some(Validation::List(items.clone())),
                Some(json!({
                    "condition": {"type": "ONE_OF_LIST", "values": items.iter().map(|v| json!({"userEnteredValue": v})).collect::<Vec<_>>()},
                    "showCustomUi": true,
                    "strict": false,
                })),
            ),
            Rule::Range(r) => (
                Some(Validation::Range(r.clone())),
                Some(json!({
                    "condition": {"type": "ONE_OF_RANGE", "values": [{"userEnteredValue": r}]},
                    "showCustomUi": true,
                    "strict": false,
                })),
            ),
            Rule::None => (None, None),
        };
        let Some(snaps) = ranges.iter().map(|r| self.restore_op(*r)).collect::<Option<Vec<_>>>() else { return };
        let requests = ranges
            .iter()
            .map(|r| {
                let mut req = json!({"setDataValidation": {"range": r.grid(sheet)}});
                if let Some(rule) = &udv {
                    req["setDataValidation"]["rule"] = rule.clone();
                }
                req
            })
            .collect();
        // show it right away
        let d = self.doc.as_mut().unwrap();
        if let Some(g) = d.book.sheet_mut(sheet).and_then(|s| s.grid.as_mut()) {
            for (r, c) in ranges.iter().flat_map(|x| (x.r0..x.r1).flat_map(move |r| (x.c0..x.c1).map(move |c| (r, c)))) {
                if validation.is_none() && g.get(r, c).is_none() {
                    continue;
                }
                let cell = g.get_mut(r, c);
                cell.validation = validation.clone();
                cell.udv = udv.clone();
            }
        }
        self.perform(vec![Op::Batch { requests, local: Local::None }], snaps, false);
    }

    /// Downloads the spreadsheet (or this tab) to the Downloads folder.
    pub fn download(&mut self, format: &'static str, ext: &'static str, this_sheet: bool) {
        if self.demo {
            self.notify("Downloading needs a Google account (you're in demo mode).".into());
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let (id, sheet) = (d.book.id.clone(), d.sheet);
        let name = if this_sheet {
            format!("{} - {}", d.book.title, d.cur().map(|s| s.title.as_str()).unwrap_or(""))
        } else {
            d.book.title.clone()
        };
        self.notify(format!("Downloading \"{name}.{ext}\"…"));
        self.spawn(move |api| {
            let gid = if this_sheet { format!("&gid={sheet}") } else { String::new() };
            let r = api.export(&id, format, &gid).and_then(|bytes| {
                let path = unique_path(&downloads_dir(), &name, ext);
                std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save the file: {e}"))?;
                Ok(format!("Saved to {}", path.display()))
            });
            Msg::Notice(r)
        });
    }

    /// Ctrl+; and Ctrl+Shift+; : today's date / the current time in the selected cell.
    pub fn insert_now(&mut self, time: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let (r, c) = d.anchor;
        let now = crate::home::local(time::OffsetDateTime::now_utc());
        // ISO forms that Google reads as a real date / time in every locale
        let v = if time {
            now.format(time::macros::format_description!("[hour]:[minute]:[second]"))
        } else {
            now.format(time::macros::format_description!("[year]-[month]-[day]"))
        };
        let v = v.unwrap_or_default();
        self.set_values(r, c, vec![vec![v]]);
    }

    /// The dropdown dialog. Returns (keep open, action).
    pub fn dropdown_modal(&mut self, ui: &mut egui::Ui, items: &mut String, range: &mut String, use_range: &mut bool) -> (bool, crate::app::Action) {
        let pal = self.pal;
        let mut keep = true;
        let mut action: crate::app::Action = None;
        ui.label(RichText::new("Dropdown").font(bold(18.0)));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.radio_value(use_range, false, "Items I type");
            ui.radio_value(use_range, true, "Values from a range");
        });
        ui.add_space(6.0);
        if *use_range {
            let r = crate::bidi::text_edit(ui, range, crate::theme::font(14.0), false, "dd_range", |t| t.hint_text("=Lists!A2:A20").desired_width(360.0).margin(egui::Margin::symmetric(10, 7)));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.label(RichText::new("A range on this sheet (A2:A20) or another one (Lists!A2:A).").size(12.0).color(pal.dim));
        } else {
            let r = crate::bidi::text_edit(ui, items, crate::theme::font(14.0), true, "dd_items", |t| t.desired_width(360.0).desired_rows(6).margin(egui::Margin::symmetric(10, 7)));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.label(RichText::new("One item per line.").size(12.0).color(pal.dim));
        }
        ui.add_space(12.0);
        if crate::app::dialog_buttons(ui, pal, "Done", &mut keep) {
            let rule = if *use_range {
                let t = range.trim();
                if t.is_empty() {
                    return (true, None);
                }
                Rule::Range(if t.starts_with('=') { t.to_string() } else { format!("={t}") })
            } else {
                let list: Vec<String> = items.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                if list.is_empty() {
                    return (true, None);
                }
                Rule::List(list)
            };
            keep = false;
            action = Some(Box::new(move |app: &mut App| app.set_validation(rule)));
        }
        (keep, action)
    }

    /// Opens the dropdown dialog, starting from the selected cell's current list.
    pub fn open_dropdown_dialog(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let cur = d.grid().and_then(|g| g.get(d.anchor.0, d.anchor.1)).and_then(|c| c.validation.clone());
        let (items, range, use_range) = match cur {
            Some(Validation::List(l)) => (l.join("\n"), String::new(), false),
            Some(Validation::Range(r)) => (String::new(), r, true),
            _ => (String::new(), String::new(), false),
        };
        self.modal = Some(Modal::Dropdown { items, range, use_range });
    }
}

/// One of the folders Windows keeps for the user. They may have moved it to another disk, so it
/// isn't always the one with that name in their user folder.
fn known_folder(id: &windows_sys::core::GUID, name: &str) -> std::path::PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath};
    // (tests stay out of the real ones)
    if !cfg!(test) {
        let mut p: *mut u16 = std::ptr::null_mut();
        // SAFETY: on success it's a text that ends in a zero and is ours to free
        let found = unsafe {
            let ok = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) >= 0 && !p.is_null();
            let path = ok.then(|| {
                let n = (0..).take_while(|&i| *p.add(i) != 0).count();
                std::path::PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)))
            });
            CoTaskMemFree(p as *const _);
            path
        };
        if let Some(d) = found.filter(|d| d.is_absolute()) {
            return d;
        }
    }
    std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(".")).join(name)
}

fn downloads_dir() -> std::path::PathBuf {
    let d = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Downloads, "Downloads");
    if d.is_dir() { d } else { d.parent().map(Into::into).unwrap_or(d) }
}

/// "name.ext", or "name (2).ext" if that's taken. Characters Windows forbids are replaced.
fn unique_path(dir: &std::path::Path, name: &str, ext: &str) -> std::path::PathBuf {
    let clean = file_name(name, '_');
    let mut p = dir.join(format!("{clean}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{clean} ({n}).{ext}"));
        n += 1;
    }
    p
}

/// A spreadsheet title made safe to use as a Windows file name: no path separators or other
/// forbidden characters, no trailing dots or spaces, and not a device name like `CON` or `NUL`
/// (which Windows would treat as the device, not a file).
pub fn file_name(name: &str, replace: char) -> String {
    let clean: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { replace } else { c }).collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']).trim();
    if clean.is_empty() {
        return "Spreadsheet".into();
    }
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|r| {
            let mut ch = r.chars();
            matches!((ch.next(), ch.next()), (Some(c), None) if c.is_ascii_digit() || "¹²³".contains(c))
        });
    if device { format!("_{clean}") } else { clean.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names() {
        assert_eq!(file_name("con", '_'), "_con");
        assert_eq!(file_name("NUL.report", '_'), "_NUL.report");
        assert_eq!(file_name("COM1", '_'), "_COM1");
        assert_eq!(file_name("lpt9 ", '_'), "_lpt9");
        assert_eq!(file_name("COM².csv", '_'), "_COM².csv");
        assert_eq!(file_name("Console", '_'), "Console");
        assert_eq!(file_name("..", '_'), "Spreadsheet");
        assert_eq!(file_name("a/b", '_'), "a_b");
    }

    #[test]
    fn cell_links() {
        use crate::app::safe_link;
        assert_eq!(safe_link(" https://example.com/a?b=1 "), Some("https://example.com/a?b=1"));
        assert!(safe_link("HTTP://example.com").is_some());
        assert!(safe_link("mailto:someone@example.com").is_some());
        for bad in ["C:\\Windows\\System32\\calc.exe", "\\\\server\\share\\x.exe", "file:///C:/x.bat", "ms-settings:", "search-ms:query=x", "javascript:alert(1)", "https://a\u{0}b"] {
            assert_eq!(safe_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn file_names() {
        let dir = std::env::temp_dir();
        let p = unique_path(&dir, "Budget: 2026/Q1?", "xlsx");
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "Budget_ 2026_Q1_.xlsx");
    }

    #[test]
    fn refs() {
        assert_eq!(split_ref("='My sheet'!$A$2:$A"), (Some("My sheet".to_string()), "A2:A".to_string()));
        assert_eq!(split_ref("=A1:A3"), (None, "A1:A3".to_string()));
        let r = parse_open_range("A2:A", 50).unwrap();
        assert_eq!((r.r0, r.c0, r.r1, r.c1), (1, 0, 50, 1));
        let r = parse_open_range("B:C", 10).unwrap();
        assert_eq!((r.r0, r.c0, r.r1, r.c1), (0, 1, 10, 3));
    }
}
