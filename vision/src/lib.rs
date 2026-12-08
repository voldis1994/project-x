//! Fast computer vision for Capital.com screen understanding.
//!
//! Capture backends prefer Windows Graphics Capture / Desktop Duplication on
//! Windows. The fast path never waits on the multimodal LLM. Missing values
//! stay Missing — they are never invented.

mod capture;
mod chart;
mod detect;
mod regions;
mod workspace;

pub use capture::{CaptureBackendImpl, Frame, ScreenCapturer};
pub use chart::analyze_candles;
pub use detect::VisionEngine;
pub use regions::{RegionMap, RegionRole};
pub use workspace::{
    capital_window_open, ensure_capital_workspace, ensure_capital_workspace_ex, WorkspaceLaunch,
};
