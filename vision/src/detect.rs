use crate::capture::{CaptureBackendImpl, Frame, ScreenCapturer};
use crate::chart::analyze_candles;
use crate::regions::{detect_regions, RegionMap, RegionRole};
use anyhow::Result;
use chrono::Utc;
use image::RgbaImage;
use parking_lot::RwLock;
use projectx_configuration::{
    AccountMode, CaptureBackend, MeasuredValue, ObservedPosition, PositionKind, Rect,
    ScreenSnapshot, Settings, TradeSide,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, info};

pub struct VisionEngine {
    capturer: Box<dyn ScreenCapturer>,
    regions: Arc<RwLock<RegionMap>>,
    last_full_scan: Instant,
    full_rescan_interval: Duration,
    min_confidence: f32,
}

impl VisionEngine {
    pub fn new(settings: &Settings, fixture: Option<PathBuf>) -> Result<Self> {
        let capturer =
            CaptureBackendImpl::create(settings.vision.capture_backend.clone(), fixture)?;
        info!(backend = capturer.name(), "vision capturer ready");
        Ok(Self {
            capturer,
            regions: Arc::new(RwLock::new(RegionMap::default())),
            last_full_scan: Instant::now() - Duration::from_secs(3600),
            full_rescan_interval: Duration::from_millis(settings.vision.full_rescan_interval_ms),
            min_confidence: settings.vision.region_confidence_min,
        })
    }

    pub fn with_backend(backend: CaptureBackend, fixture: Option<PathBuf>) -> Result<Self> {
        let capturer = CaptureBackendImpl::create(backend, fixture)?;
        Ok(Self {
            capturer,
            regions: Arc::new(RwLock::new(RegionMap::default())),
            last_full_scan: Instant::now() - Duration::from_secs(3600),
            full_rescan_interval: Duration::from_secs(5),
            min_confidence: 0.55,
        })
    }

    pub fn regions(&self) -> Arc<RwLock<RegionMap>> {
        self.regions.clone()
    }

    pub fn capture_raw(&mut self) -> Result<Frame> {
        self.capturer.capture()
    }

    /// Full or targeted observation. Re-scans layout when unreliable or interval elapsed.
    pub fn observe(&mut self) -> Result<(ScreenSnapshot, RgbaImage)> {
        let frame = self.capturer.capture()?;
        let process_start = Instant::now();
        let need_full = {
            let map = self.regions.read();
            !map.reliable || self.last_full_scan.elapsed() >= self.full_rescan_interval
        };

        if need_full {
            let dark_ui = looks_like_trading_ui(&frame.image);
            let map = detect_regions(frame.image.width(), frame.image.height(), dark_ui);
            *self.regions.write() = map;
            self.last_full_scan = Instant::now();
            debug!("full region rescan completed");
        }

        let map = self.regions.read().clone();
        let candles = map
            .rect(RegionRole::Chart)
            .map(|r| analyze_candles(&frame.image, &r))
            .unwrap_or_default();

        let window_found = map.reliable && map.get(RegionRole::Window).is_some();
        let mut snap = ScreenSnapshot {
            captured_at: Utc::now(),
            width: frame.image.width(),
            height: frame.image.height(),
            capture_ms: frame.capture_ms,
            window_found,
            account_mode: AccountMode::Unknown,
            instrument: None,
            timeframe_seconds: None,
            bid: MeasuredValue::missing(),
            ask: MeasuredValue::missing(),
            last_price: MeasuredValue::missing(),
            balance: MeasuredValue::missing(),
            equity: MeasuredValue::missing(),
            pnl: MeasuredValue::missing(),
            lot_size: MeasuredValue::missing(),
            elements: map.to_elements(),
            candles,
            open_positions: detect_open_positions(&frame.image, &map),
            popups: vec![],
            errors: vec![],
            regions_reliable: map.reliable
                && map
                    .regions
                    .iter()
                    .any(|(_, _, c)| *c >= self.min_confidence),
        };

        // Visual account-mode hint from badge region green/red dominance.
        if let Some(rect) = map.rect(RegionRole::AccountBadge) {
            snap.account_mode = classify_account_badge(&frame.image, &rect);
        }

        let _ = process_start;
        Ok((snap, frame.image))
    }

    pub fn invalidate_regions(&mut self) {
        self.regions.write().reliable = false;
    }
}

fn detect_open_positions(image: &RgbaImage, map: &RegionMap) -> Vec<ObservedPosition> {
    let Some(panel) = map.rect(RegionRole::PositionsPanel) else {
        return vec![];
    };

    // Heuristic: look for saturated green/red pixels inside the positions panel.
    // This avoids inventing positions when the UI doesn't show any.
    let x0 = panel.x.max(0) as u32;
    let y0 = panel.y.max(0) as u32;
    let x1 = ((panel.x + panel.width as i32).max(0) as u32).min(image.width());
    let y1 = ((panel.y + panel.height as i32).max(0) as u32).min(image.height());

    if x1 <= x0 || y1 <= y0 {
        return vec![];
    }

    let mut green = 0u32;
    let mut red = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = image.get_pixel(x, y).0;
            if p[1] > p[0] + 20 && p[1] > p[2] + 20 && p[1] > 80 {
                green += 1;
            }
            if p[0] > p[1] + 20 && p[0] > p[2] + 20 && p[0] > 80 {
                red += 1;
            }
        }
    }

    let strong = green + red;
    if strong < 400 {
        return vec![];
    }

    let side = if green > red {
        Some(TradeSide::Buy)
    } else if red > green {
        Some(TradeSide::Sell)
    } else {
        None
    };

    // Approximate close button within the right side of the positions panel.
    let bw = (panel.width / 5).max(40);
    let bh = (panel.height / 3).max(18);
    let close_button = Rect {
        x: panel.x + panel.width as i32 - bw as i32 - 4,
        y: panel.y + 6,
        width: bw,
        height: bh,
    };

    vec![ObservedPosition {
        id: None,
        kind: PositionKind::Broker,
        side,
        instrument: None,
        size: MeasuredValue::missing(),
        entry: MeasuredValue::missing(),
        current: MeasuredValue::missing(),
        pnl: MeasuredValue::missing(),
        stop_loss: MeasuredValue::missing(),
        take_profit: MeasuredValue::missing(),
        close_button: Some(close_button),
    }]
}

fn looks_like_trading_ui(image: &RgbaImage) -> bool {
    let mut dark = 0u64;
    let mut total = 0u64;
    let step = 8u32;
    for y in (0..image.height()).step_by(step as usize) {
        for x in (0..image.width()).step_by(step as usize) {
            let p = image.get_pixel(x, y).0;
            let lum = (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3;
            if lum < 70 {
                dark += 1;
            }
            total += 1;
        }
    }
    total > 0 && (dark as f64 / total as f64) > 0.45
}

fn classify_account_badge(image: &RgbaImage, rect: &projectx_configuration::Rect) -> AccountMode {
    let x0 = rect.x.max(0) as u32;
    let y0 = rect.y.max(0) as u32;
    let x1 = ((rect.x + rect.width as i32).max(0) as u32).min(image.width());
    let y1 = ((rect.y + rect.height as i32).max(0) as u32).min(image.height());
    let mut green = 0u32;
    let mut red = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = image.get_pixel(x, y).0;
            if p[1] > p[0] && p[1] > p[2] {
                green += 1;
            }
            if p[0] > p[1] && p[0] > p[2] {
                red += 1;
            }
        }
    }
    if green > red && green > 30 {
        AccountMode::Demo
    } else if red > green && red > 30 {
        AccountMode::Live
    } else {
        AccountMode::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use projectx_configuration::CaptureBackend;

    #[test]
    fn synthetic_observe_finds_regions_and_candles() {
        let mut eng = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
        let (snap, _) = eng.observe().unwrap();
        assert!(snap.window_found);
        assert!(snap.regions_reliable);
        assert!(!snap.candles.is_empty());
        assert_eq!(snap.account_mode, AccountMode::Demo);
    }
}
