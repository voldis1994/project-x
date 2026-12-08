//! User-defined 5-second US100 scalping strategy.
//!
//! Rules (do not invent extras / do not change without user instruction):
//! - Instrument: US100
//! - Chart: 5 seconds (never auto-substitute)
//! - Entry only after configured N-point grid breakout crossing
//! - BUY and SELL allowed
//! - Robot-initiated close requires positive on-screen P&L
//! - Positive P&L does NOT force an immediate close
//! - Closing moment is chosen from the current situation (not RSI/MACD/EMA/ATR)
//! - No cooldown, daily loss limit, fixed R:R, TP1/TP2, invented filters

use anyhow::{bail, Result};
use projectx_configuration::{
    ActionType, ProposedAction, ScreenSnapshot, Settings, TradeSide, SCALP_INTERVAL_SECONDS,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::{info, warn};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ScalpSignal {
    None,
    Enter(TradeSide),
    Hold,
    /// Situational close — only emitted when P&L > 0 AND situation warrants exit.
    Close,
    Blocked {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScalpState {
    pub reference_level: Option<f64>,
    pub breakout_points: Option<f64>,
    pub last_signal: ScalpSignal,
    pub last_price: Option<f64>,
    pub in_position: bool,
    pub position_side: Option<TradeSide>,
    pub position_pnl: Option<f64>,
    /// Best favorable price seen while in the current position (for situational exit).
    pub favorable_extreme: Option<f64>,
    /// Consecutive adverse candle observations while profitable.
    pub adverse_ticks: u32,
}

impl Default for ScalpState {
    fn default() -> Self {
        Self {
            reference_level: None,
            breakout_points: None,
            last_signal: ScalpSignal::None,
            last_price: None,
            in_position: false,
            position_side: None,
            position_pnl: None,
            favorable_extreme: None,
            adverse_ticks: 0,
        }
    }
}

pub struct ScalpingEngine {
    state: ScalpState,
    instrument: String,
}

impl ScalpingEngine {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            state: ScalpState {
                breakout_points: settings.scalping.breakout_points,
                reference_level: settings.scalping.reference_level,
                ..Default::default()
            },
            instrument: settings.scalping.instrument.clone(),
        }
    }

    pub fn state(&self) -> &ScalpState {
        &self.state
    }

    pub fn set_reference_level(&mut self, level: f64) {
        self.state.reference_level = Some(level);
        info!(level, "scalping reference level set");
    }

    pub fn set_breakout_points(&mut self, points: f64) -> Result<()> {
        if points <= 0.0 {
            bail!("breakout points must be positive");
        }
        self.state.breakout_points = Some(points);
        Ok(())
    }

    pub fn sync_position(&mut self, in_position: bool, side: Option<TradeSide>, pnl: Option<f64>) {
        if !in_position && self.state.in_position {
            // Position closed — reset situational trackers.
            self.state.favorable_extreme = None;
            self.state.adverse_ticks = 0;
        }
        if in_position && !self.state.in_position {
            self.state.favorable_extreme = None;
            self.state.adverse_ticks = 0;
        }
        self.state.in_position = in_position;
        self.state.position_side = side;
        self.state.position_pnl = pnl;
    }

    pub fn evaluate(&mut self, snap: &ScreenSnapshot) -> ScalpSignal {
        if let Some(inst) = &snap.instrument {
            if !inst.eq_ignore_ascii_case(&self.instrument) {
                let sig = ScalpSignal::Blocked {
                    reason: format!(
                        "instrument mismatch: expected {}, got {inst}",
                        self.instrument
                    ),
                };
                self.state.last_signal = sig.clone();
                return sig;
            }
        } else {
            let sig = ScalpSignal::Blocked {
                reason: "instrument not identified on screen".into(),
            };
            self.state.last_signal = sig.clone();
            return sig;
        }

        match snap.timeframe_seconds {
            Some(secs) if secs == SCALP_INTERVAL_SECONDS => {}
            Some(secs) => {
                let sig = ScalpSignal::Blocked {
                    reason: format!(
                        "technical limitation: required {SCALP_INTERVAL_SECONDS}s chart, platform shows {secs}s — will not auto-substitute"
                    ),
                };
                warn!(%secs, "scalping timeframe blocked");
                self.state.last_signal = sig.clone();
                return sig;
            }
            None => {
                let sig = ScalpSignal::Blocked {
                    reason: format!("timeframe not readable; required {SCALP_INTERVAL_SECONDS}s"),
                };
                self.state.last_signal = sig.clone();
                return sig;
            }
        }

        let Some(points) = self.state.breakout_points else {
            let sig = ScalpSignal::Blocked {
                reason: "breakout_points not defined by user — refusing to invent".into(),
            };
            self.state.last_signal = sig.clone();
            return sig;
        };

        let price = snap.last_price.value.or(snap.bid.value).or(snap.ask.value);
        let Some(price) = price else {
            let sig = ScalpSignal::Blocked {
                reason: "price missing from OCR/vision — not inventing".into(),
            };
            self.state.last_signal = sig.clone();
            return sig;
        };
        let prev_price = self.state.last_price;
        self.state.last_price = Some(price);

        let Some(reference) = self.state.reference_level else {
            let sig = ScalpSignal::Blocked {
                reason: "reference_level not defined by user — refusing to invent".into(),
            };
            self.state.last_signal = sig.clone();
            return sig;
        };

        if self.state.in_position {
            if self.state.position_pnl.is_none() {
                self.state.position_pnl = snap.pnl.value;
            }
            let pnl = self.state.position_pnl;

            // Hard rule: robot cannot initiate close unless P&L is positive.
            let Some(p) = pnl else {
                let sig = ScalpSignal::Hold;
                self.state.last_signal = sig.clone();
                return sig;
            };
            if p <= 0.0 {
                self.state.adverse_ticks = 0;
                let sig = ScalpSignal::Hold;
                self.state.last_signal = sig.clone();
                return sig;
            }

            // Positive P&L — NOT an automatic close. Choose moment from situation.
            self.update_favorable_extreme(price);
            let adverse_candle = last_candle_against(snap, self.state.position_side);
            let pullback = adverse_pullback_from_extreme(
                price,
                self.state.favorable_extreme,
                self.state.position_side,
                points,
            );
            if adverse_candle {
                self.state.adverse_ticks = self.state.adverse_ticks.saturating_add(1);
            } else {
                self.state.adverse_ticks = 0;
            }

            // Situational exit: profitable AND (adverse candle streak OR pullback from extreme).
            // This is not RSI/MACD — it uses already-observed candles / price path only.
            let should_close = self.state.adverse_ticks >= 2 || pullback;
            let sig = if should_close {
                ScalpSignal::Close
            } else {
                ScalpSignal::Hold
            };
            self.state.last_signal = sig.clone();
            return sig;
        }

        let upper = reference + points;
        let lower = reference - points;

        // Entry only after a true crossing of the user-defined breakout level.
        let sig = match prev_price {
            Some(prev) if prev <= upper && price > upper => ScalpSignal::Enter(TradeSide::Buy),
            Some(prev) if prev >= lower && price < lower => ScalpSignal::Enter(TradeSide::Sell),
            _ => ScalpSignal::None,
        };
        self.state.last_signal = sig.clone();
        sig
    }

    fn update_favorable_extreme(&mut self, price: f64) {
        match self.state.position_side {
            Some(TradeSide::Buy) => {
                self.state.favorable_extreme = Some(
                    self.state
                        .favorable_extreme
                        .map(|e| e.max(price))
                        .unwrap_or(price),
                );
            }
            Some(TradeSide::Sell) => {
                self.state.favorable_extreme = Some(
                    self.state
                        .favorable_extreme
                        .map(|e| e.min(price))
                        .unwrap_or(price),
                );
            }
            None => {}
        }
    }

    pub fn signal_to_action(&self, signal: &ScalpSignal) -> Option<ProposedAction> {
        match signal {
            ScalpSignal::Enter(TradeSide::Buy) => Some(ProposedAction {
                action_type: ActionType::OpenBuy,
                params: HashMap::new(),
                requires_live_auth: true,
            }),
            ScalpSignal::Enter(TradeSide::Sell) => Some(ProposedAction {
                action_type: ActionType::OpenSell,
                params: HashMap::new(),
                requires_live_auth: true,
            }),
            ScalpSignal::Close => Some(ProposedAction {
                action_type: ActionType::ClosePosition,
                params: HashMap::new(),
                requires_live_auth: true,
            }),
            _ => None,
        }
    }

    pub fn action_key(signal: &ScalpSignal) -> String {
        format!("{:?}-{}", signal, Uuid::new_v4())
    }
}

fn last_candle_against(snap: &ScreenSnapshot, side: Option<TradeSide>) -> bool {
    let Some(c) = snap.candles.last() else {
        return false;
    };
    match side {
        Some(TradeSide::Buy) => !c.bullish,
        Some(TradeSide::Sell) => c.bullish,
        None => false,
    }
}

fn adverse_pullback_from_extreme(
    price: f64,
    extreme: Option<f64>,
    side: Option<TradeSide>,
    breakout_points: f64,
) -> bool {
    let Some(ext) = extreme else {
        return false;
    };
    // Small situational pullback threshold: 20% of the user breakout grid.
    // Not a new strategy definition — only timing once already profitable.
    let thresh = (breakout_points * 0.2).max(0.5);
    match side {
        Some(TradeSide::Buy) => ext - price >= thresh,
        Some(TradeSide::Sell) => price - ext >= thresh,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use projectx_configuration::{AccountMode, CandleVisual, DataProvenance, MeasuredValue};

    fn snap_with(price: f64, tf: Option<u32>, bullish: Option<bool>) -> ScreenSnapshot {
        let mut candles = vec![];
        if let Some(b) = bullish {
            candles.push(CandleVisual {
                index: 0,
                open_y: 10,
                close_y: 20,
                high_y: 5,
                low_y: 25,
                bullish: b,
                body_height_px: 10,
                provenance: DataProvenance::VisualEstimate,
            });
        }
        ScreenSnapshot {
            captured_at: Utc::now(),
            width: 100,
            height: 100,
            capture_ms: 1,
            window_found: true,
            account_mode: AccountMode::Demo,
            instrument: Some("US100".into()),
            timeframe_seconds: tf,
            bid: MeasuredValue::exact(price, price.to_string(), 0.9),
            ask: MeasuredValue::exact(price, price.to_string(), 0.9),
            last_price: MeasuredValue::exact(price, price.to_string(), 0.9),
            balance: MeasuredValue::missing(),
            equity: MeasuredValue::missing(),
            pnl: MeasuredValue::missing(),
            lot_size: MeasuredValue::missing(),
            elements: vec![],
            candles,
            open_positions: vec![],
            popups: vec![],
            errors: vec![],
            regions_reliable: true,
        }
    }

    #[test]
    fn does_not_close_immediately_on_first_positive_pnl() {
        let settings = Settings::default();
        let mut eng = ScalpingEngine::from_settings(&settings);
        eng.set_reference_level(100.0);
        assert!(matches!(
            eng.evaluate(&snap_with(105.0, Some(5), None)),
            ScalpSignal::None
        ));
        assert!(matches!(
            eng.evaluate(&snap_with(111.0, Some(5), None)),
            ScalpSignal::Enter(TradeSide::Buy)
        ));
        eng.sync_position(true, Some(TradeSide::Buy), Some(2.0));
        // First profitable tick with no adverse situation => Hold, not Close.
        assert!(matches!(
            eng.evaluate(&snap_with(112.0, Some(5), Some(true))),
            ScalpSignal::Hold
        ));
        // Adverse candle streak while still profitable => Close.
        assert!(matches!(
            eng.evaluate(&snap_with(111.5, Some(5), Some(false))),
            ScalpSignal::Hold
        ));
        assert!(matches!(
            eng.evaluate(&snap_with(111.0, Some(5), Some(false))),
            ScalpSignal::Close
        ));
    }
}
