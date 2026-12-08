use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiRequest {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub task_context: Value,
    pub vision_summary: Value,
    pub user_prompt: String,
    pub image_b64: Option<String>,
    /// When true, worker must refuse text-only generation without a chart image.
    pub require_image: bool,
    pub max_new_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiResponse {
    pub id: Uuid,
    pub request_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub ok: bool,
    pub error: Option<String>,
    pub analysis: String,
    pub rationale: String,
    pub proposed_actions: Vec<Value>,
    pub confidence: f32,
    pub load_ms: Option<u64>,
    pub generate_ms: Option<u64>,
    pub device: Option<String>,
    pub raw_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerStatus {
    pub ready: bool,
    pub model_loaded: bool,
    pub device: String,
    pub model_path: Option<String>,
    pub last_error: Option<String>,
    pub cold_start: bool,
}
