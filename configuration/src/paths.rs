use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Canonical on-disk layout for PROJECT X.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPaths {
    pub root: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub models_dir: PathBuf,
    pub fixtures_dir: PathBuf,
    pub reports_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

impl ProjectPaths {
    /// Resolve paths relative to the executable / workspace root.
    pub fn discover() -> Result<Self> {
        let root = discover_root()?;
        Ok(Self::from_root(root))
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            logs_dir: root.join("logs"),
            models_dir: root.join("models"),
            fixtures_dir: root.join("tests").join("fixtures"),
            reports_dir: root.join("data").join("reports"),
            runtime_dir: root.join("data").join("runtime"),
            root,
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    pub fn database_file(&self) -> PathBuf {
        self.data_dir.join("projectx.db")
    }

    pub fn pid_file(&self) -> PathBuf {
        self.runtime_dir.join("projectx.pid")
    }

    pub fn ai_worker_script(&self) -> PathBuf {
        self.root.join("ai_worker").join("worker.py")
    }

    pub fn diagnostics_report(&self) -> PathBuf {
        self.reports_dir.join("diagnostics_latest.json")
    }

    /// Dedicated browser profile for the agent's Capital.com workspace window.
    pub fn browser_profile_dir(&self, dirname: &str) -> PathBuf {
        self.data_dir.join(dirname)
    }
}

/// Ensure required directories exist without deleting existing user data.
pub fn ensure_dirs(paths: &ProjectPaths) -> Result<()> {
    for dir in [
        &paths.config_dir,
        &paths.data_dir,
        &paths.logs_dir,
        &paths.models_dir,
        &paths.fixtures_dir,
        &paths.reports_dir,
        &paths.runtime_dir,
    ] {
        fs::create_dir_all(dir)
            .with_context(|| format!("failed to create directory {}", dir.display()))?;
    }
    Ok(())
}

fn discover_root() -> Result<PathBuf> {
    if let Ok(override_root) = std::env::var("PROJECTX_ROOT") {
        return Ok(PathBuf::from(override_root));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Prefer directory that already contains config/ or Cargo.toml.
            let candidate = dir.to_path_buf();
            if candidate.join("config").exists() || candidate.join("Cargo.toml").exists() {
                return Ok(candidate);
            }
            // Release layout: bin/ next to project root.
            if let Some(parent) = dir.parent() {
                if parent.join("config").exists() || parent.join("INSTALL.bat").exists() {
                    return Ok(parent.to_path_buf());
                }
            }
        }
    }
    Ok(std::env::current_dir()?)
}
