//! The app icon, drawn in code (no image files or decoders needed).

/// Colors of the sheets-rs mark: a teal rounded tile holding a small table with an amber header row.
/// (Deliberately its own design, not Google's logo.)
pub const TILE: [u8; 3] = [0x0f, 0x7b, 0x6c];
pub const HEADER: [u8; 3] = [0xf5, 0xa5, 0x24];
/// Layout in 64-unit design coordinates: tile, table, column lines, row lines.
pub const TILE_RECT: (f32, f32, f32, f32, f32) = (5.0, 5.0, 59.0, 59.0, 13.0);
pub const TABLE: (f32, f32, f32, f32) = (15.0, 17.0, 49.0, 47.0);
pub const COL_LINES: [f32; 2] = [26.3, 37.7];
pub const ROW_LINES: [f32; 3] = [25.0, 32.3, 39.6];
pub const LINE: f32 = 1.7;

/// The color at a point of the mark, in design coordinates (None = transparent).
pub fn color_at(fx: f32, fy: f32) -> Option<[u8; 3]> {
    let (l, t, r, b, rad) = TILE_RECT;
    let cx = fx.clamp(l + rad, r - rad);
    let cy = fy.clamp(t + rad, b - rad);
    if !(fx >= l && fx <= r && fy >= t && fy <= b && ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() <= rad) {
        return None;
    }
    let (tl, tt, tr, tb) = TABLE;
    if fx < tl || fx >= tr || fy < tt || fy >= tb {
        return Some(TILE);
    }
    let line = COL_LINES.iter().any(|v| (fx - v).abs() < LINE / 2.0) || ROW_LINES.iter().any(|v| (fy - v).abs() < LINE / 2.0);
    Some(if line { TILE } else if fy < ROW_LINES[0] { HEADER } else { [0xff, 0xff, 0xff] })
}

/// RGBA pixels of a `size`×`size` app icon.
pub fn rgba(size: usize) -> (Vec<u8>, u32, u32) {
    let k = 64.0 / size as f32;
    let mut px = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            if let Some(c) = color_at((x as f32 + 0.5) * k, (y as f32 + 0.5) * k) {
                let i = (y * size + x) * 4;
                px[i..i + 3].copy_from_slice(&c);
                px[i + 3] = 255;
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
