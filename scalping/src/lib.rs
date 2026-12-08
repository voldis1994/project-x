//! User-defined 5-second US100 scalping strategy.
//!
//! Rules (do not invent extras / do not change without user instruction):
//! - Instrument: US100
//! - Chart: 5 seconds (never auto-substitute)
//! - Entry only after configured N-point grid breakout crossing
//! - BUY and SELL allowed
//! - Robot-initiated close requires positive on-screen P&L
//! - Positive P&L does NOT force an immediate close
//! - Closing moment is chosen by AI from the live chart situation (not hardcoded filters)
//! - No cooldown, daily loss limit, fixed R:R, TP1/TP2, invented candle/pullback exits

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
    /// Emitted only when CORE/AI explicitly decides to close (never from a hardcoded exit formula).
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
        self.state.in_position = in_position;
        self.state.position_side = side;
        self.state.position_pnl = pnl;
    }

    /// True when a robot-initiated close is allowed by the user's P&L rule.
    pub fn robot_close_allowed(&self) -> bool {
        matches!(self.state.position_pnl, Some(p) if p > 0.0)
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
            // Fast path never invents exit filters. Hold while open; AI chooses close timing
            // (CORE only executes Close when P&L is positive).
            let sig = ScalpSignal::Hold;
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use projectx_configuration::{AccountMode, MeasuredValue};

    fn snap_with(price: f64, tf: Option<u32>) -> ScreenSnapshot {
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
            candles: vec![],
            open_positions: vec![],
            popups: vec![],
            errors: vec![],
            regions_reliable: true,
        }
    }

    #[test]
    fn does_not_auto_close_on_positive_pnl() {
        let settings = Settings::default();
        let mut eng = ScalpingEngine::from_settings(&settings);
        eng.set_reference_level(100.0);
        assert!(matches!(
            eng.evaluate(&snap_with(105.0, Some(5))),
            ScalpSignal::None
        ));
        assert!(matches!(
            eng.evaluate(&snap_with(111.0, Some(5))),
            ScalpSignal::Enter(TradeSide::Buy)
        ));
        eng.sync_position(true, Some(TradeSide::Buy), Some(2.0));
        // Positive P&L alone must not force Close — AI chooses the moment.
        assert!(matches!(
            eng.evaluate(&snap_with(112.0, Some(5))),
            ScalpSignal::Hold
        ));
        assert!(eng.robot_close_allowed());
        eng.sync_position(true, Some(TradeSide::Buy), Some(-1.0));
        assert!(!eng.robot_close_allowed());
        assert!(matches!(
            eng.evaluate(&snap_with(110.0, Some(5))),
            ScalpSignal::Hold
        ));
    }
}
