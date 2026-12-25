//! Everything around the grid: title bar, toolbar, formula bar, sheet tabs, find bar, and the
//! keyboard shortcuts.

use crate::app::{App, Drag, EditFocus, Find, Modal, commit_edit, icon_button, logo};
use crate::bidi;
use crate::grid::{set_cursor_end, start_edit, wants_ref};
use crate::model::*;
use crate::ops::{self, FmtChange};
use crate::theme::{bold, font, icon};
use egui::{self, Align, Button, Color32, CornerRadius, Event, Frame, Id, Key, Layout, Margin, Modifiers, RichText, Sense, Stroke, pos2, vec2};

/// The standard spreadsheet color palette (rows of 10).
pub const PALETTE: [[u32; 10]; 8] = [
    [0x000000, 0x434343, 0x666666, 0x999999, 0xb7b7b7, 0xcccccc, 0xd9d9d9, 0xefefef, 0xf3f3f3, 0xffffff],
    [0x980000, 0xff0000, 0xff9900, 0xffff00, 0x00ff00, 0x00ffff, 0x4a86e8, 0x0000ff, 0x9900ff, 0xff00ff],
    [0xe6b8af, 0xf4cccc, 0xfce5cd, 0xfff2cc, 0xd9ead3, 0xd0e0e3, 0xc9daf8, 0xcfe2f3, 0xd9d2e9, 0xead1dc],
    [0xdd7e6b, 0xea9999, 0xf9cb9c, 0xffe599, 0xb6d7a8, 0xa2c4c9, 0xa4c2f4, 0x9fc5e8, 0xb4a7d6, 0xd5a6bd],
    [0xcc4125, 0xe06666, 0xf6b26b, 0xffd966, 0x93c47d, 0x76a5af, 0x6d9eeb, 0x6fa8dc, 0x8e7cc3, 0xc27ba0],
    [0xa61c00, 0xcc0000, 0xe69138, 0xf1c232, 0x6aa84f, 0x45818e, 0x3c78d8, 0x3d85c6, 0x674ea7, 0xa64d79],
    [0x85200c, 0x990000, 0xb45f06, 0xbf9000, 0x38761d, 0x134f5c, 0x1155cc, 0x0b5394, 0x351c75, 0x741b47],
    [0x5b0f00, 0x660000, 0x783f04, 0x7f6000, 0x274e13, 0x0c343d, 0x1c4587, 0x073763, 0x20124d, 0x4c1130],
];

fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// One row of color dots; returns the clicked one.
fn dots(ui: &mut egui::Ui, colors: &[u32]) -> Option<Color32> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for &c in colors {
            let col = hex(c);
            let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
            ui.painter().circle_filled(r.center(), 8.0, col);
            if c == 0xffffff || resp.hovered() {
                ui.painter().circle_stroke(r.center(), 8.0, Stroke::new(1.0, Color32::from_gray(150)));
            }
            if resp.on_hover_text(format!("#{c:06x}")).clicked() {
                out = Some(col);
            }
        }
    });
    out
}

/// A color grid, with the colors picked before under "Custom" and a picker for a new one.
/// Returns Some(None) for "reset", Some(Some(c)) for a color.
pub fn palette(ui: &mut egui::Ui, reset: &str, custom: &mut Vec<u32>) -> Option<Option<Color32>> {
    let mut out = None;
    if ui.button(reset).clicked() {
        out = Some(None);
    }
    ui.add_space(4.0);
    for row in PALETTE {
        if let Some(c) = dots(ui, &row) {
            out = Some(Some(c));
        }
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Custom").size(12.0).color(ui.visuals().weak_text_color()));
    if !custom.is_empty()
        && let Some(c) = dots(ui, custom) {
            out = Some(Some(c));
        }
    // a new color: the picker, or #RRGGBB typed in
    let id = Id::unique("custom_color");
    let (mut col, mut text): (Color32, String) = ui.data(|m| m.get_temp(id)).unwrap_or((hex(0x4a86e8), "#4a86e8".into()));
    let mut picked = false;
    ui.collapsing("New color…", |ui| {
        if egui::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) {
            text = format!("#{:02x}{:02x}{:02x}", col.r(), col.g(), col.b());
        }
        ui.horizontal(|ui| {
            let t = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0));
            if t.changed()
                && let Ok(v) = u32::from_str_radix(text.trim().trim_start_matches('#'), 16)
                && text.trim().trim_start_matches('#').len() == 6 {
                    col = hex(v);
                }
            if ui.button("Use this color").clicked() {
                picked = true;
            }
        });
    });
    ui.data_mut(|m| m.insert_temp(id, (col, text)));
    if picked {
        let v = (u32::from(col.r()) << 16) | (u32::from(col.g()) << 8) | u32::from(col.b());
        custom.retain(|c| *c != v);
        custom.insert(0, v);
        custom.truncate(10);
        out = Some(Some(col));
    }
    out
}

fn tool(ui: &mut egui::Ui, label: RichText, tip: &str, on: bool) -> egui::Response {
    let pal_on = ui.visuals().selection.bg_fill;
    ui.add(
        Button::new(label)
            .frame(on)
            .fill(if on { pal_on } else { Color32::TRANSPARENT })
            .corner_radius(CornerRadius::same(4))
            .min_size(vec2(28.0, 28.0)),
    )
    .on_hover_text(tip)
}

/// Groups of toolbar buttons, and about how wide each is (measured once drawn).
pub const GROUPS: usize = 9;
pub const GROUP_W: [f32; GROUPS] = [88.0, 78.0, 235.0, 106.0, 198.0, 108.0, 162.0, 92.0, 38.0];

const SIZES: [f32; 11] = [6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 18.0, 24.0, 36.0];

/// The next font size up or down the toolbar's list.
fn next_size(size: f32, up: bool) -> f32 {
    if up {
        SIZES.iter().copied().find(|s| *s > size).unwrap_or(size + 1.0)
    } else {
        SIZES.iter().rev().copied().find(|s| *s < size).unwrap_or((size - 1.0).max(1.0))
    }
}

/// A thick line under a toolbar button showing the current color.
fn color_bar(ui: &egui::Ui, r: &egui::Response, c: Color32) {
    let rect = r.rect;
    let bar = egui::Rect::from_min_max(pos2(rect.center().x - 8.0, rect.bottom() - 6.0), pos2(rect.center().x + 8.0, rect.bottom() - 3.0));
    ui.painter().rect_filled(bar, 0.0, c);
    if c == Color32::WHITE {
        ui.painter().rect_stroke(bar, 0.0, Stroke::new(0.5, Color32::from_gray(160)), egui::StrokeKind::Inside);
    }
}

/// One of Google's border buttons: a little square with the lines it sets drawn solid.
fn border_btn(ui: &mut egui::Ui, kind: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
    let v = ui.visuals();
    if r.hovered() {
        ui.painter().rect_filled(rect, 4.0, v.widgets.hovered.bg_fill);
    }
    let on = v.widgets.inactive.fg_stroke.color;
    let off = v.weak_text_color();
    let b = egui::Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
    let (l, rr, t, bt) = (b.left(), b.right(), b.top(), b.bottom());
    let (cx, cy) = (b.center().x, b.center().y);
    let lines = [
        ("top", [pos2(l, t), pos2(rr, t)]),
        ("bottom", [pos2(l, bt), pos2(rr, bt)]),
        ("left", [pos2(l, t), pos2(l, bt)]),
        ("right", [pos2(rr, t), pos2(rr, bt)]),
        ("h", [pos2(l, cy), pos2(rr, cy)]),
        ("v", [pos2(cx, t), pos2(cx, bt)]),
    ];
    for (side, seg) in lines {
        let solid = match kind {
            "all" => true,
            "outer" => !matches!(side, "h" | "v"),
            "inner" => matches!(side, "h" | "v"),
            "horizontal" => side == "h",
            "vertical" => side == "v",
            k => k == side,
        };
        let st = if solid { Stroke::new(1.5, on) } else { Stroke::new(1.0, off) };
        if solid {
            ui.painter().line_segment(seg, st);
        } else {
            ui.painter().add(egui::Shape::dashed_line(&seg, st, 1.5, 1.5));
        }
    }
    r.on_hover_text(tip)
}

fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
}

/// Number from a cell for the selection summary.
use crate::visuals::cell_number;


fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        let s = format!("{}", n as i64);
        // thousands separators
        let (sign, digits) = if let Some(d) = s.strip_prefix('-') { ("-", d) } else { ("", s.as_str()) };
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        format!("{sign}{out}")
    } else {
        format!("{:.2}", n)
    }
}

impl App {
    pub fn book_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        if self.doc.as_ref().is_some_and(|d| d.paint.is_some()) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.doc.as_mut().unwrap().paint = None;
        }
        self.menu_paste_arrived(&ctx);
        self.edit_keys(&ctx);
        self.grid_keys(&ctx);

        egui::Panel::top("book_top")
            .frame(Frame::new().fill(pal.side).inner_margin(Margin { left: 12, right: 16, top: 8, bottom: 2 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| {
                self.title_row(ui);
                ui.add_space(6.0);
                Frame::new().fill(pal.toolbar).corner_radius(CornerRadius::same(24)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.toolbar(ui);
                });
                ui.add_space(4.0);
            });
        if !self.settings.hide_formula_bar || self.doc.as_ref().is_some_and(|d| d.edit.as_ref().is_some_and(|e| e.focus == EditFocus::Bar)) {
        egui::Panel::top("formula_bar")
            .frame(Frame::new().fill(pal.side).inner_margin(Margin { left: 6, right: 8, top: 3, bottom: 3 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.formula_bar(ui));
        }
        egui::Panel::bottom("tabs")
            .frame(Frame::new().fill(pal.side).inner_margin(Margin { left: 6, right: 10, top: 2, bottom: 2 }).stroke(Stroke::new(1.0, pal.grid)))
            .show_separator_line(false)
            .resizable(false)
            .exact_size(38.0)
            .show(ui, |ui| self.tabs(ui));
        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.cell_bg)).show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.grid_ui(ui, rect);
            self.find_bar(ui, rect);
        });
        self.edit_focus_check(&ctx);
    }

    /// The clipboard's text after Paste was picked from a menu.
    fn menu_paste_arrived(&mut self, ctx: &egui::Context) {
        let Some(values_only) = self.paste_req else { return };
        let text = ctx.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, Event::Paste(_)))?;
            match i.events.remove(at) {
                Event::Paste(t) => Some(t),
                _ => None,
            }
        });
        let Some(text) = text else { return };
        self.paste_req = None;
        if text.is_empty() {
            self.notify("There's no text on the clipboard to paste.".into());
            return;
        }
        self.commit_and_write();
        self.paste(&text, values_only);
    }

    /// Logo, title with star and save status, and the menu bar under it; Share on the right.
    fn title_row(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.doc.as_ref() else { return };
        let (id, title, url) = (d.book.id.clone(), d.book.title.clone(), d.book.url.clone());
        let (writes, saved, loading) = (d.writes, d.saved_at, !d.loading.is_empty());
        let running_now = d.running.is_some();
        let starred = self.home.files.iter().find(|f| f.id == id).is_some_and(|f| f.starred);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if logo(ui, 40.0).on_hover_text("Sheets home (Ctrl+O)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.close_book();
                return;
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let g = bidi::galley(ui.painter(), &title, font(18.0), pal.text, 420.0, 1);
                    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 28.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
                    }
                    let x = bidi::draw_x(&g, r.left() + 6.0, r.right() - 6.0);
                    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, pal.text);
                    if resp.on_hover_text("Rename").clicked() {
                        self.modal = Some(Modal::RenameBook(title.clone()));
                    }
                    let (ic, tip, col) = if starred { (icon::STAR_FILLED, "Remove from starred", hex(0xf4b400)) } else { (icon::STAR, "Star", pal.dim) };
                    if ui.add(Button::new(RichText::new(ic).size(15.0).color(col)).frame(false).min_size(vec2(28.0, 28.0))).on_hover_text(tip).clicked() {
                        self.toggle_star(&id, !starred);
                    }
                    ui.add_space(6.0);
                    let running = self.doc.as_ref().and_then(|d| d.running.as_ref().map(|r| r.0.clone()).or(d.pending_run.clone()));
                    let status = if let Some(f) = running {
                        format!("Running {f}…")
                    } else if self.demo {
                        "Demo mode: changes aren't saved".to_string()
                    } else if self.sync.offline.load(std::sync::atomic::Ordering::Relaxed) {
                        if writes > 0 { "Offline: changes will be saved when you're back online" } else { "Offline" }.into()
                    } else if writes > 0 {
                        "Saving…".into()
                    } else if saved.is_some_and(|t| t.elapsed().as_secs() < 8) {
                        "Saved to Drive".into()
                    } else {
                        String::new()
                    };
                    ui.label(RichText::new(status).size(12.5).color(pal.dim));
                });
                ui.horizontal(|ui| self.menu_bar(ui));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let share = Button::new(RichText::new(format!("{}  Share", icon::LOCK)).size(14.0).color(if pal.dark { pal.on_accent } else { hex(0x001d35) }))
                    .fill(if pal.dark { pal.accent } else { pal.accent_soft })
                    .corner_radius(CornerRadius::same(18))
                    .min_size(vec2(96.0, 36.0));
                if ui.add_enabled(!url.is_empty(), share).on_hover_text("Sharing opens in your browser").clicked() {
                    let _ = open::that_detached(&url);
                }
                if loading || self.busy > 0 || running_now {
                    ui.add_space(6.0);
                    ui.add(egui::Spinner::new().size(16.0).color(pal.dim));
                }
            });
        });
    }

    fn toggle_star(&mut self, id: &str, on: bool) {
        if let Some(f) = self.home.files.iter_mut().find(|f| f.id == id) {
            f.starred = on;
        } else if let Some(d) = self.doc.as_ref() {
            self.home.files.insert(0, FileInfo { id: id.into(), name: d.book.title.clone(), starred: on, ..Default::default() });
        }
        if self.demo {
            return;
        }
        let id = id.to_string();
        self.spawn(move |api| crate::app::Msg::FileDone(api.star_file(&id, on).map(|_| if on { "Starred.".into() } else { "Removed from starred.".into() }), None));
    }

    /// The toolbar. Groups that don't fit in the window move into a "⋯" menu at the end.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // flat buttons, as in Google's toolbar: a background only on hover or when on
            {
                let v = ui.visuals_mut();
                v.widgets.inactive.bg_stroke = Stroke::NONE;
                v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                v.widgets.hovered.bg_stroke = Stroke::NONE;
                v.widgets.open.bg_stroke = Stroke::NONE;
                v.widgets.active.bg_stroke = Stroke::NONE;
                for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                    w.corner_radius = CornerRadius::same(4);
                }
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding.x = 8.0;
            let gap = 13.0; // a separator and the space around it
            let avail = ui.available_width();
            let width = |n: usize| self.tool_w[..n].iter().sum::<f32>() + gap * n.saturating_sub(1) as f32;
            let shown = if width(GROUPS) <= avail { GROUPS } else { (1..GROUPS).rev().find(|n| width(*n) + gap + 32.0 <= avail).unwrap_or(1) };
            for g in 0..shown {
                if g > 0 {
                    sep(ui);
                }
                let r = ui.scope(|ui| self.tool_group(ui, g));
                self.tool_w[g] = r.response.rect.width();
            }
            if shown == GROUPS {
                return;
            }
            sep(ui);
            let more = Button::new(RichText::new(icon::MORE).size(14.0)).frame_when_inactive(false).min_size(vec2(28.0, 28.0));
            // stays open while you use it, so several things can be changed in one go
            let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            let r = egui::containers::menu::MenuButton::from_button(more).config(config).ui(ui, |ui| {
                for g in shown..GROUPS {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.tool_group(ui, g);
                    });
                }
            });
            r.0.on_hover_text("More tools");
        });
    }

    fn tool_group(&mut self, ui: &mut egui::Ui, group: usize) {
        let pal = self.pal;
        let f = self.active_fmt();
        let (can_undo, can_redo) = self.doc.as_ref().map(|d| (!d.undo.is_empty(), !d.redo.is_empty())).unwrap_or((false, false));
        let cell = self.doc.as_ref().and_then(|d| d.grid().and_then(|g| g.get(d.anchor.0, d.anchor.1)).cloned()).unwrap_or_default();
        // inside the ⋯ menu, submenus get their own arrow
        let more = if egui::containers::menu::is_in_menu(ui) { "" } else { " ▾" };
        match group {
            0 => {
                if ui.add_enabled(can_undo, Button::new(RichText::new(icon::UNDO).size(14.0)).frame(false).min_size(vec2(28.0, 28.0))).on_hover_text("Undo (Ctrl+Z)").clicked() {
                    self.undo(false);
                }
                if ui.add_enabled(can_redo, Button::new(RichText::new(icon::REDO).size(14.0)).frame(false).min_size(vec2(28.0, 28.0))).on_hover_text("Redo (Ctrl+Y)").clicked() {
                    self.undo(true);
                }
                let painting = self.doc.as_ref().is_some_and(|d| d.paint.is_some());
                if tool(ui, RichText::new(icon::BRUSH).size(14.0), "Paint format: then click or drag over the cells to give this look", painting).clicked() {
                    self.toggle_paint();
                }
            }
            1 => {
                let z = self.settings.zoom;
                egui::ComboBox::from_id_salt("zoom").selected_text(format!("{:.0}%", z * 100.0)).width(64.0).show_ui(ui, |ui| {
                    for v in [50, 75, 90, 100, 125, 150, 200] {
                        if ui.selectable_label((z * 100.0).round() as i32 == v, format!("{v}%")).clicked() {
                            self.settings.zoom = v as f32 / 100.0;
                            self.settings.save();
                        }
                    }
                });
            }
            2 => {
                if tool(ui, RichText::new("$").size(15.0), "Format as currency", f.num_type == "CURRENCY").clicked() {
                    self.format(FmtChange::Number("CURRENCY".into(), String::new()));
                }
                if tool(ui, RichText::new("%").size(15.0), "Format as percent", f.num_type == "PERCENT").clicked() {
                    self.format(FmtChange::Number("PERCENT".into(), "0.00%".into()));
                }
                // the pattern in effect (just changed here, or from Google), else the type's default
                let pattern = if !f.num_pattern.is_empty() {
                    f.num_pattern.clone()
                } else {
                    cell.ufmt.as_ref().and_then(|v| v["numberFormat"]["pattern"].as_str().map(String::from)).filter(|p| !p.is_empty()).unwrap_or_else(|| crate::numfmt::default_pattern(&f.num_type).to_string())
                };
                if tool(ui, RichText::new(".0←").size(13.0), "Decrease decimal places", false).clicked() {
                    let p = ops::adjust_decimals(&pattern, &cell.shown, false);
                    let t = if f.num_type.is_empty() || f.num_type == "TEXT" { "NUMBER".to_string() } else { f.num_type.clone() };
                    self.format(FmtChange::Number(t, p));
                }
                if tool(ui, RichText::new(".00→").size(13.0), "Increase decimal places", false).clicked() {
                    let p = ops::adjust_decimals(&pattern, &cell.shown, true);
                    let t = if f.num_type.is_empty() || f.num_type == "TEXT" { "NUMBER".to_string() } else { f.num_type.clone() };
                    self.format(FmtChange::Number(t, p));
                }
                ui.menu_button(RichText::new(format!("123{more}")).size(13.0), |ui| {
                    if let Some(c) = crate::menus::number_formats(ui, pal) {
                        self.format(c);
                    }
                })
                .response
                .on_hover_text("More formats");
            }
            3 => {
                // Google's font menu
                let fam = if f.family.is_empty() { "Arial".to_string() } else { f.family.clone() };
                let short: String = if fam.chars().count() > 12 { fam.chars().take(11).chain(['…']).collect() } else { fam.clone() };
                let fb = egui::containers::menu::MenuButton::from_button(Button::new(RichText::new(format!("{short}{more}")).size(13.0)).frame_when_inactive(false).min_size(vec2(96.0, 28.0)))
                    .ui(ui, |ui| {
                        ui.set_min_width(190.0);
                        let mut names: Vec<&str> = crate::theme::CELL_FONT_FILES.iter().map(|f| f.0).collect();
                        if !names.iter().any(|n| n.eq_ignore_ascii_case(&fam)) {
                            // a Google font this PC doesn't have: still listed, drawn in Arial
                            names.push(&fam);
                        }
                        for n in names {
                            let label = if n == "Arial" { "Default (Arial)" } else { n };
                            // like Google, each name is drawn in its own font
                            let text = RichText::new(label).font(crate::theme::cell_font(n, false, 14.0));
                            if ui.add(Button::selectable(n.eq_ignore_ascii_case(&fam), text)).clicked() {
                                self.format(FmtChange::Font(n.to_string()));
                                ui.close();
                            }
                        }
                    });
                fb.0.on_hover_text("Font");
                sep(ui);
                // Google's "− 10 +"
                let size = f.size;
                if tool(ui, RichText::new("−").size(16.0), "Decrease font size (Ctrl+Shift+,)", false).clicked() {
                    self.format(FmtChange::Size(next_size(size, false)));
                }
                let sz = egui::containers::menu::MenuButton::from_button(
                    Button::new(RichText::new(format!("{size}")).size(13.5)).stroke(Stroke::new(1.0, pal.dim)).corner_radius(CornerRadius::same(4)).min_size(vec2(34.0, 24.0)),
                )
                .ui(ui, |ui| {
                    ui.set_min_width(70.0);
                    for s in SIZES {
                        if ui.selectable_label(size == s, format!("{s}")).clicked() {
                            self.format(FmtChange::Size(s));
                            ui.close();
                        }
                    }
                });
                sz.0.on_hover_text("Font size");
                if tool(ui, RichText::new("+").size(16.0), "Increase font size (Ctrl+Shift+.)", false).clicked() {
                    self.format(FmtChange::Size(next_size(size, true)));
                }
            }
            4 => {
                if tool(ui, RichText::new("B").font(bold(15.0)), "Bold (Ctrl+B)", f.bold).clicked() {
                    self.format(FmtChange::Bold(!f.bold));
                }
                if tool(ui, RichText::new("I").size(15.0).italics(), "Italic (Ctrl+I)", f.italic).clicked() {
                    self.format(FmtChange::Italic(!f.italic));
                }
                if tool(ui, RichText::new("S").size(15.0).strikethrough(), "Strikethrough (Alt+Shift+5)", f.strike).clicked() {
                    self.format(FmtChange::Strike(!f.strike));
                }
                if tool(ui, RichText::new("U").size(15.0).underline(), "Underline (Ctrl+U)", f.underline).clicked() {
                    self.format(FmtChange::Underline(!f.underline));
                }
                // text color and fill color, each with a bar showing the current color
                let fg = f.fg.unwrap_or(if pal.dark { Color32::WHITE } else { Color32::BLACK });
                let r = ui.menu_button(RichText::new("A").font(bold(15.0)).color(pal.text), |ui| {
                    if let Some(c) = palette(ui, "Reset", &mut self.settings.custom_colors) {
                        ui.close();
                        self.settings.save();
                        self.format(FmtChange::Fg(c));
                    }
                });
                color_bar(ui, &r.response, fg);
                r.response.on_hover_text("Text color");
                let r = ui.menu_button(RichText::new(icon::FILL).size(15.0).color(pal.text), |ui| {
                    if let Some(c) = palette(ui, "Reset", &mut self.settings.custom_colors) {
                        ui.close();
                        self.settings.save();
                        self.format(FmtChange::Bg(c));
                    }
                });
                color_bar(ui, &r.response, f.bg.unwrap_or(if pal.dark { pal.toolbar } else { Color32::WHITE }));
                r.response.on_hover_text("Fill color");
            }
            5 => {
                // stays open while the line color and style are picked
                let keep_open = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                egui::containers::menu::MenuButton::new(RichText::new(format!("{}{more}", icon::GRID)).size(14.0)).config(keep_open).ui(ui, |ui| {
                    // Google's layout: two rows of five, then line color and style
                    let rows = [
                        [("all", "All borders"), ("inner", "Inner borders"), ("horizontal", "Horizontal borders"), ("vertical", "Vertical borders"), ("outer", "Outer borders (Ctrl+Shift+7)")],
                        [("left", "Left border (Alt+Shift+4)"), ("top", "Top border (Alt+Shift+1)"), ("right", "Right border (Alt+Shift+2)"), ("bottom", "Bottom border (Alt+Shift+3)"), ("none", "Clear borders (Alt+Shift+6)")],
                    ];
                    for row in rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (k, tip) in row {
                                if border_btn(ui, k, tip).clicked() {
                                    self.borders(k);
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        let r = ui.menu_button(RichText::new(icon::FONT_COLOR).size(14.0), |ui| {
                            if let Some(c) = palette(ui, "Black", &mut self.settings.custom_colors) {
                                self.settings.save();
                                self.border_color = c.unwrap_or(Color32::BLACK);
                            }
                        });
                        color_bar(ui, &r.response, self.border_color);
                        r.response.on_hover_text("Border color");
                        let styles = [("SOLID", "Thin"), ("SOLID_MEDIUM", "Medium"), ("SOLID_THICK", "Thick"), ("DASHED", "Dashed"), ("DOTTED", "Dotted"), ("DOUBLE", "Double")];
                        let cur = styles.iter().find(|s| s.0 == self.border_style).map(|s| s.1).unwrap_or("Thin");
                        ui.menu_button(cur, |ui| {
                            for (k, l) in styles {
                                if ui.add(Button::selectable(self.border_style == k, l)).clicked() {
                                    self.border_style = k;
                                }
                            }
                        })
                        .response
                        .on_hover_text("Border style");
                    });
                })
                .0
                .on_hover_text("Borders");
                // like Google: the icon merges (or unmerges a merged selection), the ▾ has the options
                let (merged, single) = self
                    .doc
                    .as_ref()
                    .map(|d| {
                        let s = d.sel();
                        (d.grid().is_some_and(|g| g.merges.iter().any(|m| m.intersects(&s))), s.is_cell())
                    })
                    .unwrap_or((false, true));
                if more.is_empty() {
                    // in the toolbar's overflow menu: the full list
                } else if tool(ui, RichText::new("⇔").size(14.0), if merged { "Unmerge" } else { "Merge cells" }, merged).clicked() {
                    if merged {
                        self.unmerge();
                    } else if !single {
                        self.merge("MERGE_ALL");
                    }
                }
                let label = if more.is_empty() { "⇔  Merge".to_string() } else { "▾".to_string() };
                ui.menu_button(RichText::new(label).size(if more.is_empty() { 14.0 } else { 10.0 }), |ui| {
                    for (k, l) in [("MERGE_ALL", "Merge all"), ("MERGE_ROWS", "Merge horizontally"), ("MERGE_COLUMNS", "Merge vertically")] {
                        if ui.button(l).clicked() {
                            self.merge(k);
                            ui.close();
                        }
                    }
                    if ui.button("Unmerge").clicked() {
                        self.unmerge();
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Merge type");
            }
            6 => {
                let al_icon = match f.halign {
                    Some(HAlign::Center) => icon::ALIGN_CENTER,
                    Some(HAlign::Right) => icon::ALIGN_RIGHT,
                    _ => icon::ALIGN_LEFT,
                };
                ui.menu_button(RichText::new(format!("{al_icon}{more}")).size(14.0), |ui| {
                    for (a, ic, l) in [(HAlign::Left, icon::ALIGN_LEFT, "Left"), (HAlign::Center, icon::ALIGN_CENTER, "Center"), (HAlign::Right, icon::ALIGN_RIGHT, "Right")] {
                        if ui.button(format!("{ic}  {l}")).clicked() {
                            self.format(FmtChange::HAlign(a));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Horizontal align");
                ui.menu_button(RichText::new(format!("↕{more}")).size(14.0), |ui| {
                    for (a, l) in [(VAlign::Top, "Top"), (VAlign::Middle, "Middle"), (VAlign::Bottom, "Bottom")] {
                        if ui.selectable_label(f.valign == a, l).clicked() {
                            self.format(FmtChange::VAlign(a));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Vertical align");
                ui.menu_button(RichText::new(format!("↩{more}")).size(14.0), |ui| {
                    for (w, l) in [(Wrap::Overflow, "Overflow"), (Wrap::Wrap, "Wrap"), (Wrap::Clip, "Clip")] {
                        if ui.selectable_label(f.wrap == w, l).clicked() {
                            self.format(FmtChange::Wrap(w));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Text wrapping");
            }
            7 => {
                if tool(ui, RichText::new(icon::LINK).size(14.0), "Insert link (Ctrl+K)", false).clicked() {
                    self.open_link_dialog();
                }
                if tool(ui, RichText::new(icon::TEXT).size(14.0), "Insert note (Shift+F2)", false).clicked() {
                    self.open_note_dialog();
                }
                if tool(ui, RichText::new("Σ").size(15.0), "Insert SUM", false).clicked() {
                    self.insert_function("SUM");
                }
            }
            8 => {
                let filtered = self.has_filter();
                if tool(ui, RichText::new(crate::filter::FILTER).size(14.0), if filtered { "Remove filter" } else { "Create a filter" }, filtered).clicked() {
                    if filtered { self.remove_filter() } else { self.create_filter() }
                }
            }
            _ => {}
        }
    }

    pub fn insert_function(&mut self, name: &str) {
        let Some(d) = self.doc.as_mut() else { return };
        let sel = d.sel();
        // like Google's Σ button: a SUM of the cells above when one cell is selected
        let text = if sel.is_cell() {
            let (r, c) = d.anchor;
            let mut top = r;
            while top > 0 && d.grid().and_then(|g| g.get(top - 1, c)).is_some_and(|x| x.kind == Kind::Number) {
                top -= 1;
            }
            if top < r { format!("={name}({}:{})", Range::cell(top, c).a1(), Range::cell(r - 1, c).a1()) } else { format!("={name}(") }
        } else {
            d.select(sel.r1.min(d.dims().0 - 1), sel.c0);
            format!("={name}({})", sel.a1())
        };
        start_edit(d, Some(text), false);
    }

    fn formula_bar(&mut self, ui: &mut egui::Ui) {
        const ONE: f32 = 28.0; // a one-line bar
        let line = ui.fonts_mut(|f| f.row_height(&font(13.5)));
        let pal = self.pal;
        let lines = self.settings.bar_lines.clamp(1, 12);
        let Some(d) = self.doc.as_mut() else { return };
        let h = ONE + line * (lines - 1) as f32;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let mid = row.top() + ONE / 2.0;

        // name box
        let nb_rect = egui::Rect::from_min_size(row.min + vec2(0.0, 1.0), vec2(94.0, ONE - 2.0));
        let label = d.sel().a1();
        let nb = d.name_box.get_or_insert_with(String::new);
        let editing_nb = ui.memory(|m| m.has_focus(Id::unique("namebox")));
        if !editing_nb {
            *nb = label;
        }
        let edge = if editing_nb { pal.sel } else if ui.rect_contains_pointer(nb_rect) { pal.dim } else { pal.line };
        ui.painter().rect(nb_rect, 5.0, pal.cell_bg, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        let r = ui
            .put(nb_rect, egui::TextEdit::singleline(nb).id(Id::unique("namebox")).desired_width(94.0).align(egui::Align2::LEFT_CENTER).font(font(13.0)).frame(Frame::NONE.inner_margin(Margin { left: 9, right: 9, top: 2, bottom: 6 })))
            .on_hover_text("Go to a cell or range: type B12 or A1:C9 and press Enter");
        if r.gained_focus() {
            // ready to type over, like a browser's address bar
            let mut st = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
            let end = egui::text::CCursor::new(nb.chars().count());
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
            st.store(ui.ctx(), r.id);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            && let Some(rg) = parse_range(nb) {
                let (rows, cols) = d.dims();
                if rg.r1 <= rows && rg.c1 <= cols {
                    d.one_range();
                    d.anchor = (rg.r0, rg.c0);
                    d.head = (rg.r1 - 1, rg.c1 - 1);
                    d.scroll_to_sel = true;
                }
            }
        let x = nb_rect.right() + 9.0;
        ui.painter().line_segment([pos2(x, mid - 10.0), pos2(x, mid + 10.0)], Stroke::new(1.0, pal.grid));
        let fx = ui.painter().layout_job(egui::text::LayoutJob::single_section(
            "fx".into(),
            egui::TextFormat { font_id: font(13.5), italics: true, color: pal.dim, ..Default::default() },
        ));
        ui.painter().galley(pos2(x + 9.0, mid - fx.size().y / 2.0), fx, pal.dim);

        // ▾ shows more lines; so does dragging the bar's bottom edge
        let tall = lines > 1;
        let chevron = egui::Rect::from_center_size(pos2(row.right() - 14.0, mid), vec2(26.0, 26.0));
        let btn = Button::new(RichText::new(if tall { icon::UP } else { icon::DOWN }).size(10.0).color(pal.dim)).frame_when_inactive(false);
        if ui.put(chevron, btn).on_hover_text(if tall { "Show one line" } else { "Show more lines (or drag the edge below)" }).clicked() {
            self.settings.bar_lines = if tall { 1 } else { 5 };
            self.settings.save();
        }
        let grip = egui::Rect::from_min_max(pos2(row.left(), row.bottom() - 1.0), pos2(row.right(), row.bottom() + 4.0));
        let g = ui.interact(grip, Id::unique("bar_grip"), Sense::drag()).on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical);
        if g.dragged()
            && let Some(p) = g.interact_pointer_pos() {
                self.settings.bar_lines = (1.0 + (p.y - row.top() - ONE) / line).round().clamp(1.0, 12.0) as u8;
            }
        if g.drag_stopped() {
            self.settings.save();
        }

        // the text; longer than the bar, it scrolls
        let rect = egui::Rect::from_min_max(pos2(x + 28.0, row.top()), pos2(chevron.left() - 4.0, row.bottom()));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("bar_text").max_rect(rect).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("bar_scroll").auto_shrink([false, false]).max_height(h).min_scrolled_height(0.0).show(&mut child, |ui| {
            let w = ui.available_width();
            fn set(t: egui::TextEdit<'_>, w: f32, lines: u8) -> egui::TextEdit<'_> {
                t.desired_width(w).desired_rows(lines as usize).frame(Frame::NONE.inner_margin(Margin { left: 4, right: 4, top: 5, bottom: 2 })).lock_focus(true)
            }
            if let Some(e) = d.edit.as_mut().filter(|e| e.sheet == d.sheet) {
                let req = e.focus_req && e.focus == EditFocus::Bar;
                let resp = bidi::text_edit(ui, &mut e.text, font(13.5), true, "bar", |t| set(t, w, lines));
                d.bar_edit_id = Some(resp.id);
                if req || (e.hold > 0 && e.focus == EditFocus::Bar) {
                    resp.request_focus();
                    e.focus_req = false;
                    if e.hold > 0 {
                        if !ui.input(|i| i.pointer.any_down()) {
                            e.hold -= 1;
                        }
                        ui.ctx().request_repaint();
                        set_cursor_end(ui.ctx(), resp.id, e.text.chars().count());
                    }
                }
                if resp.has_focus() {
                    if e.focus != EditFocus::Bar {
                        e.ref_span = None;
                    }
                    e.focus = EditFocus::Bar;
                    e.had_focus = true;
                    e.quick = false;
                }
            } else {
                let (r, c) = d.anchor;
                let mut text = d.grid().and_then(|g| g.get(r, c)).map(|x| x.input.clone()).unwrap_or_default();
                let before = text.clone();
                let resp = bidi::text_edit(ui, &mut text, font(13.5), true, "bar", |t| set(t, w, lines));
                d.bar_edit_id = Some(resp.id);
                if resp.has_focus() || text != before {
                    start_edit(d, Some(text), false);
                    if let Some(e) = d.edit.as_mut() {
                        e.orig = before;
                        e.focus = EditFocus::Bar;
                        e.focus_req = false;
                        e.had_focus = true;
                    }
                }
            }
        });
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.doc.as_ref() else { return };
        let sheets: Vec<(i64, String, bool, Option<Color32>)> = d.book.sheets.iter().map(|s| (s.id, s.title.clone(), s.hidden, s.tab_color)).collect();
        let cur = d.sheet;
        let stats = self.selection_stats();
        let summary = self.stats_line(&stats);
        let charts = d.grid().map_or(0, |g| g.charts);
        let tab_url = (!d.book.url.is_empty()).then(|| format!("{}#gid={cur}", d.book.url.split('#').next().unwrap_or(&d.book.url)));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, icon::ADD, "Add sheet (Shift+F11)").clicked() {
                self.add_sheet();
            }
            ui.menu_button(RichText::new(icon::MENU).size(14.0), |ui| {
                ui.set_min_width(200.0);
                for (id, t, hidden, _) in &sheets {
                    let label = if *hidden { format!("{}  (hidden)", bidi::isolate(t)) } else { t.clone() };
                    if ui.selectable_label(*id == cur, bidi::wt(ui, label)).clicked() {
                        if *hidden {
                            self.hide_sheet(*id, false);
                        } else {
                            self.switch_sheet(*id);
                        }
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("All sheets");
            ui.add_space(6.0);
            let avail = ui.available_width() - if summary.is_empty() { 0.0 } else { 260.0 } - if charts > 0 { 190.0 } else { 0.0 };
            let drag_id = Id::unique("tab_drag");
            let dragging: Option<i64> = ui.ctx().data(|m| m.get_temp(drag_id));
            let mut rects: Vec<(i64, egui::Rect)> = vec![];
            let mut dropped: Option<i64> = None;
            egui::ScrollArea::horizontal()
                .max_width(avail.max(100.0))
                .auto_shrink([true, true])
                .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR | egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (id, t, hidden, tc) in &sheets {
                        if *hidden {
                            continue;
                        }
                        let on = *id == cur;
                        let g = bidi::galley(ui.painter(), t, if on { bold(13.0) } else { font(13.0) }, if on { pal.tab_on_text } else { pal.text }, 240.0, 1);
                        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 34.0, 30.0), Sense::click_and_drag());
                        rects.push((*id, r));
                        let p = ui.painter();
                        let lifted = dragging == Some(*id);
                        if on {
                            p.rect_filled(r.shrink2(vec2(0.0, 2.0)), 6.0, pal.tab_on);
                        } else if resp.hovered() || lifted {
                            p.rect_filled(r.shrink2(vec2(0.0, 2.0)), 6.0, pal.hover);
                        }
                        if let Some(c) = tc {
                            p.rect_filled(egui::Rect::from_min_max(pos2(r.left() + 4.0, r.bottom() - 4.0), pos2(r.right() - 4.0, r.bottom() - 1.0)), 1.0, *c);
                        }
                        let x = bidi::draw_x(&g, r.left() + 12.0, r.right() - 22.0);
                        let col = if on { pal.tab_on_text } else { pal.text };
                        p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, col);
                        // the ▾ opens the tab's menu, as in Google Sheets (its own widget, on top of the tab)
                        let arrow = egui::Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(20.0, 22.0));
                        let arrow_resp = ui.interact(arrow, Id::unique(("tab_arrow", *id)), Sense::click());
                        if arrow_resp.hovered() {
                            ui.painter().rect_filled(arrow, 4.0, if on { pal.header_sel } else { pal.line });
                        }
                        ui.painter().text(arrow.center(), egui::Align2::CENTER_CENTER, icon::DOWN, font(8.0), if on { pal.tab_on_text } else { pal.dim });
                        if resp.clicked() {
                            self.switch_sheet(*id);
                        }
                        if resp.double_clicked() {
                            self.modal = Some(Modal::RenameSheet(*id, t.clone()));
                        }
                        if resp.drag_started() {
                            ui.ctx().data_mut(|m| m.insert_temp(drag_id, *id));
                        }
                        if resp.drag_stopped() {
                            dropped = Some(*id);
                        }
                        egui::Popup::menu(&arrow_resp).show(|ui| self.tab_menu(ui, *id, t));
                        resp.context_menu(|ui| self.tab_menu(ui, *id, t));
                    }
                });
                // while dragging: a blue bar where the tab will land
                if let (Some(dragged), Some(pos)) = (dragging, ui.ctx().pointer_interact_pos()) {
                    let before = rects.iter().find(|(_, r)| pos.x < r.center().x).map(|(i, _)| *i);
                    let x = match before {
                        Some(b) => rects.iter().find(|(i, _)| *i == b).map(|(_, r)| r.left() - 1.0),
                        None => rects.last().map(|(_, r)| r.right() + 1.0),
                    };
                    if let (Some(x), Some(first)) = (x, rects.first()) {
                        let r = first.1;
                        ui.painter().with_clip_rect(ui.clip_rect().expand(2.0)).line_segment([pos2(x, r.top() + 3.0), pos2(x, r.bottom() - 3.0)], Stroke::new(3.0, pal.sel));
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if dropped == Some(dragged) {
                        self.drop_sheet(dragged, before);
                    }
                }
            });
            if dropped.is_some() || !ui.ctx().input(|i| i.pointer.any_down()) {
                ui.ctx().data_mut(|m| m.remove::<i64>(drag_id));
            }
            if !summary.is_empty() || charts > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if charts > 0 {
                        // charts aren't drawn here: say so, rather than leave them silently missing
                        let text = if charts == 1 { "1 chart on this tab".to_string() } else { format!("{charts} charts on this tab") };
                        let b = ui.add(egui::Button::new(RichText::new(format!("{}  {text}", icon::OPEN)).size(12.5).color(pal.accent)).frame(false));
                        if b.on_hover_text("Charts aren't shown in this app. Click to see them in your browser.").clicked()
                            && let Some(u) = &tab_url {
                                let _ = open::that_detached(u);
                            }
                        ui.add_space(8.0);
                    }
                    if !summary.is_empty() {
                        // click to choose which totals show, like Google's ▾ there
                        let chosen = &mut self.settings.stats;
                        let mut changed = false;
                        ui.menu_button(RichText::new(format!("{summary}  {}", icon::DOWN)).size(12.5).color(pal.dim), |ui| {
                            ui.set_min_width(220.0);
                            ui.set_max_width(220.0);
                            for (k, l, v) in &stats {
                                let mut on = chosen.iter().any(|s| s == k);
                                let r = ui.horizontal(|ui| {
                                    let c = ui.checkbox(&mut on, *l);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(v).color(pal.dim)));
                                    c
                                });
                                if r.inner.changed() {
                                    chosen.retain(|s| s != k);
                                    if on {
                                        chosen.push(k.to_string());
                                    }
                                    changed = true;
                                }
                            }
                            ui.separator();
                            ui.label(RichText::new("Tick the totals to show here").size(11.0).color(pal.dim));
                        })
                        .response
                        .on_hover_text("Choose which totals to show");
                        if changed {
                            const ORDER: [&str; 6] = ["sum", "avg", "min", "max", "count", "nums"];
                            chosen.sort_by_key(|s| ORDER.iter().position(|o| o == s));
                            self.settings.save();
                        }
                    }
                });
            }
        });
    }

    /// The menu of a sheet tab (right-click, or its ▾).
    fn tab_menu(&mut self, ui: &mut egui::Ui, id: i64, title: &str) {
        ui.set_min_width(190.0);
        if ui.button("Delete").clicked() {
            self.modal = Some(Modal::DeleteSheet(id));
            ui.close();
        }
        if ui.button("Duplicate").clicked() {
            self.duplicate_sheet(id);
            ui.close();
        }
        if ui.button("Rename").clicked() {
            self.modal = Some(Modal::RenameSheet(id, title.to_string()));
            ui.close();
        }
        ui.menu_button("Change color", |ui| {
            if let Some(c) = palette(ui, "Reset", &mut self.settings.custom_colors) {
                ui.close();
                self.settings.save();
                self.tab_color(id, c);
            }
        });
        if ui.button("Hide sheet").clicked() {
            self.hide_sheet(id, true);
            ui.close();
        }
        ui.separator();
        if ui.button("Move right").clicked() {
            self.move_sheet(id, 1);
            ui.close();
        }
        if ui.button("Move left").clicked() {
            self.move_sheet(id, -1);
            ui.close();
        }
        ui.label(RichText::new("Tip: drag a tab to move it").size(11.5).color(self.pal.dim));
    }

    /// Moves a dragged tab in front of `before` (or to the end).
    fn drop_sheet(&mut self, id: i64, before: Option<i64>) {
        let Some(d) = self.doc.as_ref() else { return };
        let mut order: Vec<i64> = d.book.sheets.iter().map(|s| s.id).filter(|x| *x != id).collect();
        let at = before.and_then(|b| order.iter().position(|x| *x == b)).unwrap_or(order.len());
        order.insert(at, id);
        let to = order.iter().position(|x| *x == id).unwrap_or(0);
        self.move_sheet_to(id, to);
    }

    /// Totals of the selected cells for the bottom bar: (key, label, value) for each kind, or
    /// empty for a single cell. A cell in two of the selected ranges counts once.
    fn selection_stats(&self) -> Vec<(&'static str, &'static str, String)> {
        let Some(d) = self.doc.as_ref() else { return vec![] };
        let s = d.sel();
        if !d.multi() && (s.is_cell() || d.expand(Range::cell(d.anchor.0, d.anchor.1)) == s) {
            return vec![];
        }
        let Some(g) = d.grid() else { return vec![] };
        let all: Vec<Range> = d.ranges().into_iter().map(|r| d.used_part(r)).collect();
        let (mut sum, mut n, mut count) = (0.0, 0usize, 0usize);
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        // the number format the numbers share, if they all have the same one (Google shows the
        // totals in it: "Sum: $21,591.50")
        let mut shared: Option<Option<(String, String)>> = None;
        for (i, u) in all.iter().enumerate() {
            for (r, c) in (u.r0..u.r1).flat_map(|r| (u.c0..u.c1).map(move |c| (r, c))) {
                if all[..i].iter().any(|o| o.contains(r, c)) {
                    continue;
                }
                if let Some(cell) = g.get(r, c) {
                    if !cell.shown.is_empty() {
                        count += 1;
                    }
                    if let Some(v) = cell_number(cell) {
                        let f = cell.fmt.as_deref().filter(|f| !f.num_type.is_empty() && !matches!(f.num_type.as_str(), "TEXT" | "DATE" | "TIME" | "DATE_TIME")).map(|f| (f.num_type.clone(), f.num_pattern.clone()));
                        shared = match shared {
                            None => Some(f),
                            Some(prev) if prev == f => Some(prev),
                            _ => Some(None),
                        };
                        sum += v;
                        n += 1;
                        min = min.min(v);
                        max = max.max(v);
                    }
                }
            }
        }
        if count == 0 {
            return vec![];
        }
        let mut out = vec![];
        if n > 0 {
            let show = |v: f64| shared.clone().flatten().and_then(|(t, p)| crate::numfmt::format(v, &t, &p)).unwrap_or_else(|| fmt_num(v));
            out.push(("sum", "Sum", show(sum)));
            out.push(("avg", "Average", show(sum / n as f64)));
            out.push(("min", "Min", show(min)));
            out.push(("max", "Max", show(max)));
        }
        out.push(("count", "Count", count.to_string()));
        if n > 0 {
            out.push(("nums", "Count numbers", n.to_string()));
        }
        out
    }

    /// The chosen totals as one line ("Sum: 12   Average: 4"), or Count alone for text.
    fn stats_line(&self, stats: &[(&'static str, &'static str, String)]) -> String {
        let pick: Vec<String> = stats
            .iter()
            .filter(|(k, ..)| self.settings.stats.iter().any(|s| s == k))
            .map(|(k, l, v)| format!("{}: {v}", if *k == "avg" { "Avg" } else { l }))
            .collect();
        if pick.is_empty() {
            // nothing chosen applies (e.g. only Sum, over text): show what there is
            stats.iter().find(|s| s.0 == "count").map(|(_, l, v)| format!("{l}: {v}")).unwrap_or_default()
        } else {
            pick.join("   ")
        }
    }

    // ------------------------------------------------------------------ find

    pub fn open_find(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        let f = d.find.get_or_insert_with(Find::default);
        f.focus = true;
    }

    fn find_bar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let pal = self.pal;
        let Some(d) = self.doc.as_mut() else { return };
        let Some(f) = d.find.as_mut() else { return };
        // recompute matches
        if f.matches.is_empty() && !f.query.is_empty()
            && let Some(g) = d.book.sheet(d.sheet).and_then(|s| s.grid.as_ref()) {
                let q = if f.match_case { f.query.clone() } else { f.query.to_lowercase() };
                for (r, row) in g.cells.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        let s = if f.match_case { cell.shown.clone() } else { cell.shown.to_lowercase() };
                        if !s.is_empty() && s.contains(&q) {
                            f.matches.push((r, c));
                        }
                    }
                }
                f.idx = f.matches.iter().position(|m| *m >= d.anchor).unwrap_or(0);
            }
        let mut close = false;
        let mut go: Option<isize> = None;
        let mut replace = false;
        egui::Area::new(Id::unique("findbar")).fixed_pos(pos2(rect.right() - 420.0, rect.top() + 30.0)).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let before = f.query.clone();
                    let r = bidi::text_edit(ui, &mut f.query, font(13.5), false, "find", |t| t.desired_width(190.0).hint_text("Find in sheet").margin(Margin::symmetric(8, 5)));
                    if f.focus {
                        r.request_focus();
                        f.focus = false;
                    }
                    if f.query != before {
                        f.matches.clear();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        go = Some(if ui.input(|i| i.modifiers.shift) { -1 } else { 1 });
                        r.request_focus();
                    }
                    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }
                    let n = f.matches.len();
                    ui.label(RichText::new(if f.query.is_empty() { String::new() } else if n == 0 { "0 of 0".into() } else { format!("{} of {n}", f.idx + 1) }).size(12.5).color(pal.dim));
                    if ui.add(Button::new(icon::UP).frame(false)).on_hover_text("Previous (Shift+Enter)").clicked() {
                        go = Some(-1);
                    }
                    if ui.add(Button::new(icon::DOWN).frame(false)).on_hover_text("Next (Enter)").clicked() {
                        go = Some(1);
                    }
                    if ui.add(Button::new(icon::MORE).frame(false)).on_hover_text("Find and replace (Ctrl+H)").clicked() {
                        replace = true;
                    }
                    if ui.add(Button::new(icon::CLOSE).frame(false)).clicked() {
                        close = true;
                    }
                });
            });
        });
        let mut target = None;
        if let Some(step) = go
            && !f.matches.is_empty() {
                let n = f.matches.len() as isize;
                f.idx = ((f.idx as isize + step).rem_euclid(n)) as usize;
                target = Some(f.matches[f.idx]);
            }
        let q = f.query.clone();
        if let Some((r, c)) = target {
            d.select(r, c);
        }
        if replace {
            d.find = None;
            self.modal = Some(Modal::Replace { find: q, replace: String::new(), match_case: false, whole: false, formulas: false });
            return;
        }
        if close {
            d.find = None;
        }
    }

    // ------------------------------------------------------------------ keys

    /// Keys while a cell is being edited (Enter / Tab / Esc / arrows), before the text box sees them.
    fn edit_keys(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() {
            return;
        }
        let Some(d) = self.doc.as_mut() else { return };
        let Some(e) = d.edit.as_ref() else { return };
        let focused = [d.cell_edit_id, d.bar_edit_id].iter().flatten().any(|id| ctx.memory(|m| m.has_focus(*id)));
        if !focused && e.had_focus {
            return;
        }
        let quick = e.quick;
        let ref_ok = wants_ref(e);
        let mut action: Option<(isize, isize, bool)> = None; // (dr, dc, save)
        let mut arrow_ref: Option<(isize, isize, bool)> = None;
        let mut by_arrow = false;
        // formula suggestions take Tab / Enter / arrows / Esc while they're showing
        let sugg = crate::functions::current(ctx, d);
        let n_sugg = sugg.as_ref().map(|s| s.2.len()).unwrap_or(0);
        let mut ac_accept = false;
        let mut ac_move = 0isize;
        let mut ac_hide = false;
        // AutoComplete from the column: Enter / Tab take it, Esc dismisses it
        let hint = crate::functions::value_hint(d);
        let mut hint_take = false;
        let mut hint_off = false;
        let mut f4 = false;
        let mut array_f = false;
        ctx.input_mut(|i| {
            let mut keep = vec![];
            for ev in i.events.drain(..) {
                if hint.is_some() {
                    match &ev {
                        Event::Key { key: Key::Enter | Key::Tab, pressed: true, modifiers, .. } if !modifiers.alt && !modifiers.ctrl => hint_take = true,
                        Event::Key { key: Key::Escape, pressed: true, .. } => {
                            hint_off = true;
                            continue;
                        }
                        _ => {}
                    }
                }
                if n_sugg > 0 {
                    match &ev {
                        Event::Key { key: Key::Tab | Key::Enter, pressed: true, modifiers, .. } if !modifiers.any() => {
                            ac_accept = true;
                            continue;
                        }
                        Event::Key { key: Key::ArrowDown, pressed: true, .. } => {
                            ac_move += 1;
                            continue;
                        }
                        Event::Key { key: Key::ArrowUp, pressed: true, .. } => {
                            ac_move -= 1;
                            continue;
                        }
                        Event::Key { key: Key::Escape, pressed: true, .. } => {
                            ac_hide = true;
                            continue;
                        }
                        Event::Key { key: Key::Tab | Key::Enter | Key::Escape | Key::ArrowUp | Key::ArrowDown, pressed: false, .. } => continue,
                        _ => {}
                    }
                }
                match &ev {
                    Event::Key { key: Key::F4, pressed: true, .. } => f4 = true,
                    Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.ctrl && modifiers.shift => {
                        array_f = true;
                        if action.is_none() {
                            action = Some((1, 0, true));
                        }
                    }
                    Event::Key { key: Key::Enter, pressed: true, modifiers, .. } => {
                        if modifiers.alt || modifiers.ctrl {
                            keep.push(Event::Text("\n".into()));
                        } else if action.is_none() {
                            action = Some((if modifiers.shift { -1 } else { 1 }, 0, true));
                        }
                    }
                    Event::Key { key: Key::Tab, pressed: true, modifiers, .. } => {
                        if action.is_none() {
                            action = Some((0, if modifiers.shift { -1 } else { 1 }, true));
                        }
                    }
                    Event::Key { key: Key::Escape, pressed: true, .. } => action = Some((0, 0, false)),
                    Event::Key { key: k @ (Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight), pressed: true, modifiers, .. } if quick && action.is_none() => {
                        let (dr, dc) = match k {
                            Key::ArrowUp => (-1, 0),
                            Key::ArrowDown => (1, 0),
                            Key::ArrowLeft => (0, -1),
                            _ => (0, 1),
                        };
                        if ref_ok {
                            arrow_ref = Some((dr, dc, modifiers.shift));
                        } else {
                            action = Some((dr, dc, true));
                            by_arrow = true;
                        }
                    }
                    Event::Key { key: Key::Enter | Key::Tab | Key::Escape, pressed: false, .. } => {}
                    _ => keep.push(ev),
                }
            }
            i.events = keep;
        });
        if f4 {
            let e = d.edit.as_mut().unwrap();
            let id = if e.focus == EditFocus::Bar { d.bar_edit_id } else { d.cell_edit_id };
            if e.text.starts_with('=')
                && let Some(id) = id {
                    let cur = egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap_or(e.text.chars().count());
                    if let Some((t, at)) = crate::grid::cycle_ref(&e.text, cur) {
                        e.text = t;
                        e.ref_span = None;
                        crate::grid::set_cursor_end(ctx, id, at);
                    }
                }
            return;
        }
        if hint_off && action.is_none_or(|a| !a.2) {
            let e = d.edit.as_mut().unwrap();
            e.vs_off = Some(e.text.clone());
            if action.is_none() {
                return;
            }
        }
        if let (true, Some(full), Some((_, _, true))) = (hint_take, &hint, action)
            && let Some(e) = d.edit.as_mut() {
                e.text = full.clone();
            }
        if let Some((start, word, list)) = sugg.filter(|_| ac_accept || ac_move != 0 || ac_hide) {
            let e = d.edit.as_mut().unwrap();
            if ac_hide {
                e.ac_off = Some(e.text.clone());
            } else if ac_move != 0 {
                e.ac_sel = (e.ac_sel.min(list.len() - 1) as isize + ac_move).rem_euclid(list.len() as isize) as usize;
            } else {
                let name = list[e.ac_sel.min(list.len() - 1)].name.clone();
                crate::functions::accept(ctx, d, start, &word, &name);
            }
            return;
        }
        if n_sugg == 0
            && let Some(e) = d.edit.as_mut() {
                e.ac_sel = 0;
            }
        if let Some((dr, dc, extend)) = arrow_ref {
            let rtl = d.cur().is_some_and(|s| s.rtl);
            let (rows, cols) = d.dims();
            let e = d.edit.as_mut().unwrap();
            let base = e.ref_anchor.unwrap_or((e.r, e.c));
            let dc = if rtl { -dc } else { dc };
            let nr = (base.0 as isize + dr).clamp(0, rows as isize - 1) as usize;
            let nc = (base.1 as isize + dc).clamp(0, cols as isize - 1) as usize;
            let a1 = if extend { Range::span((e.r, e.c), (nr, nc)).a1() } else { Range::cell(nr, nc).a1() };
            match e.ref_span.filter(|(s, l)| s + l == e.text.len()) {
                Some((s, l)) => {
                    e.text.replace_range(s..s + l, &a1);
                    e.ref_span = Some((s, a1.len()));
                }
                None => {
                    let s = e.text.len();
                    e.text.push_str(&a1);
                    e.ref_span = Some((s, a1.len()));
                }
            }
            e.ref_anchor = Some((nr, nc));
            let id = if e.focus == EditFocus::Bar { d.bar_edit_id } else { d.cell_edit_id };
            if let Some(id) = id {
                set_cursor_end(ctx, id, e.text.chars().count());
            }
            return;
        }
        let Some((dr, dc, save)) = action else { return };
        // Ctrl+Shift+Enter: =ARRAYFORMULA(…), like Google
        if array_f
            && let Some(e) = d.edit.as_mut()
            && e.text.starts_with('=') && !e.text[1..].trim_start().to_ascii_uppercase().starts_with("ARRAYFORMULA(") {
                e.text = format!("=ARRAYFORMULA({})", &e.text[1..]);
            }
        let rtl = d.cur().is_some_and(|s| s.rtl);
        let edit = commit_edit(d, save);
        ctx.memory_mut(|m| m.stop_text_input());
        if let Some((r, c, text)) = edit {
            // auto-close a formula's parentheses like Google does
            let mut text = text;
            if text.starts_with('=') {
                let open = text.matches('(').count();
                let close = text.matches(')').count();
                if open > close {
                    text.push_str(&")".repeat(open - close));
                }
            }
            self.set_values(r, c, vec![vec![text]]);
        }
        if by_arrow {
            self.move_sel(dr, if rtl { -dc } else { dc }, false, false);
        } else if dc != 0 {
            self.tab_move(dc);
        } else if dr != 0 {
            self.enter_move(dr);
        }
    }

    /// Tab: the next column (the one to the left in a right-to-left sheet), remembering where
    /// the row was started.
    fn tab_move(&mut self, dc: isize) {
        let Some(d) = self.doc.as_ref() else { return };
        let start = d.tab_run.filter(|t| t.1 == d.anchor).map_or(d.anchor.1, |t| t.0);
        self.move_sel(0, dc, false, false);
        let d = self.doc.as_mut().unwrap();
        d.tab_run = Some((start.min(d.anchor.1), d.anchor));
    }

    /// Enter after typing: the next row, back in the column where Tab started.
    fn enter_move(&mut self, dr: isize) {
        let Some(d) = self.doc.as_mut() else { return };
        let back = d.tab_run.take().filter(|t| t.1 == d.anchor && dr > 0).map(|t| t.0);
        self.move_sel(dr, 0, false, false);
        if let Some(c) = back {
            let d = self.doc.as_mut().unwrap();
            let m = d.expand(Range::cell(d.anchor.0, c));
            d.select(m.r0, m.c0);
        }
    }

    /// Commits the edit when focus moved somewhere else (a toolbar button, another window…).
    fn edit_focus_check(&mut self, ctx: &egui::Context) {
        let Some(d) = self.doc.as_mut() else { return };
        let Some(e) = d.edit.as_ref() else { return };
        if e.focus_req || e.hold > 0 || !e.had_focus || matches!(d.drag, Some(Drag::Ref)) {
            return;
        }
        let focused = [d.cell_edit_id, d.bar_edit_id].iter().flatten().any(|id| ctx.memory(|m| m.has_focus(*id)));
        if !focused {
            let pressed_grid = ctx.input(|i| i.pointer.any_down()) && wants_ref(e);
            if pressed_grid {
                return;
            }
            self.commit_and_write();
        }
    }

    pub fn move_sel(&mut self, dr: isize, dc: isize, extend: bool, jump: bool) {
        let Some(d) = self.doc.as_mut() else { return };
        let (rows, cols) = d.dims();
        let from = if extend { d.head } else { d.anchor };
        // leave a merged cell from its far edge
        let m = d.expand(Range::cell(from.0, from.1));
        let mut r = from.0 as isize;
        let mut c = from.1 as isize;
        if !extend {
            if dr > 0 {
                r = m.r1 as isize - 1;
            }
            if dc > 0 {
                c = m.c1 as isize - 1;
            }
            if dr < 0 {
                r = m.r0 as isize;
            }
            if dc < 0 {
                c = m.c0 as isize;
            }
        }
        let g = d.grid();
        let blank = |r: isize, c: isize| g.is_none_or(|g| g.is_blank(r as usize, c as usize));
        let hidden = |r: isize, c: isize| g.is_some_and(|g| (dr != 0 && g.row_h(r as usize) == 0.0) || (dc != 0 && g.col_w(c as usize) == 0.0));
        let inside = |r: isize, c: isize| r >= 0 && c >= 0 && (r as usize) < rows && (c as usize) < cols;
        if jump {
            // Ctrl+arrow: to the edge of the current block of data, or the next block
            let (nr, nc) = (r + dr, c + dc);
            if !inside(nr, nc) {
            } else if !blank(r, c) && !blank(nr, nc) {
                while inside(r + dr, c + dc) && !blank(r + dr, c + dc) {
                    r += dr;
                    c += dc;
                }
            } else {
                r = nr;
                c = nc;
                while inside(r + dr, c + dc) && blank(r, c) {
                    r += dr;
                    c += dc;
                }
            }
        } else {
            r += dr;
            c += dc;
            while inside(r, c) && hidden(r, c) {
                r += dr;
                c += dc;
            }
        }
        let r = r.clamp(0, rows as isize - 1) as usize;
        let c = c.clamp(0, cols as isize - 1) as usize;
        if extend {
            d.head = (r, c);
        } else {
            d.one_range();
            d.anchor = (r, c);
            d.head = (r, c);
            // land on a merge's top-left
            let mm = d.expand(Range::cell(r, c));
            d.anchor = (mm.r0, mm.c0);
            d.head = d.anchor;
        }
        d.scroll_to_sel = true;
        d.list_open = None;
    }

    /// Shortcuts when the grid has the keyboard (no text box focused).
    fn grid_keys(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() || ctx.memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(ctx) {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        if d.edit.is_some() || d.list_open.is_some() || d.filter_menu.is_some() {
            return;
        }
        let rtl = d.cur().is_some_and(|s| s.rtl);
        let events: Vec<Event> = ctx.input(|i| i.events.clone());
        let mut consumed_text = false;
        let mut typed = false;
        // Alt+Shift shortcuts (borders, strikethrough): Windows also sends their character ("^", "%")
        let alt_key = events.iter().any(|e| matches!(e, Event::Key { pressed: true, modifiers: m, .. } if m.alt && !m.ctrl));
        for ev in events {
            match ev {
                Event::Text(_) if alt_key => {}
                Event::Text(t) if !consumed_text && t != " " && !t.chars().all(|c| c.is_control()) => {
                    consumed_text = true;
                    typed = true;
                    let d = self.doc.as_mut().unwrap();
                    start_edit(d, Some(t), true);
                }
                // fast typing: what came right after the first key belongs to the new text too
                Event::Text(t) if consumed_text => {
                    if let Some(e) = self.doc.as_mut().and_then(|d| d.edit.as_mut()) {
                        e.text.push_str(&t);
                    }
                }
                Event::Key { key: key @ (Key::Enter | Key::Tab), pressed: true, modifiers: m, .. } if consumed_text => {
                    consumed_text = false;
                    self.commit_and_write();
                    let dir = if m.shift { -1 } else { 1 };
                    if key == Key::Tab { self.tab_move(dir) } else { self.enter_move(dir) }
                }
                Event::Copy => self.copy(false),
                Event::Cut => self.copy(true),
                Event::Paste(t) => {
                    let shift = ctx.input(|i| i.modifiers.shift);
                    self.paste(&t, shift);
                }
                // typing has started: the other keys of this frame (spaces…) are part of the text
                Event::Key { .. } if consumed_text => {}
                Event::Key { key, pressed: true, modifiers: m, .. } => self.grid_key(key, m, rtl, ctx),
                _ => {}
            }
        }
        if typed {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(_))));
        }
    }

    fn grid_key(&mut self, key: Key, m: Modifiers, rtl: bool, ctx: &egui::Context) {
        let cmd = m.command;
        let lr = |dc: isize| if rtl { -dc } else { dc };
        match key {
            Key::ArrowUp => self.move_sel(-1, 0, m.shift, cmd),
            Key::ArrowDown if m.alt => {
                // Alt+↓ opens a dropdown cell's list (taken here, so the list doesn't move down too)
                ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowDown));
                if let Some(d) = self.doc.as_mut() {
                    let (r, c) = d.anchor;
                    if d.grid().and_then(|g| g.get(r, c)).and_then(|c| c.validation.as_ref()).is_some_and(|v| v.is_dropdown()) {
                        d.list_open = Some((r, c));
                    }
                }
            }
            Key::ArrowDown => self.move_sel(1, 0, m.shift, cmd),
            Key::ArrowLeft => self.move_sel(0, lr(-1), m.shift, cmd),
            Key::ArrowRight => self.move_sel(0, lr(1), m.shift, cmd),
            Key::Tab => self.tab_move(if m.shift { -1 } else { 1 }),
            Key::Enter if !cmd => {
                if let Some(d) = self.doc.as_mut() {
                    if m.shift {
                        self.move_sel(-1, 0, false, false);
                    } else {
                        start_edit(d, None, false);
                    }
                }
            }
            Key::F2 if m.shift => self.open_note_dialog(),
            Key::F2 => {
                if let Some(d) = self.doc.as_mut() {
                    start_edit(d, None, false);
                }
            }
            Key::F5 => self.reload(),
            Key::F11 if m.shift => self.add_sheet(),
            Key::Escape => {
                if let Some(d) = self.doc.as_mut() {
                    d.clip = None;
                }
            }
            Key::Backspace if cmd => {
                // Google: back to the active cell
                if let Some(d) = self.doc.as_mut() {
                    d.scroll_to_sel = true;
                }
            }
            Key::Delete | Key::Backspace => self.clear_values(),
            Key::Space if m.shift && !cmd => {
                if let Some(d) = self.doc.as_mut() {
                    let (_, cols) = d.dims();
                    d.anchor.1 = 0;
                    d.head.1 = cols - 1;
                }
            }
            Key::Space if cmd => {
                if let Some(d) = self.doc.as_mut() {
                    let (rows, _) = d.dims();
                    d.anchor.0 = 0;
                    d.head.0 = rows - 1;
                }
            }
            Key::Space => {
                // toggle checkboxes in the selection
                let Some(d) = self.doc.as_ref() else { return };
                let sheet = d.sheet;
                let Some(g) = d.grid() else { return };
                let is_box = |r: usize, c: usize| g.get(r, c).filter(|x| x.validation == Some(Validation::Checkbox));
                let ranges: Vec<Range> = d
                    .ranges()
                    .into_iter()
                    .map(|r| d.used_part(r))
                    .filter(|s| (s.r0..s.r1).any(|r| (s.c0..s.c1).any(|c| is_box(r, c).is_some())))
                    .collect();
                if !ranges.is_empty() {
                    let all = ranges.iter().all(|s| (s.r0..s.r1).all(|r| (s.c0..s.c1).all(|c| is_box(r, c).is_none_or(|x| x.checked()))));
                    let v = if all { "FALSE" } else { "TRUE" };
                    let redo = ranges
                        .iter()
                        .map(|s| {
                            let cell = |r, c| if is_box(r, c).is_some() { v.to_string() } else { g.get(r, c).map(|x| x.input.clone()).unwrap_or_default() };
                            ops::Op::Values { sheet, r0: s.r0, c0: s.c0, rows: (s.r0..s.r1).map(|r| (s.c0..s.c1).map(|c| cell(r, c)).collect()).collect() }
                        })
                        .collect();
                    let Some(undo) = self.restore_all(&ranges) else { return };
                    self.perform(redo, undo, false);
                } else if let Some(d) = self.doc.as_mut() {
                    start_edit(d, Some(" ".into()), true);
                }
            }
            Key::Home => {
                if let Some(d) = self.doc.as_mut() {
                    let r = if cmd { 0 } else { d.anchor.0 };
                    d.select(r, 0);
                }
            }
            Key::End => {
                if let Some(d) = self.doc.as_mut() {
                    let (ur, uc) = d.grid().map(|g| g.used()).unwrap_or((1, 1));
                    let r = if cmd { ur.max(1) - 1 } else { d.anchor.0 };
                    let c = if cmd { uc.max(1) - 1 } else { d.grid().and_then(|g| g.cells.get(r)).and_then(|row| row.iter().rposition(|x| !x.is_empty())).unwrap_or(0) };
                    d.select(r, c);
                }
            }
            Key::PageDown if cmd => self.cycle_sheet(1),
            Key::PageUp if cmd => self.cycle_sheet(-1),
            Key::PageDown | Key::PageUp => {
                let rows = self.doc.as_ref().map(|d| ((d.row_y.last().copied().unwrap_or(0.0) / d.row_y.len().max(1) as f32).max(1.0), d.dims().0)).unwrap_or((21.0, 1000));
                let page = (ctx.content_rect().height() / rows.0 / 1.5).max(5.0) as isize;
                self.move_sel(if key == Key::PageDown { page } else { -page }, 0, m.shift, false);
            }
            Key::Z if cmd && m.shift => self.undo(true),
            Key::Z if cmd => self.undo(false),
            Key::Y if cmd => self.undo(true),
            Key::A if cmd => {
                if let Some(d) = self.doc.as_mut() {
                    let (rows, cols) = d.dims();
                    d.anchor = (0, 0);
                    d.head = (rows - 1, cols - 1);
                }
            }
            Key::B if cmd => {
                let b = self.active_fmt().bold;
                self.format(FmtChange::Bold(!b));
            }
            Key::I if cmd => {
                let b = self.active_fmt().italic;
                self.format(FmtChange::Italic(!b));
            }
            Key::U if cmd => {
                let b = self.active_fmt().underline;
                self.format(FmtChange::Underline(!b));
            }
            Key::Num5 if m.alt && m.shift => {
                let b = self.active_fmt().strike;
                self.format(FmtChange::Strike(!b));
            }
            Key::Num7 if cmd && m.shift => self.borders("outer"),
            Key::Num1 if m.alt && m.shift && !cmd => self.borders("top"),
            Key::Num2 if m.alt && m.shift && !cmd => self.borders("right"),
            Key::Num3 if m.alt && m.shift && !cmd => self.borders("bottom"),
            Key::Num4 if m.alt && m.shift && !cmd => self.borders("left"),
            Key::Num6 if m.alt && m.shift && !cmd => self.borders("none"),
            Key::Num7 if m.alt && m.shift && !cmd => self.borders("outer"),
            Key::Num2 if cmd && m.shift => self.format(FmtChange::Number("TIME".into(), String::new())),
            Key::Num6 if cmd && m.shift => self.format(FmtChange::Number("SCIENTIFIC".into(), "0.00E+00".into())),
            Key::L if cmd && m.shift => self.format(FmtChange::HAlign(HAlign::Left)),
            Key::E if cmd && m.shift => self.format(FmtChange::HAlign(HAlign::Center)),
            Key::R if cmd && m.shift => self.format(FmtChange::HAlign(HAlign::Right)),
            Key::Num1 if cmd && m.shift => self.format(FmtChange::Number("NUMBER".into(), "#,##0.00".into())),
            Key::Num3 if cmd && m.shift => self.format(FmtChange::Number("DATE".into(), String::new())),
            Key::Num4 if cmd && m.shift => self.format(FmtChange::Number("CURRENCY".into(), String::new())),
            Key::Num5 if cmd && m.shift => self.format(FmtChange::Number("PERCENT".into(), "0.00%".into())),
            Key::Backslash if cmd => self.format(FmtChange::Clear),
            Key::V if cmd && m.alt => self.paste_format_only(),
            Key::D if cmd => self.fill(true),
            Key::R if cmd => self.fill(false),
            Key::F if cmd => self.open_find(),
            Key::O if cmd => self.close_book(),
            Key::Comma | Key::Period if cmd && m.shift => {
                let s = self.active_fmt().size;
                self.format(FmtChange::Size(next_size(s, key == Key::Period)));
            }
            Key::H if cmd => {
                self.modal = Some(Modal::Replace { find: String::new(), replace: String::new(), match_case: false, whole: false, formulas: false });
            }
            Key::K if cmd => self.open_link_dialog(),
            Key::S if cmd => {
                let msg = if self.demo { "Demo mode: nothing is saved." } else { "Every change is saved to Google Drive automatically." };
                self.notify(msg.into());
            }
            Key::Semicolon if cmd => self.insert_now(m.shift),
            Key::Backtick if cmd => {
                self.settings.show_formulas = !self.settings.show_formulas;
                self.settings.save();
            }
            Key::Slash if cmd => self.modal = Some(Modal::Help),
            Key::Slash if m.alt => self.modal = Some(Modal::Commands(String::new(), 0)),
            // Ctrl+Alt+= / Ctrl+Alt+−: insert / delete rows (columns when whole columns are selected)
            Key::Plus | Key::Equals | Key::Minus if cmd && m.alt => {
                let Some(d) = self.doc.as_ref() else { return };
                let s = d.sel();
                let cols = s.r0 == 0 && s.r1 >= d.dims().0 && !(s.c0 == 0 && s.c1 >= d.dims().1);
                if key == Key::Minus {
                    self.delete_dims(!cols);
                } else if cols {
                    self.insert_dim(false, s.c0, s.cols());
                } else {
                    self.insert_dim(true, s.r0, s.rows());
                }
            }
            Key::Plus | Key::Equals if cmd => self.settings.zoom = (self.settings.zoom + 0.1).min(2.0),
            Key::Minus if cmd => self.settings.zoom = (self.settings.zoom - 0.1).max(0.5),
            Key::Num0 if cmd => self.settings.zoom = 1.0,
            _ => {}
        }
    }

    fn cycle_sheet(&mut self, dir: isize) {
        let Some(d) = self.doc.as_ref() else { return };
        let vis: Vec<i64> = d.book.sheets.iter().filter(|s| !s.hidden).map(|s| s.id).collect();
        let Some(i) = vis.iter().position(|id| *id == d.sheet) else { return };
        let n = vis.len() as isize;
        let next = vis[((i as isize + dir).rem_euclid(n)) as usize];
        self.switch_sheet(next);
    }

    /// Ctrl+D / Ctrl+R.
    fn fill(&mut self, down: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let s = d.sel();
        let (src, dst) = if down {
            if s.rows() < 2 {
                if s.r0 == 0 {
                    return;
                }
                (Range { r0: s.r0 - 1, r1: s.r0, ..s }, Range { r0: s.r0 - 1, ..s })
            } else {
                (Range { r1: s.r0 + 1, ..s }, s)
            }
        } else if s.cols() < 2 {
            if s.c0 == 0 {
                return;
            }
            (Range { c0: s.c0 - 1, c1: s.c0, ..s }, Range { c0: s.c0 - 1, ..s })
        } else {
            (Range { c1: s.c0 + 1, ..s }, s)
        };
        self.autofill(src, dst, false);
    }
}
