//! Verify every action against the live Capital.com screen (observe → act → verify).

use chrono::Utc;
use projectx_configuration::{ActionType, ObservedPosition, ScreenSnapshot, TradeSide};
use serde::{Deserialize, Serialize};
use tracing::info;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationResult {
    pub ok: bool,
    pub action: ActionType,
    pub detail: String,
    pub at: chrono::DateTime<Utc>,
}

pub struct VerificationEngine;

impl VerificationEngine {
    pub fn verify_open(
        before: &ScreenSnapshot,
        after: &ScreenSnapshot,
        side: TradeSide,
    ) -> VerificationResult {
        let before_n = count_broker(before);
        let after_n = count_broker(after);
        let ok = after_n > before_n || side_appeared(after, side) || pnl_changed(before, after);
        VerificationResult {
            ok,
            action: if side == TradeSide::Buy {
                ActionType::OpenBuy
            } else {
                ActionType::OpenSell
            },
            detail: if ok {
                format!("open verified: broker positions {before_n} -> {after_n}")
            } else {
                format!(
                    "open NOT verified: broker positions {before_n} -> {after_n}; unclear result — do not retry yet"
                )
            },
            at: Utc::now(),
        }
    }

    pub fn verify_close(before: &ScreenSnapshot, after: &ScreenSnapshot) -> VerificationResult {
        let before_n = count_broker(before);
        let after_n = count_broker(after);
        let ok = after_n < before_n || (before_n > 0 && after_n == 0);
        VerificationResult {
            ok,
            action: ActionType::ClosePosition,
            detail: if ok {
                format!("close verified: {before_n} -> {after_n}")
            } else {
                format!("close NOT verified: {before_n} -> {after_n}")
            },
            at: Utc::now(),
        }
    }

    pub fn verify_instrument(after: &ScreenSnapshot, expected: &str) -> VerificationResult {
        let ok = after
            .instrument
            .as_deref()
            .map(|i| i.eq_ignore_ascii_case(expected))
            .unwrap_or(false);
        VerificationResult {
            ok,
            action: ActionType::NavigateInstrument,
            detail: format!("instrument now {:?} expected {expected}", after.instrument),
            at: Utc::now(),
        }
    }

    pub fn verify_timeframe(after: &ScreenSnapshot, expected_secs: u32) -> VerificationResult {
        let ok = after.timeframe_seconds == Some(expected_secs);
        VerificationResult {
            ok,
            action: ActionType::SetTimeframe,
            detail: format!(
                "timeframe {:?} expected {expected_secs}s",
                after.timeframe_seconds
            ),
            at: Utc::now(),
        }
    }

    pub fn verify_click_changed(
        before: &ScreenSnapshot,
        after: &ScreenSnapshot,
        action: ActionType,
    ) -> VerificationResult {
        let changed = before.captured_at != after.captured_at
            && (before.last_price.value != after.last_price.value
                || before.elements.len() != after.elements.len()
                || before.popups != after.popups
                || before.instrument != after.instrument
                || count_broker(before) != count_broker(after));
        let result = VerificationResult {
            ok: changed || matches!(action, ActionType::Wait | ActionType::None),
            action,
            detail: if changed {
                "screen state changed after action".into()
            } else {
                "no observable change after click — possible failed click".into()
            },
            at: Utc::now(),
        };
        info!(?result, "verification");
        result
    }
}

fn count_broker(snap: &ScreenSnapshot) -> usize {
    snap.open_positions
        .iter()
        .filter(|p| p.kind == projectx_configuration::PositionKind::Broker)
        .count()
}

fn side_appeared(snap: &ScreenSnapshot, side: TradeSide) -> bool {
    snap.open_positions.iter().any(|p| p.side == Some(side))
}

fn pnl_changed(before: &ScreenSnapshot, after: &ScreenSnapshot) -> bool {
    before.pnl.value != after.pnl.value
}

pub fn summarize_positions(positions: &[ObservedPosition]) -> String {
    format!("{} broker/graphic rows", positions.len())
}
