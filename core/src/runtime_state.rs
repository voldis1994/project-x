use chrono::Utc;
use parking_lot::RwLock;
use projectx_configuration::{
    AccountMode, AiDecision, LatencyStats, ModuleHealth, ModuleStatus, ScreenSnapshot, Settings,
    SystemError, SystemRunState, TradeStyle, UserTask, WinLossStats, WorkMode,
};
use projectx_interface::UiViewState;
use std::sync::Arc;
use sysinfo::System;

#[derive(Debug, Clone)]
pub struct RuntimeSnapshot {
    pub run_state: SystemRunState,
    pub work_mode: WorkMode,
    pub trade_style: TradeStyle,
    pub settings: Settings,
    pub last_screen: Option<ScreenSnapshot>,
    pub last_ai: Option<AiDecision>,
    pub active_task: Option<UserTask>,
    pub modules: Vec<ModuleHealth>,
    pub errors: Vec<SystemError>,
    pub win_loss: WinLossStats,
    pub lot_size: f64,
    pub latency: Vec<LatencyStats>,
    pub ocr_accuracy: String,
    pub halt_trading: bool,
    pub live_auth_pending: bool,
    pub pending_live_summary: String,
    pub status_line: String,
    pub cpu_ema: f32,
    pub cpu_samples: u32,
}

impl RuntimeSnapshot {
    pub fn from_settings(settings: Settings) -> Self {
        let work_mode = match settings.work_mode {
            projectx_configuration::WorkModeSetting::Analysis => WorkMode::Analysis,
            projectx_configuration::WorkModeSetting::Demo => WorkMode::Demo,
            projectx_configuration::WorkModeSetting::Live => WorkMode::Live,
        };
        let trade_style = match settings.trade_style {
            projectx_configuration::TradeStyleSetting::Scalping => TradeStyle::Scalping,
            projectx_configuration::TradeStyleSetting::LongerTrade => TradeStyle::LongerTrade,
        };
        let modules = default_modules();
        Self {
            run_state: SystemRunState::Stopped,
            work_mode,
            trade_style,
            lot_size: settings.lot_size,
            settings,
            last_screen: None,
            last_ai: None,
            active_task: None,
            modules,
            errors: vec![],
            win_loss: WinLossStats::default(),
            latency: vec![],
            ocr_accuracy: "n/a".into(),
            halt_trading: false,
            live_auth_pending: false,
            pending_live_summary: String::new(),
            status_line: "Stopped — press S to START (or type /start + Enter)".into(),
            cpu_ema: 0.0,
            cpu_samples: 0,
        }
    }

    pub fn build_ui_state(&mut self, sys: &mut System) -> UiViewState {
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let raw = sys.global_cpu_usage();
        // sysinfo first sample is often meaningless (0 or 100) — warm up EMA.
        let cpu = if self.cpu_samples < 2 {
            self.cpu_samples = self.cpu_samples.saturating_add(1);
            self.cpu_ema = raw.clamp(0.0, 100.0);
            0.0
        } else {
            self.cpu_ema = self.cpu_ema * 0.75 + raw.clamp(0.0, 100.0) * 0.25;
            self.cpu_ema
        };
        let ram = if sys.total_memory() > 0 {
            (sys.used_memory() as f32 / sys.total_memory() as f32) * 100.0
        } else {
            0.0
        };
        let (instrument, price, balance, equity, pnl, account, capture) =
            if let Some(s) = &self.last_screen {
                (
                    s.instrument.clone().unwrap_or_else(|| "—".into()),
                    s.last_price
                        .value
                        .map(|v| format!("{v:.2}"))
                        .unwrap_or_else(|| "—".into()),
                    s.balance
                        .value
                        .map(|v| format!("{v:.2}"))
                        .unwrap_or_else(|| "—".into()),
                    s.equity
                        .value
                        .map(|v| format!("{v:.2}"))
                        .unwrap_or_else(|| "—".into()),
                    s.pnl
                        .value
                        .map(|v| format!("{v:.2}"))
                        .unwrap_or_else(|| "—".into()),
                    s.account_mode,
                    format!("{}ms", s.capture_ms),
                )
            } else {
                (
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    AccountMode::Unknown,
                    "—".into(),
                )
            };

        let active_position = self
            .last_screen
            .as_ref()
            .map(|s| {
                let n = s
                    .open_positions
                    .iter()
                    .filter(|p| p.kind == projectx_configuration::PositionKind::Broker)
                    .count();
                if n == 0 {
                    "none".into()
                } else {
                    format!("{n} broker")
                }
            })
            .unwrap_or_else(|| "none".into());

        let ai_ms = self
            .latency
            .iter()
            .find(|l| l.stage.contains("ai"))
            .map(|l| format!("p50={} p95={} max={}", l.p50_ms, l.p95_ms, l.max_ms))
            .unwrap_or_else(|| "—".into());

        UiViewState {
            title: projectx_configuration::APP_NAME.to_string(),
            run_state: self.run_state,
            work_mode: self.work_mode,
            trade_style: self.trade_style,
            instrument,
            price,
            balance,
            equity,
            pnl,
            lot_size: self.lot_size,
            account_mode: account,
            win_loss: self.win_loss.clone(),
            active_position,
            ai_task: self
                .active_task
                .as_ref()
                .map(|t| t.text.clone())
                .unwrap_or_else(|| "idle".into()),
            ai_analysis: self
                .last_ai
                .as_ref()
                .map(|a| {
                    if a.stale {
                        format!("[STALE] {}", a.analysis)
                    } else {
                        a.analysis.clone()
                    }
                })
                .unwrap_or_default(),
            modules: self.modules.clone(),
            capture_ms: capture,
            ocr_accuracy: self.ocr_accuracy.clone(),
            ai_ms,
            cpu_pct: cpu,
            gpu_pct: "intel/local".into(),
            ram_pct: ram,
            errors: self.errors.clone(),
            latency: self.latency.clone(),
            status_line: self.status_line.clone(),
            input_buffer: String::new(),
            live_auth_pending: self.live_auth_pending,
        }
    }
}

fn default_modules() -> Vec<ModuleHealth> {
    const NAMES: &[&str] = &[
        "core",
        "vision",
        "ocr",
        "ai",
        "memory",
        "execution",
        "scalping",
        "positions",
        "verification",
        "recovery",
        "diagnostics",
        "interface",
    ];
    NAMES
        .iter()
        .map(|n| ModuleHealth {
            name: (*n).into(),
            status: ModuleStatus::Offline,
            detail: "init".into(),
            updated_at: Utc::now(),
        })
        .collect()
}

#[derive(Clone)]
pub struct SharedRuntime {
    inner: Arc<RwLock<RuntimeSnapshot>>,
}

impl SharedRuntime {
    pub fn new(settings: Settings) -> Self {
        Self {
            inner: Arc::new(RwLock::new(RuntimeSnapshot::from_settings(settings))),
        }
    }

    pub fn read(&self) -> parking_lot::RwLockReadGuard<'_, RuntimeSnapshot> {
        self.inner.read()
    }

    pub fn write(&self) -> parking_lot::RwLockWriteGuard<'_, RuntimeSnapshot> {
        self.inner.write()
    }

    pub fn set_module(&self, name: &str, status: ModuleStatus, detail: impl Into<String>) {
        let mut g = self.inner.write();
        if let Some(m) = g.modules.iter_mut().find(|m| m.name == name) {
            m.status = status;
            m.detail = detail.into();
            m.updated_at = Utc::now();
        }
    }
}
