use anyhow::{bail, Result};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{info, warn};

/// Ensures only one module drives mouse/keyboard concurrently.
#[derive(Clone)]
pub struct InputLock {
    inner: Arc<Mutex<Option<Owner>>>,
}

#[derive(Debug)]
struct Owner {
    name: String,
    since: Instant,
}

pub struct InputGuard {
    lock: InputLock,
    name: String,
}

impl InputLock {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
        }
    }

    pub fn try_acquire(&self, name: impl Into<String>) -> Result<InputGuard> {
        let name = name.into();
        let mut guard = self.inner.lock();
        if let Some(owner) = guard.as_ref() {
            bail!(
                "input busy: owned by {} for {}ms",
                owner.name,
                owner.since.elapsed().as_millis()
            );
        }
        *guard = Some(Owner {
            name: name.clone(),
            since: Instant::now(),
        });
        info!(owner = %name, "input lock acquired");
        Ok(InputGuard {
            lock: self.clone(),
            name,
        })
    }

    pub fn force_release_stale(&self, max_age: Duration) {
        let mut guard = self.inner.lock();
        if let Some(owner) = guard.as_ref() {
            if owner.since.elapsed() > max_age {
                warn!(owner = %owner.name, "force-releasing stale input lock");
                *guard = None;
            }
        }
    }

    pub fn current_owner(&self) -> Option<String> {
        self.inner.lock().as_ref().map(|o| o.name.clone())
    }
}

impl Default for InputLock {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for InputGuard {
    fn drop(&mut self) {
        let mut guard = self.lock.inner.lock();
        if guard.as_ref().map(|o| o.name.as_str()) == Some(self.name.as_str()) {
            *guard = None;
            info!(owner = %self.name, "input lock released");
        }
    }
}
