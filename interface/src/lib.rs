//! Fullscreen Windows terminal control panel for PROJECT X.

mod panel;
mod state;

pub use panel::{run_ui, UiCommand};
pub use state::UiViewState;
