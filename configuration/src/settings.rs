use crate::paths::ProjectPaths;
use crate::{DEFAULT_BREAKOUT_POINTS, DEFAULT_SCALP_INSTRUMENT, SCALP_INTERVAL_SECONDS};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub instrument: String,
    pub lot_size: f64,
    pub account_mode_preference: AccountModePreference,
    pub work_mode: WorkModeSetting,
    pub trade_style: TradeStyleSetting,
    pub scalping: ScalpingSettings,
    pub ai: AiSettings,
    pub ui: UiSettings,
    pub vision: VisionSettings,
    pub safety: SafetySettings,
    pub hardware: HardwareProfile,
    /// Agent-owned Capital.com browser workspace (dedicated profile + auto-open).
    #[serde(default)]
    pub workspace: WorkspaceSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    /// On START / missing window, launch the agent's own Capital.com browser window.
    pub auto_open_capital: bool,
    /// Dedicated Chromium/Edge profile under data/ — agent works only here.
    pub profile_dirname: String,
    pub demo_url: String,
    pub live_url: String,
    /// auto | msedge | chrome | brave
    pub browser: String,
    /// Marker embedded in launched process args / used for diagnostics.
    pub window_marker: String,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            auto_open_capital: true,
            profile_dirname: "browser-profile/projectx-capital".into(),
            demo_url: "https://capital.com/trading/platform".into(),
            live_url: "https://capital.com/trading/platform".into(),
            browser: "auto".into(),
            window_marker: "PROJECT-X-CAPITAL-WORKSPACE".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountModePreference {
    Demo,
    Live,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkModeSetting {
    Analysis,
    Demo,
    Live,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeStyleSetting {
    Scalping,
    LongerTrade,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScalpingSettings {
    pub instrument: String,
    pub interval_seconds: u32,
    /// 10-point grid reference level. Must be set by the user; never invent a new definition.
    pub breakout_points: Option<f64>,
    pub reference_level: Option<f64>,
    /// Robot-initiated close requires positive on-screen P&L.
    pub require_positive_pnl_to_close: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSettings {
    pub model_id: String,
    pub model_path: Option<PathBuf>,
    pub search_paths: Vec<PathBuf>,
    pub prefer_gpu: bool,
    pub allow_cpu_fallback: bool,
    pub max_new_tokens: u32,
    pub request_timeout_ms: u64,
    pub worker_python: String,
    /// Keep model loaded in memory after first load.
    pub keep_loaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSettings {
    pub language: String,
    pub refresh_ms: u64,
    pub fullscreen_terminal: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionSettings {
    pub capture_backend: CaptureBackend,
    pub full_rescan_interval_ms: u64,
    pub fast_loop_target_ms: u64,
    pub ocr_timeout_ms: u64,
    pub region_confidence_min: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureBackend {
    Auto,
    WindowsGraphicsCapture,
    DesktopDuplication,
    Gdi,
    Fixture,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetySettings {
    /// Never auto-switch DEMO → LIVE.
    pub allow_auto_demo_to_live: bool,
    /// LIVE money trades require explicit user authorization.
    pub live_requires_authorization: bool,
    /// STOP stops new actions; never means close-all.
    pub stop_closes_positions: bool,
    pub max_concurrent_input_owners: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub target_os: String,
    pub target_arch: String,
    pub min_ram_gb: u32,
    pub require_nvidia: bool,
    pub prefer_intel_igpu: bool,
    pub prefer_npu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let mut search_paths = Vec::new();
        if let Some(home) = dirs::home_dir() {
            search_paths.push(home.join("OpenVINO").join("Qwen3-VL-8B-Instruct-int4-ov"));
            search_paths.push(home.join("models").join("Qwen3-VL-8B-Instruct-int4-ov"));
            search_paths.push(
                home.join(".cache")
                    .join("huggingface")
                    .join("hub")
                    .join("models--OpenVINO--Qwen3-VL-8B-Instruct-int4-ov"),
            );
        }
        search_paths.push(PathBuf::from("models/Qwen3-VL-8B-Instruct-int4-ov"));
        search_paths.push(PathBuf::from(
            "C:\\Users\\Public\\Models\\Qwen3-VL-8B-Instruct-int4-ov",
        ));

        Self {
            instrument: DEFAULT_SCALP_INSTRUMENT.to_string(),
            lot_size: 0.1,
            account_mode_preference: AccountModePreference::Demo,
            work_mode: WorkModeSetting::Analysis,
            trade_style: TradeStyleSetting::Scalping,
            scalping: ScalpingSettings {
                instrument: DEFAULT_SCALP_INSTRUMENT.to_string(),
                interval_seconds: SCALP_INTERVAL_SECONDS,
                breakout_points: Some(DEFAULT_BREAKOUT_POINTS),
                reference_level: None,
                require_positive_pnl_to_close: true,
            },
            ai: AiSettings {
                model_id: "OpenVINO/Qwen3-VL-8B-Instruct-int4-ov".to_string(),
                model_path: None,
                search_paths,
                prefer_gpu: true,
                allow_cpu_fallback: true,
                max_new_tokens: 512,
                request_timeout_ms: 120_000,
                worker_python: "python".to_string(),
                keep_loaded: true,
            },
            ui: UiSettings {
                language: "lv".to_string(),
                refresh_ms: 200,
                fullscreen_terminal: true,
            },
            vision: VisionSettings {
                capture_backend: CaptureBackend::Auto,
                full_rescan_interval_ms: 5_000,
                fast_loop_target_ms: 500,
                ocr_timeout_ms: 250,
                region_confidence_min: 0.55,
            },
            safety: SafetySettings {
                allow_auto_demo_to_live: false,
                live_requires_authorization: true,
                stop_closes_positions: false,
                max_concurrent_input_owners: 1,
            },
            hardware: HardwareProfile {
                target_os: "Windows 11".to_string(),
                target_arch: "x64".to_string(),
                min_ram_gb: 16,
                require_nvidia: false,
                prefer_intel_igpu: true,
                prefer_npu: true,
            },
            workspace: WorkspaceSettings::default(),
        }
    }
}

impl Settings {
    pub fn load_or_create(paths: &ProjectPaths) -> Result<Self> {
        let file = paths.settings_file();
        let mut settings = if file.exists() {
            let raw = fs::read_to_string(&file)
                .with_context(|| format!("read settings {}", file.display()))?;
            serde_json::from_str(&raw)
                .with_context(|| format!("parse settings {}", file.display()))?
        } else {
            let settings = Settings::default();
            settings.save(paths)?;
            settings
        };
        settings.apply_runtime_overrides(paths);
        Ok(settings)
    }

    /// Prefer PROJECTX_PYTHON / project venv over bare `python` so OpenVINO deps resolve.
    pub fn apply_runtime_overrides(&mut self, paths: &ProjectPaths) {
        if let Ok(py) = std::env::var("PROJECTX_PYTHON") {
            let trimmed = py.trim();
            if !trimmed.is_empty() {
                self.ai.worker_python = trimmed.to_string();
            }
        } else {
            let win = paths
                .root
                .join("ai_worker")
                .join(".venv")
                .join("Scripts")
                .join("python.exe");
            let unix = paths
                .root
                .join("ai_worker")
                .join(".venv")
                .join("bin")
                .join("python");
            if win.is_file() {
                self.ai.worker_python = win.display().to_string();
            } else if unix.is_file() {
                self.ai.worker_python = unix.display().to_string();
            }
        }

        if let Ok(model) = std::env::var("PROJECTX_MODEL_PATH") {
            let trimmed = model.trim();
            if !trimmed.is_empty() {
                self.ai.model_path = Some(PathBuf::from(trimmed));
            }
        }

        // Prefer capital.com/trading/platform over the old platform.capital.com host.
        const NEW_URL: &str = "https://capital.com/trading/platform";
        if let Ok(url) = std::env::var("PROJECTX_CAPITAL_URL") {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                self.workspace.demo_url = trimmed.to_string();
                self.workspace.live_url = trimmed.to_string();
            }
        } else {
            for url in [&mut self.workspace.demo_url, &mut self.workspace.live_url] {
                let lower = url.to_ascii_lowercase();
                if lower.contains("platform.capital.com") || lower.trim_end_matches('/').is_empty()
                {
                    *url = NEW_URL.to_string();
                }
            }
        }
    }

    pub fn save(&self, paths: &ProjectPaths) -> Result<()> {
        fs::create_dir_all(&paths.config_dir)?;
        let raw = serde_json::to_string_pretty(self)?;
        fs::write(paths.settings_file(), raw)?;
        Ok(())
    }

    /// Returns configured breakout points only if the user defined them.
    pub fn breakout_points(&self) -> Option<f64> {
        self.scalping.breakout_points
    }
}
