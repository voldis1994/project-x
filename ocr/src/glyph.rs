//! Local pixel glyph OCR — reads digits/letters from crops without inventing values.
//! Used when Tesseract is not installed (typical Windows first-run).

use image::RgbaImage;

/// 5×7 bitmaps for glyphs we must recognize on Capital.com (prices, US100, DEMO/LIVE, 5s).
const GLYPHS: &[(&str, [u8; 7])] = &[
    // rows packed as 5 LSBs
    (
        "0",
        [
            0b01110, 0b10001, 0b10001, 0b10011, 0b10101, 0b11001, 0b01110,
        ],
    ),
    (
        "1",
        [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        "2",
        [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
    ),
    (
        "3",
        [
            0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110,
        ],
    ),
    (
        "4",
        [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
    ),
    (
        "5",
        [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
    ),
    (
        "6",
        [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        "7",
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
    ),
    (
        "8",
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        "9",
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
    ),
    (
        ".",
        [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100,
        ],
    ),
    (
        "+",
        [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
    ),
    (
        "-",
        [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
    ),
    (
        "U",
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        "S",
        [
            0b01110, 0b10001, 0b10000, 0b01110, 0b00001, 0b10001, 0b01110,
        ],
    ),
    (
        "D",
        [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
    ),
    (
        "E",
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        "M",
        [
            0b10001, 0b11011, 0b10101, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        "O",
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        "L",
        [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        "I",
        [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        "V",
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b01010, 0b00100,
        ],
    ),
    (
        "N",
        [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        "A",
        [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        "X",
        [
            0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b01010, 0b10001,
        ],
    ),
    (
        "C",
        [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
    ),
    (
        "T",
        [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ),
];

/// Read text-like content from an image crop by matching bright glyphs to templates.
/// Returns empty string when nothing reliable is found (never invents).
pub fn glyph_read(image: &RgbaImage) -> String {
    if image.width() < 4 || image.height() < 6 {
        return String::new();
    }
    let mask = binarize(image);
    let boxes = segment_glyphs(&mask, image.width(), image.height());
    if boxes.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (x0, y0, x1, y1) in boxes {
        if let Some(ch) = match_glyph(&mask, image.width(), x0, y0, x1, y1) {
            out.push_str(ch);
        }
    }
    out
}

fn binarize(image: &RgbaImage) -> Vec<bool> {
    let w = image.width() as usize;
    let h = image.height() as usize;
    let mut lum = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let p = image.get_pixel(x as u32, y as u32).0;
            lum.push((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3);
        }
    }
    // Threshold: mid between dark background and bright text (Capital.com dark UI).
    let mut sorted = lum.clone();
    sorted.sort_unstable();
    let p10 = sorted[sorted.len() / 10];
    let p90 = sorted[sorted.len().saturating_mul(9) / 10];
    let thr = if p90 > p10 + 40 { (p10 + p90) / 2 } else { 140 };
    lum.into_iter().map(|v| v >= thr).collect()
}

fn segment_glyphs(mask: &[bool], width: u32, height: u32) -> Vec<(u32, u32, u32, u32)> {
    let w = width as usize;
    let h = height as usize;
    let mut col_ink = vec![false; w];
    for x in 0..w {
        for y in 0..h {
            if mask[y * w + x] {
                col_ink[x] = true;
                break;
            }
        }
    }
    let mut boxes = Vec::new();
    let mut x = 0usize;
    while x < w {
        if !col_ink[x] {
            x += 1;
            continue;
        }
        let start = x;
        while x < w && col_ink[x] {
            x += 1;
        }
        let end = x;
        // Vertical bounds inside this column span.
        let mut y0 = h;
        let mut y1 = 0usize;
        for yy in 0..h {
            for xx in start..end {
                if mask[yy * w + xx] {
                    y0 = y0.min(yy);
                    y1 = y1.max(yy + 1);
                }
            }
        }
        if y1 > y0 && (end - start) >= 1 {
            boxes.push((start as u32, y0 as u32, end as u32, y1 as u32));
        }
        // Skip tiny gaps (part of same glyph already consumed).
        while x < w && !col_ink[x] {
            x += 1;
        }
    }
    boxes
}

fn match_glyph(
    mask: &[bool],
    width: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> Option<&'static str> {
    let gw = (x1 - x0).max(1);
    let gh = (y1 - y0).max(1);
    // Normalize crop into 5×7 occupancy grid.
    let mut grid = [0u8; 7];
    for row in 0..7u32 {
        let mut bits = 0u8;
        for col in 0..5u32 {
            let sx = x0 + (col * gw) / 5;
            let sy = y0 + (row * gh) / 7;
            let mut ink = 0u32;
            let mut tot = 0u32;
            // Sample a small neighborhood.
            for dy in 0..2u32 {
                for dx in 0..2u32 {
                    let xx = (sx + dx).min(width - 1);
                    let yy = (sy + dy).min(y1 - 1).max(y0);
                    let idx = (yy as usize) * (width as usize) + (xx as usize);
                    if mask.get(idx).copied().unwrap_or(false) {
                        ink += 1;
                    }
                    tot += 1;
                }
            }
            if ink * 2 >= tot {
                bits |= 1 << (4 - col);
            }
        }
        grid[row as usize] = bits;
    }

    let mut best: Option<(&'static str, u32)> = None;
    for (ch, tmpl) in GLYPHS {
        let mut dist = 0u32;
        for r in 0..7 {
            let a = grid[r];
            let b = tmpl[r];
            dist += (a ^ b).count_ones();
        }
        // Dot is tiny — require tighter match.
        let max_dist = if *ch == "." { 4 } else { 8 };
        if dist <= max_dist && best.map(|(_, d)| dist < d).unwrap_or(true) {
            best = Some((*ch, dist));
        }
    }
    best.map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn draw_digit_zero() -> RgbaImage {
        // Rough bright ring approximating "0" on dark bg.
        let mut img = RgbaImage::from_pixel(20, 28, Rgba([20, 20, 20, 255]));
        for y in 4..24 {
            for x in 4..16 {
                let on_edge = x == 4 || x == 15 || y == 4 || y == 23;
                if on_edge {
                    img.put_pixel(x, y, Rgba([230, 230, 230, 255]));
                }
            }
        }
        img
    }

    #[test]
    fn glyph_read_finds_something_on_bright_digitish_blob() {
        let img = draw_digit_zero();
        let text = glyph_read(&img);
        // May read as 0/O/C — any non-empty reliable glyph is progress vs empty invent-nothing stub.
        assert!(!text.is_empty(), "expected at least one glyph, got empty");
    }
}
