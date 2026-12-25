//! A tiny CPU rasterizer for egui meshes.
//!
//! egui already anti-aliases by "feathering" (thin translucent triangles along edges), so a
//! plain point-sampled triangle filler with premultiplied-alpha blending gives the same result
//! as the GPU renderer. Rendering on the CPU means no OpenGL/DirectX driver is ever loaded,
//! which is where most of the memory of a typical GPU-backed UI goes.

use egui::epaint::{ClippedPrimitive, ImageDelta, Mesh, Primitive, Vertex};
use egui::{ImageData, TextureId};
use std::collections::HashMap;

pub struct Texture {
    w: usize,
    h: usize,
    /// premultiplied sRGBA
    px: Vec<[u8; 4]>,
    /// the picture in the sizes it's drawn in, the newest one last
    fits: Vec<Fit>,
}

/// A picture in the size it has on the screen: one texel for each pixel. Without that it would
/// look jagged, with every second or third line of its pixels left out.
struct Fit {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

/// Where a picture is on the screen, in pixels: all of it, even if only a part is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: i64,
    y: i64,
    w: usize,
    h: usize,
}

#[derive(Default)]
pub struct Textures {
    map: HashMap<TextureId, Texture>,
}

impl Textures {
    pub fn set(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(img) = &delta.image;
        let [w, h] = img.resolution();
        let src = img.pixels().iter().map(|c| c.to_array());
        match delta.pos {
            None => {
                self.map.insert(id, Texture { w, h, px: src.collect(), fits: vec![] });
            }
            Some([x0, y0]) => {
                let Some(t) = self.map.get_mut(&id) else { return };
                let src: Vec<[u8; 4]> = src.collect();
                for y in 0..h {
                    let dy = y0 + y;
                    if dy >= t.h {
                        break;
                    }
                    let n = w.min(t.w.saturating_sub(x0));
                    let d = dy * t.w + x0;
                    t.px[d..d + n].copy_from_slice(&src[y * w..y * w + n]);
                }
                t.fits.clear();
            }
        }
    }

    /// Makes the pictures in the sizes that are about to be drawn, if they aren't there from the
    /// last frame.
    fn prepare(&mut self, prims: &[ClippedPrimitive], ppp: f32) {
        for p in prims {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            // (the font's own texture always fits)
            if mesh.texture_id == TextureId::default() {
                continue;
            }
            let Some(tex) = self.map.get_mut(&mesh.texture_id) else { continue };
            for (_, place) in pictures(mesh, ppp) {
                let Some(p) = place else { continue };
                if (p.w, p.h) != (tex.w, tex.h) && !tex.fits.iter().any(|f| (f.w, f.h) == (p.w, p.h)) {
                    let px = resize(&tex.px, (tex.w, tex.h), (p.w, p.h));
                    if tex.fits.len() > 2 {
                        tex.fits.remove(0);
                    }
                    tex.fits.push(Fit { w: p.w, h: p.h, px });
                }
            }
        }
    }

    pub fn free(&mut self, id: TextureId) {
        self.map.remove(&id);
    }
}

/// The pictures in a mesh: how many triangles each takes, and where it is (None: it's turned or
/// bent, or far too big).
fn pictures(mesh: &Mesh, ppp: f32) -> Vec<(usize, Option<Place>)> {
    let mut out = vec![];
    let tris = mesh.indices.chunks_exact(3);
    let (mut n, mut lo, mut hi) = (0, 0, 0);
    // (each shape brings its own corners: one that only has new ones is the next shape)
    for t in tris {
        let (min, max) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        if n > 0 && min > hi {
            out.push((n, place(mesh.vertices.get(lo as usize..=hi as usize).unwrap_or(&[]), ppp)));
            (n, lo, hi) = (0, min, max);
        }
        if n == 0 {
            (lo, hi) = (min, max);
        }
        (n, lo, hi) = (n + 1, lo.min(min), hi.max(max));
    }
    if n > 0 {
        out.push((n, place(mesh.vertices.get(lo as usize..=hi as usize).unwrap_or(&[]), ppp)));
    }
    out
}

fn place(corners: &[Vertex], ppp: f32) -> Option<Place> {
    // where 0 and 1 of the picture are, by the corners that are the farthest apart
    let along = |f: &dyn Fn(&Vertex) -> (f32, f32)| {
        let all = corners.iter().map(f);
        let a = all.clone().min_by(|a, b| a.0.total_cmp(&b.0))?;
        let b = all.clone().max_by(|a, b| a.0.total_cmp(&b.0))?;
        let size = ((b.0 - a.0) * ppp) as f64 / (b.1 - a.1) as f64;
        let start = (a.0 * ppp) as f64 - a.1 as f64 * size;
        let straight = size.is_finite() && size > 0.0 && all.into_iter().all(|(p, t)| ((p * ppp) as f64 - start - t as f64 * size).abs() < 0.5);
        // (halves always go the same way, whatever the rounding error)
        straight.then(|| ((start + 0.502).floor() as i64, (size.round() as usize).max(1)))
    };
    let (x, w) = along(&|v| (v.pos.x, v.uv.x))?;
    let (y, h) = along(&|v| (v.pos.y, v.uv.y))?;
    (w <= 16_000 && h <= 16_000 && w * h <= 40_000_000).then_some(Place { x, y, w, h })
}

/// For each pixel of a line in its new size: the first pixel of the old line it's made of, and
/// how much of that one and the next ones it takes (a Catmull-Rom curve, as wide as what the new
/// pixel covers: sharp, but without the stripes and steps of leaving pixels out).
fn shares(old: usize, new: usize) -> (Vec<(usize, usize)>, Vec<f32>) {
    let curve = |t: f32| match t.abs() {
        t if t < 1.0 => (1.5 * t - 2.5) * t * t + 1.0,
        t if t < 2.0 => ((-0.5 * t + 2.5) * t - 4.0) * t + 2.0,
        _ => 0.0,
    };
    let step = old as f32 / new as f32;
    let wide = step.max(1.0);
    let (mut at, mut parts) = (Vec::with_capacity(new), vec![]);
    for i in 0..new {
        let middle = (i as f32 + 0.5) * step - 0.5;
        let (from, to) = ((middle - 2.0 * wide).ceil() as i64, (middle + 2.0 * wide).floor() as i64);
        let first = from.clamp(0, old as i64 - 1) as usize;
        let last = to.clamp(0, old as i64 - 1) as usize;
        let begin = parts.len();
        parts.resize(begin + last - first + 1, 0.0);
        let mut sum = 0.0;
        for j in from..=to {
            let c = curve((j as f32 - middle) / wide);
            // (what's beyond the edge is like the edge)
            parts[begin + j.clamp(first as i64, last as i64) as usize - first] += c;
            sum += c;
        }
        parts[begin..].iter_mut().for_each(|c| *c /= sum);
        at.push((first, begin));
    }
    (at, parts)
}

/// A picture in another size.
fn resize(px: &[[u8; 4]], (w, h): (usize, usize), (nw, nh): (usize, usize)) -> Vec<[u8; 4]> {
    let mut out = vec![[0u8; 4]; nw * nh];
    if w == 0 || h == 0 || px.len() < w * h {
        return out;
    }
    let (across, parts_x) = shares(w, nw);
    let (down, parts_y) = shares(h, nh);
    let of = |at: &[(usize, usize)], parts: &[f32], i: usize| (at[i].0, at[i].1, at.get(i + 1).map_or(parts.len(), |n| n.1));
    let threads = if w * h + nw * nh < 100_000 { 1 } else { threads() };
    // first every line to its new width, then all of them to the new height
    let mut wide = vec![[0f32; 4]; nw * h];
    let lines = |chunk: &mut [[f32; 4]], y0: usize| {
        for (y, line) in chunk.chunks_mut(nw).enumerate() {
            let src = &px[(y0 + y) * w..(y0 + y + 1) * w];
            for (i, d) in line.iter_mut().enumerate() {
                let (first, a, b) = of(&across, &parts_x, i);
                let mut sum = [0f32; 4];
                for (s, c) in src[first..].iter().zip(&parts_x[a..b]) {
                    for k in 0..4 {
                        sum[k] += s[k] as f32 * c;
                    }
                }
                *d = sum;
            }
        }
    };
    let band = h.div_ceil(threads);
    std::thread::scope(|s| {
        let lines = &lines;
        for (i, chunk) in wide.chunks_mut(band * nw).enumerate() {
            if threads == 1 { lines(chunk, 0) } else { drop(s.spawn(move || lines(chunk, i * band))) }
        }
    });
    let rows = |chunk: &mut [[u8; 4]], y0: usize| {
        let mut sum = vec![[0f32; 4]; nw];
        for (y, line) in chunk.chunks_mut(nw).enumerate() {
            let (first, a, b) = of(&down, &parts_y, y0 + y);
            sum.fill([0.0; 4]);
            for (k, c) in parts_y[a..b].iter().enumerate() {
                for (d, s) in sum.iter_mut().zip(&wide[(first + k) * nw..]) {
                    for j in 0..4 {
                        d[j] += s[j] * c;
                    }
                }
            }
            for (d, s) in line.iter_mut().zip(&sum) {
                // (premultiplied: no color can be more than there is of the pixel)
                let a = (s[3] + 0.5).clamp(0.0, 255.0);
                *d = [(s[0] + 0.5).clamp(0.0, a) as u8, (s[1] + 0.5).clamp(0.0, a) as u8, (s[2] + 0.5).clamp(0.0, a) as u8, a as u8];
            }
        }
    };
    let band = nh.div_ceil(threads);
    std::thread::scope(|s| {
        let rows = &rows;
        for (i, chunk) in out.chunks_mut(band * nw).enumerate() {
            if threads == 1 { rows(chunk, 0) } else { drop(s.spawn(move || rows(chunk, i * band))) }
        }
    });
    out
}

/// Where to draw: `buf` holds rows `y0 .. y0 + h` of a `w`-pixel-wide frame, so a frame can
/// be split into horizontal strips that are drawn on several threads at once.
pub struct Target<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
    pub y0: usize,
}

#[inline(always)]
fn mul(a: u8, b: u8) -> u8 {
    ((a as u32 * b as u32 + 127) / 255) as u8
}

#[inline(always)]
fn blend(dst: u32, s: [u8; 4]) -> u32 {
    let a = s[3] as u32;
    if a == 255 {
        return (s[0] as u32) << 16 | (s[1] as u32) << 8 | s[2] as u32;
    }
    if a == 0 && s[0] == 0 && s[1] == 0 && s[2] == 0 {
        return dst;
    }
    let inv = 255 - a;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let r = (s[0] as u32 + (dr * inv + 127) / 255).min(255);
    let g = (s[1] as u32 + (dg * inv + 127) / 255).min(255);
    let b = (s[2] as u32 + (db * inv + 127) / 255).min(255);
    r << 16 | g << 8 | b
}

impl Texture {
    #[inline(always)]
    fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        let x = ((u * self.w as f32) as isize).clamp(0, self.w as isize - 1) as usize;
        let y = ((v * self.h as f32) as isize).clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }
}

#[inline(always)]
fn modulate(t: [u8; 4], c: [u8; 4]) -> [u8; 4] {
    [mul(t[0], c[0]), mul(t[1], c[1]), mul(t[2], c[2]), mul(t[3], c[3])]
}

fn threads() -> usize {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 12))
}

/// Clears and draws a whole frame, split into strips drawn on all CPU cores at once (each
/// strip gets every primitive in order, clipped to its rows, so the result is the same as
/// drawing it on one thread, just several times faster on big or high-DPI windows).
pub fn paint_frame(buf: &mut [u32], w: usize, h: usize, clear_rgb: u32, textures: &mut Textures, prims: &[ClippedPrimitive], ppp: f32) {
    textures.prepare(prims, ppp);
    let textures = &*textures;
    // small frames aren't worth the threads
    let n = if w * h < 200_000 { 1 } else { threads() };
    let band = h.div_ceil(n).max(1);
    if n == 1 {
        let mut t = Target { buf, w, h, y0: 0 };
        clear(&mut t, clear_rgb);
        paint(&mut t, textures, prims, ppp);
        return;
    }
    std::thread::scope(|s| {
        for (i, chunk) in buf[..w * h].chunks_mut(band * w).enumerate() {
            s.spawn(move || {
                let rows = chunk.len() / w;
                let mut t = Target { buf: chunk, w, h: rows, y0: i * band };
                clear(&mut t, clear_rgb);
                paint(&mut t, textures, prims, ppp);
            });
        }
    });
}

pub fn clear(target: &mut Target, rgb: u32) {
    target.buf.fill(rgb);
}

pub fn paint(target: &mut Target, textures: &Textures, prims: &[ClippedPrimitive], ppp: f32) {
    for p in prims {
        let Primitive::Mesh(mesh) = &p.primitive else { continue };
        let Some(tex) = textures.map.get(&mesh.texture_id) else { continue };
        let clip = [
            ((p.clip_rect.min.x * ppp).round().max(0.0) as usize).min(target.w),
            ((p.clip_rect.min.y * ppp).round().max(0.0) as usize).clamp(target.y0, target.y0 + target.h),
            ((p.clip_rect.max.x * ppp).round().max(0.0) as usize).min(target.w),
            ((p.clip_rect.max.y * ppp).round().max(0.0) as usize).clamp(target.y0, target.y0 + target.h),
        ];
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            continue;
        }
        draw_mesh(target, tex, mesh, ppp, clip);
    }
}

#[derive(Clone, Copy)]
struct V {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    c: [f32; 4],
}

fn conv(v: &Vertex, ppp: f32) -> V {
    let c = v.color.to_array();
    V {
        x: v.pos.x * ppp,
        y: v.pos.y * ppp,
        u: v.uv.x,
        v: v.uv.y,
        c: [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32],
    }
}

/// Tie-breaking rule for pixels exactly on an edge: anti-symmetric, so a pixel on the edge
/// shared by two triangles is drawn by exactly one of them (no double-blended seams).
#[inline(always)]
fn owns_edge(a: &V, b: &V) -> bool {
    a.y > b.y || (a.y == b.y && a.x < b.x)
}

/// Text: an upright rectangle showing its part of the texture at exactly one texel per pixel.
/// Copied straight across, texel by texel. Filling it as two triangles instead could pick the
/// texel next door where a letter lands between two pixels, which lost or doubled thin strokes
/// ("Fami y"). Returns false if `q` is something else.
fn draw_glyph(t: &mut Target, tex: &Texture, mesh: &Mesh, q: &[u32], ppp: f32, clip: [usize; 4]) -> bool {
    let i = q[0];
    if q != [i, i + 1, i + 2, i + 2, i + 1, i + 3] {
        return false;
    }
    let Some([a, b, c, d]) = mesh.vertices.get(i as usize..i as usize + 4) else { return false };
    if a.color != b.color || a.color != c.color || a.color != d.color {
        return false;
    }
    if a.pos.y != b.pos.y || c.pos.y != d.pos.y || a.pos.x != c.pos.x || b.pos.x != d.pos.x || a.uv.y != b.uv.y || c.uv.y != d.uv.y || a.uv.x != c.uv.x || b.uv.x != d.uv.x {
        return false;
    }
    let (w, h) = ((d.pos.x - a.pos.x) * ppp, (d.pos.y - a.pos.y) * ppp);
    let (tw, th) = ((d.uv.x - a.uv.x) * tex.w as f32, (d.uv.y - a.uv.y) * tex.h as f32);
    if tw < 0.5 || th < 0.5 || (w - tw).abs() > 0.05 || (h - th).abs() > 0.05 {
        return false;
    }
    // halves always go the same way, whatever the rounding error
    let snap = |v: f32| (v + 0.502).floor() as i64;
    let (x0, y0) = (snap(a.pos.x * ppp), snap(a.pos.y * ppp));
    let (u0, v0) = (snap(a.uv.x * tex.w as f32), snap(a.uv.y * tex.h as f32));
    let (w, h) = (tw.round() as i64, th.round() as i64);
    let color = a.color.to_array();
    let (cx0, cx1) = (x0.max(clip[0] as i64), (x0 + w).min(clip[2] as i64));
    for y in y0.max(clip[1] as i64)..(y0 + h).min(clip[3] as i64) {
        let v = v0 + y - y0;
        if v < 0 || v >= tex.h as i64 {
            continue;
        }
        let row = (y as usize - t.y0) * t.w;
        for x in cx0..cx1 {
            let u = u0 + x - x0;
            if u < 0 || u >= tex.w as i64 {
                continue;
            }
            let s = tex.px[v as usize * tex.w + u as usize];
            if s != [0; 4] {
                let p = &mut t.buf[row + x as usize];
                *p = blend(*p, modulate(s, color));
            }
        }
    }
    true
}

fn draw_mesh(t: &mut Target, tex: &Texture, mesh: &Mesh, ppp: f32, clip: [usize; 4]) {
    let mut skip = 0;
    // the picture the triangle belongs to, in the size it has here
    let mut pics = if mesh.texture_id == TextureId::default() { vec![] } else { pictures(mesh, ppp) }.into_iter();
    let (mut left, mut pic) = (0, None::<(Place, &[[u8; 4]])>);
    for (k, tri) in mesh.indices.chunks_exact(3).enumerate() {
        if left == 0 {
            if let Some((n, place)) = pics.next() {
                left = n;
                pic = place.and_then(|p| {
                    let same = (p.w, p.h) == (tex.w, tex.h);
                    let px = if same { &tex.px } else { &tex.fits.iter().find(|f| (f.w, f.h) == (p.w, p.h))?.px };
                    Some((p, px.as_slice()))
                });
            }
        }
        left = left.saturating_sub(1);
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if let Some(q) = mesh.indices.get(k * 3..k * 3 + 6) {
            if draw_glyph(t, tex, mesh, q, ppp, clip) {
                skip = 1;
                continue;
            }
        }
        let (Some(a), Some(b), Some(c)) = (
            mesh.vertices.get(tri[0] as usize),
            mesh.vertices.get(tri[1] as usize),
            mesh.vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let solid = a.color == b.color && b.color == c.color && a.uv == b.uv && b.uv == c.uv;
        let (a, mut b, mut c) = (conv(a, ppp), conv(b, ppp), conv(c, ppp));
        let mut area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-8 {
            continue;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            area = -area;
        }
        let minx = a.x.min(b.x).min(c.x).floor().max(clip[0] as f32) as usize;
        let maxx = (a.x.max(b.x).max(c.x).ceil() as usize).min(clip[2]);
        let miny = a.y.min(b.y).min(c.y).floor().max(clip[1] as f32) as usize;
        let maxy = (a.y.max(b.y).max(c.y).ceil() as usize).min(clip[3]);
        if minx >= maxx || miny >= maxy {
            continue;
        }

        // Edge functions e(p) = A*x + B*y + C, positive inside.
        // e0 is opposite a (edge b->c), e1 opposite b (c->a), e2 opposite c (a->b).
        // (f64: the products are exact in that. In f32 they were off by up to 0.03 pixels far
        // from the top left corner, and pixels fell through between two triangles.)
        let edge = |p: &V, q: &V| {
            let (px, py, qx, qy) = (p.x as f64, p.y as f64, q.x as f64, q.y as f64);
            (py - qy, qx - px, px * qy - py * qx)
        };
        let e = [edge(&b, &c), edge(&c, &a), edge(&a, &b)];
        let own = [owns_edge(&b, &c), owns_edge(&c, &a), owns_edge(&a, &b)];
        let inv_area = 1.0 / area as f64;

        let solid_px = if solid {
            let s = tex.sample(a.u, a.v);
            let col = [a.c[0] as u8, a.c[1] as u8, a.c[2] as u8, a.c[3] as u8];
            Some(modulate(s, col))
        } else {
            None
        };
        if let Some(px) = solid_px {
            if px[3] == 0 && px[0] == 0 && px[1] == 0 && px[2] == 0 {
                continue;
            }
        }

        for y in miny..maxy {
            let py = y as f64 + 0.5;
            // Find the span [lo, hi) of x where all edge functions are >= 0.
            let mut lo = minx as f64;
            let mut hi = maxx as f64;
            let mut empty = false;
            for (ea, eb, ec) in e {
                let k = eb * py + ec; // e = ea*x + k
                if ea > 0.0 {
                    lo = lo.max(-k / ea - 0.5 - 1.0);
                } else if ea < 0.0 {
                    hi = hi.min(-k / ea - 0.5 + 2.0);
                } else if k < 0.0 {
                    empty = true;
                }
            }
            if empty || lo >= hi {
                continue;
            }
            let x0 = (lo.floor().max(minx as f64)) as usize;
            let x1 = (hi.ceil() as usize).min(maxx);
            let row = (y - t.y0) * t.w;
            let weights = |x: usize| {
                let px = x as f64 + 0.5;
                (
                    e[0].0 * px + e[0].1 * py + e[0].2,
                    e[1].0 * px + e[1].1 * py + e[1].2,
                    e[2].0 * px + e[2].1 * py + e[2].2,
                )
            };
            let inside = |x: usize| {
                let (w0, w1, w2) = weights(x);
                !(w0 < 0.0 || w1 < 0.0 || w2 < 0.0)
                    && !((w0 == 0.0 && !own[0]) || (w1 == 0.0 && !own[1]) || (w2 == 0.0 && !own[2]))
            };
            // Triangles are convex: find the exact span ends, then fill without per-pixel tests.
            let Some(first) = (x0..x1).find(|&x| inside(x)) else { continue };
            let last = (first..x1).rev().find(|&x| inside(x)).unwrap_or(first);
            if let Some(s) = solid_px {
                let span = &mut t.buf[row + first..=row + last];
                if s[3] == 255 {
                    span.fill((s[0] as u32) << 16 | (s[1] as u32) << 8 | s[2] as u32);
                } else {
                    for d in span {
                        *d = blend(*d, s);
                    }
                }
                continue;
            }
            // a picture: its line of texels here, one for each pixel
            let line = pic.map(|(p, px)| {
                let ty = (y as i64 - p.y).clamp(0, p.h as i64 - 1) as usize;
                (p, &px[ty * p.w..(ty + 1) * p.w])
            });
            if let (Some((p, line)), true) = (line, a.c == b.c && b.c == c.c) {
                let col = [a.c[0] as u8, a.c[1] as u8, a.c[2] as u8, a.c[3] as u8];
                for (i, d) in t.buf[row + first..=row + last].iter_mut().enumerate() {
                    let s = line[((first + i) as i64 - p.x).clamp(0, p.w as i64 - 1) as usize];
                    *d = blend(*d, if col == [255; 4] { s } else { modulate(s, col) });
                }
                continue;
            }
            for x in first..=last {
                let (w0, w1, w2) = weights(x);
                let (l0, l1, l2) = ((w0 * inv_area) as f32, (w1 * inv_area) as f32, (w2 * inv_area) as f32);
                let col = [
                    (a.c[0] * l0 + b.c[0] * l1 + c.c[0] * l2 + 0.5) as u8,
                    (a.c[1] * l0 + b.c[1] * l1 + c.c[1] * l2 + 0.5) as u8,
                    (a.c[2] * l0 + b.c[2] * l1 + c.c[2] * l2 + 0.5) as u8,
                    (a.c[3] * l0 + b.c[3] * l1 + c.c[3] * l2 + 0.5) as u8,
                ];
                let s = match line {
                    Some((p, line)) => line[(x as i64 - p.x).clamp(0, p.w as i64 - 1) as usize],
                    None => tex.sample(a.u * l0 + b.u * l1 + c.u * l2, a.v * l0 + b.v * l1 + c.v * l2),
                };
                let d = &mut t.buf[row + x];
                *d = blend(*d, modulate(s, col));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{ClippedShape, Shape, TessellationOptions, Tessellator};
    use egui::{Color32, Pos2, Rect, pos2};

    fn render(center: Pos2) -> Vec<u32> {
        let mut tex = Textures::default();
        // 1x1 white texture standing in for the font atlas
        let img = egui::ColorImage::new([1, 1], vec![Color32::WHITE]);
        tex.set(TextureId::Managed(0), &ImageDelta::full(img, Default::default()));
        let shape = Shape::circle_filled(center, 4.0, Color32::from_rgb(0, 150, 230));
        let clip = Rect::from_min_size(Pos2::ZERO, egui::vec2(20.0, 20.0));
        let mut t = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], vec![]);
        let prims = t.tessellate_shapes(vec![ClippedShape { clip_rect: clip, shape, transform_after_tessellation: Default::default() }]);
        let mut buf = vec![0u32; 400];
        let mut target = Target { buf: &mut buf, w: 20, h: 20, y0: 0 };
        paint(&mut target, &tex, &prims, 1.0);
        buf
    }

    /// Every whole pixel of a rounded box is filled, wherever it is (its corners are made of
    /// thin triangles, and rounding errors left holes between those). And how long it takes.
    #[test]
    fn round_corners_have_no_holes() {
        let mut tex = Textures::default();
        tex.set(TextureId::Managed(0), &ImageDelta::full(egui::ColorImage::new([1, 1], vec![Color32::WHITE]), Default::default()));
        let (w, h) = (1600, 1000);
        let mut took = std::time::Duration::ZERO;
        for k in 0..60 {
            let r = Rect::from_min_size(pos2(24.0 + (k * 19) as f32, 13.0 + (k * 14) as f32), egui::vec2(60.0 + (k * 5) as f32, 48.0));
            let radius = [4.0, 8.0, 12.0, 16.0, 20.0, 24.0][k % 6];
            let mut t = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], vec![]);
            let prims = t.tessellate_shapes(vec![ClippedShape { clip_rect: Rect::EVERYTHING, shape: Shape::rect_filled(r, radius, Color32::WHITE), transform_after_tessellation: Default::default() }]);
            let mut buf = vec![0u32; w * h];
            let start = std::time::Instant::now();
            paint(&mut Target { buf: &mut buf, w, h, y0: 0 }, &tex, &prims, 1.0);
            took += start.elapsed();
            for y in r.top() as usize..r.bottom() as usize {
                for x in r.left() as usize..(r.right() as usize).min(w) {
                    // how far the pixel's middle is inside of the box
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let c = pos2(p.x.clamp(r.left() + radius, r.right() - radius), p.y.clamp(r.top() + radius, r.bottom() - radius));
                    let straight = p.x == c.x || p.y == c.y;
                    if radius - p.distance(c) > if straight { 0.49 } else { 0.8 } {
                        assert_eq!(buf[y * w + x], 0xffffff, "a hole at {x},{y} in {r:?}, radius {radius}");
                    }
                }
            }
        }
        println!("{took:?}");
    }

    /// A picture of `w` by `h` pixels, drawn at `r` with these round corners.
    fn picture(px: Vec<Color32>, (w, h): (usize, usize), r: Rect, radius: f32, ppp: f32) -> (Vec<u32>, usize) {
        let mut tex = Textures::default();
        tex.set(TextureId::Managed(0), &ImageDelta::full(egui::ColorImage::new([1, 1], vec![Color32::WHITE]), Default::default()));
        tex.set(TextureId::Managed(7), &ImageDelta::full(egui::ColorImage::new([w, h], px), Default::default()));
        let shape = egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(TextureId::Managed(7), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        // (and once more somewhere else, in the same mesh)
        let other = Rect::from_min_size(pos2(200.0, 5.0), egui::vec2(20.0, 20.0));
        let twice = egui::epaint::RectShape { rect: other, ..shape.clone() };
        let mut t = Tessellator::new(ppp, TessellationOptions::default(), [1, 1], vec![]);
        let of = |s: egui::epaint::RectShape| ClippedShape { clip_rect: Rect::EVERYTHING, shape: s.into(), transform_after_tessellation: Default::default() };
        let prims = t.tessellate_shapes(vec![of(shape), of(twice)]);
        let (bw, bh) = (460, 400);
        let mut buf = vec![0u32; bw * bh];
        paint_frame(&mut buf, bw, bh, 0, &mut tex, &prims, ppp);
        assert_eq!(tex.map[&TextureId::Managed(7)].fits.iter().filter(|f| (f.w, f.h) != (w, h)).count(), tex.map[&TextureId::Managed(7)].fits.len());
        (buf, bw)
    }

    #[test]
    fn pictures_get_smaller_without_steps() {
        // thin lines, black and white by turns: from afar they're grey, all of them
        let stripes: Vec<Color32> = (0..200 * 200).map(|i| if i % 2 == 0 { Color32::WHITE } else { Color32::BLACK }).collect();
        for radius in [0.0, 12.0] {
            let r = Rect::from_min_size(pos2(10.3, 20.6), egui::vec2(71.0, 71.0));
            let (buf, w) = picture(stripes.clone(), (200, 200), r, radius, 1.0);
            for (x, y) in (24..68).flat_map(|x| (34..78).map(move |y| (x, y))) {
                let c = buf[y * w + x] & 0xff;
                assert!((112..=143).contains(&c), "{c} at {x},{y}");
            }
        }
        // from left to right a little brighter each time: no pixel twice, none left out
        let ramp: Vec<Color32> = (0..200 * 20).map(|i| Color32::from_gray((i % 200) as u8)).collect();
        for (k, ppp) in [(0, 1.0), (1, 1.25), (2, 1.5), (3, 1.0)] {
            for radius in [0.0, 9.0] {
                let r = Rect::from_min_size(pos2(10.0 + k as f32 * 0.37, 20.0 + k as f32 * 0.21), egui::vec2(100.0, 40.0));
                let (buf, w) = picture(ramp.clone(), (200, 20), r, radius, ppp);
                let y = ((r.center().y) * ppp) as usize;
                let line: Vec<i32> = ((r.left() * ppp) as usize + 2..(r.right() * ppp) as usize - 2).map(|x| (buf[y * w + x] & 0xff) as i32).collect();
                let step = 200.0 / (100.0 * ppp);
                assert!(line.windows(2).all(|p| (p[1] - p[0]) as f32 >= step - 1.0 && (p[1] - p[0]) as f32 <= step + 1.0), "{ppp} {radius}: {line:?}");
            }
        }
        // in its own size: as it is, pixel by pixel
        let dots: Vec<Color32> = (0..60 * 50).map(|i| Color32::from_rgb((i * 7 % 256) as u8, (i * 13 % 256) as u8, (i * 29 % 256) as u8)).collect();
        for radius in [0.0, 6.0] {
            let (buf, w) = picture(dots.clone(), (60, 50), Rect::from_min_size(pos2(30.4, 40.4), egui::vec2(60.0, 50.0)), radius, 1.0);
            for (x, y) in (8..52).flat_map(|x| (8..42).map(move |y| (x, y))) {
                let c = dots[y * 60 + x];
                assert_eq!(buf[(40 + y) * w + 30 + x], (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32, "{x},{y} radius {radius}");
            }
        }
    }

    #[test]
    fn sizes() {
        let one = vec![[10u8, 20, 30, 40]; 30 * 20];
        for to in [(30, 20), (1, 1), (7, 19), (64, 33)] {
            let got = resize(&one, (30, 20), to);
            assert!(got.len() == to.0 * to.1 && got.iter().all(|p| *p == [10, 20, 30, 40]), "{to:?}: {:?}", got[0]);
        }
        // a photo as big as they're kept, as wide as the reader: how long it takes
        let big: Vec<[u8; 4]> = (0..1400 * 1050).map(|i| [(i % 251) as u8, (i % 241) as u8, (i % 239) as u8, 255]).collect();
        let t = std::time::Instant::now();
        let small = resize(&big, (1400, 1050), (800, 600));
        println!("{:?}", t.elapsed());
        assert!(small.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn small_circles_are_round() {
        for k in 0..10 {
            let c = pos2(10.0 + k as f32 * 0.1, 10.0 + k as f32 * 0.13);
            let buf = render(c);
            let corner = buf[(c.y as usize - 4) * 20 + (c.x as usize - 4)];
            let s: String = (0..20).map(|y| (0..20).map(|x| if buf[y*20+x] & 0xff > 200 { '#' } else if buf[y*20+x] != 0 { '+' } else { '.' }).collect::<String>() + "\n").collect();
            assert!(corner & 0xff < 120, "corner filled at {c:?}\n{s}");
        }
    }
}
