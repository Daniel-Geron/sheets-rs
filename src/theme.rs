//! Colors, fonts (Windows system fonts) and egui style.

use egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Theme,
};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Segoe Fluent Icons / Segoe MDL2 Assets code points (ship with Windows).
#[allow(dead_code)]
pub mod icon {
    pub const MENU: &str = "\u{E700}";
    pub const LEFT: &str = "\u{E76B}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const ADD: &str = "\u{E710}";
    pub const DELETE: &str = "\u{E74D}";
    pub const EDIT: &str = "\u{E70F}";
    pub const CLOSE: &str = "\u{E711}";
    pub const PIN: &str = "\u{E707}";
    pub const CALENDAR: &str = "\u{E787}";
    pub const CLOCK: &str = "\u{E823}";
    pub const VIDEO: &str = "\u{E714}";
    pub const PEOPLE: &str = "\u{E716}";
    pub const TEXT: &str = "\u{E8E4}";
    pub const CHECK: &str = "\u{E73E}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const HELP: &str = "\u{E897}";
    pub const REPEAT: &str = "\u{E8EE}";
    pub const COPY: &str = "\u{E8C8}";
    pub const SEARCH: &str = "\u{E721}";
    pub const MORE: &str = "\u{E712}";
    pub const BELL: &str = "\u{EA8F}";
    pub const LOCK: &str = "\u{E72E}";
    pub const BAG: &str = "\u{E821}";
    pub const TAG: &str = "\u{E8EC}";
    pub const ATTACH: &str = "\u{E723}";
    pub const TASK: &str = "\u{E762}";
    pub const CIRCLE: &str = "\u{EA3A}";
    pub const CHECKED: &str = "\u{E73A}";
    pub const UPLOAD: &str = "\u{E898}";
    pub const HOME: &str = "\u{E80F}";
    pub const BACK: &str = "\u{E72B}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const REDO: &str = "\u{E7A6}";
    pub const CUT: &str = "\u{E8C6}";
    pub const PASTE: &str = "\u{E77F}";
    pub const SORT: &str = "\u{E8CB}";
    pub const LINK: &str = "\u{E71B}";
    pub const ALIGN_LEFT: &str = "\u{E8E4}";
    pub const ALIGN_CENTER: &str = "\u{E8E3}";
    pub const ALIGN_RIGHT: &str = "\u{E8E2}";
    pub const FONT_COLOR: &str = "\u{E8D3}";
    pub const BRUSH: &str = "\u{E771}";
    pub const FILL: &str = "\u{E7E6}";
    pub const STAR: &str = "\u{E734}";
    pub const STAR_FILLED: &str = "\u{E735}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const INFO: &str = "\u{E946}";
    pub const GRID: &str = "\u{E80A}";
    pub const DOC: &str = "\u{E8A5}";
    pub const FONT_SIZE: &str = "\u{E8E9}";
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Pal {
    pub dark: bool,
    /// main surface (the sheet card, popups)
    pub bg: Color32,
    /// app chrome behind the card (top bar, sidebar)
    pub side: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub accent_soft: Color32,
    pub hover: Color32,
    pub now: Color32,
    pub create: Color32,
    pub danger: Color32,
    /// cell selection (Google's blue)
    pub sel: Color32,
    /// sheet surface and grid lines
    pub cell_bg: Color32,
    pub grid: Color32,
    pub header: Color32,
    pub header_sel: Color32,
    pub green: Color32,
    /// toolbar pill
    pub toolbar: Color32,
    /// active sheet tab: background, text
    pub tab_on: Color32,
    pub tab_on_text: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            dark,
            bg: hex(0x1e1f20),
            side: hex(0x131314),
            line: hex(0x3c4043),
            text: hex(0xe3e3e3),
            dim: hex(0x9aa0a6),
            accent: hex(0xa8c7fa),
            on_accent: hex(0x062e6f),
            accent_soft: hex(0x004a77),
            hover: hex(0x2d2f31),
            now: hex(0xf28b82),
            create: hex(0x37393b),
            danger: hex(0xf28b82),
            sel: hex(0x8ab4f8),
            cell_bg: hex(0x1e1f20),
            grid: hex(0x3a3c3f),
            header: hex(0x28292a),
            header_sel: hex(0x2f4a6e),
            green: hex(0x81c995),
            toolbar: hex(0x2a2b2d),
            tab_on: hex(0x2c3a4f),
            tab_on_text: hex(0xa8c7fa),
        }
    } else {
        Pal {
            dark,
            bg: hex(0xffffff),
            side: hex(0xf9fbfd),
            line: hex(0xdde3ea),
            text: hex(0x1f1f1f),
            dim: hex(0x5f6368),
            accent: hex(0x0b57d0),
            on_accent: hex(0xffffff),
            accent_soft: hex(0xc2e7ff),
            hover: hex(0xeceff3),
            now: hex(0xea4335),
            create: hex(0xffffff),
            danger: hex(0xb3261e),
            sel: hex(0x1a73e8),
            cell_bg: hex(0xffffff),
            grid: hex(0xe1e1e1),
            header: hex(0xf8f9fa),
            header_sel: hex(0xd3e3fd),
            green: hex(0x188038),
            toolbar: hex(0xedf2fa),
            tab_on: hex(0xe1e9f7),
            tab_on_text: hex(0x0b57d0),
        }
    }
}

impl Pal {
    /// How a table's row color is shown. Dark mode turns light row colors into dark ones that keep
    /// their tint; white rows look like empty cells (None), as white cell fills already do.
    pub fn band(&self, c: Color32) -> Option<Color32> {
        if !self.dark || luma(c) < 215.0 {
            return Some(c);
        }
        if c == Color32::WHITE {
            return None;
        }
        let mean = (c.r() as f32 + c.g() as f32 + c.b() as f32) / 3.0;
        let f = |base: u8, v: u8| (base as f32 + 9.0 + (v as f32 - mean) * 0.8).clamp(0.0, 255.0).round() as u8;
        let b = self.cell_bg;
        Some(Color32::from_rgb(f(b.r(), c.r()), f(b.g(), c.g()), f(b.b(), c.b())))
    }
}

/// Perceived brightness, 0 to 255.
pub fn luma(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

/// Readable text color on top of an event color.
pub fn on_color(c: Color32) -> Color32 {
    if luma(c) > 175.0 { hex(0x1f1f1f) } else { Color32::WHITE }
}

#[allow(dead_code)]
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

fn fonts_dir() -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    win.join("Fonts")
}

fn read_first(names: &[&str]) -> Option<Vec<u8>> {
    let dir = fonts_dir();
    names.iter().find_map(|n| std::fs::read(dir.join(n)).ok())
}

/// Uses the fonts Windows already has (Segoe UI + Segoe Fluent Icons) instead of bundling any.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let regular = read_first(&["segoeui.ttf", "arial.ttf", "tahoma.ttf"]);
    let semibold = read_first(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    let icons = read_first(&["SegoeIcons.ttf", "segmdl2.ttf"]);
    let symbols = read_first(&["seguisym.ttf"]);

    let mut prop = vec![];
    let mut boldf = vec![];
    if let Some(b) = regular {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(b)));
        prop.push("ui".to_string());
    }
    if let Some(b) = semibold {
        fonts.font_data.insert("ui-bold".into(), Arc::new(FontData::from_owned(b)));
        boldf.push("ui-bold".to_string());
    } else {
        boldf.extend(prop.clone());
    }
    for (name, data) in [("icons", icons), ("symbols", symbols)] {
        if let Some(b) = data {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
            prop.push(name.into());
            boldf.push(name.into());
        }
    }
    fonts.families.insert(FontFamily::Proportional, prop.clone());
    fonts.families.insert(FontFamily::Monospace, prop);
    fonts.families.insert(FontFamily::Name("bold".into()), boldf);
    // cells use Arial, as in Google Sheets, from the first frame
    add_cell_font(&mut fonts, "Arial");
    let mut st = CELL_FONTS.lock().unwrap();
    st.ready = fonts.families.keys().filter_map(|f| if let FontFamily::Name(n) = f { Some(n.to_string()) } else { None }).collect();
    st.defs = Some(fonts.clone());
    drop(st);
    ctx.set_fonts(fonts);
}

/// Fonts a cell can use that Windows has: (name, regular file, bold file). Google's other fonts
/// (Roboto, Lato…) aren't on Windows and are drawn in Arial.
pub const CELL_FONT_FILES: &[(&str, &str, &str)] = &[
    ("Arial", "arial.ttf", "arialbd.ttf"),
    ("Calibri", "calibri.ttf", "calibrib.ttf"),
    ("Cambria", "cambria.ttc", "cambriab.ttf"),
    ("Comic Sans MS", "comic.ttf", "comicbd.ttf"),
    ("Consolas", "consola.ttf", "consolab.ttf"),
    ("Courier New", "cour.ttf", "courbd.ttf"),
    ("Georgia", "georgia.ttf", "georgiab.ttf"),
    ("Impact", "impact.ttf", "impact.ttf"),
    ("Segoe UI", "segoeui.ttf", "segoeuib.ttf"),
    ("Tahoma", "tahoma.ttf", "tahomabd.ttf"),
    ("Times New Roman", "times.ttf", "timesbd.ttf"),
    ("Trebuchet MS", "trebuc.ttf", "trebucbd.ttf"),
    ("Verdana", "verdana.ttf", "verdanab.ttf"),
];

#[derive(Default)]
struct CellFonts {
    defs: Option<FontDefinitions>,
    /// family names egui has right now
    ready: HashSet<String>,
    /// fonts asked for that aren't loaded yet
    wanted: BTreeSet<&'static str>,
}

static CELL_FONTS: std::sync::LazyLock<Mutex<CellFonts>> = std::sync::LazyLock::new(Default::default);

/// The name a cell font is drawn with: one of CELL_FONT_FILES (Arial for any other).
pub fn cell_font_name(family: &str) -> &'static str {
    CELL_FONT_FILES.iter().find(|f| f.0.eq_ignore_ascii_case(family.trim())).map(|f| f.0).unwrap_or("Arial")
}

fn add_cell_font(defs: &mut FontDefinitions, name: &'static str) -> bool {
    let Some(&(_, reg, bld)) = CELL_FONT_FILES.iter().find(|f| f.0 == name) else { return false };
    let dir = fonts_dir();
    let Ok(r) = std::fs::read(dir.join(reg)) else { return false };
    let b = std::fs::read(dir.join(bld)).ok();
    let fallback: Vec<String> = ["ui", "icons", "symbols"].into_iter().filter(|f| defs.font_data.contains_key(*f)).map(String::from).collect();
    defs.font_data.insert(format!("cell:{name}"), Arc::new(FontData::from_owned(r)));
    let mut regular = vec![format!("cell:{name}")];
    regular.extend(fallback.iter().cloned());
    defs.families.insert(FontFamily::Name(format!("c:{name}").into()), regular.clone());
    let bold_fam = if let Some(b) = b {
        defs.font_data.insert(format!("cellb:{name}"), Arc::new(FontData::from_owned(b)));
        let mut v = vec![format!("cellb:{name}")];
        v.extend(fallback);
        v
    } else {
        regular
    };
    defs.families.insert(FontFamily::Name(format!("cb:{name}").into()), bold_fam);
    true
}

/// The font for cell text in `family` (Google's fontFamily; "" = Arial). A font that isn't
/// loaded yet is loaded for the next frame, and Arial is used until then.
pub fn cell_font(family: &str, is_bold: bool, px: f32) -> FontId {
    let name = cell_font_name(family);
    let key = |n: &str| format!("{}:{n}", if is_bold { "cb" } else { "c" });
    let mut st = CELL_FONTS.lock().unwrap();
    for (i, n) in [name, "Arial"].into_iter().enumerate() {
        let k = key(n);
        if st.ready.contains(&k) {
            return FontId::new(px, FontFamily::Name(k.into()));
        }
        if i == 0 {
            st.wanted.insert(name);
        }
    }
    if is_bold { bold(px) } else { font(px) }
}

/// Loads the cell fonts asked for since the last frame. True when fonts changed (text sizes
/// worked out with the stand-in font are then stale).
pub fn sync_cell_fonts(ctx: &egui::Context) -> bool {
    let mut st = CELL_FONTS.lock().unwrap();
    // what egui has now (fonts set last frame are in place at the start of this one)
    let now: HashSet<String> = ctx.fonts(|f| f.families()).into_iter().filter_map(|f| if let FontFamily::Name(n) = f { Some(n.to_string()) } else { None }).collect();
    let changed = now.len() != st.ready.len();
    st.ready = now;
    if st.wanted.is_empty() {
        return changed;
    }
    let wanted = std::mem::take(&mut st.wanted);
    let Some(mut defs) = st.defs.take() else { return changed };
    let mut added = false;
    for name in wanted {
        if !defs.families.contains_key(&FontFamily::Name(format!("c:{name}").into())) {
            added |= add_cell_font(&mut defs, name);
        }
    }
    if added {
        ctx.set_fonts(defs.clone());
        ctx.request_repaint();
    }
    st.defs = Some(defs);
    changed
}

pub fn setup_style(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let p = pal(theme == Theme::Dark);
        ctx.style_mut_of(theme, |s| {
            s.text_styles = [
                (TextStyle::Small, font(11.0)),
                (TextStyle::Body, font(14.0)),
                (TextStyle::Button, font(14.0)),
                (TextStyle::Heading, font(22.0)),
                (TextStyle::Monospace, font(13.0)),
            ]
            .into();
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.scroll = egui::style::ScrollStyle::floating();
            s.spacing.combo_height = 320.0;
            let v = &mut s.visuals;
            v.panel_fill = p.side;
            v.window_fill = p.bg;
            v.extreme_bg_color = if p.dark { hex(0x28292a) } else { hex(0xf0f4f9) };
            v.faint_bg_color = p.hover;
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.accent_soft;
            v.selection.stroke = Stroke::new(1.0, p.accent);
            v.window_corner_radius = CornerRadius::same(14);
            v.menu_corner_radius = CornerRadius::same(10);
            v.window_stroke = Stroke::new(1.0, p.line);
            v.override_text_color = None;
            for w in [
                &mut v.widgets.noninteractive,
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                w.corner_radius = CornerRadius::same(8);
            }
            v.widgets.noninteractive.fg_stroke.color = p.text;
            v.widgets.noninteractive.bg_stroke.color = p.line;
            v.widgets.inactive.fg_stroke.color = p.text;
            v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            v.widgets.inactive.bg_fill = p.hover;
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
            v.widgets.hovered.weak_bg_fill = p.hover;
            v.widgets.hovered.bg_fill = p.hover;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.line);
            v.widgets.hovered.fg_stroke.color = p.text;
            v.widgets.active.weak_bg_fill = p.accent_soft;
            v.widgets.active.bg_fill = p.accent_soft;
            v.widgets.active.fg_stroke.color = p.text;
            v.widgets.open.weak_bg_fill = p.hover;
            v.widgets.open.fg_stroke.color = p.text;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows_follow_the_theme() {
        let (dark, light) = (pal(true), pal(false));
        let (gray, blue, green) = (hex(0xf6f8f9), hex(0xe8f0fe), hex(0x356854));
        assert_eq!(dark.band(Color32::WHITE), None);
        assert!(luma(dark.band(gray).unwrap()) < 60.0);
        let b = dark.band(blue).unwrap();
        assert!(luma(b) < 60.0 && b.b() > b.r());
        assert_eq!(dark.band(green), Some(green));
        for c in [Color32::WHITE, gray, blue, green] {
            assert_eq!(light.band(c), Some(c));
        }
    }
}
