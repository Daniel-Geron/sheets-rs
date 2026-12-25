//! Home screen: recent spreadsheets from Google Drive, search, create, open from a link.

use crate::app::{App, Modal, Msg, icon_button, logo};
use crate::config::HomeSort;
use crate::theme::{bold, font, icon};
use egui::{self, Align, Button, Color32, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, RichText, Sense, Stroke, vec2};

/// "Dec 7, 2026" / "3:15 PM" for today.
fn when(rfc: &str) -> String {
    use time::macros::format_description as fd;
    let Ok(t) = time::OffsetDateTime::parse(rfc, &time::format_description::well_known::Rfc3339) else { return String::new() };
    let t = local(t);
    let now = local(time::OffsetDateTime::now_utc());
    let s = if t.date() == now.date() {
        t.format(fd!("[hour repr:12 padding:none]:[minute] [period]"))
    } else if t.year() == now.year() {
        t.format(fd!("[month repr:short] [day padding:none]"))
    } else {
        t.format(fd!("[month repr:short] [day padding:none], [year]"))
    };
    s.unwrap_or_default()
}

/// A time in this PC's time zone (with the offset in force at that moment).
pub fn local(t: time::OffsetDateTime) -> time::OffsetDateTime {
    time::UtcOffset::local_offset_at(t).map_or(t, |o| t.to_offset(o))
}

/// Spreadsheet id from a docs.google.com link (or a bare id).
pub fn id_from_link(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(i) = s.find("/spreadsheets/d/") {
        let rest = &s[i + "/spreadsheets/d/".len()..];
        let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        return (id.len() > 20).then_some(id);
    }
    (s.len() > 20 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string())
}

/// Tab id from a link's `#gid=123` (or `?gid=`).
pub fn gid_from_link(s: &str) -> Option<i64> {
    let i = s.find("gid=")?;
    s[i + 4..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

impl App {
    /// Shown instead of the file list while a spreadsheet opens.
    pub fn opening_ui(&mut self, ui: &mut egui::Ui, id: &str) {
        let pal = self.pal;
        let name = self
            .home
            .files
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.name.clone())
            .or_else(|| match &self.settings.start {
                crate::config::StartWith::Book(x, t) if x == id => Some(t.clone()),
                _ => None,
            });
        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 60.0).max(0.0));
                ui.add(egui::Spinner::new().size(28.0).color(pal.dim));
                ui.add_space(14.0);
                let text = match name {
                    Some(n) => format!("Opening {n}…"),
                    None => "Opening spreadsheet…".into(),
                };
                crate::bidi::label(ui, RichText::new(text).font(font(15.0)).color(pal.text));
                ui.add_space(18.0);
                if ui.button("Cancel").clicked() {
                    self.opening = None;
                    self.files_if_needed();
                }
            });
        });
    }

    /// Arrow keys and Enter in the file list (also from the search box, once a file is picked).
    fn home_keys(&mut self, ctx: &egui::Context) {
        let focused = ctx.memory(|m| m.focused());
        let in_search = focused.is_some() && focused == self.home.search_id;
        if self.modal.is_some() || self.opening.is_some() || (focused.is_some() && !in_search) || egui::Popup::is_any_open(ctx) {
            return;
        }
        let n = self.home.files.len();
        let pressed = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let cur = self.home.picked.filter(|i| *i < n);
        let mut next = cur;
        if n > 0 {
            if pressed(Key::ArrowDown) {
                next = Some(cur.map_or(0, |i| (i + 1).min(n - 1)));
            }
            if pressed(Key::ArrowUp) {
                // up from the first file goes back to the search box
                next = cur.and_then(|i| i.checked_sub(1));
                if let (Some(0), Some(id)) = (cur, self.home.search_id) {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
            if !in_search {
                for (k, i) in [(Key::PageDown, cur.unwrap_or(0) + 8), (Key::PageUp, cur.unwrap_or(0).saturating_sub(8)), (Key::Home, 0), (Key::End, n - 1)] {
                    if pressed(k) {
                        next = Some(i.min(n - 1));
                    }
                }
            }
        }
        if next != cur {
            self.home.picked = next;
            self.home.show_picked = true;
            if let (true, Some(id), Some(_)) = (in_search, focused, next) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
        } else if let Some(i) = cur.filter(|_| !in_search)
            && pressed(Key::Enter) {
                let id = self.sorted_files()[i].id.clone();
                self.open_book(&id);
            }
    }

    /// The files in the order the list shows them.
    fn sorted_files(&self) -> Vec<crate::model::FileInfo> {
        let mut files = self.home.files.clone();
        // as you type: the listed files whose name has it (Enter searches all of Drive)
        let q = self.home.query.trim().to_lowercase();
        if !q.is_empty() && self.home.query != self.home.searched {
            files.retain(|f| f.name.to_lowercase().contains(&q));
        }
        if self.settings.home_sort == HomeSort::Name {
            files.sort_by_key(|f| f.name.to_lowercase());
        }
        files
    }

    pub fn home_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        self.home_keys(&ui.ctx().clone());
        egui::Panel::top("home_top")
            .frame(Frame::new().fill(pal.side).inner_margin(Margin { left: 16, right: 14, top: 8, bottom: 8 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    logo(ui, 34.0);
                    ui.label(RichText::new("Sheets").size(22.0).color(pal.text));
                    ui.add_space(24.0);
                    let w = (ui.available_width() - 160.0).clamp(160.0, 620.0);
                    let r = crate::bidi::text_edit(ui, &mut self.home.query, font(14.0), false, "home_search", |t| {
                        t.hint_text(format!("{}  Search", icon::SEARCH)).desired_width(w).margin(Margin::symmetric(14, 9))
                    });
                    self.home.search_id = Some(r.id);
                    if r.has_focus() {
                        self.home.picked = None;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.load_files();
                    }
                    if !self.home.searched.is_empty() && self.home.query.is_empty() && !r.has_focus() {
                        self.load_files();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, icon::SETTINGS, "Settings").clicked() {
                            self.modal = Some(Modal::Settings);
                        }
                        if icon_button(ui, icon::HELP, "Keyboard shortcuts").clicked() {
                            self.modal = Some(Modal::Help);
                        }
                        if !self.demo && icon_button(ui, icon::REFRESH, "Refresh").clicked() {
                            self.load_files();
                        }
                        if self.home.loading || self.opening.is_some() || self.busy > 0 {
                            ui.add(egui::Spinner::new().size(16.0).color(pal.dim));
                        }
                    });
                });
            });

        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.side).inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 14 })).show(ui, |ui| {
            Frame::new().fill(pal.bg).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(24)).show(ui, |ui| {
                let full = ui.available_rect_before_wrap();
                ui.set_min_size(full.size());
                let max_w = full.width().min(980.0);
                let col = egui::Rect::from_min_size(egui::pos2(full.center().x - max_w / 2.0, full.top()), vec2(max_w, full.height()));
                ui.scope_builder(egui::UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Min)), |ui| {
                    self.start_row(ui);
                    ui.add_space(18.0);
                    self.file_list(ui);
                });
            });
        });
    }

    fn start_row(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.label(RichText::new("Start a new spreadsheet").font(bold(15.0)).color(pal.text));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            // "Blank" tile
            let (rect, resp) = ui.allocate_exact_size(vec2(150.0, 112.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let p = ui.painter();
            p.rect(rect, 8.0, pal.cell_bg, Stroke::new(if resp.hovered() { 2.0 } else { 1.0 }, if resp.hovered() { pal.green } else { pal.line }), egui::StrokeKind::Inside);
            let plus = rect.center() - vec2(0.0, 10.0);
            for (a, b) in [(vec2(-14.0, 0.0), vec2(14.0, 0.0)), (vec2(0.0, -14.0), vec2(0.0, 14.0))] {
                p.line_segment([plus + a, plus + b], Stroke::new(4.0, pal.green));
            }
            p.text(rect.center_bottom() - vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, "Blank spreadsheet", font(13.0), pal.text);
            if resp.clicked() {
                self.create_book();
            }
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new("Open from a link").color(pal.dim));
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.home.link)
                            .hint_text("https://docs.google.com/spreadsheets/d/…")
                            .desired_width(360.0)
                            .margin(Margin::symmetric(10, 7)),
                    );
                    let go = ui.add_enabled(!self.home.link.trim().is_empty(), Button::new("Open"));
                    if go.clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        match id_from_link(&self.home.link) {
                            Some(id) => {
                                self.home.link.clear();
                                self.open_book(&id);
                            }
                            None => self.notify("That doesn't look like a Google Sheets link.".into()),
                        }
                    }
                });
            });
        });
    }

    pub fn create_book(&mut self) {
        if self.demo {
            self.notify("Creating spreadsheets needs a Google account (you're in demo mode).".into());
            return;
        }
        self.opening = Some(String::new());
        self.spawn(|api| {
            let r = api.create("Untitled spreadsheet");
            Msg::Created(r)
        });
        // open_book is called when Created arrives; it sets `opening` to the new id
    }

    fn file_list(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            let title = if self.home.searched.is_empty() { "Recent spreadsheets".to_string() } else { format!("Results for \"{}\"", self.home.searched) };
            ui.label(RichText::new(title).font(bold(15.0)).color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut sort = self.settings.home_sort;
                if ui.selectable_label(sort == HomeSort::Name, "A–Z").on_hover_text("Sort by name").clicked() {
                    sort = HomeSort::Name;
                }
                if ui.selectable_label(sort == HomeSort::Recent, "Recent").on_hover_text("Most recently opened or changed first").clicked() {
                    sort = HomeSort::Recent;
                }
                if sort != self.settings.home_sort {
                    self.home.picked = None;
                    self.settings.home_sort = sort;
                    self.settings.save();
                }
            });
        });
        ui.add_space(6.0);
        let files = self.sorted_files();
        if files.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                let msg = if self.home.loading || !self.home.loaded_once && !self.demo {
                    "Loading your spreadsheets…"
                } else if self.home.searched.is_empty() && self.home.query.trim().is_empty() {
                    "No spreadsheets yet. Create one above."
                } else {
                    "No spreadsheets match your search."
                };
                ui.label(RichText::new(msg).color(pal.dim));
            });
            return;
        }
        // header
        let row_h = 44.0;
        let w = ui.available_width();
        let cols = [w * 0.52, w * 0.22, w * 0.2];
        let (hr, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        let p = ui.painter();
        let mut x = hr.left() + 44.0;
        for (i, t) in ["Name", "Owner", "Last opened"].iter().enumerate() {
            p.text(egui::pos2(x, hr.center().y), egui::Align2::LEFT_CENTER, *t, font(12.5), pal.dim);
            x += cols[i] + if i == 0 { -44.0 } else { 0.0 };
        }
        p.line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, pal.line));

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, f) in files.into_iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                let p = ui.painter();
                if self.home.picked == Some(i) {
                    p.rect(rect, 8.0, pal.hover, Stroke::new(1.5, pal.sel), egui::StrokeKind::Inside);
                    if std::mem::take(&mut self.home.show_picked) {
                        resp.scroll_to_me(None);
                    }
                } else if resp.hovered() {
                    p.rect_filled(rect, 8.0, pal.hover);
                }
                let icon_r = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y), vec2(22.0, 22.0));
                draw_file_icon(p, icon_r);
                let name_w = cols[0] - 60.0;
                let g = crate::bidi::galley(p, &f.name, font(14.0), pal.text, name_w, 1);
                let gw = g.size().x;
                // Right-aligned (Hebrew) galleys are anchored at their right edge.
                let gx = rect.left() + 44.0 + if g.job.halign == egui::Align::RIGHT { gw } else { 0.0 };
                p.galley(egui::pos2(gx, rect.center().y - g.size().y / 2.0), g, pal.text);
                if f.starred {
                    p.text(egui::pos2(rect.left() + 44.0 + gw.min(name_w) + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, icon::STAR_FILLED, font(12.0), Color32::from_rgb(0xf9, 0xab, 0x00));
                }
                let owner = if f.owned_by_me { "me".to_string() } else { f.owner.clone() };
                let og = crate::bidi::galley(p, &owner, font(13.0), pal.dim, cols[1] - 12.0, 1);
                let ox = rect.left() + cols[0];
                p.galley(egui::pos2(crate::bidi::draw_x(&og, ox, ox + og.size().x), rect.center().y - og.size().y / 2.0), og, pal.dim);
                let t = f.viewed.as_deref().map(when).unwrap_or_else(|| when(&f.modified));
                p.text(egui::pos2(rect.left() + cols[0] + cols[1], rect.center().y), egui::Align2::LEFT_CENTER, t, font(13.0), pal.dim);
                if resp.clicked() {
                    self.open_book(&f.id);
                }
                let f2 = f.clone();
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    if ui.button(format!("{}  Open", icon::OPEN)).clicked() {
                        self.open_book(&f2.id);
                        ui.close();
                    }
                    if ui.button(format!("{}  Open in browser", icon::LINK)).clicked() {
                        let _ = open::that_detached(format!("https://docs.google.com/spreadsheets/d/{}/edit", f2.id));
                        ui.close();
                    }
                    if ui.button(format!("{}  Create desktop shortcut", icon::PIN)).clicked() {
                        match crate::extensions::create_shortcut(&f2.id, &f2.name) {
                            Ok(m) | Err(m) => self.notify(m),
                        }
                        ui.close();
                    }
                    let is_start = matches!(&self.settings.start, crate::config::StartWith::Book(x, _) if *x == f2.id);
                    let label = if is_start { "Don't open when the app starts" } else { "Open when the app starts" };
                    if ui.button(format!("{}  {label}", icon::HOME)).clicked() {
                        self.settings.start = if is_start { crate::config::StartWith::Home } else { crate::config::StartWith::Book(f2.id.clone(), f2.name.clone()) };
                        self.settings.save();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(format!("{}  Rename", icon::EDIT)).clicked() {
                        self.modal = Some(Modal::RenameFile(f2.id.clone(), f2.name.clone()));
                        ui.close();
                    }
                    if ui.button(format!("{}  Make a copy", icon::COPY)).clicked() {
                        let (id, name) = (f2.id.clone(), format!("Copy of {}", f2.name));
                        self.spawn(move |api| Msg::FileDone(api.copy_file(&id, &name).map(|c| format!("Created \"{}\".", c.name)), None));
                        ui.close();
                    }
                    let star = if f2.starred { "Remove from starred" } else { "Add to starred" };
                    if ui.button(format!("{}  {star}", icon::STAR)).clicked() {
                        let (id, on) = (f2.id.clone(), !f2.starred);
                        if let Some(x) = self.home.files.iter_mut().find(|x| x.id == id) {
                            x.starred = on;
                        }
                        self.spawn(move |api| Msg::FileDone(api.star_file(&id, on).map(|_| if on { "Starred.".into() } else { "Removed from starred.".into() }), None));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(format!("{}  Move to trash", icon::DELETE)).clicked() {
                        self.modal = Some(Modal::TrashFile(f2.id.clone(), f2.name.clone()));
                        ui.close();
                    }
                });
            }
        });
    }
}

pub fn draw_file_icon(p: &egui::Painter, r: egui::Rect) {
    let green = Color32::from_rgb(0x18, 0x80, 0x38);
    let body = egui::Rect::from_min_max(egui::pos2(r.left() + r.width() * 0.14, r.top()), egui::pos2(r.right() - r.width() * 0.14, r.bottom()));
    p.rect_filled(body, 2.0, green);
    let t = egui::Rect::from_min_max(
        egui::pos2(body.left() + body.width() * 0.2, body.top() + body.height() * 0.42),
        egui::pos2(body.right() - body.width() * 0.2, body.bottom() - body.height() * 0.14),
    );
    p.rect_filled(t, 0.0, Color32::WHITE);
    let s = Stroke::new(1.0, green);
    p.line_segment([egui::pos2(t.center().x, t.top()), egui::pos2(t.center().x, t.bottom())], s);
    for k in 1..3 {
        let y = t.top() + t.height() * k as f32 / 3.0;
        p.line_segment([egui::pos2(t.left(), y), egui::pos2(t.right(), y)], s);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        // mid-month, so no time zone moves it to another month
        assert_eq!(super::when("2020-01-15T12:00:00Z"), "Jan 15, 2020");
        assert_eq!(super::when("not a date"), "");
        let now = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap();
        let today = super::when(&now);
        assert!(today.ends_with("AM") || today.ends_with("PM"), "{today}");
    }

    #[test]
    fn links() {
        let id = "1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcd";
        assert_eq!(super::id_from_link(&format!("https://docs.google.com/spreadsheets/d/{id}/edit#gid=0")).as_deref(), Some(id));
        assert_eq!(super::id_from_link(id).as_deref(), Some(id));
        assert_eq!(super::id_from_link("https://example.com"), None);
        assert_eq!(super::gid_from_link(&format!("https://docs.google.com/spreadsheets/d/{id}/edit#gid=12345")), Some(12345));
        assert_eq!(super::gid_from_link(id), None);
    }
}
