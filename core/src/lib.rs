//! PROJECT X Rust CORE — owns the main execution loop.
//! The AI model never controls this loop; slow reasoning runs off-thread.

#![allow(clippy::too_many_arguments)]
#![allow(clippy::collapsible_if)]

mod bus;
mod orchestrator;
mod runtime_state;

pub use bus::{EventBus, SystemEvent};
pub use orchestrator::Orchestrator;
pub use runtime_state::SharedRuntime;
