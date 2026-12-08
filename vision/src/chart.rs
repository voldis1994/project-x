use image::{Rgba, RgbaImage};
use projectx_configuration::{CandleVisual, DataProvenance, Rect};

/// Detect candle-like vertical bodies inside a chart region using color heuristics.
/// Values are visual estimates (pixel geometry), not invented OHLC prices.
pub fn analyze_candles(image: &RgbaImage, chart: &Rect) -> Vec<CandleVisual> {
    let mut candles = Vec::new();
    if chart.width < 40 || chart.height < 40 {
        return candles;
    }

    let x0 = chart.x.max(0) as u32;
    let y0 = chart.y.max(0) as u32;
    let x1 = (chart.x + chart.width as i32).clamp(0, image.width() as i32) as u32;
    let y1 = (chart.y + chart.height as i32).clamp(0, image.height() as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return candles;
    }

    let mut col = x0 + 8;
    let mut index = 0usize;
    while col + 8 < x1 && index < 120 {
        let mut green = 0u32;
        let mut red = 0u32;
        let mut min_y = y1;
        let mut max_y = y0;
        for x in col..col + 8 {
            for y in y0..y1 {
                let p = image.get_pixel(x, y).0;
                if is_bull(p) {
                    green += 1;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                } else if is_bear(p) {
                    red += 1;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let total = green + red;
        if total > 20 {
            let bullish = green >= red;
            let body = max_y.saturating_sub(min_y).max(1);
            candles.push(CandleVisual {
                index,
                open_y: if bullish { max_y as i32 } else { min_y as i32 },
                close_y: if bullish { min_y as i32 } else { max_y as i32 },
                high_y: min_y as i32,
                low_y: max_y as i32,
                bullish,
                body_height_px: body,
                provenance: DataProvenance::VisualEstimate,
            });
            index += 1;
        }
        col += 14;
    }
    candles
}

fn is_bull(p: [u8; 4]) -> bool {
    p[1] > 120 && p[1] > p[0].saturating_add(30) && p[1] > p[2].saturating_add(20)
}

fn is_bear(p: [u8; 4]) -> bool {
    p[0] > 120 && p[0] > p[1].saturating_add(30) && p[0] > p[2].saturating_add(20)
}

#[allow(dead_code)]
pub fn crop(image: &RgbaImage, rect: &Rect) -> RgbaImage {
    let x0 = rect.x.max(0) as u32;
    let y0 = rect.y.max(0) as u32;
    let w = rect.width.min(image.width().saturating_sub(x0));
    let h = rect.height.min(image.height().saturating_sub(y0));
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            out.put_pixel(x, y, *image.get_pixel(x0 + x, y0 + y));
        }
    }
    let _ = Rgba([0, 0, 0, 0]);
    out
}
