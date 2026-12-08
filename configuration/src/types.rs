use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemRunState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Faulted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    Analysis,
    Demo,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeStyle {
    Scalping,
    LongerTrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountMode {
    Unknown,
    Demo,
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleStatus {
    Offline,
    Starting,
    Ready,
    Busy,
    Degraded,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataProvenance {
    /// Digitally read via OCR from a known region with confidence.
    ExactOcr,
    /// Visually estimated (e.g. candle body from pixels).
    VisualEstimate,
    /// Derived from prior verified exact values.
    Derived,
    /// Missing — must never be invented.
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeasuredValue {
    pub value: Option<f64>,
    pub raw_text: Option<String>,
    pub provenance: DataProvenance,
    pub confidence: f32,
    pub observed_at: DateTime<Utc>,
}

impl MeasuredValue {
    pub fn missing() -> Self {
        Self {
            value: None,
            raw_text: None,
            provenance: DataProvenance::Missing,
            confidence: 0.0,
            observed_at: Utc::now(),
        }
    }

    pub fn exact(value: f64, raw: impl Into<String>, confidence: f32) -> Self {
        Self {
            value: Some(value),
            raw_text: Some(raw.into()),
            provenance: DataProvenance::ExactOcr,
            confidence,
            observed_at: Utc::now(),
        }
    }

    pub fn estimate(value: f64, confidence: f32) -> Self {
        Self {
            value: Some(value),
            raw_text: None,
            provenance: DataProvenance::VisualEstimate,
            confidence,
            observed_at: Utc::now(),
        }
    }

    pub fn is_usable(&self, min_confidence: f32) -> bool {
        self.value.is_some()
            && self.provenance != DataProvenance::Missing
            && self.confidence >= min_confidence
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionKind {
    /// Actual broker position visible in Capital.com.
    Broker,
    /// Chart drawing tool only — never confuse with Broker.
    ChartGraphic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x + self.width as i32
            && py < self.y + self.height as i32
    }

    pub fn center(&self) -> (i32, i32) {
        (
            self.x + self.width as i32 / 2,
            self.y + self.height as i32 / 2,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElement {
    pub id: String,
    pub label: String,
    pub region: Rect,
    pub confidence: f32,
    pub kind: UiElementKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiElementKind {
    Window,
    Chart,
    BuyButton,
    SellButton,
    ClosePositionButton,
    InstrumentLabel,
    AccountModeBadge,
    Balance,
    Equity,
    Pnl,
    BidPrice,
    AskPrice,
    LotSize,
    StopLoss,
    TakeProfit,
    Timeframe,
    ChartTool,
    Popup,
    ErrorBanner,
    PositionRow,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandleVisual {
    pub index: usize,
    pub open_y: i32,
    pub close_y: i32,
    pub high_y: i32,
    pub low_y: i32,
    pub bullish: bool,
    pub body_height_px: u32,
    pub provenance: DataProvenance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenSnapshot {
    pub captured_at: DateTime<Utc>,
    pub width: u32,
    pub height: u32,
    pub capture_ms: u64,
    pub window_found: bool,
    pub account_mode: AccountMode,
    pub instrument: Option<String>,
    pub timeframe_seconds: Option<u32>,
    pub bid: MeasuredValue,
    pub ask: MeasuredValue,
    pub last_price: MeasuredValue,
    pub balance: MeasuredValue,
    pub equity: MeasuredValue,
    pub pnl: MeasuredValue,
    pub lot_size: MeasuredValue,
    pub elements: Vec<UiElement>,
    pub candles: Vec<CandleVisual>,
    pub open_positions: Vec<ObservedPosition>,
    pub popups: Vec<String>,
    pub errors: Vec<String>,
    pub regions_reliable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservedPosition {
    pub id: Option<String>,
    pub kind: PositionKind,
    pub side: Option<TradeSide>,
    pub instrument: Option<String>,
    pub size: MeasuredValue,
    pub entry: MeasuredValue,
    pub current: MeasuredValue,
    pub pnl: MeasuredValue,
    pub stop_loss: MeasuredValue,
    pub take_profit: MeasuredValue,
    pub close_button: Option<Rect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatencySample {
    pub stage: String,
    pub ms: u64,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatencyStats {
    pub stage: String,
    pub count: u64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
    pub last_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleHealth {
    pub name: String,
    pub status: ModuleStatus,
    pub detail: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiDecision {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub task_summary: String,
    pub analysis: String,
    pub rationale: String,
    pub proposed_actions: Vec<ProposedAction>,
    pub confidence: f32,
    pub based_on_snapshot_at: DateTime<Utc>,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedAction {
    pub action_type: ActionType,
    pub params: HashMap<String, serde_json::Value>,
    pub requires_live_auth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    NavigateInstrument,
    SetTimeframe,
    ZoomChart,
    DrawHorizontalLine,
    DrawTrendline,
    DrawRectangle,
    DrawText,
    DrawPriceLabel,
    DrawLongPositionGraphic,
    DrawShortPositionGraphic,
    RecolorObject,
    MoveObject,
    DeleteObject,
    SetLotSize,
    OpenBuy,
    OpenSell,
    SetStopLoss,
    SetTakeProfit,
    ModifyPosition,
    ClosePosition,
    OpenHistory,
    Wait,
    RequestUserAuth,
    ReportBlocked,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserTask {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub language: String,
    pub text: String,
    pub progress: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeRecord {
    pub id: Uuid,
    pub opened_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub side: TradeSide,
    pub instrument: String,
    pub size: f64,
    pub entry: Option<f64>,
    pub exit: Option<f64>,
    pub pnl: Option<f64>,
    pub mode: WorkMode,
    pub initiated_by: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WinLossStats {
    pub wins: u64,
    pub losses: u64,
    pub last_24h_wins: u64,
    pub last_24h_losses: u64,
    pub last_24h_pnl: f64,
}

impl Default for WinLossStats {
    fn default() -> Self {
        Self {
            wins: 0,
            losses: 0,
            last_24h_wins: 0,
            last_24h_losses: 0,
            last_24h_pnl: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TestStatus {
    Pass,
    Fail,
    NotTested,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticTestResult {
    pub id: u32,
    pub name: String,
    pub status: TestStatus,
    pub detail: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemError {
    pub code: String,
    pub message: String,
    pub recoverable: bool,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveAuthRequest {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub summary: String,
    pub approved: Option<bool>,
}
