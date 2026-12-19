//! The app icon, drawn in code (no image files or decoders needed).
//!
//! A Windows 11 (Fluent) style mark: a light spreadsheet page with an amber header row, and in
//! front of it a teal plate holding a white table glyph, with soft gradients and shadows.
//! (Deliberately its own design, not Google's logo.)

type Rgb = [f32; 3];

const fn rgb(v: u32) -> Rgb {
    [((v >> 16) & 0xff) as f32, ((v >> 8) & 0xff) as f32, (v & 0xff) as f32]
}

/// Page, plate and glyph in 64-unit design coordinates: (left, top, right, bottom, corner radius).
const PAGE: (f32, f32, f32, f32, f32) = (17.0, 5.0, 59.0, 53.0, 6.0);
const HEADER_BOTTOM: f32 = 16.5;
const PAGE_COLS: [f32; 2] = [31.0, 45.0];
const PAGE_ROWS: [f32; 3] = [25.5, 34.5, 43.5];
const PLATE: (f32, f32, f32, f32, f32) = (5.0, 23.0, 41.0, 59.0, 7.0);
const GLYPH: (f32, f32, f32, f32, f32) = (12.5, 31.5, 33.5, 50.5, 2.5);
const GLYPH_STROKE: f32 = 3.0;

const PAGE_TOP: Rgb = rgb(0xffffff);
const PAGE_BOTTOM: Rgb = rgb(0xe6eeec);
const PAGE_LINE: Rgb = rgb(0xc5d4d0);
const HEADER_TOP: Rgb = rgb(0xffcb52);
const HEADER_BOTTOM_C: Rgb = rgb(0xf29a1c);
const PLATE_LIGHT: Rgb = rgb(0x2fc4a8);
const PLATE_DARK: Rgb = rgb(0x0a5f52);
const SHADOW: Rgb = rgb(0x0b2a26);

/// Signed distance from a point to a rounded rectangle (negative inside).
fn rrect(x: f32, y: f32, (l, t, r, b, rad): (f32, f32, f32, f32, f32)) -> f32 {
    let qx = (x - (l + r) / 2.0).abs() - ((r - l) / 2.0 - rad);
    let qy = (y - (t + b) / 2.0).abs() - ((b - t) / 2.0 - rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Edge coverage of a shape at signed distance `d`, for pixels `px` units wide.
fn cover(d: f32, px: f32) -> f32 {
    (0.5 - d / px).clamp(0.0, 1.0)
}

/// Soft shadow strength at signed distance `d` from the shape casting it.
fn soft(d: f32, blur: f32) -> f32 {
    let t = ((d + blur * 0.3) / blur).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Paints `c` with opacity `a` over the premultiplied pixel `px`.
fn over(px: &mut [f32; 4], c: Rgb, a: f32) {
    for i in 0..3 {
        px[i] = c[i] * a + px[i] * (1.0 - a);
    }
    px[3] = a + px[3] * (1.0 - a);
}

/// The premultiplied color of the mark at a point, for pixels `px` design units wide.
fn shade(x: f32, y: f32, px: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    // shadows under the whole mark
    let page = rrect(x, y, PAGE);
    let plate = rrect(x, y, PLATE);
    let below = rrect(x, y - 1.5, PAGE).min(rrect(x, y - 1.5, PLATE));
    over(&mut out, SHADOW, 0.22 * soft(below, 3.5));
    // the page
    let a = cover(page, px);
    if a > 0.0 {
        let (_, t, _, b, _) = PAGE;
        let mut c = mix(PAGE_TOP, PAGE_BOTTOM, (y - t) / (b - t));
        let line = |v: f32| cover((y - v).abs() - 0.8, px);
        let col = |v: f32| cover((x - v).abs() - 0.8, px);
        if y < HEADER_BOTTOM {
            c = mix(HEADER_TOP, HEADER_BOTTOM_C, (y - t) / (HEADER_BOTTOM - t));
        } else {
            let g = PAGE_ROWS.iter().map(|&v| line(v)).chain(PAGE_COLS.iter().map(|&v| col(v))).fold(0.0, f32::max);
            c = mix(c, PAGE_LINE, g);
        }
        // a thin darker line under the header
        c = mix(c, rgb(0xd9860f), cover((y - HEADER_BOTTOM).abs() - 0.45, px) * 0.8);
        over(&mut out, c, a);
    }
    // the plate's shadow on the page
    let cast = rrect(x - 1.0, y - 2.0, PLATE);
    over(&mut out, SHADOW, 0.30 * soft(cast, 4.0) * cover(page, px));
    // the plate
    let a = cover(plate, px);
    if a > 0.0 {
        let (l, t, r, b, _) = PLATE;
        let diag = ((x - l) + (y - t)) / ((r - l) + (b - t));
        let mut c = mix(PLATE_LIGHT, PLATE_DARK, diag);
        // soft sheen near the top edge
        c = mix(c, rgb(0xffffff), 0.18 * (1.0 - ((y - t) / 6.0).clamp(0.0, 1.0)));
        // the table glyph: an outline with a filled header row and two cells
        let (gl, gt, gr, gb, _) = GLYPH;
        let ring = (rrect(x, y, GLYPH).abs() - GLYPH_STROKE / 2.0).max(-1.0);
        let inside = rrect(x, y, (gl, gt, gr, gb, 0.0)) < 0.0;
        let mid_x = (x - (gl + gr) / 2.0).abs() - GLYPH_STROKE / 2.0;
        let mut g = cover(ring, px);
        if inside {
            // a solid header row, and a line down the middle below it
            g = g.max(cover(y - (gt + 7.0), px)).max(cover(mid_x, px));
        }
        c = mix(c, rgb(0xffffff), g);
        over(&mut out, c, a);
    }
    out
}

/// RGBA pixels of a `size`×`size` app icon (edges smoothed).
pub fn rgba(size: usize) -> (Vec<u8>, u32, u32) {
    let k = 64.0 / size as f32;
    let mut px = vec![0u8; size * size * 4];
    // 3×3 samples a pixel keep thin lines and soft shadows smooth at every size
    let n = 3;
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..n {
                for sx in 0..n {
                    let fx = (x as f32 + (sx as f32 + 0.5) / n as f32) * k;
                    let fy = (y as f32 + (sy as f32 + 0.5) / n as f32) * k;
                    let s = shade(fx, fy, k);
                    for i in 0..4 {
                        acc[i] += s[i];
                    }
                }
            }
            let a = acc[3] / (n * n) as f32;
            let i = (y * size + x) * 4;
            if a > 0.0 {
                for c in 0..3 {
                    px[i + c] = (acc[c] / acc[3]).round().clamp(0.0, 255.0) as u8;
                }
                px[i + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    (px, size as u32, size as u32)
}

// ------------------------------------------------------------------ tiny PNG encoder

#[allow(dead_code)]
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uncompressed ("stored" deflate) RGBA PNG.
#[allow(dead_code)]
pub fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) as usize * h as usize);
    for row in rgba.chunks_exact(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push((i + 1 == chunks.len()) as u8);
        let n = c.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
    }
}
