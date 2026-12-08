//! PROJECT X configuration and shared domain types.
//!
//! Market data is sourced only from what is visually available on Capital.com.
//! No broker API, WebSocket, DOM scraping, or cloud AI is permitted.

mod paths;
mod settings;
mod types;

pub use paths::{ensure_dirs, ProjectPaths};
pub use settings::{
    AccountModePreference, AiSettings, CaptureBackend, HardwareProfile, SafetySettings,
    ScalpingSettings, Settings, TradeStyleSetting, UiSettings, VisionSettings, WorkModeSetting,
};
pub use types::*;

/// Application identity shown in the control panel.
pub const APP_NAME: &str = "PROJECT X — LOCAL AI";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default instrument for the user-defined 5-second scalping strategy.
pub const DEFAULT_SCALP_INSTRUMENT: &str = "US100";

/// Required chart interval for scalping (seconds). Must not be substituted silently.
pub const SCALP_INTERVAL_SECONDS: u32 = 5;

/// Default breakout grid size in points (user-configurable; never invent if unset).
pub const DEFAULT_BREAKOUT_POINTS: f64 = 10.0;
