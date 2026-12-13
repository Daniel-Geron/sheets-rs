//! Cells that show a picture instead of text: `=IMAGE(url, …)` and `=SPARKLINE(data, {options})`.
//! Google's API returns no value for these, so the app reads the formula and draws them itself.
//!
//! Images are downloaded straight from the web (Google's own site proxies them; this app can't).
//! To keep a shared spreadsheet from using that against you, a download:
//! - only goes to http(s) addresses on the public internet, never your PC or local network
//!   (so a cell can't poke your router), checked again on every redirect;
//! - never carries your Google sign-in;
//! - is capped in size, and the picture in pixels, before it is decoded.

use crate::model::{Cell, Grid, Kind, parse_cell, parse_open_range, split_ref};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use std::collections::HashMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// Settings → "Load pictures in IMAGE() cells". Set from the UI every frame.
static WEB_IMAGES: AtomicBool = AtomicBool::new(true);

pub fn set_web_images(on: bool) {
    WEB_IMAGES.store(on, Ordering::Relaxed);
}

/// What a cell's formula asks to draw.
#[derive(Debug, PartialEq)]
pub enum Visual {
    Image { url: String, mode: u8, h: Option<f32>, w: Option<f32> },
    Sparkline { data: Vec<Option<f64>>, opts: HashMap<String, String> },
}

/// The visual for a cell, if its whole formula is `=IMAGE(…)` or `=SPARKLINE(…)`.
pub fn visual(cell: &Cell, g: &Grid) -> Option<Visual> {
    let f = cell.input.trim_start();
    if !f.starts_with('=') || f.len() < 8 {
        return None;
    }
    if let Some(args) = call(f, "IMAGE") {
        let url = text_arg(args.first()?, g)?;
        let num = |i: usize| args.get(i).and_then(|a| num_arg(a, g));
        let mode = num(1).map_or(1, |m| m as u8).clamp(1, 4);
        return Some(Visual::Image { url, mode, h: num(2).map(|v| v as f32), w: num(3).map(|v| v as f32) });
    }
    if let Some(args) = call(f, "SPARKLINE") {
        let data = data_arg(args.first()?, g)?;
        let opts = args.get(1).map(|a| options(a)).unwrap_or_default();
        return Some(Visual::Sparkline { data, opts });
    }
    None
}

/// Draws the visual inside `cr` (screen rect of the cell). `z` is the zoom.
pub fn draw(p: &Painter, cr: Rect, v: &Visual, z: f32, dark: bool) {
    let p = p.with_clip_rect(p.clip_rect().intersect(cr.shrink(0.5)));
    match v {
        Visual::Image { url, mode, h, w } => draw_image(&p, cr, url, *mode, *h, *w, z),
        Visual::Sparkline { data, opts } => draw_sparkline(&p, cr.shrink2(vec2(3.0 * z, 3.0 * z)), data, opts, dark),
    }
}

// ------------------------------------------------------------------ formula parsing

/// The arguments of `=NAME(…)` when that call is the whole formula.
fn call<'a>(f: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let body = f.trim().strip_prefix('=')?.trim_start();
    if body.len() <= name.len() || !body[..name.len()].eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = body[name.len()..].trim_start().strip_prefix('(')?;
    let inner = rest.trim_end().strip_suffix(')')?;
    // the closing paren must be the call's own, not the end of something nested
    let args = split_top(inner, &[',', ';'])?;
    Some(args)
}

/// Splits at top-level separators (outside quotes, parentheses and braces). None if unbalanced.
fn split_top<'a>(s: &'a str, seps: &[char]) -> Option<Vec<&'a str>> {
    let mut out = vec![];
    let (mut depth, mut quoted, mut start) = (0i32, false, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '{' => depth += 1,
            ')' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            c if depth == 0 && seps.contains(&c) => {
                out.push(s[start..i].trim());
                start = i + ch.len_utf8();
            }
            _ => {}
        }
    }
    if depth != 0 || quoted {
        return None;
    }
    out.push(s[start..].trim());
    Some(out)
}

fn unquote(a: &str) -> Option<String> {
    let a = a.trim();
    (a.len() >= 2 && a.starts_with('"') && a.ends_with('"')).then(|| a[1..a.len() - 1].replace("\"\"", "\""))
}

/// A same-tab cell reference ("B2", "$B$2").
fn ref_cell<'a>(a: &str, g: &'a Grid) -> Option<&'a Cell> {
    let (sheet, r) = split_ref(a);
    if sheet.is_some() || r.contains(':') {
        return None;
    }
    let (row, col) = parse_cell(&r)?;
    g.get(row, col)
}

fn text_arg(a: &str, g: &Grid) -> Option<String> {
    unquote(a).or_else(|| ref_cell(a, g).map(|c| c.shown.clone())).filter(|s| !s.trim().is_empty())
}

fn num_arg(a: &str, g: &Grid) -> Option<f64> {
    a.trim().parse().ok().or_else(|| ref_cell(a, g).and_then(cell_number))
}

/// A cell's number: the typed value, or else what it shows ("$1,200.50", "12%").
pub fn cell_number(c: &Cell) -> Option<f64> {
    if c.kind != Kind::Number {
        return None;
    }
    if let Some(n) = c.uval.as_ref().and_then(|v| v["numberValue"].as_f64()) {
        return Some(n);
    }
    let s: String = c.shown.chars().filter(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '-' | 'E' | 'e')).collect();
    let n: f64 = s.parse().ok()?;
    let n = if c.shown.contains('(') && c.shown.contains(')') && n > 0.0 { -n } else { n };
    Some(if c.shown.trim_end().ends_with('%') { n / 100.0 } else { n })
}

/// SPARKLINE data: a range on this tab ("B2:M2", "A2:A") or an array ({1,2,3}).
fn data_arg(a: &str, g: &Grid) -> Option<Vec<Option<f64>>> {
    let a = a.trim();
    if let Some(inner) = a.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
        return Some(inner.split([',', ';', '\\']).map(|x| x.trim().parse().ok()).collect());
    }
    let (sheet, r) = split_ref(a);
    if sheet.is_some() {
        return None; // another tab's cells may not be loaded
    }
    let range = parse_open_range(&r, g.cells.len())?;
    let rows = range.r1.min(g.cells.len().max(range.r0 + 1));
    if range.area() > 100_000 {
        return None;
    }
    let mut out = vec![];
    for row in range.r0..rows {
        for col in range.c0..range.c1 {
            out.push(g.get(row, col).and_then(cell_number));
        }
    }
    // an open range ("A2:A") ends at the last number
    while out.len() > 1 && out.last() == Some(&None) {
        out.pop();
    }
    Some(out)
}

/// `{"charttype","column";"color","red"}` → {"charttype": "column", "color": "red"}.
fn options(a: &str) -> HashMap<String, String> {
    let Some(inner) = a.trim().strip_prefix('{').and_then(|x| x.strip_suffix('}')) else { return HashMap::new() };
    let items: Vec<String> = split_top(inner, &[',', ';', '\\'])
        .unwrap_or_default()
        .into_iter()
        .map(|x| unquote(x).unwrap_or_else(|| x.trim().to_string()))
        .collect();
    items.chunks(2).filter(|p| p.len() == 2).map(|p| (p[0].to_ascii_lowercase(), p[1].clone())).collect()
}

// ------------------------------------------------------------------ sparklines

pub fn color(s: &str) -> Option<Color32> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            6 => Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
            3 => Some(Color32::from_rgb(((v >> 8) & 15) as u8 * 17, ((v >> 4) & 15) as u8 * 17, (v & 15) as u8 * 17)),
            _ => None,
        };
    }
    let rgb: u32 = match s.as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "navy" => 0x000080,
        "teal" => 0x008080,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "gold" => 0xffd700,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "darkgreen" => 0x006400,
        "darkred" => 0x8b0000,
        "darkblue" => 0x00008b,
        "lightgreen" => 0x90ee90,
        "lightblue" => 0xadd8e6,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        _ => return None,
    };
    Some(Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

const BLUE: Color32 = Color32::from_rgb(0x42, 0x85, 0xf4);
const ORANGE: Color32 = Color32::from_rgb(0xf2, 0x99, 0x00);

fn draw_sparkline(p: &Painter, r: Rect, data: &[Option<f64>], opts: &HashMap<String, String>, dark: bool) {
    if r.width() < 2.0 || r.height() < 2.0 {
        return;
    }
    let opt = |k: &str| opts.get(k).map(|s| s.as_str());
    let num = |k: &str| opt(k).and_then(|s| s.trim().parse::<f64>().ok());
    let col = |k: &str, d: Color32| opt(k).and_then(color).unwrap_or(d);
    let on = |k: &str| opt(k).is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1");
    let zero_empty = opt("empty").is_some_and(|s| s.eq_ignore_ascii_case("zero"));
    let mut vals: Vec<Option<f64>> = data.iter().map(|v| v.or(zero_empty.then_some(0.0))).collect();
    if on("rtl") {
        vals.reverse();
    }
    let present: Vec<f64> = vals.iter().flatten().copied().collect();
    if present.is_empty() {
        return;
    }
    let kind = opt("charttype").unwrap_or("line").to_ascii_lowercase();
    let main = col("color", BLUE);
    let axis_col = col("axiscolor", if dark { Color32::from_gray(140) } else { Color32::from_gray(100) });
    match kind.as_str() {
        "bar" => {
            // one horizontal bar split into the values, alternating two colors
            let total: f64 = present.iter().map(|v| v.max(0.0)).sum();
            let max = num("max").unwrap_or(total).max(f64::EPSILON);
            let colors = [col("color1", BLUE), col("color2", ORANGE)];
            let mut x = r.left();
            for (i, v) in present.iter().enumerate() {
                let w = (v.max(0.0) / max) as f32 * r.width();
                let seg = Rect::from_min_max(pos2(x, r.top()), pos2((x + w).min(r.right()), r.bottom()));
                p.rect_filled(seg, 0.0, colors[i % 2]);
                x += w;
                if x >= r.right() {
                    break;
                }
            }
        }
        "column" | "winloss" => {
            let n = vals.len().max(1);
            let win = kind == "winloss";
            let (lo, hi) = if win {
                (-1.0, 1.0)
            } else {
                let lo = num("ymin").unwrap_or_else(|| present.iter().copied().fold(f64::INFINITY, f64::min).min(0.0));
                let hi = num("ymax").unwrap_or_else(|| present.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(0.0));
                (lo, if hi > lo { hi } else { lo + 1.0 })
            };
            let y_of = |v: f64| r.bottom() - ((v.clamp(lo, hi) - lo) / (hi - lo)) as f32 * r.height();
            let base = y_of(0.0);
            let slot = r.width() / n as f32;
            let gap = (slot * 0.2).clamp(0.0, 2.0);
            let (min, max) = (present.iter().copied().fold(f64::INFINITY, f64::min), present.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            let first = vals.iter().position(|v| v.is_some());
            let last = vals.iter().rposition(|v| v.is_some());
            for (i, v) in vals.iter().enumerate() {
                let Some(v) = *v else { continue };
                // (f64::signum gives 1 for 0, so not that)
                let shown = if !win { v } else if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
                if win && shown == 0.0 {
                    continue;
                }
                let mut c = if v < 0.0 { col("negcolor", main) } else { main };
                if v == min && opts.contains_key("lowcolor") {
                    c = col("lowcolor", c);
                }
                if v == max && opts.contains_key("highcolor") {
                    c = col("highcolor", c);
                }
                if Some(i) == first && opts.contains_key("firstcolor") {
                    c = col("firstcolor", c);
                }
                if Some(i) == last && opts.contains_key("lastcolor") {
                    c = col("lastcolor", c);
                }
                let x0 = r.left() + i as f32 * slot + gap / 2.0;
                let y = y_of(shown);
                let bar = Rect::from_min_max(pos2(x0, y.min(base)), pos2(x0 + (slot - gap).max(1.0), y.max(base).max(y.min(base) + 1.0)));
                p.rect_filled(bar, 0.0, c);
            }
            if on("axis") || win {
                p.line_segment([pos2(r.left(), base), pos2(r.right(), base)], Stroke::new(1.0, axis_col));
            }
        }
        _ => {
            // line
            let lo = num("ymin").unwrap_or_else(|| present.iter().copied().fold(f64::INFINITY, f64::min));
            let hi = num("ymax").unwrap_or_else(|| present.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            let n = vals.len();
            let x_of = |i: usize| if n <= 1 { r.center().x } else { r.left() + i as f32 / (n - 1) as f32 * r.width() };
            let y_of = |v: f64| if hi > lo { r.bottom() - ((v.clamp(lo, hi) - lo) / (hi - lo)) as f32 * r.height() } else { r.center().y };
            let pts: Vec<Pos2> = vals.iter().enumerate().filter_map(|(i, v)| v.map(|v| pos2(x_of(i), y_of(v)))).collect();
            let width = num("linewidth").unwrap_or(1.0).clamp(0.5, 10.0) as f32;
            if pts.len() == 1 {
                p.circle_filled(pts[0], width.max(1.5), main);
            } else {
                p.add(Shape::line(pts, Stroke::new(width, main)));
            }
        }
    }
}

// ------------------------------------------------------------------ images

enum Src {
    Loading,
    Ready(Arc<image::RgbaImage>),
    Failed,
}

#[derive(Default)]
struct Store {
    src: HashMap<String, Src>,
    /// scaled copies for the sizes on screen: (url, width px, height px)
    tex: HashMap<(String, u32, u32), egui::TextureHandle>,
    in_flight: usize,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Default::default);
const MAX_DOWNLOADS: usize = 4;
const MAX_BYTES: u64 = 15 * 1024 * 1024;

fn draw_image(p: &Painter, cr: Rect, url: &str, mode: u8, h: Option<f32>, w: Option<f32>, z: f32) {
    if !WEB_IMAGES.load(Ordering::Relaxed) || !is_web(url) {
        return;
    }
    let ctx = p.ctx().clone();
    let mut st = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let img = match st.src.get(url) {
        Some(Src::Ready(img)) => img.clone(),
        Some(_) => return,
        None => {
            if st.in_flight >= MAX_DOWNLOADS {
                ctx.request_repaint_after(Duration::from_millis(300));
                return;
            }
            st.in_flight += 1;
            st.src.insert(url.to_string(), Src::Loading);
            let url = url.to_string();
            std::thread::spawn(move || {
                let r = std::panic::catch_unwind(|| fetch(&url)).unwrap_or_else(|_| Err("decoder panicked".into()));
                let mut st = STORE.lock().unwrap_or_else(|e| e.into_inner());
                st.in_flight -= 1;
                if st.src.len() > 400 {
                    st.src.retain(|_, s| matches!(s, Src::Loading));
                    st.tex.clear();
                }
                st.src.insert(url, r.map(|i| Src::Ready(Arc::new(i))).unwrap_or(Src::Failed));
                ctx.request_repaint();
            });
            return;
        }
    };
    // where it goes, in points
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let area = cr.shrink(1.0);
    let size = match mode {
        2 => area.size(),
        3 => vec2(iw, ih) * z,
        4 => vec2(w.unwrap_or(iw), h.unwrap_or(ih)) * z,
        _ => {
            let s = (area.width() / iw).min(area.height() / ih);
            vec2(iw, ih) * s
        }
    };
    if size.x < 1.0 || size.y < 1.0 {
        return;
    }
    // snap to whole pixels: the rasterizer samples one texel per pixel
    let ppp = ctx.pixels_per_point();
    let (pw, ph) = ((size.x * ppp).round().clamp(1.0, 2048.0) as u32, (size.y * ppp).round().clamp(1.0, 2048.0) as u32);
    let min = area.center() - size / 2.0;
    let min = pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    let dest = Rect::from_min_size(min, vec2(pw as f32, ph as f32) / ppp);
    let key = (url.to_string(), pw, ph);
    if !st.tex.contains_key(&key) {
        if st.tex.len() > 300 {
            st.tex.clear();
        }
        let scaled = image::imageops::resize(img.as_ref(), pw, ph, image::imageops::FilterType::Triangle);
        let ci = egui::ColorImage::from_rgba_unmultiplied([pw as usize, ph as usize], scaled.as_raw());
        let t = ctx.load_texture(format!("cellimg:{url}:{pw}x{ph}"), ci, egui::TextureOptions::NEAREST);
        st.tex.insert(key.clone(), t);
    }
    let id = st.tex[&key].id();
    drop(st);
    p.image(id, dest, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

fn is_web(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    (l.starts_with("https://") || l.starts_with("http://")) && !url.chars().any(|c| c.is_control() || c == ' ')
}

/// (scheme, host, port) of an http(s) URL. Refuses user:password@ forms.
fn host_of(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let auth = rest.split(['/', '?', '#']).next()?;
    if auth.contains('@') || auth.is_empty() {
        return None;
    }
    let default = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        (h.to_string(), after.strip_prefix(':').map_or(Some(default), |p| p.parse().ok())?)
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()?),
            None => (auth.to_string(), default),
        }
    };
    (scheme == "http" || scheme == "https").then_some((scheme, host, port))
}

/// True for addresses on the public internet (not this PC, the local network, or reserved).
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1])) // carrier-grade NAT
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return is_public(IpAddr::V4(m));
            }
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link-local
                || (s[0] == 0x2001 && s[1] == 0x0db8)) // documentation
        }
    }
}

fn check_public(url: &str) -> Result<(), String> {
    let (_, host, port) = host_of(url).ok_or("not a web address")?;
    let addrs: Vec<_> = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?.collect();
    if addrs.is_empty() || addrs.iter().any(|a| !is_public(a.ip())) {
        return Err("address is on this PC or the local network".into());
    }
    Ok(())
}

fn fetch(url: &str) -> Result<image::RgbaImage, String> {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0) // followed by hand, so each hop is checked
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent("sheets-rs")
            .build()
            .into()
    });
    let mut url = url.trim().to_string();
    for _ in 0..5 {
        check_public(&url)?;
        let mut resp = AGENT.get(&url).call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirect without a location")?;
            url = join(&url, loc).ok_or("bad redirect")?;
            continue;
        }
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let bytes = resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())?;
        return decode(&bytes);
    }
    Err("too many redirects".into())
}

/// A redirect target, made absolute.
fn join(base: &str, loc: &str) -> Option<String> {
    let loc = loc.trim();
    if is_web(loc) {
        return Some(loc.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    if let Some(l) = loc.strip_prefix("//") {
        return Some(format!("{scheme}://{l}"));
    }
    if loc.starts_with('/') {
        return Some(format!("{scheme}://{auth}{loc}"));
    }
    None
}

fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(8000);
    lim.max_image_height = Some(8000);
    lim.max_alloc = Some(256 * 1024 * 1024);
    r.limits(lim);
    let img = r.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > 1024 || img.height() > 1024 { img.thumbnail(1024, 1024) } else { img };
    Ok(img.to_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with(vals: &[(usize, usize, f64)]) -> Grid {
        let mut g = Grid::default();
        for &(r, c, v) in vals {
            let cell = g.get_mut(r, c);
            cell.kind = Kind::Number;
            cell.shown = v.to_string();
            cell.uval = Some(serde_json::json!({ "numberValue": v }));
        }
        g
    }

    fn cell(f: &str) -> Cell {
        Cell { input: f.into(), ..Default::default() }
    }

    #[test]
    fn parses_image_calls() {
        let g = Grid::default();
        assert_eq!(
            visual(&cell(r#"=IMAGE("https://x.com/a.png")"#), &g),
            Some(Visual::Image { url: "https://x.com/a.png".into(), mode: 1, h: None, w: None })
        );
        assert_eq!(
            visual(&cell(r#"=image("https://x.com/a,b.png", 4, 50, 80)"#), &g),
            Some(Visual::Image { url: "https://x.com/a,b.png".into(), mode: 4, h: Some(50.0), w: Some(80.0) })
        );
        // a cell holding the address
        let mut g2 = Grid::default();
        g2.get_mut(0, 0).shown = "https://x.com/b.jpg".into();
        assert!(matches!(visual(&cell("=IMAGE(A1)"), &g2), Some(Visual::Image { url, .. }) if url == "https://x.com/b.jpg"));
        // only when the call is the whole formula
        assert_eq!(visual(&cell(r#"=IF(A1, IMAGE("https://x.com/a.png"))"#), &g), None);
        assert_eq!(visual(&cell(r#"=IMAGE("https://x.com/a.png") & "x""#), &g), None);
        assert_eq!(visual(&cell("=IMAGES(1)"), &g), None);
    }

    #[test]
    fn parses_sparklines() {
        let g = grid_with(&[(0, 0, 1.0), (0, 1, 5.0), (0, 2, 3.0)]);
        let Some(Visual::Sparkline { data, opts }) = visual(&cell(r#"=SPARKLINE(A1:C1, {"charttype","column";"color","red"})"#), &g) else { panic!() };
        assert_eq!(data, vec![Some(1.0), Some(5.0), Some(3.0)]);
        assert_eq!(opts["charttype"], "column");
        assert_eq!(opts["color"], "red");
        let Some(Visual::Sparkline { data, .. }) = visual(&cell("=SPARKLINE({1,2;3})"), &g) else { panic!() };
        assert_eq!(data, vec![Some(1.0), Some(2.0), Some(3.0)]);
        // other tabs aren't loaded: no chart rather than a wrong one
        assert_eq!(visual(&cell("=SPARKLINE(Other!A1:C1)"), &g), None);
        assert_eq!(color("#f00"), Some(Color32::RED));
        assert_eq!(color("Blue"), Some(Color32::from_rgb(0, 0, 255)));
    }

    #[test]
    fn images_only_come_from_the_public_internet() {
        for ip in ["127.0.0.1", "10.1.2.3", "192.168.1.1", "172.16.0.5", "169.254.169.254", "0.0.0.0", "100.64.1.1", "::1", "fe80::1", "fd00::1", "::ffff:192.168.1.1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "142.250.75.14", "2606:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(check_public("http://127.0.0.1/x.png").is_err());
        assert!(check_public("http://localhost:8080/x.png").is_err());
        assert!(check_public("http://[::1]/x.png").is_err());
        assert!(check_public("http://user:pw@example.com/x.png").is_err());
        assert!(check_public("file:///C:/x.png").is_err());
        assert_eq!(host_of("https://a.b:8443/x?y").map(|h| h.2), Some(8443));
        assert_eq!(join("https://a.com/x/y.png", "/z.png").as_deref(), Some("https://a.com/z.png"));
        assert_eq!(join("https://a.com/x", "//cdn.com/z.png").as_deref(), Some("https://cdn.com/z.png"));
        assert_eq!(join("https://a.com/x", "file:///C:/x"), None);
    }

    #[test]
    fn huge_pictures_are_refused() {
        use image::ImageEncoder;
        let mut png = vec![];
        image::codecs::png::PngEncoder::new(&mut png).write_image(&[0, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8).unwrap();
        assert!(decode(&png).is_ok());
        png[16..20].copy_from_slice(&60000u32.to_be_bytes());
        png[20..24].copy_from_slice(&60000u32.to_be_bytes());
        assert!(decode(&png).is_err());
        assert!(decode(b"<svg></svg>").is_err());
    }
}
