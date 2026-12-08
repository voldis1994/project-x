use projectx_configuration::{
    AccountMode, LatencyStats, ModuleHealth, SystemError, SystemRunState, TradeStyle, WinLossStats,
    WorkMode, APP_NAME,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiViewState {
    pub title: String,
    pub run_state: SystemRunState,
    pub work_mode: WorkMode,
    pub trade_style: TradeStyle,
    pub instrument: String,
    pub price: String,
    pub balance: String,
    pub equity: String,
    pub pnl: String,
    pub lot_size: f64,
    pub account_mode: AccountMode,
    pub win_loss: WinLossStats,
    pub active_position: String,
    pub ai_task: String,
    pub ai_analysis: String,
    pub modules: Vec<ModuleHealth>,
    pub capture_ms: String,
    pub ocr_accuracy: String,
    pub ai_ms: String,
    pub cpu_pct: f32,
    pub gpu_pct: String,
    pub ram_pct: f32,
    pub errors: Vec<SystemError>,
    pub latency: Vec<LatencyStats>,
    pub status_line: String,
    pub input_buffer: String,
    pub live_auth_pending: bool,
}

impl Default for UiViewState {
    fn default() -> Self {
        Self {
            title: APP_NAME.to_string(),
            run_state: SystemRunState::Stopped,
            work_mode: WorkMode::Analysis,
            trade_style: TradeStyle::Scalping,
            instrument: "—".into(),
            price: "—".into(),
            balance: "—".into(),
            equity: "—".into(),
            pnl: "—".into(),
            lot_size: 0.1,
            account_mode: AccountMode::Unknown,
            win_loss: WinLossStats::default(),
            active_position: "none".into(),
            ai_task: "idle".into(),
            ai_analysis: String::new(),
            modules: vec![],
            capture_ms: "—".into(),
            ocr_accuracy: "—".into(),
            ai_ms: "—".into(),
            cpu_pct: 0.0,
            gpu_pct: "n/a".into(),
            ram_pct: 0.0,
            errors: vec![],
            latency: vec![],
            status_line: "Ready. Type a command in Latvian or English.".into(),
            input_buffer: String::new(),
            live_auth_pending: false,
        }
    }
}
