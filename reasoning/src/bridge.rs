use crate::model_find::find_model;
use crate::protocol::{AiRequest, AiResponse, WorkerStatus};
use anyhow::{bail, Context, Result};
use chrono::{Duration as ChronoDuration, Utc};
use image::RgbaImage;
use parking_lot::RwLock;
use projectx_configuration::{ActionType, AiDecision, ProposedAction, Settings, WorkMode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Instant;
use tracing::{info, warn};
use uuid::Uuid;

pub struct AiEngine {
    settings: Settings,
    worker: Option<Child>,
    stdin: Option<std::process::ChildStdin>,
    stdout: Option<BufReader<std::process::ChildStdout>>,
    status: Arc<RwLock<WorkerStatus>>,
    model_path: Option<PathBuf>,
    worker_script: PathBuf,
    last_decision: Arc<RwLock<Option<AiDecision>>>,
}

impl AiEngine {
    pub fn new(settings: &Settings, worker_script: PathBuf) -> Result<Self> {
        let model = find_model(&settings.ai)?;
        let model_path = model.as_ref().map(|m| m.path.clone());
        Ok(Self {
            settings: settings.clone(),
            worker: None,
            stdin: None,
            stdout: None,
            status: Arc::new(RwLock::new(WorkerStatus {
                ready: false,
                model_loaded: false,
                device: "uninitialized".into(),
                model_path: model_path.as_ref().map(|p| p.display().to_string()),
                last_error: if model_path.is_none() {
                    Some(
                        "Qwen3-VL OpenVINO model not found — run FETCH_MODEL.bat or set PROJECTX_MODEL_PATH"
                            .into(),
                    )
                } else {
                    None
                },
                cold_start: true,
            })),
            model_path,
            worker_script,
            last_decision: Arc::new(RwLock::new(None)),
        })
    }

    pub fn status(&self) -> WorkerStatus {
        self.status.read().clone()
    }

    pub fn model_path(&self) -> Option<&PathBuf> {
        self.model_path.as_ref()
    }

    pub fn last_decision(&self) -> Option<AiDecision> {
        self.last_decision.read().clone()
    }

    pub fn worker_alive(&mut self) -> bool {
        match self.worker.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    let code = status.code();
                    // Windows STATUS_ACCESS_VIOLATION = 0xC0000005 → i32 -1073741819
                    let av = matches!(code, Some(-1073741819));
                    if av {
                        warn!(?status, "AI worker native crash 0xC0000005 (OpenVINO) — need GenAI >=2026.4 / CPU");
                        self.status.write().last_error = Some(
                            "OpenVINO native crash 0xC0000005 — re-run INSTALL.bat (GenAI >=2026.4.1) or set PROJECTX_PREFER_GPU=0"
                                .into(),
                        );
                        self.status.write().device = "native-crash".into();
                    } else {
                        warn!(?status, "AI worker process exited");
                        self.status.write().last_error =
                            Some(format!("AI worker exited: {status:?}"));
                    }
                    self.worker = None;
                    self.stdin = None;
                    self.stdout = None;
                    false
                }
                Err(e) => {
                    warn!(error = %e, "AI worker try_wait failed");
                    false
                }
            },
            None => self.status.read().device == "offline-stub",
        }
    }

    pub fn start_worker(&mut self) -> Result<()> {
        if !self.worker_script.exists() {
            warn!(
                path = %self.worker_script.display(),
                "AI worker script missing; using offline stub reasoner"
            );
            self.status.write().ready = true;
            self.status.write().device = "offline-stub".into();
            return Ok(());
        }

        let python = resolve_worker_python(&self.settings.ai.worker_python);
        info!(%python, script = %self.worker_script.display(), "starting AI worker");

        let err_log = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("logs")
            .join("ai_worker.err.log");
        let _ = std::fs::create_dir_all(err_log.parent().unwrap_or(std::path::Path::new(".")));
        let stderr_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&err_log)
            .ok();

        let mut cmd = Command::new(&python);
        cmd.arg(&self.worker_script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(file) = stderr_file {
            cmd.stderr(Stdio::from(file));
        } else {
            cmd.stderr(Stdio::null());
        }
        if let Some(path) = &self.model_path {
            cmd.env("PROJECTX_MODEL_PATH", path);
        }
        cmd.env(
            "PROJECTX_PREFER_GPU",
            if self.settings.ai.prefer_gpu {
                "1"
            } else {
                "0"
            },
        );
        cmd.env(
            "PROJECTX_ALLOW_CPU",
            if self.settings.ai.allow_cpu_fallback {
                "1"
            } else {
                "0"
            },
        );
        // Force UTF-8 so Windows cp125x consoles do not break JSON lines.
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUTF8", "1");

        match cmd.spawn() {
            Ok(mut child) => {
                let stdin = child.stdin.take();
                let stdout = child.stdout.take().map(BufReader::new);
                self.stdin = stdin;
                self.stdout = stdout;
                self.worker = Some(child);
                // Handshake
                match self.rpc(&json!({"cmd": "status"})) {
                    Ok(hello) => {
                        if let Ok(st) = serde_json::from_value::<WorkerStatus>(hello) {
                            *self.status.write() = st;
                        } else {
                            self.status.write().ready = true;
                        }
                        info!(%python, "AI worker process started");
                        Ok(())
                    }
                    Err(e) => {
                        let tail = std::fs::read_to_string(&err_log)
                            .unwrap_or_default()
                            .chars()
                            .rev()
                            .take(800)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect::<String>();
                        warn!(
                            error = %e,
                            err_log = %err_log.display(),
                            stderr_tail = %tail,
                            "AI worker handshake failed; offline stub active"
                        );
                        self.shutdown();
                        self.status.write().ready = true;
                        self.status.write().device = "offline-stub".into();
                        self.status.write().last_error =
                            Some(format!("handshake failed: {e}; see {}", err_log.display()));
                        Ok(())
                    }
                }
            }
            Err(e) => {
                warn!(error = %e, python = %python, "failed to spawn AI worker; offline stub active");
                self.status.write().ready = true;
                self.status.write().device = "offline-stub".into();
                self.status.write().last_error = Some(format!("{python}: {e}"));
                Ok(())
            }
        }
    }

    fn rpc(&mut self, msg: &Value) -> Result<Value> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Ok(
                json!({"ready": true, "model_loaded": false, "device": "offline-stub", "cold_start": false}),
            );
        };
        let Some(stdout) = self.stdout.as_mut() else {
            bail!("AI worker stdout missing");
        };
        writeln!(stdin, "{}", msg)?;
        stdin.flush()?;
        let mut line = String::new();
        stdout
            .read_line(&mut line)
            .context("read AI worker response")?;
        if line.trim().is_empty() {
            bail!("empty AI worker response");
        }
        Ok(serde_json::from_str(line.trim())?)
    }

    pub fn ensure_loaded(&mut self) -> Result<()> {
        if self.status.read().model_loaded {
            return Ok(());
        }
        if self.stdin.is_none() {
            return Ok(());
        }
        let path = self
            .model_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let resp = self.rpc(&json!({"cmd": "load", "model_path": path}))?;
        if let Some(ok) = resp.get("ok").and_then(|v| v.as_bool()) {
            self.status.write().model_loaded = ok;
            if let Some(dev) = resp.get("device").and_then(|v| v.as_str()) {
                self.status.write().device = dev.to_string();
            }
            self.status.write().cold_start = false;
            if !ok {
                self.status.write().last_error = resp
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
        }
        Ok(())
    }

    /// Ask the model. Chart modes require a targeted image — never invent visual analysis.
    pub fn reason(
        &mut self,
        user_prompt: &str,
        task_context: Value,
        vision_summary: Value,
        targeted_image: Option<&RgbaImage>,
        mode: WorkMode,
    ) -> Result<AiDecision> {
        let request_id = Uuid::new_v4();
        let require_image = matches!(mode, WorkMode::Analysis)
            || matches!(
                self.settings.trade_style,
                projectx_configuration::TradeStyleSetting::LongerTrade
            );
        if require_image && targeted_image.is_none() {
            bail!("chart image required for AI analysis — refusing blind text-only reasoning");
        }
        let image_b64 = targeted_image.map(encode_png_b64).transpose()?;
        if require_image && image_b64.is_none() {
            bail!("failed to encode chart image for AI");
        }
        let req = AiRequest {
            id: request_id,
            created_at: Utc::now(),
            task_context: task_context.clone(),
            vision_summary: vision_summary.clone(),
            user_prompt: user_prompt.to_string(),
            image_b64,
            require_image,
            max_new_tokens: self.settings.ai.max_new_tokens,
        };

        let started = Instant::now();
        let response = if self.stdin.is_some() {
            self.ensure_loaded()?;
            let raw = self.rpc(&json!({
                "cmd": "generate",
                "request": req,
            }))?;
            serde_json::from_value::<AiResponse>(raw).unwrap_or_else(|e| AiResponse {
                id: Uuid::new_v4(),
                request_id,
                created_at: Utc::now(),
                ok: false,
                error: Some(e.to_string()),
                analysis: String::new(),
                rationale: String::new(),
                proposed_actions: vec![],
                confidence: 0.0,
                load_ms: None,
                generate_ms: Some(started.elapsed().as_millis() as u64),
                device: Some(self.status.read().device.clone()),
                raw_text: None,
            })
        } else if require_image {
            AiResponse {
                id: Uuid::new_v4(),
                request_id,
                created_at: Utc::now(),
                ok: false,
                error: Some("offline-stub cannot visually analyze chart".into()),
                analysis: String::new(),
                rationale: "Model worker unavailable — no blind chart analysis.".into(),
                proposed_actions: vec![],
                confidence: 0.0,
                load_ms: Some(0),
                generate_ms: Some(started.elapsed().as_millis() as u64),
                device: Some("offline-stub".into()),
                raw_text: None,
            }
        } else {
            offline_reason(&req, mode)
        };

        if !response.ok {
            warn!(
                error = ?response.error,
                "AI response not ok — marking decision non-actionable"
            );
        }

        let mut decision = decision_from_response(&response, &vision_summary)?;
        if !response.ok {
            decision.stale = true;
            decision.proposed_actions.clear();
            decision.confidence = 0.0;
            if decision.analysis.is_empty() {
                decision.analysis = response
                    .error
                    .clone()
                    .unwrap_or_else(|| "AI visual analysis failed".into());
            }
        }
        *self.last_decision.write() = Some(decision.clone());
        self.status.write().cold_start = false;
        Ok(decision)
    }

    pub fn mark_stale_if_outdated(&self, snapshot_at: chrono::DateTime<Utc>, max_age_secs: i64) {
        let mut guard = self.last_decision.write();
        if let Some(d) = guard.as_mut() {
            if snapshot_at - d.based_on_snapshot_at > ChronoDuration::seconds(max_age_secs)
                || Utc::now() > d.expires_at
            {
                d.stale = true;
            }
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{}", json!({"cmd":"shutdown"}));
            let _ = stdin.flush();
        }
        if let Some(mut child) = self.worker.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.stdin = None;
        self.stdout = None;
        self.status.write().ready = false;
        self.status.write().model_loaded = false;
    }
}

impl Drop for AiEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn resolve_worker_python(configured: &str) -> String {
    if let Ok(env_py) = std::env::var("PROJECTX_PYTHON") {
        let trimmed = env_py.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let candidates = [
        configured,
        r"ai_worker\.venv\Scripts\python.exe",
        "ai_worker/.venv/bin/python",
        "python",
        "py",
    ];
    for c in candidates {
        if c.is_empty() {
            continue;
        }
        let path = PathBuf::from(c);
        if path.is_file() {
            return c.to_string();
        }
        if !path.is_absolute() {
            if let Ok(cwd) = std::env::current_dir() {
                let abs = cwd.join(&path);
                if abs.is_file() {
                    return abs.display().to_string();
                }
            }
        }
    }
    configured.to_string()
}

fn encode_png_b64(img: &RgbaImage) -> Result<String> {
    let mut buf = Vec::new();
    {
        let dyn_img = image::DynamicImage::ImageRgba8(img.clone());
        dyn_img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)?;
    }
    Ok(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        buf,
    ))
}

fn offline_reason(req: &AiRequest, mode: WorkMode) -> AiResponse {
    let instrument = req
        .vision_summary
        .get("instrument")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let analysis = format!(
        "Offline stub reasoner (model worker unavailable). Mode={mode:?}. Instrument={instrument}. \
         Use structured vision/OCR fields; do not invent prices. For LONGER TRADE the live Qwen3-VL \
         model should choose analysis methods. For SCALPING, breakout logic stays in Scalping Engine."
    );
    AiResponse {
        id: Uuid::new_v4(),
        request_id: req.id,
        created_at: Utc::now(),
        ok: true,
        error: Some("offline-stub".into()),
        analysis: analysis.clone(),
        rationale: "Deterministic local stub so CORE keeps running when OpenVINO model is absent."
            .into(),
        proposed_actions: vec![
            json!({"action_type":"wait","params":{},"requires_live_auth":false}),
        ],
        confidence: 0.2,
        load_ms: Some(0),
        generate_ms: Some(1),
        device: Some("offline-stub".into()),
        raw_text: Some(analysis),
    }
}

fn decision_from_response(resp: &AiResponse, vision_summary: &Value) -> Result<AiDecision> {
    let snapshot_at = vision_summary
        .get("captured_at")
        .and_then(|v| v.as_str())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let mut proposed = Vec::new();
    for item in &resp.proposed_actions {
        let action_type = item
            .get("action_type")
            .and_then(|v| v.as_str())
            .unwrap_or("wait");
        let at =
            serde_json::from_value::<ActionType>(json!(action_type)).unwrap_or(ActionType::Wait);
        let params = item
            .get("params")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default();
        let requires_live_auth = item
            .get("requires_live_auth")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        proposed.push(ProposedAction {
            action_type: at,
            params,
            requires_live_auth,
        });
    }

    Ok(AiDecision {
        id: resp.id,
        created_at: resp.created_at,
        expires_at: resp.created_at + ChronoDuration::seconds(45),
        task_summary: resp.analysis.chars().take(160).collect(),
        analysis: resp.analysis.clone(),
        rationale: resp.rationale.clone(),
        proposed_actions: proposed,
        confidence: resp.confidence,
        based_on_snapshot_at: snapshot_at,
        stale: false,
    })
}
