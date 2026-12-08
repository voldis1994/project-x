use anyhow::Result;
use projectx_configuration::AiSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelLocation {
    pub path: PathBuf,
    pub source: String,
    pub valid: bool,
}

/// Search known locations for an already-downloaded Qwen3-VL OpenVINO model.
/// Never re-download if a valid local copy exists.
pub fn find_model(settings: &AiSettings) -> Result<Option<ModelLocation>> {
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();
    if let Some(p) = &settings.model_path {
        candidates.push((p.clone(), "settings.model_path".into()));
    }
    if let Ok(env) = std::env::var("PROJECTX_MODEL_PATH") {
        candidates.push((PathBuf::from(env), "env:PROJECTX_MODEL_PATH".into()));
    }
    for p in &settings.search_paths {
        candidates.push((p.clone(), "settings.search_paths".into()));
    }

    for (path, source) in candidates {
        if looks_valid_model(&path) {
            info!(path = %path.display(), %source, "found local Qwen3-VL model");
            return Ok(Some(ModelLocation {
                path,
                source,
                valid: true,
            }));
        }
    }
    warn!("Qwen3-VL OpenVINO model not found locally");
    Ok(None)
}

fn looks_valid_model(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    // OpenVINO GenAI export typically contains openvino_model.xml / .bin or nested files.
    let markers = [
        "openvino_model.xml",
        "openvino_model.bin",
        "config.json",
        "generation_config.json",
    ];
    if path.is_file() {
        return path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("xml") || e.eq_ignore_ascii_case("bin"))
            .unwrap_or(false);
    }
    markers.iter().any(|m| path.join(m).exists())
        || path
            .read_dir()
            .map(|mut d| d.any(|e| e.is_ok()))
            .unwrap_or(false)
            && path.join("config.json").exists()
}
