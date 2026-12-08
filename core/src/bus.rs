use projectx_configuration::{AiDecision, ScreenSnapshot, SystemError, TradeStyle, WorkMode};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SystemEvent {
    Tick,
    Snapshot(Box<ScreenSnapshot>),
    AiDecision(Box<AiDecision>),
    Error(SystemError),
    ModeChanged(WorkMode),
    StyleChanged(TradeStyle),
    UserCommand(String),
    StopRequested,
    StartRequested,
    DiagnosticsRequested,
    LiveAuth { approved: bool },
    LotAdjusted(f64),
}

#[derive(Clone)]
pub struct EventBus {
    tx: Sender<SystemEvent>,
    rx: std::sync::Arc<Mutex<Receiver<SystemEvent>>>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx: std::sync::Arc::new(Mutex::new(rx)),
        }
    }

    pub fn emit(&self, event: SystemEvent) {
        let _ = self.tx.send(event);
    }

    pub fn sender(&self) -> Sender<SystemEvent> {
        self.tx.clone()
    }

    pub fn try_recv(&self) -> Option<SystemEvent> {
        self.rx.lock().ok()?.try_recv().ok()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}
