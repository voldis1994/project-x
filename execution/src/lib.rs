//! Physical input execution. Only one owner may control mouse/keyboard at a time.
//! Element locations are always dynamic Rects — never fixed recorded click macros.

mod input;
mod lock;

pub use input::{ExecutionEngine, InputBackend, SimulatedBackend};
pub use lock::{InputGuard, InputLock};
