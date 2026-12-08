//! Position Manager — runs independently of slow AI reasoning.
//! Never acts on a stale AI decision when market/position state changed.
//! Distinguishes broker positions from chart Long/Short graphic objects.

use chrono::Utc;
use parking_lot::RwLock;
use projectx_configuration::{
    ObservedPosition, PositionKind, ScreenSnapshot, TradeRecord, TradeSide, WorkMode,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::{debug, warn};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PositionManagerState {
    pub broker_positions: Vec<ObservedPosition>,
    pub chart_graphics: Vec<ObservedPosition>,
    pub last_update: Option<chrono::DateTime<Utc>>,
    pub pending_open: bool,
    pub pending_close: bool,
    pub last_action_fingerprint: Option<String>,
}

#[derive(Clone)]
pub struct PositionManager {
    state: Arc<RwLock<PositionManagerState>>,
}

impl PositionManager {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(PositionManagerState::default())),
        }
    }

    pub fn state(&self) -> PositionManagerState {
        self.state.read().clone()
    }

    pub fn update_from_snapshot(&self, snap: &ScreenSnapshot) {
        let mut broker = Vec::new();
        let mut graphics = Vec::new();
        for p in &snap.open_positions {
            match p.kind {
                PositionKind::Broker => broker.push(p.clone()),
                PositionKind::ChartGraphic => graphics.push(p.clone()),
            }
        }
        let mut st = self.state.write();
        // Update broker positions based on what the vision layer detected.
        // If detection returned empty but the screen P&L suggests exposure,
        // keep previous positions to avoid flip-flopping due to OCR failures.
        if !broker.is_empty() {
            st.broker_positions = broker;
        } else if !st.broker_positions.is_empty() {
            let pnl = snap.pnl.value.unwrap_or(0.0);
            let keep = pnl.abs() > 0.01;
            if !keep {
                st.broker_positions.clear();
            }
        }
        st.chart_graphics = graphics;
        st.last_update = Some(snap.captured_at);

        // Clear pending flags when screen confirms change.
        if st.pending_open && !st.broker_positions.is_empty() {
            st.pending_open = false;
        }
        if st.pending_close && st.broker_positions.is_empty() {
            st.pending_close = false;
        }
        debug!(
            brokers = st.broker_positions.len(),
            graphics = st.chart_graphics.len(),
            "positions updated"
        );
    }

    pub fn has_broker_position(&self) -> bool {
        !self.state.read().broker_positions.is_empty()
    }

    pub fn primary_broker(&self) -> Option<ObservedPosition> {
        self.state.read().broker_positions.first().cloned()
    }

    pub fn primary_side_pnl(&self) -> (Option<TradeSide>, Option<f64>) {
        let st = self.state.read();
        let p = st.broker_positions.first();
        (p.and_then(|x| x.side), p.and_then(|x| x.pnl.value))
    }

    /// Prevent duplicate opens/closes while previous action result is unclear.
    pub fn begin_action(&self, fingerprint: &str) -> bool {
        let mut st = self.state.write();
        if st.pending_open || st.pending_close {
            warn!("reject action: previous position action still pending verification");
            return false;
        }
        if st.last_action_fingerprint.as_deref() == Some(fingerprint) {
            warn!(fingerprint, "reject duplicate action fingerprint");
            return false;
        }
        st.last_action_fingerprint = Some(fingerprint.to_string());
        true
    }

    pub fn mark_pending_open(&self) {
        self.state.write().pending_open = true;
    }

    pub fn mark_pending_close(&self) {
        self.state.write().pending_close = true;
    }

    pub fn clear_pending(&self) {
        let mut st = self.state.write();
        st.pending_open = false;
        st.pending_close = false;
    }

    pub fn ambiguous(&self) -> bool {
        let st = self.state.read();
        st.pending_open || st.pending_close
    }

    pub fn open_trade_record(
        &self,
        side: TradeSide,
        instrument: &str,
        size: f64,
        entry: Option<f64>,
        mode: WorkMode,
        initiated_by: &str,
    ) -> TradeRecord {
        TradeRecord {
            id: Uuid::new_v4(),
            opened_at: Utc::now(),
            closed_at: None,
            side,
            instrument: instrument.to_string(),
            size,
            entry,
            exit: None,
            pnl: None,
            mode,
            initiated_by: initiated_by.into(),
            notes: String::new(),
        }
    }
}

impl Default for PositionManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use projectx_configuration::{AccountMode, MeasuredValue};

    #[test]
    fn blocks_duplicate_while_pending() {
        let pm = PositionManager::new();
        assert!(pm.begin_action("open-1"));
        pm.mark_pending_open();
        assert!(!pm.begin_action("open-2"));
        pm.clear_pending();
        assert!(!pm.begin_action("open-1"));
        assert!(pm.begin_action("open-3"));
    }

    #[test]
    fn separates_broker_and_graphic() {
        let pm = PositionManager::new();
        let snap = ScreenSnapshot {
            captured_at: Utc::now(),
            width: 1,
            height: 1,
            capture_ms: 1,
            window_found: true,
            account_mode: AccountMode::Demo,
            instrument: Some("US100".into()),
            timeframe_seconds: Some(5),
            bid: MeasuredValue::missing(),
            ask: MeasuredValue::missing(),
            last_price: MeasuredValue::missing(),
            balance: MeasuredValue::missing(),
            equity: MeasuredValue::missing(),
            pnl: MeasuredValue::missing(),
            lot_size: MeasuredValue::missing(),
            elements: vec![],
            candles: vec![],
            open_positions: vec![
                ObservedPosition {
                    id: Some("b1".into()),
                    kind: PositionKind::Broker,
                    side: Some(TradeSide::Buy),
                    instrument: Some("US100".into()),
                    size: MeasuredValue::exact(0.1, "0.1", 0.9),
                    entry: MeasuredValue::missing(),
                    current: MeasuredValue::missing(),
                    pnl: MeasuredValue::exact(1.0, "1", 0.9),
                    stop_loss: MeasuredValue::missing(),
                    take_profit: MeasuredValue::missing(),
                    close_button: None,
                },
                ObservedPosition {
                    id: Some("g1".into()),
                    kind: PositionKind::ChartGraphic,
                    side: Some(TradeSide::Buy),
                    instrument: Some("US100".into()),
                    size: MeasuredValue::missing(),
                    entry: MeasuredValue::missing(),
                    current: MeasuredValue::missing(),
                    pnl: MeasuredValue::missing(),
                    stop_loss: MeasuredValue::missing(),
                    take_profit: MeasuredValue::missing(),
                    close_button: None,
                },
            ],
            popups: vec![],
            errors: vec![],
            regions_reliable: true,
        };
        pm.update_from_snapshot(&snap);
        assert_eq!(pm.state().broker_positions.len(), 1);
        assert_eq!(pm.state().chart_graphics.len(), 1);
    }
}
