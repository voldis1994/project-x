//! Dynamic Capital.com UI region detection.
//! Regions are discovered from the current frame (color blobs + layout),
//! not from fixed absolute pixel coordinates for a single resolution.

use image::RgbaImage;
use projectx_configuration::{Rect, UiElement, UiElementKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionRole {
    Window,
    Header,
    Instrument,
    AccountBadge,
    Chart,
    PricePanel,
    Bid,
    Ask,
    LastPrice,
    BuyButton,
    SellButton,
    Balance,
    Equity,
    Pnl,
    LotSize,
    Timeframe,
    PositionsPanel,
    ClosePositionButton,
    ChartToolbar,
    StopLossField,
    TakeProfitField,
    PopupZone,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RegionMap {
    pub reliable: bool,
    pub screen: Option<Rect>,
    pub regions: Vec<(RegionRole, Rect, f32)>,
}

impl RegionMap {
    pub fn get(&self, role: RegionRole) -> Option<&(RegionRole, Rect, f32)> {
        self.regions.iter().find(|(r, _, _)| *r == role)
    }

    pub fn rect(&self, role: RegionRole) -> Option<Rect> {
        self.get(role).map(|(_, r, _)| r.clone())
    }

    pub fn to_elements(&self) -> Vec<UiElement> {
        self.regions
            .iter()
            .map(|(role, rect, conf)| {
                let kind = match role {
                    RegionRole::Window => UiElementKind::Window,
                    RegionRole::Chart => UiElementKind::Chart,
                    RegionRole::BuyButton => UiElementKind::BuyButton,
                    RegionRole::SellButton => UiElementKind::SellButton,
                    RegionRole::ClosePositionButton => UiElementKind::ClosePositionButton,
                    RegionRole::Instrument => UiElementKind::InstrumentLabel,
                    RegionRole::AccountBadge => UiElementKind::AccountModeBadge,
                    RegionRole::Balance => UiElementKind::Balance,
                    RegionRole::Equity => UiElementKind::Equity,
                    RegionRole::Pnl => UiElementKind::Pnl,
                    RegionRole::Bid => UiElementKind::BidPrice,
                    RegionRole::Ask => UiElementKind::AskPrice,
                    RegionRole::LotSize => UiElementKind::LotSize,
                    RegionRole::Timeframe => UiElementKind::Timeframe,
                    RegionRole::ChartToolbar => UiElementKind::ChartTool,
                    RegionRole::StopLossField => UiElementKind::StopLoss,
                    RegionRole::TakeProfitField => UiElementKind::TakeProfit,
                    RegionRole::PopupZone => UiElementKind::Popup,
                    _ => UiElementKind::Other,
                };
                UiElement {
                    id: format!("{role:?}").to_lowercase(),
                    label: format!("{role:?}"),
                    region: rect.clone(),
                    confidence: *conf,
                    kind,
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum BlobKind {
    Green,
    Red,
    Bright,
}

/// Dynamically locate Capital.com-like regions by scanning the current frame.
pub fn detect_regions_from_image(image: &RgbaImage) -> RegionMap {
    let width = image.width();
    let height = image.height();
    if width < 640 || height < 400 {
        return RegionMap {
            reliable: false,
            screen: Some(Rect {
                x: 0,
                y: 0,
                width,
                height,
            }),
            regions: vec![],
        };
    }

    let dark_ui = dark_ratio(image) > 0.40;
    if !dark_ui {
        return RegionMap {
            reliable: false,
            screen: Some(Rect {
                x: 0,
                y: 0,
                width,
                height,
            }),
            regions: vec![],
        };
    }

    let mut regions = Vec::new();
    regions.push((
        RegionRole::Window,
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        0.85,
    ));

    // Header = top strip with denser mid-tone UI chrome.
    let header_h = ((height as f32) * 0.07).clamp(36.0, 72.0) as u32;
    regions.push((
        RegionRole::Header,
        Rect {
            x: 0,
            y: 0,
            width,
            height: header_h,
        },
        0.7,
    ));

    // Instrument: brightest text-like blob in left header.
    if let Some(r) = find_bright_blob(
        image,
        Rect {
            x: 0,
            y: 0,
            width: width / 3,
            height: header_h,
        },
        40,
        18,
    ) {
        regions.push((RegionRole::Instrument, r, 0.75));
    }

    // Account badge: green/red blob in right header.
    if let Some(r) = find_colored_blob(
        image,
        Rect {
            x: (width as i32) * 2 / 3,
            y: 0,
            width: width / 3,
            height: header_h,
        },
        BlobKind::Green,
        30,
        16,
    )
    .or_else(|| {
        find_colored_blob(
            image,
            Rect {
                x: (width as i32) * 2 / 3,
                y: 0,
                width: width / 3,
                height: header_h,
            },
            BlobKind::Red,
            30,
            16,
        )
    }) {
        regions.push((RegionRole::AccountBadge, expand(r, 4, width, height), 0.8));
    }

    // BUY / SELL buttons: largest green and red blobs on the right half.
    let right = Rect {
        x: (width as i32) / 2,
        y: header_h as i32,
        width: width / 2,
        height: height.saturating_sub(header_h + 80),
    };
    let buy = find_colored_blob(image, right.clone(), BlobKind::Green, 50, 24);
    let sell = find_colored_blob(image, right.clone(), BlobKind::Red, 50, 24);
    if let Some(r) = buy.clone() {
        regions.push((RegionRole::BuyButton, r, 0.9));
    }
    if let Some(r) = sell.clone() {
        regions.push((RegionRole::SellButton, r, 0.9));
    }

    // Price panel: cluster above BUY/SELL on the right.
    if let (Some(b), Some(s)) = (buy.as_ref(), sell.as_ref()) {
        let min_x = b.x.min(s.x) - 20;
        let max_x = (b.x + b.width as i32).max(s.x + s.width as i32) + 20;
        let top = header_h as i32 + 8;
        let bottom = b.y.min(s.y) - 8;
        if bottom > top + 40 {
            let panel = Rect {
                x: min_x.max(0),
                y: top,
                width: (max_x - min_x).max(80) as u32,
                height: (bottom - top) as u32,
            };
            regions.push((RegionRole::PricePanel, panel.clone(), 0.75));
            // Split panel vertically into last / ask / bid bands.
            let band = (panel.height / 3).max(16);
            regions.push((
                RegionRole::LastPrice,
                Rect {
                    x: panel.x + 8,
                    y: panel.y + 4,
                    width: panel.width.saturating_sub(16),
                    height: band,
                },
                0.7,
            ));
            regions.push((
                RegionRole::Ask,
                Rect {
                    x: panel.x + 8,
                    y: panel.y + band as i32,
                    width: panel.width.saturating_sub(16),
                    height: band,
                },
                0.7,
            ));
            regions.push((
                RegionRole::Bid,
                Rect {
                    x: panel.x + 8,
                    y: panel.y + (band * 2) as i32,
                    width: panel.width.saturating_sub(16),
                    height: band,
                },
                0.7,
            ));
        }
    }

    // Chart = largest dark area left of the price/action column.
    let chart_right = buy
        .as_ref()
        .or(sell.as_ref())
        .map(|r| r.x - 12)
        .unwrap_or((width as i32) * 3 / 4);
    let chart = Rect {
        x: 24,
        y: header_h as i32 + 8,
        width: (chart_right - 24).max(200) as u32,
        height: height.saturating_sub(header_h + 120).max(120),
    };
    regions.push((RegionRole::Chart, chart.clone(), 0.8));

    // Chart toolbar: stacked icon slots along the chart's left edge (vertical strip).
    let tool_slots = collect_vertical_bright_segments(
        image,
        &Rect {
            x: chart.x,
            y: chart.y,
            width: 56.min(chart.width),
            height: chart.height.min(320),
        },
        12,
    );
    for (i, slot) in tool_slots.into_iter().take(12).enumerate() {
        let conf = 0.58 + (i as f32) * 0.01;
        regions.push((RegionRole::ChartToolbar, slot, conf.min(0.75)));
    }

    // SL / TP: discover bright input-like blobs under BUY/SELL (pixel scan, not fixed offsets).
    if let (Some(b), Some(s)) = (buy.as_ref(), sell.as_ref()) {
        let under = Rect {
            x: b.x.min(s.x) - 8,
            y: b.y.max(s.y) + b.height.max(s.height) as i32 + 4,
            width: ((b.width + s.width) as i32 + 40).max(120) as u32,
            height: 90,
        };
        let fields = collect_bright_segments(image, &under, 40);
        if let Some(sl) = fields.first() {
            regions.push((RegionRole::StopLossField, sl.clone(), 0.62));
        }
        if let Some(tp) = fields.get(1) {
            regions.push((RegionRole::TakeProfitField, tp.clone(), 0.62));
        } else if fields.len() == 1 {
            // Single wide field: split by scanning a second blob below.
            if let Some(tp) = find_bright_blob(
                image,
                Rect {
                    x: under.x,
                    y: under.y + 32,
                    width: under.width,
                    height: 40,
                },
                40,
                14,
            ) {
                regions.push((RegionRole::TakeProfitField, tp, 0.58));
            }
        }
    }

    // Bottom status strip: balance / equity / pnl / lot / timeframe.
    let bottom_y = (height as i32).saturating_sub(80);
    let bottom = Rect {
        x: 20,
        y: bottom_y,
        width: width.saturating_sub(40),
        height: 70,
    };
    let bright_bottom = collect_bright_segments(image, &bottom, 12);
    assign_bottom_fields(&mut regions, &bright_bottom);

    // Positions panel: band above bottom strip, left of action column.
    let pos = Rect {
        x: chart.x,
        y: (chart.y + chart.height as i32).saturating_sub(20),
        width: chart.width,
        height: 70,
    };
    regions.push((RegionRole::PositionsPanel, pos.clone(), 0.6));
    if let Some(close) = find_colored_blob(image, pos, BlobKind::Red, 18, 14) {
        regions.push((RegionRole::ClosePositionButton, close, 0.75));
    }

    regions.push((
        RegionRole::PopupZone,
        Rect {
            x: (width as i32) / 4,
            y: (height as i32) / 4,
            width: width / 2,
            height: height / 3,
        },
        0.35,
    ));

    let has_trade_controls = regions.iter().any(|(r, _, _)| {
        matches!(
            r,
            RegionRole::BuyButton | RegionRole::SellButton | RegionRole::Chart
        )
    });

    RegionMap {
        reliable: has_trade_controls,
        screen: Some(Rect {
            x: 0,
            y: 0,
            width,
            height,
        }),
        regions,
    }
}

/// Backward-compatible entry used by older call sites (layout-only, less reliable).
#[allow(dead_code)]
pub fn detect_regions(width: u32, height: u32, has_dark_trading_ui: bool) -> RegionMap {
    if !has_dark_trading_ui {
        return RegionMap {
            reliable: false,
            screen: Some(Rect {
                x: 0,
                y: 0,
                width,
                height,
            }),
            regions: vec![],
        };
    }
    // Without pixels we can only return an unreliable empty map — callers should
    // prefer detect_regions_from_image.
    RegionMap {
        reliable: false,
        screen: Some(Rect {
            x: 0,
            y: 0,
            width,
            height,
        }),
        regions: vec![],
    }
}

fn dark_ratio(image: &RgbaImage) -> f64 {
    let mut dark = 0u64;
    let mut total = 0u64;
    for y in (0..image.height()).step_by(8) {
        for x in (0..image.width()).step_by(8) {
            let p = image.get_pixel(x, y).0;
            let lum = (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3;
            if lum < 70 {
                dark += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        dark as f64 / total as f64
    }
}

fn find_colored_blob(
    image: &RgbaImage,
    area: Rect,
    kind: BlobKind,
    min_w: u32,
    min_h: u32,
) -> Option<Rect> {
    let x0 = area.x.max(0) as u32;
    let y0 = area.y.max(0) as u32;
    let x1 = ((area.x + area.width as i32).max(0) as u32).min(image.width());
    let y1 = ((area.y + area.height as i32).max(0) as u32).min(image.height());
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let mut best: Option<(u32, Rect)> = None;
    let step = 2u32;
    let mut visited = vec![false; ((x1 - x0) * (y1 - y0)) as usize];

    for y in (y0..y1).step_by(step as usize) {
        for x in (x0..x1).step_by(step as usize) {
            let idx = ((y - y0) * (x1 - x0) + (x - x0)) as usize;
            if visited[idx] || !pixel_matches(image.get_pixel(x, y).0, kind) {
                continue;
            }
            // Flood fill bounding box.
            let mut minx = x;
            let mut maxx = x;
            let mut miny = y;
            let mut maxy = y;
            let mut stack = vec![(x, y)];
            let mut count = 0u32;
            while let Some((cx, cy)) = stack.pop() {
                if cx < x0 || cy < y0 || cx >= x1 || cy >= y1 {
                    continue;
                }
                let i = ((cy - y0) * (x1 - x0) + (cx - x0)) as usize;
                if visited[i] {
                    continue;
                }
                if !pixel_matches(image.get_pixel(cx, cy).0, kind) {
                    continue;
                }
                visited[i] = true;
                count += 1;
                minx = minx.min(cx);
                maxx = maxx.max(cx);
                miny = miny.min(cy);
                maxy = maxy.max(cy);
                stack.push((cx.saturating_add(step), cy));
                stack.push((cx.saturating_sub(step), cy));
                stack.push((cx, cy.saturating_add(step)));
                stack.push((cx, cy.saturating_sub(step)));
            }
            let w = maxx.saturating_sub(minx).saturating_add(1);
            let h = maxy.saturating_sub(miny).saturating_add(1);
            if w >= min_w && h >= min_h {
                let score = count;
                let rect = Rect {
                    x: minx as i32,
                    y: miny as i32,
                    width: w,
                    height: h,
                };
                if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                    best = Some((score, rect));
                }
            }
        }
    }
    best.map(|(_, r)| r)
}

fn find_bright_blob(image: &RgbaImage, area: Rect, min_w: u32, min_h: u32) -> Option<Rect> {
    find_colored_blob(image, area, BlobKind::Bright, min_w, min_h)
}

fn pixel_matches(p: [u8; 4], kind: BlobKind) -> bool {
    match kind {
        BlobKind::Green => {
            p[1] > 110 && p[1] > p[0].saturating_add(25) && p[1] > p[2].saturating_add(20)
        }
        BlobKind::Red => {
            p[0] > 110 && p[0] > p[1].saturating_add(25) && p[0] > p[2].saturating_add(20)
        }
        BlobKind::Bright => {
            let lum = (p[0] as u16 + p[1] as u16 + p[2] as u16) / 3;
            lum > 170
        }
    }
}

fn expand(r: Rect, pad: i32, max_w: u32, max_h: u32) -> Rect {
    let x = (r.x - pad).max(0);
    let y = (r.y - pad).max(0);
    let x2 = (r.x + r.width as i32 + pad).min(max_w as i32);
    let y2 = (r.y + r.height as i32 + pad).min(max_h as i32);
    Rect {
        x,
        y,
        width: (x2 - x).max(1) as u32,
        height: (y2 - y).max(1) as u32,
    }
}

fn collect_bright_segments(image: &RgbaImage, area: &Rect, min_w: u32) -> Vec<Rect> {
    let x0 = area.x.max(0) as u32;
    let y0 = area.y.max(0) as u32;
    let x1 = ((area.x + area.width as i32).max(0) as u32).min(image.width());
    let y1 = ((area.y + area.height as i32).max(0) as u32).min(image.height());
    let mut segs = Vec::new();
    let mid_y = (y0 + y1) / 2;
    let mut x = x0;
    while x < x1 {
        let mut ink = false;
        for yy in y0..y1 {
            if pixel_matches(image.get_pixel(x, yy).0, BlobKind::Bright) {
                ink = true;
                break;
            }
        }
        if !ink {
            x += 1;
            continue;
        }
        let start = x;
        while x < x1 {
            let mut col_ink = false;
            for yy in y0..y1 {
                if pixel_matches(image.get_pixel(x, yy).0, BlobKind::Bright) {
                    col_ink = true;
                    break;
                }
            }
            if !col_ink {
                break;
            }
            x += 1;
        }
        let w = x.saturating_sub(start);
        if w >= min_w {
            segs.push(Rect {
                x: start as i32,
                y: (mid_y as i32) - 12,
                width: w,
                height: 28,
            });
        }
        x += 1;
    }
    segs
}

/// Vertical bright icon slots (chart left toolbar): consecutive bright row runs.
fn collect_vertical_bright_segments(image: &RgbaImage, area: &Rect, min_h: u32) -> Vec<Rect> {
    let x0 = area.x.max(0) as u32;
    let y0 = area.y.max(0) as u32;
    let x1 = ((area.x + area.width as i32).max(0) as u32).min(image.width());
    let y1 = ((area.y + area.height as i32).max(0) as u32).min(image.height());
    if x1 <= x0 || y1 <= y0 {
        return vec![];
    }
    let mut segs = Vec::new();
    let mid_x = (x0 + x1) / 2;
    let mut y = y0;
    while y < y1 {
        let mut ink = false;
        for xx in x0..x1 {
            if pixel_matches(image.get_pixel(xx, y).0, BlobKind::Bright) {
                ink = true;
                break;
            }
        }
        if !ink {
            y += 1;
            continue;
        }
        let start = y;
        while y < y1 {
            let mut row_ink = false;
            for xx in x0..x1 {
                if pixel_matches(image.get_pixel(xx, y).0, BlobKind::Bright) {
                    row_ink = true;
                    break;
                }
            }
            if !row_ink {
                break;
            }
            y += 1;
        }
        let h = y.saturating_sub(start);
        if h >= min_h {
            // Measure actual ink width in this band for a tighter click target.
            let mut min_ink_x = x1;
            let mut max_ink_x = x0;
            for yy in start..y {
                for xx in x0..x1 {
                    if pixel_matches(image.get_pixel(xx, yy).0, BlobKind::Bright) {
                        min_ink_x = min_ink_x.min(xx);
                        max_ink_x = max_ink_x.max(xx);
                    }
                }
            }
            let slot_x = if max_ink_x > min_ink_x {
                min_ink_x as i32
            } else {
                (mid_x as i32) - 12
            };
            let slot_w = if max_ink_x > min_ink_x {
                (max_ink_x - min_ink_x + 1).max(16)
            } else {
                28
            };
            segs.push(Rect {
                x: slot_x,
                y: start as i32,
                width: slot_w,
                height: h,
            });
        }
        y += 1;
    }
    segs
}

fn assign_bottom_fields(regions: &mut Vec<(RegionRole, Rect, f32)>, segs: &[Rect]) {
    let roles = [
        RegionRole::Balance,
        RegionRole::Equity,
        RegionRole::Pnl,
        RegionRole::LotSize,
        RegionRole::Timeframe,
    ];
    for (i, role) in roles.iter().enumerate() {
        if let Some(r) = segs.get(i) {
            regions.push((*role, r.clone(), 0.65));
        }
    }
}
