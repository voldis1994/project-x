//! Diagnostics Engine — measure latency percentiles and run the 20 built-in checks.
//! Never invent PASS results. Unavailable environments → NOT TESTED / BLOCKED.

mod latency;
mod suite;

pub use latency::LatencyTracker;
pub use suite::{run_diagnostics, DiagnosticsReport};
