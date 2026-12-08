use chrono::Utc;
use parking_lot::Mutex;
use projectx_configuration::{LatencySample, LatencyStats};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct LatencyTracker {
    inner: Arc<Mutex<HashMap<String, Vec<u64>>>>,
}

impl LatencyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, stage: &str, ms: u64) -> LatencySample {
        self.inner
            .lock()
            .entry(stage.to_string())
            .or_default()
            .push(ms);
        LatencySample {
            stage: stage.into(),
            ms,
            at: Utc::now(),
        }
    }

    pub fn stats_for(&self, stage: &str) -> Option<LatencyStats> {
        let guard = self.inner.lock();
        let samples = guard.get(stage)?;
        if samples.is_empty() {
            return None;
        }
        let mut sorted = samples.clone();
        sorted.sort_unstable();
        Some(LatencyStats {
            stage: stage.into(),
            count: sorted.len() as u64,
            p50_ms: percentile(&sorted, 0.50),
            p95_ms: percentile(&sorted, 0.95),
            max_ms: *sorted.last().unwrap(),
            last_ms: *samples.last().unwrap(),
        })
    }

    pub fn all_stats(&self) -> Vec<LatencyStats> {
        let keys: Vec<String> = self.inner.lock().keys().cloned().collect();
        keys.into_iter()
            .filter_map(|k| self.stats_for(&k))
            .collect()
    }
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    // Nearest-rank: rank = ceil(p * n), then 0-based index rank-1.
    let n = sorted.len();
    let rank = ((p * n as f64).ceil() as usize).max(1);
    sorted[(rank - 1).min(n - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let t = LatencyTracker::new();
        for i in 1..=100 {
            t.record("ocr", i);
        }
        let s = t.stats_for("ocr").unwrap();
        assert_eq!(s.p50_ms, 50);
        assert_eq!(s.max_ms, 100);
        assert!(s.p95_ms >= 95);
    }
}
