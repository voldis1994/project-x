//! Recovery Engine — detect technical faults and propose concrete recovery steps.
//! STOP never means close-all. Never reopen a trade before verifying the previous result.

use chrono::Utc;
use projectx_configuration::{AccountMode, ScreenSnapshot, SystemError};
use serde::{Deserialize, Serialize};
use tracing::{error, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    MissingWindow,
    NetworkLossHint,
    ResolutionChanged,
    BrowserStuck,
    UnexpectedPopup,
    OcrFailure,
    AiStuck,
    AiCrash,
    WrongInstrument,
    AmbiguousPosition,
    FailedClick,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryPlan {
    pub fault: FaultKind,
    pub error: SystemError,
    pub steps: Vec<String>,
    pub halt_trading: bool,
    pub invalidate_regions: bool,
    pub restart_ai_worker: bool,
}

pub struct RecoveryEngine {
    last_size: Option<(u32, u32)>,
    ai_last_ok: Option<chrono::DateTime<Utc>>,
    ocr_miss_streak: u32,
    last_ocr_fault_at: Option<chrono::DateTime<Utc>>,
}

impl RecoveryEngine {
    pub fn new() -> Self {
        Self {
            last_size: None,
            ai_last_ok: None,
            ocr_miss_streak: 0,
            last_ocr_fault_at: None,
        }
    }

    pub fn note_ai_ok(&mut self) {
        self.ai_last_ok = Some(Utc::now());
    }

    pub fn note_ocr_ok(&mut self) {
        self.ocr_miss_streak = 0;
        self.last_ocr_fault_at = None;
    }

    pub fn diagnose(
        &mut self,
        snap: Option<&ScreenSnapshot>,
        ai_alive: bool,
        position_ambiguous: bool,
        last_click_failed: bool,
        ocr_all_missing: bool,
    ) -> Option<RecoveryPlan> {
        if let Some(snap) = snap {
            if let Some((w, h)) = self.last_size {
                if w != snap.width || h != snap.height {
                    self.last_size = Some((snap.width, snap.height));
                    return Some(self.plan(
                        FaultKind::ResolutionChanged,
                        "screen resolution changed",
                        true,
                        vec![
                            "Invalidate region map".into(),
                            "Re-run full UI detection".into(),
                            "Do not use previous click targets".into(),
                        ],
                        true,
                        false,
                    ));
                }
            } else {
                self.last_size = Some((snap.width, snap.height));
            }

            if !snap.window_found {
                return Some(self.plan(
                    FaultKind::MissingWindow,
                    "Capital.com workspace window not found",
                    true,
                    vec![
                        "Auto-open agent-owned Capital.com browser profile".into(),
                        "Pause trade actions until window is visible".into(),
                        "Retry window detection after launch".into(),
                    ],
                    true,
                    false,
                ));
            }

            if !snap.popups.is_empty() {
                return Some(self.plan(
                    FaultKind::UnexpectedPopup,
                    &format!("unexpected popup: {:?}", snap.popups),
                    true,
                    vec![
                        "Capture popup region".into(),
                        "Dismiss via dynamic close control if safe".into(),
                        "Halt new trades until clear".into(),
                    ],
                    false,
                    false,
                ));
            }

            if !snap.errors.is_empty() {
                let msg = snap.errors.join("; ");
                if msg.to_lowercase().contains("network")
                    || msg.to_lowercase().contains("offline")
                    || msg.to_lowercase().contains("connection")
                {
                    return Some(self.plan(
                        FaultKind::NetworkLossHint,
                        &msg,
                        true,
                        vec![
                            "Pause trading".into(),
                            "Wait for connectivity".into(),
                            "Re-verify account mode before any order".into(),
                        ],
                        false,
                        false,
                    ));
                }
            }

            if snap.instrument.is_none() && ocr_all_missing {
                self.ocr_miss_streak = self.ocr_miss_streak.saturating_add(1);
                // Keep observing — do not hard-kill the session on the first miss.
                // Fault only after a short streak, and throttle repeats.
                let cooled = self
                    .last_ocr_fault_at
                    .map(|t| Utc::now() - t > chrono::Duration::seconds(8))
                    .unwrap_or(true);
                if self.ocr_miss_streak >= 5 && cooled {
                    self.last_ocr_fault_at = Some(Utc::now());
                    return Some(self.plan_ocr_degraded());
                }
            } else {
                self.note_ocr_ok();
            }

            if let Some(inst) = &snap.instrument {
                if !inst.eq_ignore_ascii_case("US100") && snap.account_mode != AccountMode::Unknown
                {
                    // Not always a fault in longer-trade mode; caller filters.
                }
            }
        }

        if position_ambiguous {
            return Some(self.plan(
                FaultKind::AmbiguousPosition,
                "position status unclear after action",
                true,
                vec![
                    "Do not open another trade".into(),
                    "Re-read positions panel".into(),
                    "Wait for verification".into(),
                ],
                false,
                false,
            ));
        }

        if last_click_failed {
            return Some(self.plan(
                FaultKind::FailedClick,
                "click produced no observable UI change",
                true,
                vec![
                    "Re-detect target element dynamically".into(),
                    "Retry once after rescan".into(),
                    "Escalate if still failing".into(),
                ],
                true,
                false,
            ));
        }

        if !ai_alive {
            return Some(self.plan(
                FaultKind::AiCrash,
                "AI worker process not alive",
                true,
                vec![
                    "Restart AI worker".into(),
                    "Reload local OpenVINO model".into(),
                    "Continue fast vision loop without AI until ready".into(),
                ],
                false,
                true,
            ));
        }

        if let Some(last) = self.ai_last_ok {
            if Utc::now() - last > chrono::Duration::seconds(180) {
                warn!("AI appears stuck (>180s without completion)");
                return Some(self.plan(
                    FaultKind::AiStuck,
                    "AI reasoning exceeded watchdog",
                    true,
                    vec![
                        "Do not block fast modules".into(),
                        "Mark pending AI decision stale".into(),
                        "Optionally restart worker".into(),
                    ],
                    false,
                    true,
                ));
            }
        }

        None
    }

    fn plan_ocr_degraded(&self) -> RecoveryPlan {
        warn!("OCR still missing instrument/prices — degrading, keep scanning");
        RecoveryPlan {
            fault: FaultKind::OcrFailure,
            error: SystemError {
                code: "ocrfailure".into(),
                message:
                    "OCR could not read instrument/prices — still scanning (no invented values)"
                        .into(),
                recoverable: true,
                at: Utc::now(),
            },
            steps: vec![
                "Ensure Capital.com chart is visible (not minimized/covered)".into(),
                "Install Tesseract if glyph OCR is weak: winget install UB-Mannheim.TesseractOCR"
                    .into(),
                "Re-run region rescan; do not invent prices".into(),
            ],
            // Block new trades while blind — but do NOT stop the observe loop.
            halt_trading: true,
            invalidate_regions: true,
            restart_ai_worker: false,
        }
    }

    fn plan(
        &self,
        fault: FaultKind,
        message: &str,
        recoverable: bool,
        steps: Vec<String>,
        invalidate_regions: bool,
        restart_ai_worker: bool,
    ) -> RecoveryPlan {
        // Diagnostics intentionally probes AiCrash; keep that at warn so INSTALL
        // does not look like a real worker death.
        if matches!(fault, FaultKind::AiCrash) && message == "AI worker process not alive" {
            warn!(?fault, %message, "fault diagnosed (probe or live)");
        } else {
            error!(?fault, %message, "fault diagnosed");
        }
        RecoveryPlan {
            fault,
            error: SystemError {
                code: format!("{fault:?}").to_lowercase(),
                message: message.to_string(),
                recoverable,
                at: Utc::now(),
            },
            steps,
            halt_trading: true,
            invalidate_regions,
            restart_ai_worker,
        }
    }
}

impl Default for RecoveryEngine {
    fn default() -> Self {
        Self::new()
    }
}
