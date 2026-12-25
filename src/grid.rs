//! The spreadsheet grid: drawing (formats, merges, borders, frozen panes, right-to-left sheets),
//! mouse interaction (select, resize, fill handle, references while typing a formula) and the
//! in-cell editor.

use crate::app::{App, Doc, Drag, Edit, EditFocus, MenuAt, Modal, commit_edit};
use crate::bidi;
use crate::model::*;
use crate::ops::FmtChange;
use crate::theme::{Pal, bold, font, icon, luma, on_color};
use egui::text::LayoutJob;
use egui::{self, Align, Align2, Color32, CursorIcon, Id, Painter, Rect, Sense, Shape, Stroke, StrokeKind, TextFormat, pos2, vec2};

/// Screen geometry of the visible sheet.
pub struct G {
    /// cell area (without headers)
    pub body: Rect,
    pub hw: f32,
    pub hh: f32,
    pub col_x: Vec<f32>,
    pub row_y: Vec<f32>,
    pub fc: usize,
    pub fr: usize,
    pub fx: f32,
    pub fy: f32,
    pub sx: f32,
    pub sy: f32,
    pub rtl: bool,
    pub rows: usize,
    pub cols: usize,
    pub z: f32,
}

impl G {
    fn mirror(&self, x: f32) -> f32 {
        if self.rtl { self.body.left() + self.body.right() - x } else { x }
    }
    /// Screen x-extent of column `c` (left, right).
    pub fn xs(&self, c: usize, scrolled: bool) -> (f32, f32) {
        let off = if scrolled { self.sx } else { 0.0 };
        let a = self.body.left() + self.col_x[c] - off;
        let b = self.body.left() + self.col_x[c + 1] - off;
        if self.rtl { (self.mirror(b), self.mirror(a)) } else { (a, b) }
    }
    pub fn ys(&self, r: usize, scrolled: bool) -> (f32, f32) {
        let off = if scrolled { self.sy } else { 0.0 };
        (self.body.top() + self.row_y[r] - off, self.body.top() + self.row_y[r + 1] - off)
    }
    pub fn range_rect(&self, g: &Range, sx: bool, sy: bool) -> Rect {
        let (a, b) = self.xs(g.c0, sx);
        let (c, d) = self.xs(g.c1 - 1, sx);
        let (t, _) = self.ys(g.r0, sy);
        let (_, bot) = self.ys(g.r1 - 1, sy);
        Rect::from_min_max(pos2(a.min(c), t), pos2(b.max(d), bot))
    }
    pub fn cell_rect(&self, r: usize, c: usize) -> Rect {
        self.range_rect(&Range::cell(r, c), c >= self.fc, r >= self.fr)
    }
    /// Screen x-band of the frozen (false) or scrolling (true) columns.
    pub fn qx(&self, scrolled: bool) -> (f32, f32) {
        let l = self.body.left();
        let (a, b) = if scrolled { (l + self.fx, self.body.right()) } else { (l, l + self.fx) };
        if self.rtl { (self.mirror(b), self.mirror(a)) } else { (a, b) }
    }
    pub fn qy(&self, scrolled: bool) -> (f32, f32) {
        let t = self.body.top();
        if scrolled { (t + self.fy, self.body.bottom()) } else { (t, t + self.fy) }
    }
    fn col_of(&self, content: f32) -> usize {
        self.col_x.partition_point(|v| *v <= content).saturating_sub(1).min(self.cols - 1)
    }
    fn row_of(&self, content: f32) -> usize {
        self.row_y.partition_point(|v| *v <= content).saturating_sub(1).min(self.rows - 1)
    }
    /// Column under a screen x (clamped to the sheet).
    pub fn col_at(&self, x: f32) -> usize {
        let lx = self.mirror(x) - self.body.left();
        let content = if lx < self.fx { lx } else { lx + self.sx };
        let mut c = self.col_of(content.max(0.0));
        // skip hidden columns
        while c + 1 < self.cols && self.col_x[c + 1] - self.col_x[c] <= 0.0 {
            c += 1;
        }
        c
    }
    pub fn row_at(&self, y: f32) -> usize {
        let ly = y - self.body.top();
        let content = if ly < self.fy { ly } else { ly + self.sy };
        let mut r = self.row_of(content.max(0.0));
        while r + 1 < self.rows && self.row_y[r + 1] - self.row_y[r] <= 0.0 {
            r += 1;
        }
        r
    }
    pub fn vis_cols(&self, scrolled: bool) -> std::ops::Range<usize> {
        if !scrolled {
            return 0..self.fc;
        }
        let w = self.body.width();
        let first = self.col_x.partition_point(|v| *v <= self.fx + self.sx).saturating_sub(1).max(self.fc);
        let last = self.col_x.partition_point(|v| *v < self.sx + w).min(self.cols);
        first..last.max(first)
    }
    pub fn vis_rows(&self, scrolled: bool) -> std::ops::Range<usize> {
        if !scrolled {
            return 0..self.fr;
        }
        let h = self.body.height();
        let first = self.row_y.partition_point(|v| *v <= self.fy + self.sy).saturating_sub(1).max(self.fr);
        let last = self.row_y.partition_point(|v| *v < self.sy + h).min(self.rows);
        first..last.max(first)
    }
    /// The scrollbars' tracks (vertical, horizontal), where there's anything to scroll.
    fn tracks(&self) -> (Option<Rect>, Option<Rect>) {
        let max = self.max_scroll();
        let b = self.body;
        let v = (max.y > 0.0).then(|| {
            let (x0, x1) = if self.rtl { (b.left(), b.left() + BAR) } else { (b.right() - BAR, b.right()) };
            Rect::from_min_max(pos2(x0, b.top() + self.fy), pos2(x1, b.bottom()))
        });
        let h = (max.x > 0.0).then(|| {
            let (x0, x1) = self.qx(true);
            Rect::from_min_max(pos2(x0, b.bottom() - BAR), pos2(x1, b.bottom()))
        });
        (v, h)
    }
    fn on_bar(&self, p: egui::Pos2) -> bool {
        let (v, h) = self.tracks();
        [v, h].iter().flatten().any(|r| r.contains(p))
    }
    pub fn max_scroll(&self) -> egui::Vec2 {
        vec2(
            (self.col_x[self.cols] - self.body.width() + 24.0).max(0.0),
            (self.row_y[self.rows] - self.body.height() + 64.0).max(0.0),
        )
    }
}

/// Where to scroll while the mouse is held on a scrollbar's track: one page right away, then more
/// after a moment, like other Windows apps. `paging` is (next page at, already paged).
fn page_to(ui: &egui::Ui, track: &egui::Response, paging: &mut (f64, bool)) -> Option<egui::Pos2> {
    let held = track.is_pointer_button_down_on();
    let (now, pos) = ui.input(|i| (i.time, i.pointer.interact_pos()));
    let click = track.clicked() && !paging.1; // pressed and released within one frame
    if !held {
        if track.clicked() || track.drag_stopped() {
            paging.1 = false;
        }
        return if click { pos } else { None };
    }
    if paging.1 && now < paging.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(paging.0 - now));
        return None;
    }
    let wait = if paging.1 { 0.06 } else { 0.4 };
    *paging = (now + wait, true);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
    pos
}

/// Thickness of the scrollbars.
const BAR: f32 = 9.0;

pub fn pad(z: f32) -> f32 {
    3.0 * z
}

pub fn cell_font_px(f: Option<&Fmt>, z: f32) -> f32 {
    f.map(|f| f.size).unwrap_or(10.0) * 4.0 / 3.0 * z
}

/// Effective horizontal alignment.
fn halign(cell: &Cell, rtl_sheet: bool) -> HAlign {
    if let Some(a) = cell.fmt.as_ref().and_then(|f| f.halign) {
        return a;
    }
    if cell.validation == Some(Validation::Checkbox) {
        return HAlign::Center;
    }
    match (cell.kind, rtl_sheet) {
        (Kind::Bool, _) => HAlign::Center,
        // a right-to-left sheet starts text on the right and numbers on the left
        (Kind::Number, true) => HAlign::Left,
        (Kind::Number, false) => HAlign::Right,
        (_, true) => HAlign::Right,
        _ if bidi::starts_rtl(&cell.shown) => HAlign::Right,
        _ => HAlign::Left,
    }
}

fn link_color(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(0x8a, 0xb4, 0xf8) } else { Color32::from_rgb(0x11, 0x55, 0xcc) }
}

/// The color behind a cell (its own fill or its table row's), as the app's theme shows it.
/// None is an empty cell's background.
fn back(g: &Grid, r: usize, c: usize, pal: &Pal) -> Option<Color32> {
    let own = g.get(r, c).and_then(|x| x.fmt.as_ref()).and_then(|f| f.bg);
    let of_table = |bg: Color32| {
        g.bands.iter().any(|b| b.range.contains(r, c) && [b.header, b.first, b.second, b.footer].contains(&Some(bg)))
    };
    match own {
        // Google reports table row colors as the cell's fill too
        Some(bg) if of_table(bg) => pal.band(bg),
        Some(bg) => Some(bg),
        None => g.band_color(r, c).and_then(|b| pal.band(b)),
    }
}

/// How a cell's own text colors adapt to what is behind them.
#[derive(Clone, Copy, Default)]
struct Tone {
    /// The background is dark: use light link colors.
    dark: bool,
    /// Dark gray text would vanish here: show it in this color.
    lift: Option<Color32>,
}

impl Tone {
    fn of(bg: Option<Color32>, pal: &Pal) -> Self {
        let lift = pal.dark && bg.is_none_or(|b| luma(b) < 60.0);
        Tone { dark: bg.map_or(pal.dark, |b| luma(b) <= 175.0), lift: lift.then_some(pal.text) }
    }

    fn apply(self, c: Color32) -> Color32 {
        let spread = c.r().max(c.g()).max(c.b()) - c.r().min(c.g()).min(c.b());
        self.lift.filter(|_| luma(c) < 110.0 && spread < 40).unwrap_or(c)
    }
}

fn text_color(cell: &Cell, pal: &Pal, bg: Option<Color32>) -> Color32 {
    let f = cell.fmt.as_deref();
    // rich text colors its own links
    if cell.link.is_some() && cell.runs.is_none() && f.and_then(|f| f.fg).is_none() {
        return link_color(Tone::of(bg, pal).dark);
    }
    if let Some(c) = f.and_then(|f| f.fg) {
        return Tone::of(bg, pal).apply(c);
    }
    match bg {
        Some(bg) if !pal.dark || luma(bg) >= 60.0 => on_color(bg),
        _ => pal.text,
    }
}

/// Lays out a cell's text.
/// The size a cell's content needs at 100 % zoom (text plus padding, dropdown arrow included).
/// Wrapped text is measured `width` wide; pass f32::INFINITY for its unwrapped width.
pub fn content_size(p: &Painter, cell: &Cell, formulas: bool, width: f32) -> egui::Vec2 {
    let pad_y = DEFAULT_ROW_H - cell_galley(p, "Ag", &Cell::default(), Color32::BLACK, 1.0, f32::INFINITY, Tone::default()).size().y;
    measure(p, cell, formulas, width, pad_y.max(2.0))
}

/// Widest an automatically stretched column gets; longer text overflows or wraps as usual.
const MAX_AUTO_W: f32 = 600.0;

/// What every cell of a tab needs, for auto fit. Columns grow for text that overflows (not for
/// wrapped or clipped cells); rows grow for wrapped, multi-line and large text, measured at the
/// columns' on-screen widths. Merged cells are left out. `cache` remembers measured cells by content.
pub fn compute_fit(p: &Painter, g: &Grid, formulas: bool, fixed_col: impl Fn(usize) -> bool, cache: &mut std::collections::HashMap<u64, egui::Vec2>) -> Fit {
    use std::hash::{Hash, Hasher};
    let pad_y = (DEFAULT_ROW_H - cell_galley(p, "Ag", &Cell::default(), Color32::BLACK, 1.0, f32::INFINITY, Tone::default()).size().y).max(2.0);
    if cache.len() > 200_000 {
        cache.clear();
    }
    let mut merged = std::collections::HashSet::new();
    for m in &g.merges {
        for r in m.r0..m.r1.min(m.r0 + 500) {
            for c in m.c0..m.c1.min(m.c0 + 100) {
                merged.insert((r, c));
            }
        }
    }
    let mut size = |cell: &Cell, width: f32| -> egui::Vec2 {
        if cell.runs.is_some() {
            return measure(p, cell, formulas, width, pad_y);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let text = if formulas && !cell.input.is_empty() { &cell.input } else { &cell.shown };
        text.hash(&mut h);
        width.to_bits().hash(&mut h);
        cell.link.is_some().hash(&mut h);
        match &cell.validation {
            Some(Validation::Checkbox) => 1u8,
            Some(v) if v.is_dropdown() => 2,
            _ => 0,
        }
        .hash(&mut h);
        if let Some(f) = cell.fmt.as_deref() {
            (f.size.to_bits(), f.bold, f.italic, f.wrap as u8, &f.family).hash(&mut h);
        }
        *cache.entry(h.finish()).or_insert_with(|| measure(p, cell, formulas, width, pad_y))
    };
    let cols = g.cells.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut w = vec![0.0f32; cols];
    for (r, row) in g.cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if cell.shown.is_empty() && cell.input.is_empty() || merged.contains(&(r, c)) {
                continue;
            }
            if cell.fmt.as_deref().is_some_and(|f| f.wrap != Wrap::Overflow) {
                continue;
            }
            let button = g.filter.as_ref().is_some_and(|f| f.range.r0 == r && f.range.c0 <= c && c < f.range.c1);
            let x = size(cell, f32::INFINITY).x + if button { 22.0 } else { 0.0 };
            w[c] = w[c].max(x.min(MAX_AUTO_W).ceil());
        }
    }
    let shown_w = |c: usize| {
        let saved = g.col_w(c);
        if saved == 0.0 || fixed_col(c) { saved } else { saved.max(w.get(c).copied().unwrap_or(0.0)) }
    };
    let mut h = vec![0.0f32; g.cells.len()];
    for (r, row) in g.cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if cell.shown.is_empty() && cell.input.is_empty() || merged.contains(&(r, c)) {
                continue;
            }
            let wrap = cell.fmt.as_deref().is_some_and(|f| f.wrap == Wrap::Wrap);
            let y = size(cell, if wrap { shown_w(c) } else { f32::INFINITY }).y;
            h[r] = h[r].max(y.min(2000.0).ceil());
        }
    }
    Fit { w, h, formulas }
}

fn measure(p: &Painter, cell: &Cell, formulas: bool, width: f32, pad_y: f32) -> egui::Vec2 {
    if cell.validation == Some(Validation::Checkbox) && !formulas {
        return vec2(24.0, DEFAULT_ROW_H);
    }
    let text = if formulas && !cell.input.is_empty() { cell.input.as_str() } else { cell.shown.as_str() };
    if text.is_empty() {
        return egui::Vec2::ZERO;
    }
    let arrow_w = if cell.validation.as_ref().is_some_and(|v| v.is_dropdown()) { 16.0 } else { 0.0 };
    let g = cell_galley(p, text, cell, Color32::BLACK, 1.0, width - 2.0 * pad(1.0) - arrow_w, Tone::default());
    // pad_y: whatever makes one line of the default 10 pt text exactly a default row
    vec2(g.size().x + 2.0 * pad(1.0) + arrow_w + 4.0, g.size().y + pad_y)
}

fn cell_galley(p: &Painter, text: &str, cell: &Cell, color: Color32, z: f32, width: f32, tone: Tone) -> std::sync::Arc<egui::Galley> {
    let f = cell.fmt.as_deref();
    let px = cell_font_px(f, z);
    let family = f.map(|f| f.family.as_str()).unwrap_or("");
    let fid = crate::theme::cell_font(family, f.is_some_and(|f| f.bold), px);
    let mut tf = TextFormat::simple(fid, color);
    if let Some(f) = f {
        tf.italics = f.italic;
        if f.strike {
            tf.strikethrough = Stroke::new((z).max(1.0), color);
        }
        if f.underline {
            tf.underline = Stroke::new((z).max(1.0), color);
        }
    }
    if cell.link.is_some() && cell.runs.is_none() {
        tf.underline = Stroke::new((z).max(1.0), color);
    }
    let wrap = f.is_some_and(|f| f.wrap == Wrap::Wrap);
    // rich text (left-to-right only; mixed-direction text falls back to one format)
    if let Some(runs) = cell.runs.as_deref().filter(|_| text == cell.shown && !bidi::has_rtl(text)) {
        let base_bold = f.is_some_and(|f| f.bold);
        let base_px = px;
        let mut job = LayoutJob::default();
        let spans = runs.spans(text);
        let first = spans.first().map(|s| s.0.start).unwrap_or(text.len());
        if first > 0 {
            job.append(&text[..first], 0.0, tf.clone());
        }
        for (range, run) in spans {
            let size = run.size.map(|s| s * 4.0 / 3.0 * z).unwrap_or(base_px);
            let mut t = tf.clone();
            t.font_id = crate::theme::cell_font(run.family.as_deref().unwrap_or(family), run.bold.unwrap_or(base_bold), size);
            if let Some(i) = run.italic {
                t.italics = i;
            }
            let c = run.color.map(|c| tone.apply(c)).or(run.link.as_ref().map(|_| link_color(tone.dark))).unwrap_or(color);
            t.color = c;
            let line = Stroke::new(z.max(1.0), c);
            t.underline = if run.underline.unwrap_or(f.is_some_and(|f| f.underline)) || run.link.is_some() { line } else { Stroke::NONE };
            t.strikethrough = if run.strike.unwrap_or(f.is_some_and(|f| f.strike)) { line } else { Stroke::NONE };
            job.append(&text[range], 0.0, t);
        }
        if wrap {
            job.wrap = egui::text::TextWrapping { max_width: width.max(4.0), max_rows: 200, break_anywhere: false, overflow_character: Some('…') };
        } else {
            job.wrap.max_width = f32::INFINITY;
        }
        return p.layout_job(job);
    }
    let job: LayoutJob = if wrap {
        bidi::job(p, text, tf, width.max(4.0), 200)
    } else {
        let mut j = bidi::job(p, text, tf, f32::INFINITY, 200);
        j.wrap.max_width = f32::INFINITY;
        j
    };
    p.layout_job(job)
}

impl App {
    /// The grid, filling `rect`.
    pub fn grid_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let pal = self.pal;
        let z = self.settings.zoom;
        let show_formulas = self.settings.show_formulas;
        let resp = ui.interact(rect, Id::unique("grid"), Sense::click_and_drag());

        // ---------------- auto fit (what the text needs), worked out again after any change
        let auto = self.settings.auto_fit;
        crate::visuals::set_web_images(self.settings.web_images);
        if let Some(d) = self.doc.as_mut() {
            let sheet_id = d.sheet;
            let fixed = &d.fixed;
            if let Some(g) = d.book.sheet_mut(sheet_id).and_then(|s| s.grid.as_mut()) {
                if !auto {
                    g.fit = None;
                } else if g.fit.as_ref().is_none_or(|f| f.formulas != show_formulas) {
                    let fit = compute_fit(ui.painter(), g, show_formulas, |c| fixed.contains(&(sheet_id, false, c)), &mut self.measure_cache);
                    g.fit = Some(fit);
                }
            }
        }

        // ---------------- geometry
        let Some(d) = self.doc.as_mut() else { return };
        let sheet_id = d.sheet;
        let mut col_x = std::mem::take(&mut d.col_x);
        let mut row_y = std::mem::take(&mut d.row_y);
        let Some(sheet) = d.book.sheet(d.sheet) else { return };
        let (rows, cols) = (sheet.rows.max(1), sheet.cols.max(1));
        let (fr, fc) = (sheet.frozen_rows.min(rows), sheet.frozen_cols.min(cols));
        let rtl = sheet.rtl;
        let hide_grid = sheet.hide_grid;
        let not_grid = sheet.kind != "GRID";
        let has_grid = sheet.grid.is_some();
        col_x.clear();
        row_y.clear();
        {
            let g = sheet.grid.as_ref();
            let mut x = 0.0;
            col_x.push(0.0);
            for c in 0..cols {
                x += g.map(|g| g.shown_col_w(c, d.fixed.contains(&(sheet_id, false, c)))).unwrap_or(DEFAULT_COL_W) * z;
                col_x.push(x);
            }
            let mut y = 0.0;
            row_y.push(0.0);
            for r in 0..rows {
                y += g.map(|g| g.shown_row_h(r, d.fixed.contains(&(sheet_id, true, r)))).unwrap_or(DEFAULT_ROW_H) * z;
                row_y.push(y);
            }
        }
        let digits = format!("{}", rows).len().max(3) as f32;
        let hw = (12.0 + digits * 8.0) * z.max(0.8);
        let hh = 24.0 * z.max(0.8);
        let body = if rtl {
            Rect::from_min_max(pos2(rect.left(), rect.top() + hh), pos2(rect.right() - hw, rect.bottom()))
        } else {
            Rect::from_min_max(pos2(rect.left() + hw, rect.top() + hh), rect.max)
        };
        let mut geo = G {
            body,
            hw,
            hh,
            fx: col_x[fc],
            fy: row_y[fr],
            col_x,
            row_y,
            fc,
            fr,
            sx: d.scroll.x,
            sy: d.scroll.y,
            rtl,
            rows,
            cols,
            z,
        };

        // ---------------- scrolling & zoom
        if resp.hovered() || resp.contains_pointer() {
            let (delta, zoom, ctrl) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.command));
            if ctrl && zoom != 1.0 {
                self.settings.zoom = (self.settings.zoom * zoom).clamp(0.5, 2.0);
            } else if delta != egui::Vec2::ZERO {
                let dx = if rtl { delta.x } else { -delta.x };
                geo.sx += dx;
                geo.sy -= delta.y;
            }
        }
        let d = self.doc.as_mut().unwrap();
        if d.scroll_to_sel {
            d.scroll_to_sel = false;
            let (mut r, mut c) = d.head;
            // whole columns / rows selected: stay at their start instead of jumping to the far end
            let s = d.sel();
            if s.r0 == 0 && s.r1 >= rows {
                r = d.anchor.0;
            }
            if s.c0 == 0 && s.c1 >= cols {
                c = d.anchor.1;
            }
            if c >= fc && c < cols {
                let (l, rr) = (geo.col_x[c], geo.col_x[c + 1]);
                let view = geo.body.width();
                if l - geo.sx < geo.fx {
                    geo.sx = l - geo.fx;
                } else if rr - geo.sx > view {
                    geo.sx = rr - view;
                }
            }
            if r >= fr && r < rows {
                let (t, b) = (geo.row_y[r], geo.row_y[r + 1]);
                let view = geo.body.height();
                if t - geo.sy < geo.fy {
                    geo.sy = t - geo.fy;
                } else if b - geo.sy > view {
                    geo.sy = b - view;
                }
            }
        }
        let max = geo.max_scroll();
        geo.sx = geo.sx.clamp(0.0, max.x);
        geo.sy = geo.sy.clamp(0.0, max.y);
        d.scroll = vec2(geo.sx, geo.sy);

        if not_grid {
            ui.painter().rect_filled(rect, 0.0, pal.cell_bg);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "This tab is a chart or other object. Open the spreadsheet in your browser to see it.", font(14.0), pal.dim);
            self.put_back(geo);
            return;
        }

        // ---------------- mouse
        self.grid_pointer(ui, &resp, &geo);

        // ---------------- draw
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, pal.cell_bg);
        let d = self.doc.as_ref().unwrap();
        let sel = d.sel();
        let editing = d.edit.as_ref().filter(|e| e.sheet == d.sheet).map(|e| (e.r, e.c));
        if let Some(g) = d.grid() {
            for sy in [true, false] {
                for sx in [true, false] {
                    let (x0, x1) = geo.qx(sx);
                    let (y0, y1) = geo.qy(sy);
                    if x1 <= x0 || y1 <= y0 {
                        continue;
                    }
                    let clip = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
                    let qp = p.with_clip_rect(clip);
                    draw_cells(&qp, &geo, g, sx, sy, &pal, hide_grid, show_formulas, editing);
                    crate::filter::draw_buttons(&qp, &geo, g, sx, sy, &pal);
                    draw_selection(&qp, &geo, d, sel, sx, sy, &pal);
                }
            }
        }
        draw_headers(&p, &geo, d, &pal);
        if let (Some(Drag::MoveDims { rows, a, b, .. }), Some(dest)) = (d.drag, d.move_line) {
            let ok = !(a..=b).contains(&dest);
            let line = Stroke::new(3.0, if ok { pal.sel } else { pal.dim });
            if rows {
                let y = if dest < geo.rows { geo.ys(dest, dest >= geo.fr).0 } else { geo.ys(geo.rows - 1, true).1 };
                p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], line);
            } else {
                let x = if dest < geo.cols {
                    let (l, r) = geo.xs(dest, dest >= geo.fc);
                    if geo.rtl { r } else { l }
                } else {
                    let (l, r) = geo.xs(geo.cols - 1, true);
                    if geo.rtl { l } else { r }
                };
                p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], line);
            }
        }
        // freeze lines
        let freeze = Stroke::new(3.0 * z.max(0.7), if pal.dark { Color32::from_gray(90) } else { Color32::from_gray(196) });
        if fr > 0 {
            let y = geo.body.top() + geo.fy;
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], freeze);
        }
        if fc > 0 {
            let x = geo.mirror(geo.body.left() + geo.fx);
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], freeze);
        }
        if !has_grid {
            let c = rect.center();
            p.rect_filled(Rect::from_center_size(c, vec2(150.0, 44.0)), 8.0, pal.bg);
            p.text(c, Align2::CENTER_CENTER, "Loading…", font(14.0), pal.dim);
        }
        self.add_rows_button(ui, &geo);
        self.scrollbars(ui, &geo);
        self.cell_editor(ui, &geo);
        self.cell_popups(ui, &geo);
        self.filter_popup(ui, &geo);
        self.context_menu(&resp);
        self.put_back(geo);
    }

    fn put_back(&mut self, geo: G) {
        if let Some(d) = self.doc.as_mut() {
            d.col_x = geo.col_x;
            d.row_y = geo.row_y;
        }
    }

    fn add_rows_button(&mut self, ui: &mut egui::Ui, geo: &G) {
        let y = geo.body.top() + geo.row_y[geo.rows] - geo.sy;
        if y + 44.0 < geo.body.top() || y > geo.body.bottom() || self.doc.as_ref().is_none_or(|d| d.grid().is_none()) {
            return;
        }
        let pal = self.pal;
        let r = Rect::from_min_size(pos2(geo.mirror(geo.body.left() + 12.0) - if geo.rtl { 230.0 } else { 0.0 }, y + 12.0), vec2(230.0, 30.0));
        let resp = ui.put(r, egui::Button::new(egui::RichText::new("Add 1000 more rows at the bottom").size(13.0)).fill(pal.bg).stroke(Stroke::new(1.0, pal.line)));
        if resp.clicked() {
            let Some(d) = self.doc.as_ref() else { return };
            let (rows, _) = d.dims();
            let sheet = d.sheet;
            let op = crate::ops::Op::Batch {
                requests: vec![serde_json::json!({"appendDimension": {"sheetId": sheet, "dimension": "ROWS", "length": 1000}})],
                local: crate::ops::Local::InsertRows(sheet, rows, 1000),
            };
            self.perform(vec![op], vec![crate::ops::delete_dim(sheet, true, rows, 1000)], false);
        }
    }

    fn scrollbars(&mut self, ui: &mut egui::Ui, geo: &G) {
        let pal = self.pal;
        let max = geo.max_scroll();
        let (vtrack, htrack) = geo.tracks();
        let paging = &mut self.paging;
        let Some(d) = self.doc.as_mut() else { return };
        let thick = BAR;
        let col = if pal.dark { Color32::from_gray(95) } else { Color32::from_gray(190) };
        // vertical
        if let Some(track) = vtrack {
            let bar = ui.interact(track, Id::unique("vtrack"), Sense::click_and_drag());
            let view = track.height();
            let total = max.y + view;
            let th = (view * view / total).max(24.0).min(view);
            let ty = track.top() + (view - th) * (geo.sy / max.y);
            let thumb = Rect::from_min_size(pos2(track.left() + 1.0, ty), vec2(thick - 2.0, th));
            if let Some(p) = page_to(ui, &bar, paging) {
                if p.y < thumb.top() {
                    d.scroll.y = (geo.sy - view * 0.9).max(0.0);
                } else if p.y > thumb.bottom() {
                    d.scroll.y = (geo.sy + view * 0.9).min(max.y);
                }
            }
            let r = ui.interact(thumb.expand(2.0), Id::unique("vscroll"), Sense::drag());
            ui.painter().rect_filled(thumb, 4.0, if r.hovered() || r.dragged() { pal.dim } else { col });
            if r.drag_started() {
                d.drag = Some(Drag::VScroll { start: r.interact_pointer_pos().map(|p| p.y).unwrap_or(0.0), start_scroll: geo.sy });
            }
            if r.dragged()
                && let (Some(Drag::VScroll { start, start_scroll }), Some(p)) = (d.drag, r.interact_pointer_pos()) {
                    d.scroll.y = (start_scroll + (p.y - start) * total / view).clamp(0.0, max.y);
                }
            if r.drag_stopped() {
                d.drag = None;
            }
        }
        if let Some(track) = htrack {
            let bar = ui.interact(track, Id::unique("htrack"), Sense::click_and_drag());
            let view = track.width();
            let total = max.x + view;
            let tw = (view * view / total).max(24.0).min(view);
            let frac = geo.sx / max.x;
            let tx = if geo.rtl { track.right() - tw - (view - tw) * frac } else { track.left() + (view - tw) * frac };
            let thumb = Rect::from_min_size(pos2(tx, track.top() + 1.0), vec2(tw, thick - 2.0));
            if let Some(p) = page_to(ui, &bar, paging) {
                // towards the sheet's end: right, or left in a right-to-left sheet
                let dir = if p.x < thumb.left() { -1.0 } else if p.x > thumb.right() { 1.0 } else { 0.0 } * if geo.rtl { -1.0 } else { 1.0 };
                d.scroll.x = (geo.sx + dir * view * 0.9).clamp(0.0, max.x);
            }
            let r = ui.interact(thumb.expand(2.0), Id::unique("hscroll"), Sense::drag());
            ui.painter().rect_filled(thumb, 4.0, if r.hovered() || r.dragged() { pal.dim } else { col });
            if r.drag_started() {
                d.drag = Some(Drag::HScroll { start: r.interact_pointer_pos().map(|p| p.x).unwrap_or(0.0), start_scroll: geo.sx });
            }
            if r.dragged()
                && let (Some(Drag::HScroll { start, start_scroll }), Some(p)) = (d.drag, r.interact_pointer_pos()) {
                    let dx = if geo.rtl { start - p.x } else { p.x - start };
                    d.scroll.x = (start_scroll + dx * total / view).clamp(0.0, max.x);
                }
            if r.drag_stopped() {
                d.drag = None;
            }
        }
    }

    // ------------------------------------------------------------------ pointer

    fn grid_pointer(&mut self, ui: &mut egui::Ui, resp: &egui::Response, geo: &G) {
        // on the frame of a press: where it went down, not where the pointer has moved since in the
        // same frame (a quick drag from the fill handle would otherwise start somewhere else)
        let Some(pos) = ui.input(|i| {
            let origin = i.pointer.any_pressed().then(|| i.pointer.press_origin()).flatten();
            origin.or(i.pointer.interact_pos()).or(i.pointer.hover_pos())
        }) else {
            return;
        };
        let in_rect = resp.rect.contains(pos);
        let in_body = geo.body.contains(pos);
        let in_col_hdr = pos.y < geo.body.top() && pos.y >= resp.rect.top() && (if geo.rtl { pos.x < geo.body.right() } else { pos.x > geo.body.left() });
        let in_row_hdr = pos.y >= geo.body.top() && !in_body && in_rect;
        let (primary_pressed, released, now, shift, ctrl, secondary) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.time,
                i.modifiers.shift,
                i.modifiers.command,
                i.pointer.secondary_pressed(),
            )
        });
        // A double click acts on its second press, like Windows. (egui only reports it when that
        // press is released, and a real mouse button is held down for a few frames.)
        let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
        let max_dist = ui.ctx().options(|o| o.input_options.max_click_dist);
        // When the PC is busy, both clicks can arrive in one frame: there egui's own count is right.
        let both = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
        let dbl = primary_pressed && (both || self.last_press.is_some_and(|(t, p)| now - t < delay && p.distance(pos) < max_dist));
        if primary_pressed {
            self.last_press = if dbl { None } else { Some((now, pos)) };
        }
        let z = geo.z;
        let on_bar = geo.on_bar(pos);
        let d = self.doc.as_mut().unwrap();
        if on_bar && d.drag.is_none() {
            self.last_press = None;
            return; // the scrollbars' own business
        }
        if primary_pressed && in_rect {
            d.tab_run = None;
        }

        // hover: resize handles and fill handle
        let near_col_edge = |x: f32| -> Option<usize> {
            for c in geo.vis_cols(false).chain(geo.vis_cols(true)) {
                let (l, r) = geo.xs(c, c >= geo.fc);
                let edge = if geo.rtl { l } else { r };
                if (x - edge).abs() <= 4.0 {
                    return Some(c);
                }
            }
            None
        };
        let near_row_edge = |y: f32| -> Option<usize> {
            for r in geo.vis_rows(false).chain(geo.vis_rows(true)) {
                let (_, b) = geo.ys(r, r >= geo.fr);
                if (y - b).abs() <= 3.0 {
                    return Some(r);
                }
            }
            None
        };
        // Google's freeze bars: the thick gray lines at the frozen edge, dragged from the headers
        let in_hdr_x = in_rect && if geo.rtl { pos.x > geo.body.right() } else { pos.x < geo.body.left() };
        let row_bar = in_hdr_x && (pos.y - (geo.body.top() + geo.fy)).abs() <= 4.0;
        let col_bar = in_rect && pos.y < geo.body.top() && !in_hdr_x && (pos.x - geo.mirror(geo.body.left() + geo.fx)).abs() <= 4.0;
        let col_bar = col_bar || (in_rect && pos.y < geo.body.top() && fc_zero_bar(geo, pos));
        let sel = d.sel();
        let handle = {
            let rr = geo.range_rect(&sel, sel.c1 > geo.fc, sel.r1 > geo.fr);
            let corner = if geo.rtl { rr.left_bottom() } else { rr.right_bottom() };
            Rect::from_center_size(corner, vec2(9.0, 9.0))
        };
        let handle = if d.multi() || d.paint.is_some() { Rect::NOTHING } else { handle };
        // the selection's edge: grab it to move the cells (not whole rows / columns: drag their headers)
        let edge = {
            let rr = geo.range_rect(&Range { r1: sel.r1.min(geo.rows), c1: sel.c1.min(geo.cols), ..sel }, sel.c1 > geo.fc, sel.r1 > geo.fr);
            let whole = (sel.r0 == 0 && sel.r1 >= geo.rows) || (sel.c0 == 0 && sel.c1 >= geo.cols);
            let ok = !d.multi() && d.paint.is_none() && d.edit.is_none() && !whole && in_body && !handle.contains(pos);
            ok && rr.expand(3.0).contains(pos) && !rr.shrink(3.0).contains(pos)
        };
        if d.drag.is_none() && in_rect {
            if d.paint.is_some() && in_body {
                ui.ctx().set_cursor_icon(CursorIcon::Copy);
            } else if (row_bar || col_bar) && d.edit.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            } else if in_col_hdr && near_col_edge(pos.x).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            } else if in_row_hdr && near_row_edge(pos.y).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            } else if handle.contains(pos) && d.edit.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            } else if edge {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            } else if in_body {
                ui.ctx().set_cursor_icon(CursorIcon::Cell);
            }
        }

        let ref_mode = d.edit.as_ref().is_some_and(|e| e.sheet == d.sheet && wants_ref(e));

        if secondary && in_rect {
            let (r, c) = (geo.row_at(pos.y.max(geo.body.top())), geo.col_at(pos.x));
            if in_col_hdr {
                if !d.ranges().iter().any(|s| s.r0 == 0 && s.r1 >= geo.rows && s.c0 <= c && c < s.c1) {
                    d.one_range();
                    d.anchor = (0, c);
                    d.head = (geo.rows - 1, c);
                }
                d.menu_at = Some(MenuAt::Col(c));
            } else if in_row_hdr {
                if !d.ranges().iter().any(|s| s.c0 == 0 && s.c1 >= geo.cols && s.r0 <= r && r < s.r1) {
                    d.one_range();
                    d.anchor = (r, 0);
                    d.head = (r, geo.cols - 1);
                }
                d.menu_at = Some(MenuAt::Row(r));
            } else if in_body {
                if !d.ranges().iter().any(|s| s.contains(r, c)) {
                    d.select(r, c);
                }
                d.menu_at = Some(MenuAt::Cell);
            }
        }

        // Google's arrows where rows / columns are hidden: click them to show those again
        let mark = if in_row_hdr || in_col_hdr { hidden_mark_at(geo, d, in_row_hdr, pos) } else { None };
        if let Some((a, b)) = mark {
            if d.drag.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if primary_pressed && resp.contains_pointer() && d.drag.is_none() {
                self.unhide(in_row_hdr, a, b);
                return;
            }
        }
        if primary_pressed && in_rect && resp.contains_pointer() && (row_bar || col_bar) && d.edit.is_none() {
            let to = if row_bar { geo.fr } else { geo.fc };
            d.drag = Some(Drag::Freeze { rows: row_bar, to });
            return;
        }
        if primary_pressed && in_rect && resp.contains_pointer() {
            let r = geo.row_at(pos.y.max(geo.body.top()));
            let c = geo.col_at(pos.x);
            if in_col_hdr {
                if let Some(ec) = near_col_edge(pos.x) {
                    let w = geo.col_x[ec + 1] - geo.col_x[ec];
                    if dbl {
                        let s = d.sel();
                        let (a, b) = if s.r0 == 0 && s.r1 >= geo.rows && s.c0 <= ec && ec < s.c1 { (s.c0, s.c1) } else { (ec, ec + 1) };
                        self.fit(false, &[(a, b)]);
                        return;
                    }
                    d.fixed.insert((d.sheet, false, ec));
                    d.drag = Some(Drag::ColResize { c: ec, start_w: w / z, start_x: pos.x });
                    return;
                }
                if let Some(e) = d.edit.as_ref().filter(|_| !ref_mode) {
                    let _ = e;
                    self.commit_and_write();
                }
                let d = self.doc.as_mut().unwrap();
                let s = d.sel();
                if !shift && !ctrl && !d.multi() && d.paint.is_none() && s.r0 == 0 && s.r1 >= geo.rows && s.c0 <= c && c < s.c1 && !(s.c0 == 0 && s.c1 >= geo.cols) {
                    d.drag = Some(Drag::MoveDims { rows: false, a: s.c0, b: s.c1, at: c, from: pos });
                    d.move_line = None;
                    return;
                }
                if shift {
                    d.head = (geo.rows - 1, c);
                    d.anchor.0 = 0;
                } else if ctrl {
                    if d.drop_range(Range { r0: 0, r1: geo.rows, c0: c, c1: c + 1 }) {
                        return;
                    }
                    d.add_range((0, c), (geo.rows - 1, c));
                } else {
                    d.one_range();
                    d.anchor = (0, c);
                    d.head = (geo.rows - 1, c);
                }
                d.drag = Some(Drag::Cols(c));
                return;
            }
            if in_row_hdr {
                if let Some(er) = near_row_edge(pos.y) {
                    if dbl {
                        let s = d.sel();
                        let (a, b) = if s.c0 == 0 && s.c1 >= geo.cols && s.r0 <= er && er < s.r1 { (s.r0, s.r1) } else { (er, er + 1) };
                        self.fit(true, &[(a, b)]);
                        return;
                    }
                    let h = geo.row_y[er + 1] - geo.row_y[er];
                    d.fixed.insert((d.sheet, true, er));
                    d.drag = Some(Drag::RowResize { r: er, start_h: h / z, start_y: pos.y });
                    return;
                }
                if d.edit.is_some() && !ref_mode {
                    self.commit_and_write();
                }
                let d = self.doc.as_mut().unwrap();
                let s = d.sel();
                if !shift && !ctrl && !d.multi() && d.paint.is_none() && s.c0 == 0 && s.c1 >= geo.cols && s.r0 <= r && r < s.r1 && !(s.r0 == 0 && s.r1 >= geo.rows) {
                    d.drag = Some(Drag::MoveDims { rows: true, a: s.r0, b: s.r1, at: r, from: pos });
                    d.move_line = None;
                    return;
                }
                if shift {
                    d.head = (r, geo.cols - 1);
                    d.anchor.1 = 0;
                } else if ctrl {
                    if d.drop_range(Range { r0: r, r1: r + 1, c0: 0, c1: geo.cols }) {
                        return;
                    }
                    d.add_range((r, 0), (r, geo.cols - 1));
                } else {
                    d.one_range();
                    d.anchor = (r, 0);
                    d.head = (r, geo.cols - 1);
                }
                d.drag = Some(Drag::Rows(r));
                return;
            }
            if pos.y < geo.body.top() {
                // corner: select all
                d.one_range();
                d.anchor = (0, 0);
                d.head = (geo.rows - 1, geo.cols - 1);
                return;
            }
            if !in_body {
                return;
            }
            // formula: clicking a cell inserts its reference
            if ref_mode {
                let e = d.edit.as_mut().unwrap();
                let a1 = format!("{}{}", col_name(c), r + 1);
                if let Some((s, len)) = e.ref_span.filter(|(s, l)| *s + *l == e.text.len()) {
                    e.text.replace_range(s..s + len, &a1);
                    e.ref_span = Some((s, a1.len()));
                } else {
                    let s = e.text.len();
                    e.text.push_str(&a1);
                    e.ref_span = Some((s, a1.len()));
                }
                e.ref_anchor = Some((r, c));
                e.hold = 3;
                d.drag = Some(Drag::Ref);
                return;
            }
            // a filter button opens its column menu
            let on_filter = d.grid().and_then(|g| g.filter.as_ref()).is_some_and(|f| {
                r == f.range.r0 && (f.range.c0..f.range.c1).contains(&c) && crate::filter::button_rect(geo.cell_rect(r, c), z, geo.rtl).contains(pos)
            });
            if on_filter {
                let open = d.filter_menu.as_ref().map(|m| m.col);
                if d.edit.is_some() {
                    self.commit_and_write();
                }
                if open == Some(c) {
                    // egui re-runs a frame (same click) when a popup first appears: only the
                    // first pass may close it again
                    if ui.ctx().current_pass_index() == 0 {
                        self.doc.as_mut().unwrap().filter_menu = None;
                    }
                } else {
                    self.open_filter_menu(c);
                }
                return;
            }
            if handle.contains(pos) && d.edit.is_none() {
                if dbl {
                    self.fill_to_end(sel);
                    return;
                }
                d.drag = Some(Drag::Fill { src: sel, from: pos });
                d.fill_to = Some(sel);
                return;
            }
            if edge && !shift && !ctrl {
                let grab = (r.clamp(sel.r0, sel.r1 - 1) - sel.r0, c.clamp(sel.c0, sel.c1 - 1) - sel.c0);
                d.drag = Some(Drag::Move { src: sel, grab, from: pos });
                d.move_to = None;
                return;
            }
            if let Some(e) = d.edit.as_ref() {
                // clicking inside the cell being edited keeps editing
                let er = d.expand(Range::cell(e.r, e.c));
                if er.contains(r, c) && e.sheet == d.sheet {
                    return;
                }
                self.commit_and_write();
            }
            let d = self.doc.as_mut().unwrap();
            let painting = d.paint.is_some();
            let dbl = dbl && !painting;
            // checkbox / dropdown: act on click
            let cell = d.grid().and_then(|g| g.get(r, c)).cloned();
            if let Some(cell) = cell.filter(|_| !shift && !ctrl && !painting) {
                if cell.validation == Some(Validation::Checkbox) {
                    let cr = geo.cell_rect(r, c);
                    let bx = checkbox_rect(cr, &cell, z, geo.rtl);
                    if bx.expand(3.0).contains(pos) {
                        d.select(r, c);
                        let v = if cell.checked() { "FALSE" } else { "TRUE" };
                        self.set_values(r, c, vec![vec![v.into()]]);
                        return;
                    }
                }
                if cell.validation.as_ref().is_some_and(|v| v.is_dropdown()) {
                    let cr = geo.cell_rect(r, c);
                    let arrow = if geo.rtl { Rect::from_min_max(cr.min, pos2(cr.left() + 18.0 * z, cr.bottom())) } else { Rect::from_min_max(pos2(cr.right() - 18.0 * z, cr.top()), cr.max) };
                    if arrow.contains(pos) || dbl {
                        d.select(r, c);
                        d.list_open = Some((r, c));
                        return;
                    }
                }
            }
            if ctrl && !painting
                && let Some(l) = d.grid().and_then(|g| g.get(r, c)).and_then(|c| c.link.clone()) {
                    self.open_cell_link(&l);
                    return;
                }
            // A double click, or clicking the selected cell again, opens its editor. That happens on
            // release: a drag still selects, and egui would take the keyboard away from an editor
            // opened on the press, seeing the release as a click outside it.
            let again = dbl || (!d.multi() && sel == d.expand(Range::cell(r, c)));
            self.reclick = (again && !shift && !ctrl).then_some((r, c));
            if shift {
                d.head = (r, c);
            } else if ctrl {
                if d.drop_range(d.expand(Range::cell(r, c))) {
                    return;
                }
                d.add_range((r, c), (r, c));
            } else {
                d.one_range();
                d.anchor = (r, c);
                d.head = (r, c);
            }
            d.list_open = None;
            d.drag = Some(Drag::Select);
            return;
        }

        let d = self.doc.as_mut().unwrap();
        if let Some(drag) = d.drag {
            let down = ui.input(|i| i.pointer.primary_down());
            // auto-scroll while dragging past the edge
            if down && matches!(drag, Drag::Select | Drag::Fill { .. } | Drag::Ref | Drag::Rows(_) | Drag::Cols(_) | Drag::Move { .. } | Drag::MoveDims { .. }) {
                let mut dv = vec2(0.0, 0.0);
                if pos.y > geo.body.bottom() {
                    dv.y = (pos.y - geo.body.bottom()).min(60.0);
                } else if pos.y < geo.body.top() + geo.fy && geo.sy > 0.0 && !matches!(drag, Drag::Cols(_) | Drag::MoveDims { rows: false, .. }) {
                    dv.y = -(geo.body.top() + geo.fy - pos.y).min(60.0);
                }
                let lx = geo.mirror(pos.x);
                if lx > geo.body.right() {
                    dv.x = (lx - geo.body.right()).min(60.0);
                } else if lx < geo.body.left() + geo.fx && geo.sx > 0.0 && !matches!(drag, Drag::Rows(_) | Drag::MoveDims { rows: true, .. }) {
                    dv.x = -(geo.body.left() + geo.fx - lx).min(60.0);
                }
                if dv != vec2(0.0, 0.0) {
                    d.scroll += dv * 0.5;
                    ui.ctx().request_repaint();
                }
            }
            let r = geo.row_at(pos.y.clamp(geo.body.top(), geo.body.bottom() - 1.0));
            let c = geo.col_at(pos.x.clamp(geo.body.left(), geo.body.right() - 1.0));
            match drag {
                Drag::Select if down => d.head = (r, c),
                Drag::Rows(_) if down => d.head = (r, geo.cols - 1),
                Drag::Cols(_) if down => d.head = (geo.rows - 1, c),
                Drag::Ref if down => {
                    if let Some(e) = d.edit.as_mut()
                        && let (Some((s, len)), Some(a)) = (e.ref_span, e.ref_anchor) {
                            let a1 = Range::span(a, (r, c)).a1();
                            e.text.replace_range(s..s + len, &a1);
                            e.ref_span = Some((s, a1.len()));
                            e.hold = 3;
                        }
                }
                Drag::Freeze { rows, .. } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    // the row / column edge nearest the pointer, among those on screen
                    let to = if rows {
                        if pos.y <= geo.body.top() + 4.0 {
                            0
                        } else {
                            let r = geo.row_at(pos.y);
                            let (t, b) = geo.ys(r, r >= geo.fr);
                            (if pos.y - t < b - pos.y { r } else { r + 1 }).min(geo.rows - 1)
                        }
                    } else {
                        let lx = geo.mirror(pos.x);
                        if lx <= geo.body.left() + 4.0 {
                            0
                        } else {
                            let c = geo.col_at(pos.x);
                            let (l, r) = geo.xs(c, c >= geo.fc);
                            let (l, r) = (geo.mirror(l).min(geo.mirror(r)), geo.mirror(l).max(geo.mirror(r)));
                            (if lx - l < r - lx { c } else { c + 1 }).min(geo.cols - 1)
                        }
                    };
                    d.drag = Some(Drag::Freeze { rows, to });
                    let st = Stroke::new(4.0, if self.pal.dark { Color32::from_gray(120) } else { Color32::from_gray(160) });
                    let full = ui.max_rect();
                    if rows {
                        let y = if to == 0 { geo.body.top() } else { geo.ys(to - 1, to > geo.fr).1 };
                        ui.painter().line_segment([pos2(full.left(), y), pos2(geo.body.right(), y)], st);
                    } else {
                        let x = if to == 0 {
                            geo.mirror(geo.body.left())
                        } else {
                            let (l, r) = geo.xs(to - 1, to > geo.fc);
                            if geo.rtl { l } else { r }
                        };
                        ui.painter().line_segment([pos2(x, full.top()), pos2(x, geo.body.bottom())], st);
                    }
                    ui.ctx().request_repaint();
                }
                Drag::ColResize { c, start_w, start_x } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let dx = if geo.rtl { start_x - pos.x } else { pos.x - start_x };
                    let w = (start_w + dx / z).max(2.0);
                    let sheet = d.sheet;
                    if let Some(g) = d.book.sheet_mut(sheet).and_then(|s| s.grid.as_mut()) {
                        if g.col_w.len() <= c {
                            g.col_w.resize(c + 1, DEFAULT_COL_W);
                        }
                        g.col_w[c] = w;
                    }
                }
                Drag::RowResize { r, start_h, start_y } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                    let h = (start_h + (pos.y - start_y) / z).max(2.0);
                    let sheet = d.sheet;
                    if let Some(g) = d.book.sheet_mut(sheet).and_then(|s| s.grid.as_mut()) {
                        if g.row_h.len() <= r {
                            g.row_h.resize(r + 1, DEFAULT_ROW_H);
                        }
                        g.row_h[r] = h;
                    }
                }
                Drag::Move { src, grab, from } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    let r0 = r.saturating_sub(grab.0).min(geo.rows.saturating_sub(src.rows()));
                    let c0 = c.saturating_sub(grab.1).min(geo.cols.saturating_sub(src.cols()));
                    let to = Range { r0, c0, r1: r0 + src.rows(), c1: c0 + src.cols() };
                    d.move_to = (pos.distance(from) >= 5.0 || d.move_to.is_some()).then_some(to);
                }
                Drag::MoveDims { rows, from, .. } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    let dest = if rows {
                        let (t, bt) = geo.ys(r, r >= geo.fr);
                        if pos.y < (t + bt) / 2.0 { r } else { r + 1 }
                    } else {
                        let (l, rt) = geo.xs(c, c >= geo.fc);
                        if (pos.x < (l + rt) / 2.0) != geo.rtl { c } else { c + 1 }
                    };
                    let moved = pos.distance(from) >= 5.0 || d.move_line.is_some();
                    d.move_line = moved.then_some(dest);
                }
                Drag::Fill { src, from } if down => {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                    // extend along whichever axis the pointer left the source on most
                    let dr = if r >= src.r1 { r + 1 - src.r1 } else { src.r0.saturating_sub(r) };
                    let dc = if c >= src.c1 { c + 1 - src.c1 } else { src.c0.saturating_sub(c) };
                    let to = if (dr == 0 && dc == 0) || (pos.distance(from) < 5.0 && d.fill_to == Some(src)) {
                        src
                    } else if dr >= dc {
                        if r >= src.r1 { Range { r1: r + 1, ..src } } else { Range { r0: r, ..src } }
                    } else if c >= src.c1 {
                        Range { c1: c + 1, ..src }
                    } else {
                        Range { c0: c, ..src }
                    };
                    d.fill_to = Some(to);
                }
                _ => {}
            }
            if released || !down {
                d.drag = None;
                if d.paint.is_some() && matches!(drag, Drag::Select | Drag::Rows(_) | Drag::Cols(_)) {
                    self.reclick = None;
                    self.paint_format();
                    return;
                }
                if let Some(at) = self.reclick.take()
                    && matches!(drag, Drag::Select) && d.anchor == at && d.head == at && d.edit.is_none() {
                        start_edit(d, None, false);
                        return;
                    }
                match drag {
                    Drag::Freeze { rows, to } => {
                        let now = if rows { geo.fr } else { geo.fc };
                        if to != now {
                            if rows { self.freeze(Some(to), None) } else { self.freeze(None, Some(to)) }
                        }
                    }
                    Drag::ColResize { c, start_w, .. } => {
                        let w = d.grid().map(|g| g.col_w(c)).unwrap_or(start_w);
                        let s = d.sel();
                        let (a, b) = if s.r0 == 0 && s.r1 >= geo.rows && s.c0 <= c && c < s.c1 { (s.c0, s.c1) } else { (c, c + 1) };
                        if (w - start_w).abs() > 0.5 {
                            self.resize(false, a, b, w, start_w);
                        }
                    }
                    Drag::RowResize { r, start_h, .. } => {
                        let h = d.grid().map(|g| g.row_h(r)).unwrap_or(start_h);
                        let s = d.sel();
                        let (a, b) = if s.c0 == 0 && s.c1 >= geo.cols && s.r0 <= r && r < s.r1 { (s.r0, s.r1) } else { (r, r + 1) };
                        if (h - start_h).abs() > 0.5 {
                            self.resize(true, a, b, h, start_h);
                        }
                    }
                    Drag::Move { src, .. } => {
                        if let Some(to) = d.move_to.take()
                            && to != src {
                                self.move_cells(src, (to.r0, to.c0));
                            }
                    }
                    Drag::MoveDims { rows, a, b, at, .. } => match d.move_line.take() {
                        Some(dest) => self.move_dims(rows, a, b, dest),
                        // a click on a selected header picks just that one
                        None => {
                            d.one_range();
                            if rows {
                                d.anchor = (at, 0);
                                d.head = (at, geo.cols - 1);
                            } else {
                                d.anchor = (0, at);
                                d.head = (geo.rows - 1, at);
                            }
                        }
                    },
                    Drag::Fill { src, .. } => {
                        let to = d.fill_to.take().unwrap_or(src);
                        if to != src {
                            d.anchor = (to.r0, to.c0);
                            d.head = (to.r1 - 1, to.c1 - 1);
                            self.autofill(src, to, true);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Double-click on the fill handle: fill down as far as the column beside it has data.
    fn fill_to_end(&mut self, src: Range) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(g) = d.grid() else { return };
        let rows = d.dims().0;
        let end = fill_end(g, src, rows);
        if end == src.r1 {
            self.notify("There's no data beside this to fill down along.".into());
            return;
        }
        let to = Range { r1: end, ..src };
        let d = self.doc.as_mut().unwrap();
        d.anchor = (to.r0, to.c0);
        d.head = (to.r1 - 1, to.c1 - 1);
        self.autofill(src, to, true);
    }

    pub fn commit_and_write(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        if let Some((r, c, text)) = commit_edit(d, true) {
            self.set_values(r, c, vec![vec![text]]);
        }
    }

    // ------------------------------------------------------------------ editor

    fn cell_editor(&mut self, ui: &mut egui::Ui, geo: &G) {
        let pal = self.pal;
        let z = geo.z;
        let Some(d) = self.doc.as_mut() else { return };
        let Some(e) = d.edit.as_ref().filter(|e| e.sheet == d.sheet) else { return };
        if e.focus == EditFocus::Bar && !e.focus_req && d.bar_edit_id.is_some_and(|id| ui.memory(|m| m.has_focus(id))) {
            // editing in the formula bar: still show the text in the cell
        }
        let (r, c) = (e.r, e.c);
        let area = d.expand(Range::cell(r, c));
        let cr = geo.range_rect(&area, area.c0 >= geo.fc, area.r0 >= geo.fr);
        let cell = d.grid().and_then(|g| g.get(r, c)).cloned().unwrap_or_default();
        let px = cell_font_px(cell.fmt.as_deref(), z);
        let fid = crate::theme::cell_font(cell.fmt.as_ref().map(|f| f.family.as_str()).unwrap_or(""), cell.fmt.as_ref().is_some_and(|f| f.bold), px);
        let text_w = ui.fonts_mut(|f| {
            e.text.split('\n').map(|l| f.layout_no_wrap(l.to_string(), fid.clone(), pal.text).size().x).fold(0.0, f32::max)
        });
        let lines = e.text.split('\n').count().max(1) as f32;
        let line_h = ui.fonts_mut(|f| f.row_height(&fid));
        let w = (text_w + 2.0 * pad(z) + 12.0).max(cr.width()).min(geo.body.width() - 8.0);
        let h = (lines * line_h + 6.0).max(cr.height());
        let rect = if geo.rtl { Rect::from_min_max(pos2(cr.right() - w, cr.top()), pos2(cr.right(), cr.top() + h)) } else { Rect::from_min_size(cr.min, vec2(w, h)) };
        let rect = rect.intersect(geo.body.expand(2.0));
        let behind = d.grid().and_then(|g| back(g, r, c, &pal));
        let bg = behind.unwrap_or(pal.cell_bg);
        let fg = cell.fmt.as_ref().and_then(|f| f.fg).map(|c| Tone::of(behind, &pal).apply(c)).unwrap_or(if behind.is_some() { on_color(bg) } else { pal.text });
        ui.painter().rect_filled(rect, 0.0, bg);
        let quick = e.quick;
        let focus_req = e.focus_req && e.focus == EditFocus::Cell;
        let had_bar_focus = d.bar_edit_id.is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(pad(z) - 1.0, 1.0))).layout(egui::Layout::top_down(Align::Min)));
        child.style_mut().visuals.override_text_color = Some(fg);
        child.style_mut().visuals.extreme_bg_color = bg;
        let e = d.edit.as_mut().unwrap();
        let resp = bidi::text_edit(&mut child, &mut e.text, fid, true, "cell", |t| {
            t.frame(egui::Frame::NONE).margin(egui::Margin::ZERO).desired_width(rect.width() - 2.0 * pad(z)).desired_rows(1).background_color(bg).lock_focus(true)
        });
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, pal.sel), StrokeKind::Outside);
        d.cell_edit_id = Some(resp.id);
        if focus_req || (e.hold > 0 && e.focus == EditFocus::Cell) {
            resp.request_focus();
            e.focus_req = false;
            if e.hold > 0 && !ui.input(|i| i.pointer.any_down()) {
                e.hold -= 1;
            }
            ui.ctx().request_repaint();
            set_cursor_end(ui.ctx(), resp.id, e.text.chars().count());
        }
        if resp.has_focus() {
            e.focus = EditFocus::Cell;
            e.had_focus = true;
        }
        let _ = (quick, had_bar_focus);
        if e.text.len() != e.vs_len {
            e.vs_grew = e.text.len() > e.vs_len;
            e.vs_len = e.text.len();
        }
        if let Some(full) = crate::functions::value_hint(d) {
            value_hint_ui(ui, d, &full, rect, pal);
        }
        let Some(e) = d.edit.as_mut() else { return };
        // show where formula references point
        if e.text.starts_with('=') {
            let refs = formula_refs(&e.text);
            let colors = [Color32::from_rgb(0x42, 0x85, 0xf4), Color32::from_rgb(0xea, 0x43, 0x35), Color32::from_rgb(0xa1, 0x42, 0xf4), Color32::from_rgb(0x34, 0xa8, 0x53), Color32::from_rgb(0xff, 0x6d, 0x01)];
            for (i, rg) in refs.iter().enumerate() {
                if rg.r1 > geo.rows || rg.c1 > geo.cols {
                    continue;
                }
                let rr = geo.range_rect(rg, rg.c0 >= geo.fc, rg.r0 >= geo.fr);
                let col = colors[i % colors.len()];
                let p = ui.painter().with_clip_rect(geo.body);
                p.rect_filled(rr, 0.0, col.gamma_multiply(0.12));
                p.add(Shape::dashed_line(&[rr.left_top(), rr.right_top(), rr.right_bottom(), rr.left_bottom(), rr.left_top()], Stroke::new(1.5, col), 4.0, 3.0));
            }
            crate::functions::help_ui(ui, d, rect.left_bottom() + vec2(0.0, 4.0), pal);
        }
    }

    /// Dropdown list, link card and note tooltip.
    fn cell_popups(&mut self, ui: &mut egui::Ui, geo: &G) {
        let pal = self.pal;
        let Some(d) = self.doc.as_mut() else { return };
        // dropdown
        if let Some((r, c)) = d.list_open {
            let opts = match d.grid().and_then(|g| g.get(r, c)).and_then(|c| c.validation.clone()) {
                Some(Validation::List(o)) => o,
                Some(Validation::Range(rf)) => match range_options(d, &rf) {
                    Ok(o) => o,
                    Err(Some(sheet)) => {
                        // that tab isn't loaded yet: fetch it, the list fills in when it arrives
                        if !d.loading.contains(&sheet) {
                            self.load_grid(sheet);
                        }
                        vec!["Loading…".to_string()]
                    }
                    Err(None) => {
                        self.doc.as_mut().unwrap().list_open = None;
                        vec![]
                    }
                },
                _ => {
                    d.list_open = None;
                    vec![]
                }
            };
            let loading = opts.len() == 1 && opts[0] == "Loading…";
            // arrow keys move through the list, Enter picks
            let mut key_pick = None;
            if let Some(d) = self.doc.as_mut().filter(|_| !opts.is_empty() && !loading) {
                let cur = d.grid().and_then(|g| g.get(r, c)).map(|c| c.shown.clone()).unwrap_or_default();
                let n = opts.len();
                let mut i = d.list_sel.unwrap_or_else(|| opts.iter().position(|o| *o == cur).unwrap_or(0)).min(n - 1);
                ui.input_mut(|inp| {
                    if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        i = (i + 1).min(n - 1);
                    }
                    if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        i = i.saturating_sub(1);
                    }
                    if inp.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || inp.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                        key_pick = Some(opts[i].clone());
                    }
                });
                d.list_sel = Some(i);
            }
            let hi = self.doc.as_ref().and_then(|d| d.list_sel);
            if !opts.is_empty() {
                let cr = geo.cell_rect(r, c);
                let mut pick = None;
                let mut close = false;
                let area = egui::Area::new(Id::unique("dropdown")).fixed_pos(cr.left_bottom() + vec2(0.0, 2.0)).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        let w = cr.width().max(140.0);
                        ui.set_min_width(w);
                        ui.set_max_width(w.max(260.0));
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (i, o) in opts.iter().enumerate() {
                                let b = ui.add_enabled(!loading, egui::Button::selectable(hi == Some(i), bidi::wt(ui, o.as_str())).min_size(vec2(w, 0.0)));
                                if hi == Some(i) && key_pick.is_none() {
                                    b.scroll_to_me(None);
                                }
                                if b.clicked() {
                                    pick = Some(o.clone());
                                }
                            }
                        });
                    });
                });
                // a press outside the list closes it; not the press on the cell that just opened it
                let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !cr.contains(p)));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) || (outside && !area.response.contains_pointer() && pick.is_none()) {
                    close = true;
                }
                if let Some(v) = pick.or(key_pick) {
                    self.doc.as_mut().unwrap().list_open = None;
                    self.set_values(r, c, vec![vec![v]]);
                } else if close {
                    self.doc.as_mut().unwrap().list_open = None;
                }
            }
        }
        if let Some(d) = self.doc.as_mut().filter(|d| d.list_open.is_none()) {
            d.list_sel = None;
        }
        let mut follow: Option<String> = None;
        let Some(d) = self.doc.as_ref() else { return };
        // link card under the active cell
        let single = d.sel() == d.expand(Range::cell(d.anchor.0, d.anchor.1));
        if d.edit.is_none() && d.drag.is_none() && single {
            let (r, c) = d.anchor;
            if let Some(link) = d.grid().and_then(|g| g.get(r, c)).and_then(|c| c.link.clone()) {
                let cr = geo.cell_rect(r, c);
                if geo.body.contains(cr.left_bottom()) {
                    let mut clicked = false;
                    egui::Area::new(Id::unique("linkcard")).fixed_pos(cr.left_bottom() + vec2(0.0, 4.0)).order(egui::Order::Middle).show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(icon::LINK).color(pal.dim));
                                let short: String = link.chars().take(60).collect();
                                if ui.link(bidi::wt(ui, short)).on_hover_text(&link).clicked() {
                                    clicked = true;
                                }
                            });
                        });
                    });
                    if clicked {
                        follow = Some(link);
                    }
                }
            }
        }
        // note on hover
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| geo.body.contains(*p))
            && d.drag.is_none() {
                let (r, c) = (geo.row_at(pos.y), geo.col_at(pos.x));
                if let Some(cell) = d.grid().and_then(|g| g.get(r, c)) {
                    let tip = cell.note.clone().or_else(|| (cell.kind == Kind::Error).then(|| format!("Error: {}", cell.shown)));
                    if let Some(t) = tip {
                        let cr = geo.cell_rect(r, c);
                        let at = if geo.rtl { cr.left_top() - vec2(4.0, 0.0) } else { cr.right_top() + vec2(4.0, 0.0) };
                        egui::Area::new(Id::unique("note")).fixed_pos(at).order(egui::Order::Tooltip).pivot(if geo.rtl { Align2::RIGHT_TOP } else { Align2::LEFT_TOP }).show(ui.ctx(), |ui| {
                            egui::Frame::popup(ui.style()).fill(if pal.dark { Color32::from_rgb(0x3c, 0x3a, 0x2c) } else { Color32::from_rgb(0xff, 0xf8, 0xc5) }).show(ui, |ui| {
                                ui.set_max_width(260.0);
                                crate::app::bidi_label(ui, &t, pal.text);
                            });
                        });
                    }
                }
            }
        if let Some(l) = follow {
            self.open_cell_link(&l);
        }
    }

    fn context_menu(&mut self, resp: &egui::Response) {
        let at = self.doc.as_ref().and_then(|d| d.menu_at);
        let Some(at) = at else { return };
        let mut act: crate::app::Action = None;
        let pal = self.pal;
        let d = self.doc.as_ref().unwrap();
        let sel = d.sel();
        let (rn, cn) = (sel.rows(), sel.cols());
        let multi = d.multi();
        let fr = d.cur().map(|s| (s.frozen_rows, s.frozen_cols)).unwrap_or((0, 0));
        let is_merged = d.grid().is_some_and(|g| g.merges.iter().any(|m| m.intersects(&sel)));
        let has_filter = d.grid().is_some_and(|g| g.filter.is_some());
        let has_validation = d.grid().is_some_and(|g| {
            (sel.r0..sel.r1.min(sel.r0 + 2000)).any(|r| (sel.c0..sel.c1.min(sel.c0 + 50)).any(|c| g.get(r, c).is_some_and(|x| x.validation.is_some())))
        });
        resp.context_menu(|ui| {
            ui.set_min_width(230.0);
            let item = |ui: &mut egui::Ui, ic: &str, label: &str, key: &str| -> bool {
                let r = ui.add(egui::Button::new(egui::RichText::new(format!("{ic}   {label}"))).shortcut_text(egui::RichText::new(key).color(pal.dim)));
                if r.clicked() {
                    ui.close();
                    true
                } else {
                    false
                }
            };
            if item(ui, icon::CUT, "Cut", "Ctrl+X") {
                act = Some(Box::new(|a| a.copy(true)));
            }
            if item(ui, icon::COPY, "Copy", "Ctrl+C") {
                act = Some(Box::new(|a| a.copy(false)));
            }
            if item(ui, icon::PASTE, "Paste", "Ctrl+V") {
                act = Some(Box::new(|a| a.menu_paste(false)));
            }
            if item(ui, icon::PASTE, "Paste values only", "Ctrl+Shift+V") {
                act = Some(Box::new(|a| a.menu_paste(true)));
            }
            ui.separator();
            match at {
                MenuAt::Col(_) => {
                    let s = if cn > 1 { format!("{cn} columns") } else { "1 column".into() };
                    if item(ui, icon::ADD, &format!("Insert {s} left"), "") {
                        act = Some(Box::new(move |a| a.insert_dim(false, sel.c0, cn)));
                    }
                    if item(ui, icon::ADD, &format!("Insert {s} right"), "") {
                        act = Some(Box::new(move |a| a.insert_dim(false, sel.c1, cn)));
                    }
                    if item(ui, icon::DELETE, &format!("Delete {}", if multi { "selected columns".into() } else if cn > 1 { format!("columns {} – {}", col_name(sel.c0), col_name(sel.c1 - 1)) } else { "column".into() }), "") {
                        act = Some(Box::new(|a| a.delete_dims(false)));
                    }
                    if item(ui, icon::CLOSE, if multi || cn > 1 { "Clear selected columns" } else { "Clear column" }, "") {
                        act = Some(Box::new(|a| a.clear_values()));
                    }
                    if item(ui, "\u{E8D8}", if multi || cn > 1 { "Hide selected columns" } else { "Hide column" }, "") {
                        act = Some(Box::new(|a| a.hide(false)));
                    }
                    if item(ui, "\u{E890}", "Unhide all columns", "") {
                        act = Some(Box::new(|a| a.unhide_all(false)));
                    }
                    if item(ui, "\u{E740}", "Fit to data", "") {
                        act = Some(Box::new(|a| a.fit_selected(false)));
                    }
                    if item(ui, "\u{E744}", if multi || cn > 1 { "Resize columns…" } else { "Resize column…" }, "") {
                        let w = d.grid().map(|g| g.col_w(sel.c0)).unwrap_or(100.0);
                        act = Some(Box::new(move |a| a.modal = Some(crate::app::Modal::Resize { rows: false, px: format!("{w:.0}") })));
                    }
                    ui.separator();
                    if item(ui, icon::SORT, "Sort sheet A → Z", "") {
                        act = Some(Box::new(move |a| a.sort(sel.c0, true, true)));
                    }
                    if item(ui, icon::SORT, "Sort sheet Z → A", "") {
                        act = Some(Box::new(move |a| a.sort(sel.c0, false, true)));
                    }
                    ui.separator();
                    let fz = if fr.1 == sel.c1 { "Unfreeze columns".to_string() } else { format!("Freeze up to column {}", col_name(sel.c1 - 1)) };
                    if item(ui, icon::PIN, &fz, "") {
                        let n = if fr.1 == sel.c1 { 0 } else { sel.c1 };
                        act = Some(Box::new(move |a| a.freeze(None, Some(n))));
                    }
                }
                MenuAt::Row(_) => {
                    let s = if rn > 1 { format!("{rn} rows") } else { "1 row".into() };
                    if item(ui, icon::ADD, &format!("Insert {s} above"), "") {
                        act = Some(Box::new(move |a| a.insert_dim(true, sel.r0, rn)));
                    }
                    if item(ui, icon::ADD, &format!("Insert {s} below"), "") {
                        act = Some(Box::new(move |a| a.insert_dim(true, sel.r1, rn)));
                    }
                    if item(ui, icon::DELETE, &format!("Delete {}", if multi { "selected rows".into() } else if rn > 1 { format!("rows {} – {}", sel.r0 + 1, sel.r1) } else { "row".into() }), "") {
                        act = Some(Box::new(|a| a.delete_dims(true)));
                    }
                    if item(ui, icon::CLOSE, if multi || rn > 1 { "Clear selected rows" } else { "Clear row" }, "") {
                        act = Some(Box::new(|a| a.clear_values()));
                    }
                    if item(ui, "\u{E8D8}", if multi || rn > 1 { "Hide selected rows" } else { "Hide row" }, "") {
                        act = Some(Box::new(|a| a.hide(true)));
                    }
                    if item(ui, "\u{E890}", "Unhide all rows", "") {
                        act = Some(Box::new(|a| a.unhide_all(true)));
                    }
                    if item(ui, "\u{E740}", "Fit to data", "") {
                        act = Some(Box::new(|a| a.fit_selected(true)));
                    }
                    if item(ui, "\u{E744}", if multi || rn > 1 { "Resize rows…" } else { "Resize row…" }, "") {
                        let h = d.grid().map(|g| g.row_h(sel.r0)).unwrap_or(21.0);
                        act = Some(Box::new(move |a| a.modal = Some(crate::app::Modal::Resize { rows: true, px: format!("{h:.0}") })));
                    }
                    ui.separator();
                    let fz = if fr.0 == sel.r1 { "Unfreeze rows".to_string() } else { format!("Freeze up to row {}", sel.r1) };
                    if item(ui, icon::PIN, &fz, "") {
                        let n = if fr.0 == sel.r1 { 0 } else { sel.r1 };
                        act = Some(Box::new(move |a| a.freeze(Some(n), None)));
                    }
                }
                MenuAt::Cell => {
                    if item(ui, icon::ADD, &format!("Insert {} above", if rn > 1 { format!("{rn} rows") } else { "1 row".into() }), "") {
                        act = Some(Box::new(move |a| a.insert_dim(true, sel.r0, rn)));
                    }
                    if item(ui, icon::ADD, &format!("Insert {} left", if cn > 1 { format!("{cn} columns") } else { "1 column".into() }), "") {
                        act = Some(Box::new(move |a| a.insert_dim(false, sel.c0, cn)));
                    }
                    if item(ui, icon::DELETE, if multi || rn > 1 { "Delete selected rows" } else { "Delete row" }, "") {
                        act = Some(Box::new(|a| a.delete_dims(true)));
                    }
                    if item(ui, icon::DELETE, if multi || cn > 1 { "Delete selected columns" } else { "Delete column" }, "") {
                        act = Some(Box::new(|a| a.delete_dims(false)));
                    }
                    if item(ui, icon::CLOSE, "Clear contents", "Delete") {
                        act = Some(Box::new(|a| a.clear_values()));
                    }
                    ui.menu_button(format!("{}   Insert cells", icon::ADD), |ui| {
                        if ui.button("Shift right").clicked() {
                            act = Some(Box::new(|a| a.shift_cells(false, true)));
                            ui.close();
                        }
                        if ui.button("Shift down").clicked() {
                            act = Some(Box::new(|a| a.shift_cells(true, true)));
                            ui.close();
                        }
                    });
                    ui.menu_button(format!("{}   Delete cells", icon::DELETE), |ui| {
                        if ui.button("Shift left").clicked() {
                            act = Some(Box::new(|a| a.shift_cells(false, false)));
                            ui.close();
                        }
                        if ui.button("Shift up").clicked() {
                            act = Some(Box::new(|a| a.shift_cells(true, false)));
                            ui.close();
                        }
                    });
                    ui.separator();
                    if !sel.is_cell() {
                        if item(ui, icon::SORT, "Sort range A → Z", "") {
                            act = Some(Box::new(move |a| a.sort(sel.c0, true, false)));
                        }
                        if item(ui, icon::SORT, "Sort range Z → A", "") {
                            act = Some(Box::new(move |a| a.sort(sel.c0, false, false)));
                        }
                    }
                    if !sel.is_cell() && !is_merged && item(ui, icon::GRID, "Merge cells", "") {
                        act = Some(Box::new(|a| a.merge("MERGE_ALL")));
                    }
                    if is_merged && item(ui, icon::GRID, "Unmerge", "") {
                        act = Some(Box::new(|a| a.unmerge()));
                    }
                    if item(ui, icon::LINK, "Insert link", "Ctrl+K") {
                        act = Some(Box::new(|a| a.open_link_dialog()));
                    }
                    if item(ui, icon::TEXT, "Insert note", "Shift+F2") {
                        act = Some(Box::new(|a| a.open_note_dialog()));
                    }
                    if item(ui, icon::CHECKED, "Insert checkbox", "") {
                        act = Some(Box::new(|a| a.set_validation(crate::tools::Rule::Checkbox)));
                    }
                    if item(ui, icon::DOWN, "Dropdown…", "") {
                        act = Some(Box::new(|a| a.open_dropdown_dialog()));
                    }
                    if has_validation && item(ui, icon::CLOSE, "Remove checkboxes / dropdowns", "") {
                        act = Some(Box::new(|a| a.set_validation(crate::tools::Rule::None)));
                    }
                    if item(ui, icon::CLOSE, "Clear formatting", "Ctrl+\\") {
                        act = Some(Box::new(|a| a.format(FmtChange::Clear)));
                    }
                    ui.separator();
                    if has_filter {
                        if item(ui, crate::filter::FILTER, "Remove filter", "") {
                            act = Some(Box::new(|a| a.remove_filter()));
                        }
                    } else if item(ui, crate::filter::FILTER, "Create a filter", "") {
                        act = Some(Box::new(|a| a.create_filter()));
                    }
                }
            }
        });
        if let Some(a) = act {
            a(self);
        }
    }

    pub fn open_note_dialog(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let (r, c) = d.anchor;
        let text = d.grid().and_then(|g| g.get(r, c)).and_then(|c| c.note.clone()).unwrap_or_default();
        self.modal = Some(Modal::Note { r, c, text });
    }

    pub fn open_link_dialog(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let (r, c) = d.anchor;
        let cell = d.grid().and_then(|g| g.get(r, c)).cloned().unwrap_or_default();
        self.modal = Some(Modal::Link { text: cell.shown.clone(), url: cell.link.unwrap_or_default() });
    }
}

/// True when the formula being typed is at a spot where clicking a cell should insert a reference.
/// The row after the last one to fill: where the data beside `src` stops (left side first).
fn fill_end(g: &Grid, src: Range, rows: usize) -> usize {
    let down = |c: usize| (src.r1..rows).take_while(|&r| !g.is_blank(r, c)).count();
    let left = src.c0.checked_sub(1).map_or(0, down);
    src.r1 + if left > 0 { left } else { down(src.c1) }
}

pub fn wants_ref(e: &Edit) -> bool {
    if !e.text.starts_with('=') {
        return false;
    }
    if let Some((s, l)) = e.ref_span
        && s + l == e.text.len() {
            return true;
        }
    matches!(e.text.trim_end().chars().last(), Some('=' | '(' | ',' | ';' | '+' | '-' | '*' | '/' | '&' | '<' | '>' | '^' | ':'))
}

/// Cell references in a formula ("A1", "B2:C9"), for highlighting while typing.
pub fn formula_refs(f: &str) -> Vec<Range> {
    let mut out = vec![];
    let b = f.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let ch = b[i] as char;
        if ch == '"' {
            in_str = !in_str;
            i += 1;
            continue;
        }
        if in_str || !(ch.is_ascii_alphabetic() || ch == '$') || (i > 0 && ((b[i - 1] as char).is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i;
        while j < b.len() && ((b[j] as char).is_ascii_alphanumeric() || b[j] == b'$' || b[j] == b':') {
            j += 1;
        }
        let tok = &f[start..j];
        if j < b.len() && b[j] == b'(' {
            i = j;
            continue; // function name
        }
        if let Some(r) = parse_range(tok)
            && r.r1 < 1_000_000 && r.c1 < 18_279 {
                out.push(r);
            }
        i = j.max(i + 1);
    }
    out
}

/// F4 while typing a formula: the reference at the cursor (`cursor` in chars) goes
/// A1 → $A$1 → A$1 → $A1 → A1, like Google. Returns the new text and the cursor after the reference.
pub fn cycle_ref(text: &str, cursor: usize) -> Option<(String, usize)> {
    let ch: Vec<char> = text.chars().collect();
    let cursor = cursor.min(ch.len());
    let part = |c: char| c.is_ascii_alphanumeric() || c == '$' || c == ':';
    let mut s = cursor;
    while s > 0 && part(ch[s - 1]) {
        s -= 1;
    }
    let mut e = cursor;
    while e < ch.len() && part(ch[e]) {
        e += 1;
    }
    if s == e || (e < ch.len() && ch[e] == '(') {
        return None;
    }
    // (col $, letters, row $, digits) of each side of the range
    let parse = |p: &str| -> Option<(bool, String, bool, String)> {
        let b = p.as_bytes();
        let mut i = 0;
        let cd = b.first() == Some(&b'$');
        if cd {
            i += 1;
        }
        let l0 = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let letters = p[l0..i].to_string();
        let rd = b.get(i) == Some(&b'$');
        if rd {
            i += 1;
        }
        let d0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digits = p[d0..i].to_string();
        let ok = i == b.len() && letters.len() <= 3 && (!letters.is_empty() || !digits.is_empty()) && !(rd && digits.is_empty()) && !(cd && letters.is_empty());
        ok.then_some((cd, letters, rd, digits))
    };
    let tok: String = ch[s..e].iter().collect();
    let parts: Vec<_> = tok.split(':').map(parse).collect::<Option<Vec<_>>>()?;
    if parts.len() > 2 || (parts.len() == 1 && (parts[0].1.is_empty() || parts[0].3.is_empty())) {
        return None;
    }
    let (cd, l, rd, d) = &parts[0];
    // the state the first part is in, by which $ signs it would show
    let st = match (*cd || l.is_empty(), *rd || d.is_empty()) {
        (false, false) => 0,
        (true, true) => 1,
        (false, true) => 2,
        (true, false) => 3,
    };
    let (ncd, nrd) = [(true, true), (false, true), (true, false), (false, false)][st];
    let new: Vec<String> = parts
        .iter()
        .map(|(_, l, _, d)| {
            let mut o = String::new();
            if ncd && !l.is_empty() {
                o.push('$');
            }
            o.push_str(l);
            if nrd && !d.is_empty() {
                o.push('$');
            }
            o.push_str(d);
            o
        })
        .collect();
    let new = new.join(":");
    let mut out: String = ch[..s].iter().collect();
    out.push_str(&new);
    let at = out.chars().count();
    out.extend(&ch[e..]);
    Some((out, at))
}

pub fn set_cursor_end(ctx: &egui::Context, id: Id, n: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
        st.store(ctx, id);
    }
}

/// Options of a dropdown that lists a range's values. Err(Some(sheet)) = that tab isn't loaded.
fn range_options(d: &crate::app::Doc, rf: &str) -> Result<Vec<String>, Option<i64>> {
    let (sheet, range) = split_ref(rf);
    let s = match &sheet {
        Some(t) => d.book.sheets.iter().find(|s| &s.title == t),
        None => d.cur(),
    }
    .ok_or(None)?;
    let Some(g) = s.grid.as_ref() else { return Err(Some(s.id)) };
    let rg = parse_open_range(&range, g.cells.len()).ok_or(None)?;
    let mut out: Vec<String> = vec![];
    for r in rg.r0..rg.r1.min(g.cells.len()) {
        for c in rg.c0..rg.c1 {
            if let Some(x) = g.get(r, c).map(|x| x.shown.trim().to_string()).filter(|x| !x.is_empty())
                && !out.contains(&x) {
                    out.push(x);
                }
        }
    }
    Ok(out)
}

/// Starts editing the active cell. `initial` replaces the content (typing); None keeps it (F2).
pub fn start_edit(d: &mut Doc, initial: Option<String>, quick: bool) {
    let (r, c) = d.anchor;
    let orig = d.grid().and_then(|g| g.get(r, c)).map(|c| c.input.clone()).unwrap_or_default();
    // typed text can be completed from the column; text being edited only once more is typed
    let vs_len = if initial.is_some() { 0 } else { orig.len() };
    let text = initial.unwrap_or_else(|| orig.clone());
    d.edit = Some(Edit { sheet: d.sheet, r, c, text, orig, quick, focus: EditFocus::Cell, focus_req: true, had_focus: false, ref_span: None, ref_anchor: None, hold: 0, ac_sel: 0, ac_off: None, vs_len, vs_grew: false, vs_off: None });
    d.list_open = None;
    d.scroll_to_sel = true;
}

fn checkbox_rect(cr: Rect, cell: &Cell, z: f32, rtl: bool) -> Rect {
    let s = 14.0 * z;
    let x = match halign(cell, rtl) {
        HAlign::Left => cr.left() + pad(z) + s / 2.0,
        HAlign::Right => cr.right() - pad(z) - s / 2.0,
        HAlign::Center => cr.center().x,
    };
    Rect::from_center_size(pos2(x, cr.center().y), vec2(s, s))
}

// ------------------------------------------------------------------ drawing

#[allow(clippy::too_many_arguments)]
fn draw_cells(p: &Painter, geo: &G, g: &Grid, sx: bool, sy: bool, pal: &Pal, hide_grid: bool, formulas: bool, editing: Option<(usize, usize)>) {
    let cols = geo.vis_cols(sx);
    let rows = geo.vis_rows(sy);
    if cols.is_empty() || rows.is_empty() {
        return;
    }
    let z = geo.z;
    let vis = Range { r0: rows.start, r1: rows.end, c0: cols.start, c1: cols.end };
    let merges: Vec<Range> = g.merges.iter().filter(|m| m.intersects(&vis)).copied().collect();
    let in_merge = |r: usize, c: usize| merges.iter().any(|m| m.contains(r, c));

    // backgrounds
    for r in rows.clone() {
        let (t, b) = geo.ys(r, sy);
        if b - t <= 0.0 {
            continue;
        }
        for c in cols.clone() {
            if let Some(bg) = back(g, r, c, pal) {
                let (l, rr) = geo.xs(c, sx);
                p.rect_filled(Rect::from_min_max(pos2(l, t), pos2(rr, b)), 0.0, bg);
            }
        }
    }
    // grid lines
    if !hide_grid {
        let line = Stroke::new(1.0, pal.grid);
        let (x0, x1) = geo.qx(sx);
        let (y0, y1) = geo.qy(sy);
        for c in cols.clone() {
            let (l, r) = geo.xs(c, sx);
            if r - l <= 0.0 {
                continue;
            }
            let x = if geo.rtl { l + 0.5 } else { r - 0.5 };
            p.line_segment([pos2(x, y0), pos2(x, y1)], line);
        }
        for r in rows.clone() {
            let (t, b) = geo.ys(r, sy);
            if b - t <= 0.0 {
                continue;
            }
            p.line_segment([pos2(x0, b - 0.5), pos2(x1, b - 0.5)], line);
        }
        // re-cover lines inside filled cells
        for r in rows.clone() {
            let (t, b) = geo.ys(r, sy);
            for c in cols.clone() {
                let bg = back(g, r, c, pal);
                if let Some(bg) = bg
                    && c + 1 < geo.cols && back(g, r, c + 1, pal).is_some() {
                        let (l, rr) = geo.xs(c, sx);
                        let x = if geo.rtl { l + 0.5 } else { rr - 0.5 };
                        p.line_segment([pos2(x, t), pos2(x, b - 1.0)], Stroke::new(1.0, bg));
                    }
            }
        }
    }
    // merged cells: one background over the whole area
    for m in &merges {
        let rr = geo.range_rect(m, sx, sy);
        let bg = back(g, m.r0, m.c0, pal).unwrap_or(pal.cell_bg);
        let fill = if hide_grid { rr } else { Rect::from_min_max(rr.min, rr.max - vec2(1.0, 1.0)) };
        p.rect_filled(if geo.rtl { fill.translate(vec2(1.0, 0.0)) } else { fill }, 0.0, bg);
    }

    // text
    for r in rows.clone() {
        let (t, b) = geo.ys(r, sy);
        if b - t <= 0.0 {
            continue;
        }
        let Some(row) = g.cells.get(r) else { continue };
        for c in cols.clone() {
            let Some(cell) = row.get(c) else { break };
            if cell.is_empty() || in_merge(r, c) || editing == Some((r, c)) {
                continue;
            }
            let (l, rr) = geo.xs(c, sx);
            if rr - l <= 0.0 {
                continue;
            }
            let cr = Rect::from_min_max(pos2(l, t), pos2(rr, b));
            draw_text(p, geo, g, cell, r, c, cr, sx, pal, formulas, true);
        }
    }
    for m in &merges {
        if editing == Some((m.r0, m.c0)) {
            continue;
        }
        if let Some(cell) = g.get(m.r0, m.c0).filter(|c| !c.is_empty()) {
            let rr = geo.range_rect(m, sx, sy);
            draw_text(p, geo, g, cell, m.r0, m.c0, rr, sx, pal, formulas, false);
        }
    }

    // borders
    for r in rows.clone() {
        let Some(row) = g.cells.get(r) else { continue };
        let (t, b) = geo.ys(r, sy);
        for c in cols.clone() {
            let Some(f) = row.get(c).and_then(|x| x.fmt.as_ref()) else { continue };
            if f.borders.iter().all(|b| b.is_none()) {
                continue;
            }
            let (l, rr) = geo.xs(c, sx);
            let rect = Rect::from_min_max(pos2(l, t), pos2(rr, b));
            let (left, right) = if geo.rtl { (f.borders[3], f.borders[2]) } else { (f.borders[2], f.borders[3]) };
            let edges = [
                (f.borders[0], rect.left_top(), rect.right_top()),
                (f.borders[1], rect.left_bottom() - vec2(0.0, 0.5), rect.right_bottom() - vec2(0.0, 0.5)),
                (left, rect.left_top(), rect.left_bottom()),
                (right, rect.right_top() - vec2(0.5, 0.0), rect.right_bottom() - vec2(0.5, 0.0)),
            ];
            for (bd, a, bb) in edges {
                let Some(bd) = bd else { continue };
                let col = if pal.dark && bd.color == Color32::BLACK { pal.text } else { bd.color };
                let s = Stroke::new(bd.width * z.max(0.75), col);
                if bd.dashed {
                    p.extend(Shape::dashed_line(&[a, bb], s, 3.0, 2.0));
                } else if bd.double {
                    let n = if a.x == bb.x { vec2(1.5, 0.0) } else { vec2(0.0, 1.5) };
                    p.line_segment([a - n, bb - n], Stroke::new(1.0, col));
                    p.line_segment([a + n, bb + n], Stroke::new(1.0, col));
                } else {
                    p.line_segment([a, bb], s);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text(p: &Painter, geo: &G, g: &Grid, cell: &Cell, r: usize, c: usize, cr: Rect, sx: bool, pal: &Pal, formulas: bool, can_overflow: bool) {
    let z = geo.z;
    let bg = back(g, r, c, pal);
    let color = text_color(cell, pal, bg);
    let f = cell.fmt.as_deref();
    // checkbox
    if cell.validation == Some(Validation::Checkbox) && !formulas {
        let bx = checkbox_rect(cr, cell, z, geo.rtl);
        let checked = cell.checked();
        let box_col = f.and_then(|f| f.fg).unwrap_or(if pal.dark { Color32::from_gray(170) } else { Color32::from_gray(95) });
        if checked {
            p.rect_filled(bx, 2.0 * z, box_col);
            let on = on_color(box_col);
            let pts = [bx.left_center() + vec2(bx.width() * 0.2, 0.0), pos2(bx.center().x - bx.width() * 0.08, bx.bottom() - bx.height() * 0.25), pos2(bx.right() - bx.width() * 0.18, bx.top() + bx.height() * 0.25)];
            p.line_segment([pts[0], pts[1]], Stroke::new(2.0 * z, on));
            p.line_segment([pts[1], pts[2]], Stroke::new(2.0 * z, on));
        } else {
            p.rect_stroke(bx, 2.0 * z, Stroke::new(1.5 * z.max(0.8), box_col), StrokeKind::Inside);
        }
        return;
    }
    // =IMAGE() / =SPARKLINE(): drawn here, Google sends no value for them
    if !formulas
        && let Some(v) = crate::visuals::visual(cell, g) {
            crate::visuals::draw(p, cr, &v, z, pal.dark);
            markers(p, geo, cell, cr, pal);
            return;
        }
    let text = if formulas && !cell.input.is_empty() { cell.input.as_str() } else { cell.shown.as_str() };
    let dropdown = cell.validation.as_ref().is_some_and(|v| v.is_dropdown());
    let arrow_w = if dropdown { 16.0 * z } else { 0.0 };
    let inner_w = cr.width() - 2.0 * pad(z) - arrow_w;
    let galley = cell_galley(p, text, cell, color, z, inner_w, Tone::of(bg, pal));
    let gw = galley.size().x;
    let gh = galley.size().y;
    let mut al = halign(cell, geo.rtl);
    if formulas && cell.input.starts_with('=') {
        al = if geo.rtl { HAlign::Right } else { HAlign::Left };
    }
    let wrap = f.map(|f| f.wrap).unwrap_or_default();
    // how far text may spill into empty neighbours
    let mut area = cr;
    if can_overflow && wrap == Wrap::Overflow && cell.kind != Kind::Number && gw > inner_w && !dropdown {
        // visual directions the text may spill into
        let spill_right = matches!(al, HAlign::Left | HAlign::Center);
        let spill_left = matches!(al, HAlign::Right | HAlign::Center);
        // "forward" = increasing column index
        let fwd = if geo.rtl { spill_left } else { spill_right };
        let back = if geo.rtl { spill_right } else { spill_left };
        if fwd {
            let mut k = c + 1;
            while k < geo.cols && k < c + 30 && g.is_blank(r, k) && g.merge_at(r, k).is_none() && area.width() < gw + 2.0 * pad(z) {
                let (l, rr) = geo.xs(k, sx);
                area = area.union(Rect::from_min_max(pos2(l, cr.top()), pos2(rr, cr.bottom())));
                k += 1;
            }
        }
        if back {
            let mut k = c;
            while k > 0 && k + 30 > c && g.is_blank(r, k - 1) && g.merge_at(r, k - 1).is_none() && area.width() < gw + 2.0 * pad(z) {
                k -= 1;
                let (l, rr) = geo.xs(k, sx);
                area = area.union(Rect::from_min_max(pos2(l, cr.top()), pos2(rr, cr.bottom())));
            }
        }
    }
    let inner = area.shrink2(vec2(pad(z), 0.0));
    let x = match al {
        HAlign::Left => if geo.rtl && dropdown { inner.left() + arrow_w } else { inner.left() },
        HAlign::Right => if !geo.rtl && dropdown { inner.right() - arrow_w - gw } else { inner.right() - gw },
        HAlign::Center => inner.center().x - gw / 2.0,
    };
    // numbers that don't fit: Google shows them clipped at the left
    let x = if cell.kind == Kind::Number && gw > inner.width() && al == HAlign::Right { inner.left() } else { x };
    let y = match f.map(|f| f.valign).unwrap_or_default() {
        VAlign::Top => cr.top() + 2.0 * z,
        VAlign::Middle => cr.center().y - gh / 2.0,
        VAlign::Bottom => cr.bottom() - gh - 2.0 * z,
    };
    let draw_x = if galley.job.halign == Align::RIGHT { x + gw } else { x };
    let clip = p.clip_rect().intersect(area.shrink(0.5));
    p.with_clip_rect(clip).galley(pos2(draw_x, y), galley, color);
    if dropdown {
        let ax = if geo.rtl { cr.left() + pad(z) + arrow_w / 2.0 } else { cr.right() - pad(z) - arrow_w / 2.0 };
        p.with_clip_rect(clip).text(pos2(ax, cr.center().y), Align2::CENTER_CENTER, icon::DOWN, font(9.0 * z), pal.dim);
    }
    markers(p, geo, cell, cr, pal);
}

/// The note (black) and error (red) triangles in a cell's corner.
fn markers(p: &Painter, geo: &G, cell: &Cell, cr: Rect, pal: &Pal) {
    let z = geo.z;
    let corner = |col: Color32| {
        let s = 6.0 * z.max(0.8);
        let pts = if geo.rtl {
            vec![cr.left_top(), cr.left_top() + vec2(s, 0.0), cr.left_top() + vec2(0.0, s)]
        } else {
            vec![cr.right_top(), cr.right_top() - vec2(s, 0.0), cr.right_top() + vec2(0.0, s)]
        };
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    };
    if cell.note.is_some() {
        corner(if pal.dark { Color32::from_rgb(0xfb, 0xbc, 0x04) } else { Color32::BLACK });
    }
    if cell.kind == Kind::Error {
        corner(Color32::from_rgb(0xd9, 0x30, 0x25));
    }
}

fn draw_selection(p: &Painter, geo: &G, d: &Doc, sel: Range, sx: bool, sy: bool, pal: &Pal) {
    let z = geo.z;
    // find matches
    if let Some(f) = d.find.as_ref() {
        for (i, (r, c)) in f.matches.iter().enumerate() {
            if *r >= geo.rows || *c >= geo.cols || (*c >= geo.fc) != sx || (*r >= geo.fr) != sy {
                continue;
            }
            let rr = geo.range_rect(&Range::cell(*r, *c), sx, sy);
            if i == f.idx {
                p.rect_stroke(rr, 0.0, Stroke::new(2.0, pal.green), StrokeKind::Inside);
            } else {
                p.rect_filled(rr, 0.0, Color32::from_rgba_unmultiplied(0xfb, 0xbc, 0x04, 60));
            }
        }
    }
    if sel.r0 >= geo.rows || sel.c0 >= geo.cols {
        return;
    }
    let tint = pal.sel.gamma_multiply(if pal.dark { 0.18 } else { 0.1 });
    let clip = |r: &Range| Range { r1: r.r1.min(geo.rows), c1: r.c1.min(geo.cols), ..*r };
    for o in d.others().iter().filter(|o| o.r0 < geo.rows && o.c0 < geo.cols) {
        let r = geo.range_rect(&clip(o), sx, sy);
        p.rect_filled(r, 0.0, tint);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, pal.sel), StrokeKind::Inside);
    }
    let sel = clip(&sel);
    let rr = geo.range_rect(&sel, sx, sy);
    if !sel.is_cell() && d.expand(Range::cell(d.anchor.0, d.anchor.1)) != sel {
        p.rect_filled(rr, 0.0, tint);
    }
    let active = d.expand(Range::cell(d.anchor.0.min(geo.rows - 1), d.anchor.1.min(geo.cols - 1)));
    let ar = geo.range_rect(&active, sx, sy);
    // a selection that is all in hidden (or filtered out) rows/columns shows nothing, like Google
    let shown = rr.height() >= 1.0 && rr.width() >= 1.0;
    if shown {
        p.rect_stroke(rr, 0.0, Stroke::new(1.0, pal.sel), StrokeKind::Inside);
    }
    if ar.height() >= 1.0 && ar.width() >= 1.0 {
        p.rect_stroke(ar, 0.0, Stroke::new(2.0, pal.sel), StrokeKind::Inside);
    }
    // fill handle
    if shown && d.edit.is_none() && !d.multi() {
        let corner = if geo.rtl { rr.left_bottom() } else { rr.right_bottom() };
        let h = Rect::from_center_size(corner - vec2(if geo.rtl { -1.0 } else { 1.0 }, 1.0), vec2(6.0 * z.max(0.9), 6.0 * z.max(0.9)));
        p.rect_filled(h.expand(1.0), 0.0, pal.cell_bg);
        p.rect_filled(h, 0.0, pal.sel);
    }
    if let Some(to) = d.fill_to.filter(|_| matches!(d.drag, Some(Drag::Fill { .. }))) {
        let fr = geo.range_rect(&to, sx, sy);
        p.extend(Shape::dashed_line(&[fr.left_top(), fr.right_top(), fr.right_bottom(), fr.left_bottom(), fr.left_top()], Stroke::new(1.5, pal.dim), 4.0, 3.0));
    }
    // where dragged cells will land
    if let Some(to) = d.move_to.filter(|_| matches!(d.drag, Some(Drag::Move { .. }))) {
        let fr = geo.range_rect(&Range { r1: to.r1.min(geo.rows), c1: to.c1.min(geo.cols), ..to }, sx, sy);
        p.rect_stroke(fr, 0.0, Stroke::new(2.5, pal.sel.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    // copied range ("marching ants"), or the one paint format took its look from
    let copied = d.clip.as_ref().map(|c| (c.sheet, c.range));
    if let Some((_, range)) = d.paint.or(copied).filter(|c| c.0 == d.sheet) {
        let cr = geo.range_rect(&range, sx, sy);
        p.extend(Shape::dashed_line(&[cr.left_top(), cr.right_top(), cr.right_bottom(), cr.left_bottom(), cr.left_top()], Stroke::new(2.0, pal.sel), 5.0, 4.0));
    }
}

/// Where rows (or columns) hidden by hand sit between visible ones on screen: (the edge between
/// the two visible neighbours, first hidden, end). Rows a filter hides don't get arrows.
fn hidden_marks(geo: &G, d: &Doc, rows: bool) -> Vec<(f32, usize, usize)> {
    let Some(g) = d.grid() else { return vec![] };
    let filtered: Vec<usize> = if rows { g.filter.as_ref().map(|f| f.hidden_rows.iter().map(|h| h.0).collect()).unwrap_or_default() } else { vec![] };
    let mut out = vec![];
    for scrolled in [false, true] {
        let items: Vec<usize> = if rows { geo.vis_rows(scrolled).collect() } else { geo.vis_cols(scrolled).collect() };
        let mut run: Option<usize> = None;
        for i in items {
            let (a, b) = if rows { geo.ys(i, scrolled) } else { geo.xs(i, scrolled) };
            if b - a <= 0.0 {
                if filtered.contains(&i) {
                    run = None;
                } else {
                    run.get_or_insert(i);
                }
                continue;
            }
            if let Some(s) = run.take() {
                let edge = if !rows && geo.rtl { b } else { a };
                out.push((edge, s, i));
            }
        }
    }
    out
}

/// The arrows' hit boxes, and where they're drawn: (box, first hidden, end).
fn mark_boxes(geo: &G, d: &Doc, rows: bool) -> Vec<(Rect, usize, usize)> {
    // at the header's inner edge, clear of the numbers
    let cx = if geo.rtl { geo.body.right() + 8.0 } else { geo.body.left() - 8.0 };
    let cy = geo.body.top() - geo.hh / 2.0;
    hidden_marks(geo, d, rows)
        .into_iter()
        .map(|(e, a, b)| {
            let r = if rows { Rect::from_center_size(pos2(cx, e), vec2(13.0, 20.0)) } else { Rect::from_center_size(pos2(e, cy), vec2(20.0, 14.0)) };
            (r, a, b)
        })
        .collect()
}

fn hidden_mark_at(geo: &G, d: &Doc, rows: bool, pos: egui::Pos2) -> Option<(usize, usize)> {
    mark_boxes(geo, d, rows).into_iter().find(|(r, ..)| r.contains(pos)).map(|(_, a, b)| (a, b))
}

fn draw_hidden_marks(p: &Painter, geo: &G, d: &Doc, pal: &Pal) {
    for rows in [true, false] {
        for (r, ..) in mark_boxes(geo, d, rows) {
            p.rect_filled(r, 2.0, pal.cell_bg);
            p.rect_stroke(r, 2.0, Stroke::new(1.0, pal.grid), StrokeKind::Inside);
            let c = r.center();
            let s = 3.5;
            let tri = |pts: [egui::Pos2; 3]| Shape::convex_polygon(pts.to_vec(), pal.dim, Stroke::NONE);
            if rows {
                p.add(tri([pos2(c.x - s, c.y - 2.5), pos2(c.x + s, c.y - 2.5), pos2(c.x, c.y - 2.5 - s)]));
                p.add(tri([pos2(c.x - s, c.y + 2.5), pos2(c.x, c.y + 2.5 + s), pos2(c.x + s, c.y + 2.5)]));
            } else {
                p.add(tri([pos2(c.x - 2.5, c.y - s), pos2(c.x - 2.5, c.y + s), pos2(c.x - 2.5 - s, c.y)]));
                p.add(tri([pos2(c.x + 2.5, c.y - s), pos2(c.x + 2.5 + s, c.y), pos2(c.x + 2.5, c.y + s)]));
            }
        }
    }
}

fn draw_headers(p: &Painter, geo: &G, d: &Doc, pal: &Pal) {
    let ranges = d.ranges();
    let z = geo.z;
    let top = geo.body.top() - geo.hh;
    let hdr_font = font(11.5 * z.max(0.85));
    let hdr_bold = bold(11.5 * z.max(0.85));
    let line = Stroke::new(1.0, pal.grid);
    // is this column / row in the selection, and selected from end to end?
    let col_on = |c: usize| {
        let hit = || ranges.iter().filter(move |s| c >= s.c0 && c < s.c1);
        (hit().next().is_some(), hit().any(|s| s.r0 == 0 && s.r1 >= geo.rows))
    };
    let row_on = |r: usize| {
        let hit = || ranges.iter().filter(move |s| r >= s.r0 && r < s.r1);
        (hit().next().is_some(), hit().any(|s| s.c0 == 0 && s.c1 >= geo.cols))
    };
    // column headers
    for scrolled in [true, false] {
        let (x0, x1) = geo.qx(scrolled);
        if x1 <= x0 {
            continue;
        }
        let clip = Rect::from_min_max(pos2(x0, top), pos2(x1, geo.body.top()));
        let hp = p.with_clip_rect(clip);
        hp.rect_filled(clip, 0.0, pal.header);
        for c in geo.vis_cols(scrolled) {
            let (l, r) = geo.xs(c, scrolled);
            if r - l <= 0.0 {
                continue;
            }
            let rect = Rect::from_min_max(pos2(l, top), pos2(r, geo.body.top()));
            let (on, full_cols) = col_on(c);
            if on {
                hp.rect_filled(rect, 0.0, if full_cols { pal.sel } else { pal.header_sel });
            }
            let col = if on && full_cols { Color32::WHITE } else if on { pal.text } else { pal.dim };
            hp.text(rect.center(), Align2::CENTER_CENTER, col_name(c), if on { hdr_bold.clone() } else { hdr_font.clone() }, col);
            let x = if geo.rtl { l + 0.5 } else { r - 0.5 };
            hp.line_segment([pos2(x, top), pos2(x, geo.body.top())], line);
        }
        hp.line_segment([pos2(x0, geo.body.top() - 0.5), pos2(x1, geo.body.top() - 0.5)], line);
    }
    // row headers
    let (hx0, hx1) = if geo.rtl { (geo.body.right(), geo.body.right() + geo.hw) } else { (geo.body.left() - geo.hw, geo.body.left()) };
    for scrolled in [true, false] {
        let (y0, y1) = geo.qy(scrolled);
        if y1 <= y0 {
            continue;
        }
        let clip = Rect::from_min_max(pos2(hx0, y0), pos2(hx1, y1));
        let hp = p.with_clip_rect(clip);
        hp.rect_filled(clip, 0.0, pal.header);
        for r in geo.vis_rows(scrolled) {
            let (t, b) = geo.ys(r, scrolled);
            if b - t <= 0.0 {
                continue;
            }
            let rect = Rect::from_min_max(pos2(hx0, t), pos2(hx1, b));
            let (on, full_rows) = row_on(r);
            if on {
                hp.rect_filled(rect, 0.0, if full_rows { pal.sel } else { pal.header_sel });
            }
            let col = if on && full_rows { Color32::WHITE } else if on { pal.text } else { pal.dim };
            hp.text(rect.center(), Align2::CENTER_CENTER, format!("{}", r + 1), if on { hdr_bold.clone() } else { hdr_font.clone() }, col);
            hp.line_segment([pos2(hx0, b - 0.5), pos2(hx1, b - 0.5)], line);
        }
        let x = if geo.rtl { hx0 + 0.5 } else { hx1 - 0.5 };
        hp.line_segment([pos2(x, y0), pos2(x, y1)], line);
    }
    // corner
    let corner = Rect::from_min_max(pos2(hx0, top), pos2(hx1, geo.body.top()));
    p.rect_filled(corner, 0.0, pal.header);
    p.rect_stroke(corner, 0.0, line, StrokeKind::Inside);
    // Google's freeze bars, ready to drag, when nothing is frozen yet
    let bar = if pal.dark { Color32::from_gray(90) } else { Color32::from_gray(196) };
    if geo.fr == 0 {
        p.rect_filled(Rect::from_min_max(pos2(hx0, corner.bottom() - 4.0), pos2(hx1, corner.bottom())), 0.0, bar);
    }
    if geo.fc == 0 {
        let x = if geo.rtl { hx0 } else { hx1 - 4.0 };
        p.rect_filled(Rect::from_min_max(pos2(x, top), pos2(x + 4.0, corner.bottom())), 0.0, bar);
    }
    draw_hidden_marks(p, geo, d, pal);
}

/// The column freeze bar when no columns are frozen: the corner's inner edge.
fn fc_zero_bar(geo: &G, pos: egui::Pos2) -> bool {
    geo.fc == 0 && (pos.x - geo.mirror(geo.body.left())).abs() <= 4.0
}

/// The AutoComplete suggestion under the cell being edited: the typed part, then the rest.
fn value_hint_ui(ui: &mut egui::Ui, d: &mut Doc, full: &str, cell: Rect, pal: Pal) {
    let Some(e) = d.edit.as_ref() else { return };
    let typed = e.text.chars().count();
    let rest: String = full.chars().skip(typed).collect();
    let head: String = full.chars().take(typed).collect();
    let mut clicked = false;
    egui::Area::new(Id::unique("value_hint"))
        .fixed_pos(cell.left_bottom() + vec2(0.0, 4.0))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                let mut job = egui::text::LayoutJob::default();
                job.append(&head, 0.0, egui::TextFormat { font_id: font(13.0), color: pal.text, ..Default::default() });
                job.append(&rest, 0.0, egui::TextFormat { font_id: bold(13.0), color: pal.accent, ..Default::default() });
                job.wrap.max_width = 420.0;
                job.wrap.max_rows = 2;
                if ui.add(egui::Button::selectable(false, job)).clicked() {
                    clicked = true;
                }
                ui.label(egui::RichText::new("Enter or Tab to use it · Esc to dismiss").size(11.0).color(pal.dim));
            });
        });
    if clicked {
        let ids = (d.cell_edit_id, d.bar_edit_id);
        if let Some(e) = d.edit.as_mut() {
            e.text = full.to_string();
            e.vs_len = e.text.len();
            e.vs_grew = false;
            e.hold = 3;
            let id = if e.focus == EditFocus::Bar { ids.1 } else { ids.0 };
            if let Some(id) = id {
                set_cursor_end(ui.ctx(), id, e.text.chars().count());
            }
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn f4_cycles_references() {
        let step = |t: &str, c: usize| cycle_ref(t, c).unwrap();
        assert_eq!(step("=A1", 3), ("=$A$1".into(), 5));
        assert_eq!(step("=$A$1", 5), ("=A$1".into(), 4));
        assert_eq!(step("=A$1", 4), ("=$A1".into(), 4));
        assert_eq!(step("=$A1", 4), ("=A1".into(), 3));
        assert_eq!(step("=SUM(B2:C9)+1", 7), ("=SUM($B$2:$C$9)+1".into(), 14));
        assert_eq!(step("=Sheet2!A1", 10).0, "=Sheet2!$A$1");
        assert!(cycle_ref("=SUM(", 4).is_none());
        assert!(cycle_ref("=1+", 3).is_none());
        assert!(cycle_ref("=1+2", 4).is_none());
        assert_eq!(step("=A:A", 4).0, "=$A:$A");
    }
    use super::*;

    fn text_cell(s: &str) -> Cell {
        Cell { shown: s.into(), input: s.into(), ..Default::default() }
    }

    /// Auto fit on a tab: long text widens its column, wrapped text makes its row taller,
    /// and a big tab is measured quickly.
    #[test]
    fn auto_fit() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear(); // debug builds insist the font texture update is handled
        let p = Painter::new(ctx.clone(), egui::LayerId::background(), Rect::EVERYTHING);
        let mut wrapped = text_cell("a long note that has to wrap onto several lines in a narrow column");
        wrapped.fmt = Some(Box::new(Fmt { wrap: Wrap::Wrap, ..Default::default() }));
        let g = Grid {
            cells: vec![vec![text_cell("short"), text_cell("a rather long piece of text that needs room"), wrapped]],
            ..Default::default()
        };
        let mut cache = Default::default();
        let f = compute_fit(&p, &g, false, |_| false, &mut cache);
        assert!(f.w[0] < DEFAULT_COL_W, "short text needs less than a column: {}", f.w[0]);
        assert!(f.w[1] > DEFAULT_COL_W, "long text needs a wider column: {}", f.w[1]);
        assert_eq!(f.w[2], 0.0, "wrapped text doesn't widen its column");
        assert!(f.h[0] > 2.0 * DEFAULT_ROW_H, "wrapped text makes the row taller: {}", f.h[0]);

        // one line of default text fits a default row exactly
        let one = compute_fit(&p, &Grid { cells: vec![vec![text_cell("Ag")]], ..Default::default() }, false, |_| false, &mut cache);
        assert!((one.h[0] - DEFAULT_ROW_H).abs() <= 1.0, "{}", one.h[0]);

        // 2000 rows x 15 columns of mostly different text
        let big = Grid {
            cells: (0..2000).map(|r| (0..15).map(|c| text_cell(&format!("Row {r} item {c} {}", r * 7 % 13))).collect()).collect(),
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let _ = compute_fit(&p, &big, false, |_| false, &mut Default::default());
        let first = t.elapsed();
        let t = std::time::Instant::now();
        let _ = compute_fit(&p, &big, false, |_| false, &mut cache);
        let _ = compute_fit(&p, &big, false, |_| false, &mut cache);
        println!("auto fit, 30 000 cells: {first:?} first, {:?} again", t.elapsed() / 2);
    }

    fn geo(rtl: bool) -> G {
        let col_x: Vec<f32> = (0..=10).map(|i| i as f32 * 100.0).collect();
        let row_y: Vec<f32> = (0..=50).map(|i| i as f32 * 20.0).collect();
        G {
            body: Rect::from_min_max(pos2(50.0, 30.0), pos2(550.0, 330.0)),
            hw: 50.0,
            hh: 30.0,
            fx: 100.0,
            fy: 20.0,
            col_x,
            row_y,
            fc: 1,
            fr: 1,
            sx: 250.0,
            sy: 40.0,
            rtl,
            rows: 50,
            cols: 10,
            z: 1.0,
        }
    }

    #[test]
    fn hit_testing() {
        let g = geo(false);
        assert_eq!(g.col_at(60.0), 0); // frozen column
        assert_eq!(g.col_at(160.0), 3); // 110 into the scroll area + 250 scroll = 360 → col 3
        assert_eq!(g.row_at(35.0), 0);
        assert_eq!(g.row_at(55.0), 3); // 25 + 40 = 65 → row 3
        let (l, r) = g.xs(3, true);
        assert_eq!((l, r), (100.0, 200.0));
        let g = geo(true);
        assert_eq!(g.col_at(540.0), 0);
        let (l, r) = g.xs(0, false);
        assert_eq!((l, r), (450.0, 550.0));
        assert_eq!(g.vis_cols(true), 3..8);
    }

    #[test]
    fn fill_down_stops_with_the_data_beside_it() {
        let mut g = Grid::default();
        for r in 0..6 {
            *g.get_mut(r, 0) = text_cell("x");
        }
        for r in 0..4 {
            *g.get_mut(r, 3) = text_cell("y");
        }
        assert_eq!(fill_end(&g, Range::cell(0, 1), 100), 6); // along the left
        assert_eq!(fill_end(&g, Range::cell(0, 2), 100), 4); // nothing on the left: along the right
        assert_eq!(fill_end(&g, Range::cell(7, 1), 100), 8); // nothing beside it
        assert_eq!(fill_end(&g, Range::cell(0, 1), 3), 3); // the sheet ends first
        assert_eq!(fill_end(&g, Range::cell(0, 0), 100), 1); // the first column has no left side
    }

    #[test]
    fn refs() {
        assert_eq!(formula_refs("=SUM(A1:B3)+C4*\"D5\""), vec![Range { r0: 0, c0: 0, r1: 3, c1: 2 }, Range::cell(3, 2)]);
        assert_eq!(formula_refs("=LOG10(5)"), vec![]);
        let e = Edit { sheet: 0, r: 0, c: 0, text: "=SUM(".into(), orig: String::new(), quick: true, focus: EditFocus::Cell, focus_req: false, had_focus: true, ref_span: None, ref_anchor: None, hold: 0, ac_sel: 0, ac_off: None, vs_len: 0, vs_grew: false, vs_off: None };
        assert!(wants_ref(&e));
        let e = Edit { text: "=A1".into(), ..e };
        assert!(!wants_ref(&e));
    }
}
