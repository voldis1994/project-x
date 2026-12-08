//! AI Engine bridge. Rust CORE remains the orchestrator; the multimodal model
//! runs in a side process and must not own the main execution loop.
//!
//! Model: OpenVINO/Qwen3-VL-8B-Instruct-int4-ov — searched locally first.

mod bridge;
mod model_find;
mod protocol;

pub use bridge::AiEngine;
pub use model_find::{find_model, searched_locations, ModelLocation};
pub use protocol::{AiRequest, AiResponse, WorkerStatus};
