//! Persistent memory for PROJECT X.
//!
//! AI model context is never the only memory. SQLite stores tasks, actions,
//! observations, analyses, trades, positions, errors, and user corrections.
//! After restart, tasks are restored and Capital.com state must be re-verified.

mod store;

pub use store::MemoryEngine;
