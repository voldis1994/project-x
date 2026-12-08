use anyhow::Result;
use projectx_configuration::AiSettings;
use serde::{Deserialize, Serialize};
use std::fs;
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
    for (path, source) in collect_candidates(settings) {
        if let Some(resolved) = resolve_model_dir(&path) {
            info!(path = %resolved.display(), %source, "found local Qwen3-VL OpenVINO model");
            return Ok(Some(ModelLocation {
                path: resolved,
                source,
                valid: true,
            }));
        }
    }
    warn!(
        "Qwen3-VL OpenVINO model not found locally — place under models/Qwen3-VL-8B-Instruct-int4-ov or run FETCH_MODEL.bat"
    );
    Ok(None)
}

/// Human-readable list of places we looked (for doctor / UI).
pub fn searched_locations(settings: &AiSettings) -> Vec<String> {
    collect_candidates(settings)
        .into_iter()
        .map(|(p, s)| format!("{s}: {}", p.display()))
        .collect()
}

fn collect_candidates(settings: &AiSettings) -> Vec<(PathBuf, String)> {
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();

    if let Some(p) = &settings.model_path {
        candidates.push((p.clone(), "settings.model_path".into()));
    }
    if let Ok(env) = std::env::var("PROJECTX_MODEL_PATH") {
        candidates.push((PathBuf::from(env), "env:PROJECTX_MODEL_PATH".into()));
    }

    // Written by INSTALL.bat / FETCH_MODEL.bat
    for runtime_hint in [
        PathBuf::from("data/runtime/model_path.txt"),
        project_root_hint().join("data/runtime/model_path.txt"),
    ] {
        if let Ok(raw) = fs::read_to_string(&runtime_hint) {
            let line = raw.lines().next().unwrap_or("").trim();
            if !line.is_empty() {
                candidates.push((PathBuf::from(line), "data/runtime/model_path.txt".into()));
            }
        }
    }

    for p in &settings.search_paths {
        candidates.push((p.clone(), "settings.search_paths".into()));
    }

    let home = dirs::home_dir();
    let names = [
        "Qwen3-VL-8B-Instruct-int4-ov",
        "OpenVINO-Qwen3-VL-8B-Instruct-int4-ov",
        "qwen3-vl-8b-instruct-int4-ov",
    ];

    if let Some(home) = &home {
        for name in names {
            candidates.push((home.join("OpenVINO").join(name), "home/OpenVINO".into()));
            candidates.push((home.join("models").join(name), "home/models".into()));
            candidates.push((home.join("Downloads").join(name), "home/Downloads".into()));
        }
        // Hugging Face hub cache (snapshots/<rev>/…)
        let hub = home
            .join(".cache")
            .join("huggingface")
            .join("hub")
            .join("models--OpenVINO--Qwen3-VL-8B-Instruct-int4-ov");
        candidates.push((hub.clone(), "hf-hub-root".into()));
        candidates.push((hub.join("snapshots"), "hf-hub-snapshots".into()));
    }

    candidates.push((
        PathBuf::from("models/Qwen3-VL-8B-Instruct-int4-ov"),
        "cwd/models".into(),
    ));
    candidates.push((
        project_root_hint().join("models/Qwen3-VL-8B-Instruct-int4-ov"),
        "project/models".into(),
    ));
    candidates.push((
        PathBuf::from(r"C:\Users\Public\Models\Qwen3-VL-8B-Instruct-int4-ov"),
        "Public/Models".into(),
    ));
    candidates.push((
        PathBuf::from(r"D:\Models\Qwen3-VL-8B-Instruct-int4-ov"),
        "D:/Models".into(),
    ));

    // Deduplicate while preserving order.
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (p, s) in candidates {
        let key = p.to_string_lossy().to_lowercase();
        if seen.insert(key) {
            out.push((p, s));
        }
    }
    out
}

fn project_root_hint() -> PathBuf {
    if let Ok(r) = std::env::var("PROJECTX_ROOT") {
        return PathBuf::from(r);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("models").exists() || dir.join("INSTALL.bat").exists() {
                return dir.to_path_buf();
            }
            if let Some(parent) = dir.parent() {
                if parent.join("models").exists() || parent.join("INSTALL.bat").exists() {
                    return parent.to_path_buf();
                }
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Accept a model dir, an HF snapshots folder, or a nested snapshot hash folder.
fn resolve_model_dir(path: &Path) -> Option<PathBuf> {
    if looks_valid_model(path) {
        return Some(path.to_path_buf());
    }
    if !path.exists() {
        return None;
    }
    // HF hub: …/snapshots/<hash>/
    if path.file_name().and_then(|n| n.to_str()) == Some("snapshots") {
        if let Ok(rd) = fs::read_dir(path) {
            for entry in rd.flatten() {
                let p = entry.path();
                if looks_valid_model(&p) {
                    return Some(p);
                }
            }
        }
    }
    // Parent that contains snapshots/
    let snaps = path.join("snapshots");
    if snaps.is_dir() {
        if let Ok(rd) = fs::read_dir(&snaps) {
            for entry in rd.flatten() {
                let p = entry.path();
                if looks_valid_model(&p) {
                    return Some(p);
                }
            }
        }
    }
    // One level of children (e.g. extracted zip folder wrapper).
    if let Ok(rd) = fs::read_dir(path) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() && looks_valid_model(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn looks_valid_model(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    if path.is_file() {
        return path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("xml"))
            .unwrap_or(false);
    }
    // Prefer real OpenVINO export markers — config.json alone is not enough.
    let has_xml = path.join("openvino_model.xml").exists()
        || path.join("openvino_language_model.xml").exists()
        || dir_contains_xml(path);
    let has_config =
        path.join("config.json").exists() || path.join("generation_config.json").exists();
    has_xml || (has_config && dir_contains_bin_or_xml(path))
}

fn dir_contains_xml(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .map(|rd| {
            rd.flatten().any(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("xml"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn dir_contains_bin_or_xml(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .map(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| {
                        x.eq_ignore_ascii_case("xml")
                            || x.eq_ignore_ascii_case("bin")
                            || x.eq_ignore_ascii_case("safetensors")
                    })
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_model_dir(dir.path()).is_none());
    }

    #[test]
    fn accepts_openvino_xml() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("openvino_model.xml"), "<net/>").unwrap();
        fs::write(dir.path().join("config.json"), "{}").unwrap();
        assert!(resolve_model_dir(dir.path()).is_some());
    }
}
