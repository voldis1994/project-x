use crate::bus::{EventBus, SystemEvent};
use crate::runtime_state::SharedRuntime;
use anyhow::Result;
use chrono::Utc;
use parking_lot::Mutex;
use projectx_configuration::{
    ensure_dirs, ActionType, ModuleStatus, ProjectPaths, Settings, SystemRunState, TradeSide,
    TradeStyle, UserTask, WorkMode, SCALP_INTERVAL_SECONDS,
};
use projectx_diagnostics::{run_diagnostics, LatencyTracker};
use projectx_execution::ExecutionEngine;
use projectx_interface::{run_ui, UiCommand, UiViewState};
use projectx_memory::MemoryEngine;
use projectx_ocr::OcrEngine;
use projectx_positions::PositionManager;
use projectx_reasoning::AiEngine;
use projectx_recovery::RecoveryEngine;
use projectx_scalping::ScalpingEngine;
use projectx_verification::VerificationEngine;
use projectx_vision::VisionEngine;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::System;
use tracing::{info, warn};
use uuid::Uuid;

pub struct Orchestrator {
    paths: ProjectPaths,
    runtime: SharedRuntime,
    bus: EventBus,
    stop_flag: Arc<AtomicBool>,
}

impl Orchestrator {
    pub fn bootstrap() -> Result<Self> {
        let paths = ProjectPaths::discover()?;
        ensure_dirs(&paths)?;
        let settings = Settings::load_or_create(&paths)?;
        let runtime = SharedRuntime::new(settings);
        Ok(Self {
            paths,
            runtime,
            bus: EventBus::new(),
            stop_flag: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn paths(&self) -> &ProjectPaths {
        &self.paths
    }

    pub fn runtime(&self) -> &SharedRuntime {
        &self.runtime
    }

    pub fn run_headless_diagnostics(&self) -> Result<projectx_diagnostics::DiagnosticsReport> {
        let settings = self.runtime.read().settings.clone();
        run_diagnostics(&self.paths, &settings)
    }

    pub fn run(&self) -> Result<()> {
        let (ui_tx, ui_rx) = mpsc::channel::<UiViewState>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();

        let stop = self.stop_flag.clone();
        let runtime = self.runtime.clone();
        let paths = self.paths.clone();
        let bus = self.bus.clone();

        let core_handle = thread::Builder::new()
            .name("projectx-core".into())
            .spawn(move || {
                if let Err(e) = core_loop(paths, runtime, bus, cmd_rx, ui_tx, stop) {
                    eprintln!("CORE error: {e:#}");
                }
            })?;

        // UI on main thread (terminal).
        let initial = self.runtime.write().build_ui_state(&mut System::new());
        let ui_result = run_ui(ui_rx, cmd_tx, initial);
        self.stop_flag.store(true, Ordering::SeqCst);
        self.bus.emit(SystemEvent::StopRequested);
        let _ = core_handle.join();
        ui_result
    }
}

fn core_loop(
    paths: ProjectPaths,
    runtime: SharedRuntime,
    bus: EventBus,
    cmd_rx: Receiver<UiCommand>,
    ui_tx: Sender<UiViewState>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let settings = runtime.read().settings.clone();
    let memory = MemoryEngine::open(paths.database_file())?;
    // Restore active task after restart — never auto-replay trade actions.
    if let Some(task) = memory.active_task()? {
        runtime.write().active_task = Some(task);
        runtime.write().status_line =
            "Restored task from memory — verify Capital.com state before trading".into();
    }
    runtime.write().win_loss = memory.win_loss_stats()?;

    let fixture = if cfg!(windows) {
        None
    } else {
        Some(paths.fixtures_dir.join("sample_terminal.png"))
    };
    let mut vision = VisionEngine::new(&settings, fixture)?;
    let ocr = OcrEngine::new();
    let mut ai = AiEngine::new(&settings, paths.ai_worker_script())?;
    let _ = ai.start_worker();
    let ai_device = ai.status().device.clone();
    let ai_shared = Arc::new(Mutex::new(ai));
    let mut execution = ExecutionEngine::new(!cfg!(windows));
    let mut scalping = ScalpingEngine::from_settings(&settings);
    let positions = PositionManager::new();
    positions.update_from_snapshot(&projectx_configuration::ScreenSnapshot {
        open_positions: memory.load_positions()?,
        ..dummy_snap()
    });
    let mut recovery = RecoveryEngine::new();
    let latency = LatencyTracker::new();
    let mut sys = System::new_all();

    set_all_ready(&runtime);
    runtime.set_module("memory", ModuleStatus::Ready, "sqlite open");
    if ai_shared.lock().model_path().is_none() {
        runtime.set_module(
            "ai",
            ModuleStatus::Degraded,
            "Qwen3-VL missing — run FETCH_MODEL.bat",
        );
        runtime.write().status_line =
            "AI model missing locally — run FETCH_MODEL.bat (scalping/OCR can still run)".into();
        runtime.write().ocr_accuracy = "model=missing".into();
    } else {
        runtime.set_module("ai", ModuleStatus::Ready, format!("device={}", ai_device));
    }
    runtime.write().status_line = "Stopped — press S to START (or type /start + Enter)".into();

    // Push first UI frame immediately so modules are not stuck on Offline init.
    {
        let view = runtime.write().build_ui_state(&mut sys);
        let _ = ui_tx.send(view);
    }

    let mut last_ui = Instant::now();
    let mut running = false;
    let mut last_click_failed = false;
    let mut last_ai_restart = Instant::now()
        .checked_sub(Duration::from_secs(120))
        .unwrap_or_else(Instant::now);
    let mut ai_restart_failures: u32 = 0;
    let ai_busy = Arc::new(AtomicBool::new(false));
    let ai_decision_tx = bus.sender();
    struct PendingLiveExecution {
        action: projectx_configuration::ProposedAction,
        signal_label: String,
    }
    let mut pending_live_execution: Option<PendingLiveExecution> = None;
    let mut pending_ai_actions: Option<Vec<projectx_configuration::ProposedAction>> = None;
    let mut pending_ai_id: Option<Uuid> = None;

    info!("CORE loop online");

    while !stop.load(Ordering::SeqCst) {
        // Drain UI commands without blocking the fast loop.
        while let Ok(cmd) = cmd_rx.try_recv() {
            handle_command(
                cmd,
                &runtime,
                &memory,
                &mut scalping,
                &bus,
                &mut running,
                &paths,
            )?;
        }
        while let Some(ev) = bus.try_recv() {
            match ev {
                SystemEvent::StartRequested => {
                    running = true;
                    {
                        let mut g = runtime.write();
                        g.run_state = SystemRunState::Running;
                        g.halt_trading = false;
                        g.errors.clear();
                        g.status_line =
                            "Running — opening agent Capital.com workspace if needed…".into();
                    }
                    recovery.note_ocr_ok();
                    vision.invalidate_regions();
                    let mode_now = runtime.read().work_mode;
                    let settings_now = runtime.read().settings.clone();
                    match projectx_vision::ensure_capital_workspace(&paths, &settings_now, mode_now)
                    {
                        Ok(launch) => {
                            runtime.write().status_line = if launch.already_open {
                                "Running — Capital.com workspace window found".into()
                            } else {
                                format!(
                                    "Running — opened agent workspace via {} ({})",
                                    launch.browser, launch.url
                                )
                            };
                            runtime.set_module(
                                "vision",
                                ModuleStatus::Ready,
                                if launch.already_open {
                                    "workspace open"
                                } else {
                                    "workspace launched"
                                },
                            );
                        }
                        Err(e) => {
                            warn!(error = %e, "failed to open Capital.com workspace");
                            runtime.write().status_line = format!(
                                "Running — workspace open failed: {e} (will keep scanning)"
                            );
                            runtime.set_module(
                                "vision",
                                ModuleStatus::Degraded,
                                "workspace launch failed",
                            );
                        }
                    }
                    runtime.set_module("core", ModuleStatus::Ready, "running");
                }
                SystemEvent::StopRequested => {
                    // STOP halts new actions; does NOT close positions.
                    running = false;
                    runtime.write().run_state = SystemRunState::Stopped;
                    runtime.write().status_line =
                        "STOPPED — new actions halted; positions left untouched".into();
                    pending_live_execution = None;
                    pending_ai_actions = None;
                    pending_ai_id = None;
                }
                SystemEvent::AiDecision(decision) => {
                    recovery.note_ai_ok();
                    let decision_id = decision.id;
                    let proposed_actions = decision.proposed_actions.clone();
                    memory.save_ai_decision(&decision)?;
                    runtime.write().last_ai = Some(*decision);
                    pending_ai_actions = Some(proposed_actions);
                    pending_ai_id = Some(decision_id);
                    ai_busy.store(false, Ordering::SeqCst);
                    runtime.set_module("ai", ModuleStatus::Ready, "decision received");
                }
                SystemEvent::DiagnosticsRequested => {
                    let settings = runtime.read().settings.clone();
                    match run_diagnostics(&paths, &settings) {
                        Ok(r) => {
                            let passed = r
                                .tests
                                .iter()
                                .filter(|t| t.status == projectx_configuration::TestStatus::Pass)
                                .count();
                            runtime.write().status_line = format!(
                                "Diagnostics finished: {passed}/{} PASS — see {}",
                                r.tests.len(),
                                paths.diagnostics_report().display()
                            );
                            runtime.write().latency = r.latency;
                        }
                        Err(e) => runtime.write().status_line = format!("Diagnostics error: {e}"),
                    }
                }
                SystemEvent::LiveAuth { approved } => {
                    runtime.write().live_auth_pending = false;
                    if approved {
                        runtime.write().status_line = "LIVE action approved".into();
                    } else {
                        pending_live_execution = None;
                        runtime.write().status_line = "LIVE action denied".into();
                    }
                }
                SystemEvent::LotAdjusted(delta) => {
                    let mut g = runtime.write();
                    g.lot_size = (g.lot_size + delta).max(0.01);
                    g.settings.lot_size = g.lot_size;
                    let _ = g.settings.save(&paths);
                }
                SystemEvent::ModeChanged(mode) => {
                    let prev = runtime.read().work_mode;
                    if prev == WorkMode::Demo && mode == WorkMode::Live {
                        if !runtime.read().settings.safety.allow_auto_demo_to_live {
                            // Manual UI switch is allowed; automatic switch is not.
                            // Here the user explicitly requested via UI — permit with notice.
                            runtime.write().status_line =
                                "LIVE mode selected manually — money trades still need authorization"
                                    .into();
                        }
                    }
                    runtime.write().work_mode = mode;
                }
                SystemEvent::StyleChanged(style) => {
                    runtime.write().trade_style = style;
                }
                SystemEvent::UserCommand(text) => {
                    ingest_user_command(&runtime, &memory, &mut scalping, &text)?;
                }
                _ => {}
            }
        }

        if running {
            let loop_start = Instant::now();
            runtime.set_module("vision", ModuleStatus::Busy, "capture");
            let (mut snap, image) = vision.observe()?;
            latency.record("capture", snap.capture_ms);

            let regions = vision.regions().read().clone();
            let ocr_ms = ocr.enrich(
                &mut snap,
                &image,
                &regions,
                /* allow_fixture_hints */ !cfg!(windows),
            )?;
            latency.record("ocr", ocr_ms);
            runtime.set_module("ocr", ModuleStatus::Ready, format!("{ocr_ms}ms"));

            // Persist observation; update independent position manager.
            memory.save_observation(&snap)?;
            positions.update_from_snapshot(&snap);
            memory.save_positions(&snap.open_positions)?;

            // Mark stale AI decisions when market moved.
            if let Some(prev) = runtime.read().last_ai.clone() {
                let mut d = prev;
                if d.based_on_snapshot_at != snap.captured_at {
                    // Price change invalidates trade intent freshness.
                    if runtime
                        .read()
                        .last_screen
                        .as_ref()
                        .and_then(|s| s.last_price.value)
                        != snap.last_price.value
                    {
                        d.stale = true;
                    }
                }
                if Utc::now() > d.expires_at {
                    d.stale = true;
                }
                runtime.write().last_ai = Some(d);
            }

            runtime.write().last_screen = Some(snap.clone());
            runtime.set_module(
                "vision",
                ModuleStatus::Ready,
                format!("{}x{}", snap.width, snap.height),
            );
            runtime.set_module(
                "positions",
                ModuleStatus::Ready,
                format!("broker={}", positions.state().broker_positions.len()),
            );

            // Recovery diagnosis (non-blocking). Keep observing even when OCR is blind.
            let ocr_missing = snap.last_price.value.is_none() && snap.instrument.is_none();
            runtime.write().ocr_accuracy = if ocr.tesseract_available() {
                format!("tesseract / miss={}", ocr_missing)
            } else {
                format!("glyph-local / miss={}", ocr_missing)
            };
            if !ocr_missing {
                recovery.note_ocr_ok();
                if runtime.read().halt_trading {
                    // Prices readable again — allow trading path (LIVE still needs auth).
                    runtime.write().halt_trading = false;
                    runtime.write().status_line = "OCR recovered — trading halt cleared".into();
                    runtime.write().run_state = SystemRunState::Running;
                }
                runtime.set_module("ocr", ModuleStatus::Ready, ocr.backend_label());
            } else {
                runtime.set_module(
                    "ocr",
                    ModuleStatus::Degraded,
                    format!(
                        "{} — waiting for readable instrument/price",
                        ocr.backend_label()
                    ),
                );
            }
            let ai_alive = ai_shared.lock().worker_alive();
            if !ai_alive {
                let detail = ai_shared
                    .lock()
                    .status()
                    .last_error
                    .unwrap_or_else(|| "worker not alive".into());
                runtime.set_module("ai", ModuleStatus::Degraded, detail);
            }
            if let Some(plan) = recovery.diagnose(
                Some(&snap),
                ai_alive,
                positions.ambiguous(),
                last_click_failed,
                ocr_missing,
            ) {
                memory.record_error(&plan.error)?;
                {
                    let mut g = runtime.write();
                    g.errors.push(plan.error.clone());
                    if g.errors.len() > 12 {
                        let n = g.errors.len() - 12;
                        g.errors.drain(0..n);
                    }
                    g.halt_trading = plan.halt_trading;
                    // Faulted = still observing; Stopped is only for explicit STOP.
                    if running {
                        g.run_state = SystemRunState::Faulted;
                    }
                    g.status_line = format!("{} — {}", plan.error.code, plan.error.message);
                }
                if plan.fault == projectx_recovery::FaultKind::MissingWindow {
                    let mode_now = runtime.read().work_mode;
                    let settings_now = runtime.read().settings.clone();
                    match projectx_vision::ensure_capital_workspace(&paths, &settings_now, mode_now)
                    {
                        Ok(launch) => {
                            runtime.write().status_line = format!(
                                "missingwindow — auto-opened agent workspace ({})",
                                launch.browser
                            );
                        }
                        Err(e) => warn!(error = %e, "auto-open Capital.com workspace failed"),
                    }
                }
                if plan.invalidate_regions {
                    vision.invalidate_regions();
                }
                if plan.restart_ai_worker {
                    // Back off hard after native OpenVINO crashes — avoid 60 Hz restart spam.
                    let wait_secs = (30u64 * (1u64 << ai_restart_failures.min(3))).min(300);
                    if last_ai_restart.elapsed() >= Duration::from_secs(wait_secs) {
                        last_ai_restart = Instant::now();
                        ai_restart_failures = ai_restart_failures.saturating_add(1);
                        let mut guard = ai_shared.lock();
                        guard.shutdown();
                        let _ = guard.start_worker();
                        runtime.write().status_line = format!(
                            "aicrash — restarted worker (backoff {}s, attempt {})",
                            wait_secs, ai_restart_failures
                        );
                    } else {
                        runtime.write().status_line = format!(
                            "aicrash — waiting {}s before next AI restart",
                            wait_secs.saturating_sub(last_ai_restart.elapsed().as_secs())
                        );
                    }
                }
                runtime.set_module("recovery", ModuleStatus::Degraded, plan.error.code.clone());
            } else {
                runtime.set_module("recovery", ModuleStatus::Ready, "ok");
                // Clear transient click failure after a clean cycle.
                last_click_failed = false;
                if ai_alive {
                    ai_restart_failures = 0;
                }
            }

            // Resume a previously approved LIVE action after fresh screen re-check.
            if !runtime.read().halt_trading && !runtime.read().live_auth_pending {
                if let Some(pending) = pending_live_execution.take() {
                    let mode_now = runtime.read().work_mode;
                    if matches!(mode_now, WorkMode::Live) {
                        match live_reverify_before_execute(
                            &runtime,
                            &positions,
                            &snap,
                            &pending.action,
                        ) {
                            Ok(()) => {
                                maybe_execute_trade(
                                    &runtime,
                                    &memory,
                                    &positions,
                                    &mut execution,
                                    &mut vision,
                                    &ocr,
                                    &pending.action,
                                    &pending.signal_label,
                                    &snap,
                                    &mut last_click_failed,
                                    mode_now,
                                )?;
                            }
                            Err(reason) => {
                                runtime.write().status_line =
                                    format!("LIVE re-check failed — action cancelled: {reason}");
                                warn!(%reason, "LIVE pending action cancelled after re-verify");
                            }
                        }
                    } else {
                        pending_live_execution = Some(pending);
                    }
                }
            }

            // Scalping path — independent of AI latency.
            let (side, pnl) = positions.primary_side_pnl();
            scalping.sync_position(
                positions.has_broker_position(),
                side,
                pnl.or(snap.pnl.value),
            );

            let mode = runtime.read().work_mode;
            let style = runtime.read().trade_style;
            let halt = runtime.read().halt_trading;

            if !halt
                && style == TradeStyle::Scalping
                && matches!(mode, WorkMode::Demo | WorkMode::Live)
            {
                let signal = scalping.evaluate(&snap);
                runtime.set_module("scalping", ModuleStatus::Ready, format!("{signal:?}"));
                if let Some(action) = scalping.signal_to_action(&signal) {
                    let signal_label = format!("{signal:?}");
                    let need_auth = mode == WorkMode::Live
                        && runtime.read().settings.safety.live_requires_authorization
                        && action.requires_live_auth;
                    if need_auth {
                        runtime.write().live_auth_pending = true;
                        runtime.write().pending_live_summary = format!("{action:?}");
                        runtime.write().status_line = "Waiting for LIVE authorization (Y/N)".into();
                        if pending_live_execution.is_none() {
                            pending_live_execution = Some(PendingLiveExecution {
                                action: action.clone(),
                                signal_label: signal_label.clone(),
                            });
                        }
                    } else {
                        maybe_execute_trade(
                            &runtime,
                            &memory,
                            &positions,
                            &mut execution,
                            &mut vision,
                            &ocr,
                            &action,
                            &signal_label,
                            &snap,
                            &mut last_click_failed,
                            mode,
                        )?;
                    }
                }
            } else if style == TradeStyle::Scalping {
                let _ = scalping.evaluate(&snap);
                runtime.set_module("scalping", ModuleStatus::Ready, "analysis-only / halted");
            }

            // Execute pending AI-proposed actions (trades + chart tools) in LONGER TRADE / ANALYSIS.
            if !halt && pending_ai_actions.is_some() {
                let last_ai = runtime.read().last_ai.clone();
                if let (Some(last_ai), Some(pending_id)) = (last_ai, pending_ai_id) {
                    if last_ai.id == pending_id && !last_ai.stale {
                        let actions = pending_ai_actions.take().unwrap_or_default();
                        for action in actions {
                            if is_chart_tool_action(action.action_type) {
                                // Chart drawing/tools do not require LIVE money auth.
                                match execute_chart_tool(
                                    &mut execution,
                                    &mut vision,
                                    &snap,
                                    &action,
                                    &mut last_click_failed,
                                ) {
                                    Ok(verified) => {
                                        memory.record_action(
                                            &format!("{:?}", action.action_type),
                                            &json!({"params": action.params}),
                                            if verified {
                                                "chart-tool-verified"
                                            } else {
                                                "chart-tool-unverified"
                                            },
                                            verified,
                                        )?;
                                        runtime.write().status_line = if verified {
                                            format!(
                                                "Chart tool {:?} visually verified",
                                                action.action_type
                                            )
                                        } else {
                                            format!(
                                                "Chart tool {:?} click ran but no visual change",
                                                action.action_type
                                            )
                                        };
                                    }
                                    Err(e) => {
                                        warn!(error = %e, "chart tool action failed");
                                        runtime.write().status_line =
                                            format!("Chart tool failed: {e}");
                                    }
                                }
                                continue;
                            }

                            if !matches!(
                                action.action_type,
                                ActionType::OpenBuy
                                    | ActionType::OpenSell
                                    | ActionType::ClosePosition
                                    | ActionType::SetStopLoss
                                    | ActionType::SetTakeProfit
                                    | ActionType::ModifyPosition
                            ) {
                                continue;
                            }
                            if !matches!(mode, WorkMode::Demo | WorkMode::Live) {
                                continue;
                            }
                            // Scalping entries stay on the user breakout rules. AI may only
                            // choose the close moment (and only while on-screen P&L is positive).
                            if style == TradeStyle::Scalping {
                                if action.action_type != ActionType::ClosePosition {
                                    continue;
                                }
                                if !scalping.robot_close_allowed() {
                                    runtime.write().status_line =
                                        "AI close ignored — P&L not positive".into();
                                    continue;
                                }
                            } else if style != TradeStyle::LongerTrade {
                                continue;
                            }
                            let need_auth = mode == WorkMode::Live
                                && runtime.read().settings.safety.live_requires_authorization
                                && action.requires_live_auth;
                            if need_auth {
                                runtime.write().live_auth_pending = true;
                                runtime.write().pending_live_summary = format!("{action:?}");
                                runtime.write().status_line =
                                    "Waiting for LIVE authorization (Y/N)".into();
                                pending_live_execution = Some(PendingLiveExecution {
                                    action: action.clone(),
                                    signal_label: "ai".into(),
                                });
                                break;
                            }
                            maybe_execute_trade(
                                &runtime,
                                &memory,
                                &positions,
                                &mut execution,
                                &mut vision,
                                &ocr,
                                &action,
                                "ai",
                                &snap,
                                &mut last_click_failed,
                                mode,
                            )?;
                        }
                    }
                }
            }

            // AI: longer-trade / analysis always; scalping only to choose close timing when P&L > 0.
            let scalp_close_ai = style == TradeStyle::Scalping
                && positions.has_broker_position()
                && scalping.robot_close_allowed();
            if (matches!(style, TradeStyle::LongerTrade)
                || mode == WorkMode::Analysis
                || scalp_close_ai)
                && ai_alive
            {
                if pending_ai_actions.is_none() && !ai_busy.load(Ordering::SeqCst) {
                    ai_busy.store(true, Ordering::SeqCst);
                    runtime.set_module("ai", ModuleStatus::Busy, "reasoning");
                    let ctx = memory.build_ai_context()?;
                    let vision_summary = json!({
                        "captured_at": snap.captured_at.to_rfc3339(),
                        "instrument": snap.instrument,
                        "timeframe_seconds": snap.timeframe_seconds,
                        "account_mode": snap.account_mode,
                        "bid": snap.bid,
                        "ask": snap.ask,
                        "last_price": snap.last_price,
                        "pnl": snap.pnl,
                        "candle_count": snap.candles.len(),
                        "regions_reliable": snap.regions_reliable,
                        "scalping_open": positions.has_broker_position(),
                        "scalping_close_eligible": scalp_close_ai,
                    });
                    let prompt = runtime
                        .read()
                        .active_task
                        .as_ref()
                        .map(|t| t.text.clone())
                        .unwrap_or_else(|| {
                            if scalp_close_ai {
                                "Scalping mode: position is open and on-screen P&L is positive. Look at the chart image and decide whether to ClosePosition now or Hold. Do not invent prices. Do not open a new trade. Close only if the current situation warrants it.".into()
                            } else if style == TradeStyle::LongerTrade {
                                "Analyze the market using your own method. Propose chart tools and a plan. Do not invent missing prices.".into()
                            } else {
                                "Analyze the chart and Capital.com UI state. Explain scenarios. Do not invent missing data.".into()
                            }
                        });
                    let mode_copy = mode;
                    let tx = ai_decision_tx.clone();
                    let busy = ai_busy.clone();
                    let ai_shared_clone = ai_shared.clone();
                    // Targeted crop only — never force full-screen AI each tick.
                    let crop = regions
                        .rect(projectx_vision::RegionRole::Chart)
                        .and_then(|r| crop_image(&image, &r));
                    thread::Builder::new()
                        .name("projectx-ai".into())
                        .spawn(move || {
                            let result = {
                                let mut guard = ai_shared_clone.lock();
                                guard.reason(&prompt, ctx, vision_summary, crop.as_ref(), mode_copy)
                            };
                            match result {
                                Ok(decision) => {
                                    let _ = tx.send(SystemEvent::AiDecision(Box::new(decision)));
                                }
                                Err(e) => {
                                    warn!(error = %e, "AI thread failed");
                                    busy.store(false, Ordering::SeqCst);
                                }
                            }
                        })?;
                }
            }

            latency.record("fast_loop", loop_start.elapsed().as_millis() as u64);
            runtime.write().latency = latency.all_stats();
        }

        if last_ui.elapsed() >= Duration::from_millis(settings.ui.refresh_ms.max(100)) {
            let view = runtime.write().build_ui_state(&mut sys);
            if ui_tx.send(view).is_err() {
                break;
            }
            last_ui = Instant::now();
        }

        // Idle: do not spin the CPU. Running: ~60 Hz observe budget.
        if running {
            thread::sleep(Duration::from_millis(16));
        } else {
            thread::sleep(Duration::from_millis(80));
        }
    }

    ai_shared.lock().shutdown();
    info!("CORE loop stopped");
    Ok(())
}

fn handle_command(
    cmd: UiCommand,
    runtime: &SharedRuntime,
    memory: &MemoryEngine,
    scalping: &mut ScalpingEngine,
    bus: &EventBus,
    running: &mut bool,
    paths: &ProjectPaths,
) -> Result<()> {
    match cmd {
        UiCommand::Start => {
            *running = true;
            runtime.write().status_line = "START received — bringing modules online…".into();
            runtime.write().run_state = SystemRunState::Starting;
            bus.emit(SystemEvent::StartRequested);
        }
        UiCommand::Stop => {
            *running = false;
            runtime.write().status_line = "STOP received".into();
            bus.emit(SystemEvent::StopRequested);
        }
        UiCommand::SetMode(mode) => bus.emit(SystemEvent::ModeChanged(mode)),
        UiCommand::SetStyle(style) => bus.emit(SystemEvent::StyleChanged(style)),
        UiCommand::Diagnostics => bus.emit(SystemEvent::DiagnosticsRequested),
        UiCommand::AdjustLot(delta) => bus.emit(SystemEvent::LotAdjusted(delta)),
        UiCommand::NaturalLanguage(text) => {
            ingest_user_command(runtime, memory, scalping, &text)?;
        }
        UiCommand::ApproveLive => bus.emit(SystemEvent::LiveAuth { approved: true }),
        UiCommand::DenyLive => bus.emit(SystemEvent::LiveAuth { approved: false }),
        UiCommand::Quit => {
            *running = false;
            bus.emit(SystemEvent::StopRequested);
        }
    }
    let _ = paths;
    Ok(())
}

fn ingest_user_command(
    runtime: &SharedRuntime,
    memory: &MemoryEngine,
    scalping: &mut ScalpingEngine,
    text: &str,
) -> Result<()> {
    let lower = text.to_lowercase();
    memory.add_instruction(text)?;

    if lower.contains("open capital")
        || lower.contains("workspace")
        || (lower.contains("atver") && lower.contains("capital"))
    {
        let paths = ProjectPaths::discover()?;
        let settings = runtime.read().settings.clone();
        let mode = runtime.read().work_mode;
        match projectx_vision::ensure_capital_workspace(&paths, &settings, mode) {
            Ok(launch) => {
                runtime.write().status_line = format!(
                    "Workspace: {} ({})",
                    launch.browser,
                    if launch.already_open {
                        "already open"
                    } else {
                        "launched"
                    }
                );
            }
            Err(e) => {
                runtime.write().status_line = format!("Workspace open failed: {e}");
            }
        }
    }

    if lower.contains("reference") || lower.contains("atskaites") || lower.contains("līmen") {
        if let Some(v) = extract_number(text) {
            scalping.set_reference_level(v);
            runtime.write().status_line = format!("Scalping reference level set to {v}");
        }
    }
    if lower.contains("breakout") || lower.contains("izlaušan") || lower.contains("punkt") {
        if let Some(v) = extract_number(text) {
            scalping.set_breakout_points(v)?;
            let mut g = runtime.write();
            g.settings.scalping.breakout_points = Some(v);
            g.status_line = format!("Breakout points set to {v}");
        }
    }

    let lang = if text.chars().any(|c| "āčēģīķļņšūž".contains(c)) {
        "lv"
    } else {
        "en"
    };
    memory.deactivate_all_tasks()?;
    let task = UserTask {
        id: Uuid::new_v4(),
        created_at: Utc::now(),
        language: lang.into(),
        text: text.to_string(),
        progress: "accepted".into(),
        active: true,
    };
    memory.save_task(&task)?;
    runtime.write().active_task = Some(task);
    runtime.write().status_line = format!("Task accepted ({lang})");
    Ok(())
}

fn live_reverify_before_execute(
    runtime: &SharedRuntime,
    positions: &PositionManager,
    snap: &projectx_configuration::ScreenSnapshot,
    action: &projectx_configuration::ProposedAction,
) -> Result<(), String> {
    if runtime.read().work_mode != WorkMode::Live {
        return Err("work mode is no longer LIVE".into());
    }
    if snap.account_mode != projectx_configuration::AccountMode::Live {
        return Err(format!(
            "screen account mode is {:?}, expected LIVE",
            snap.account_mode
        ));
    }
    if !snap.regions_reliable || !snap.window_found {
        return Err("Capital.com UI regions unreliable after auth".into());
    }
    if snap.last_price.value.is_none() && snap.bid.value.is_none() {
        return Err("current price missing — refusing LIVE action".into());
    }
    let expected_inst = runtime.read().settings.instrument.clone();
    if let Some(inst) = &snap.instrument {
        if !inst.eq_ignore_ascii_case(&expected_inst) {
            return Err(format!(
                "instrument mismatch after auth: {inst} vs {expected_inst}"
            ));
        }
    } else {
        return Err("instrument not readable after LIVE auth".into());
    }
    if positions.ambiguous() {
        return Err("position status ambiguous — refusing LIVE action".into());
    }
    match action.action_type {
        ActionType::ClosePosition | ActionType::ModifyPosition
            if !positions.has_broker_position() =>
        {
            return Err("no broker position visible for close/modify".into());
        }
        ActionType::OpenBuy | ActionType::OpenSell if positions.has_broker_position() => {
            return Err("broker position already open — refusing duplicate LIVE open".into());
        }
        _ => {}
    }
    if let Some(ai) = runtime.read().last_ai.clone() {
        if ai.stale {
            return Err("AI decision became stale before LIVE execution".into());
        }
    }
    Ok(())
}

fn is_chart_tool_action(action: ActionType) -> bool {
    matches!(
        action,
        ActionType::DrawHorizontalLine
            | ActionType::DrawTrendline
            | ActionType::DrawRectangle
            | ActionType::DrawText
            | ActionType::DrawPriceLabel
            | ActionType::DrawLongPositionGraphic
            | ActionType::DrawShortPositionGraphic
            | ActionType::RecolorObject
            | ActionType::MoveObject
            | ActionType::DeleteObject
            | ActionType::SetTimeframe
            | ActionType::ZoomChart
            | ActionType::NavigateInstrument
    )
}

fn chart_tool_slot_index(action_type: ActionType) -> usize {
    // Stable mapping onto detected left-toolbar slots (top → bottom).
    // Capital.com tool order varies; prefer explicit `tool_index` param when AI provides it.
    match action_type {
        ActionType::DrawTrendline => 0,
        ActionType::DrawHorizontalLine => 1,
        ActionType::DrawRectangle => 2,
        ActionType::DrawText | ActionType::DrawPriceLabel => 3,
        ActionType::DrawLongPositionGraphic | ActionType::DrawShortPositionGraphic => 4,
        ActionType::DeleteObject => 5,
        ActionType::RecolorObject | ActionType::MoveObject => 6,
        ActionType::ZoomChart => 7,
        _ => 0,
    }
}

fn chart_region_fingerprint(image: &image::RgbaImage, chart: &projectx_configuration::Rect) -> u64 {
    let Some(crop) = crop_image(image, chart) else {
        return 0;
    };
    // Sampled checksum — sensitive enough to catch new drawn ink without hashing every pixel.
    let mut h: u64 = 0xcbf29ce484222325;
    let step_x = (crop.width() / 64).max(1);
    let step_y = (crop.height() / 64).max(1);
    let mut y = 0u32;
    while y < crop.height() {
        let mut x = 0u32;
        while x < crop.width() {
            let p = crop.get_pixel(x, y).0;
            let v = (p[0] as u64) << 16 | (p[1] as u64) << 8 | p[2] as u64;
            h ^= v.wrapping_add(x as u64).wrapping_mul(0x100000001b3);
            h = h.wrapping_mul(0x100000001b3);
            x += step_x;
        }
        y += step_y;
    }
    h
}

fn select_chart_tool(
    execution: &mut ExecutionEngine,
    snap: &projectx_configuration::ScreenSnapshot,
    action: &projectx_configuration::ProposedAction,
) -> Result<bool> {
    let mut tools: Vec<_> = snap
        .elements
        .iter()
        .filter(|e| e.kind == projectx_configuration::UiElementKind::ChartTool)
        .collect();
    tools.sort_by_key(|e| (e.region.y, e.region.x));
    if tools.is_empty() {
        return Ok(false);
    }
    let idx = action
        .params
        .get("tool_index")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .unwrap_or_else(|| chart_tool_slot_index(action.action_type))
        .min(tools.len().saturating_sub(1));
    let tool = &tools[idx];
    let res = execution.click_element("ai-chart-tool", &tool.region)?;
    thread::sleep(Duration::from_millis(140));
    Ok(res.ok)
}

/// Execute a chart drawing/tool action and verify the chart pixels actually changed.
/// Returns Ok(true) only when visual verification passes — a bare click is not success.
fn execute_chart_tool(
    execution: &mut ExecutionEngine,
    vision: &mut VisionEngine,
    snap: &projectx_configuration::ScreenSnapshot,
    action: &projectx_configuration::ProposedAction,
    last_click_failed: &mut bool,
) -> Result<bool> {
    let chart = snap
        .elements
        .iter()
        .find(|e| e.kind == projectx_configuration::UiElementKind::Chart)
        .map(|e| e.region.clone())
        .ok_or_else(|| anyhow::anyhow!("chart region not found dynamically"))?;

    let (_, before_img) = vision.observe()?;
    let before_fp = chart_region_fingerprint(&before_img, &chart);

    let tool_selected = select_chart_tool(execution, snap, action)?;
    if !tool_selected {
        // No individual tool slots detected — refuse to claim success with a blind chart click.
        *last_click_failed = true;
        anyhow::bail!("chart tool slots not detected — cannot select instrument reliably");
    }

    // Draw/interact on chart using relative params when provided (0..1), else chart center.
    let rx = action
        .params
        .get("x")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.5)
        .clamp(0.05, 0.95);
    let ry = action
        .params
        .get("y")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.5)
        .clamp(0.05, 0.95);
    let x2 = action
        .params
        .get("x2")
        .and_then(|v| v.as_f64())
        .unwrap_or((rx + 0.15).min(0.95));
    let y2 = action
        .params
        .get("y2")
        .and_then(|v| v.as_f64())
        .unwrap_or(ry);

    let p1 = projectx_configuration::Rect {
        x: chart.x + (chart.width as f64 * rx) as i32,
        y: chart.y + (chart.height as f64 * ry) as i32,
        width: 4,
        height: 4,
    };
    let p2 = projectx_configuration::Rect {
        x: chart.x + (chart.width as f64 * x2) as i32,
        y: chart.y + (chart.height as f64 * y2) as i32,
        width: 4,
        height: 4,
    };

    let click_ok = match action.action_type {
        ActionType::DrawTrendline | ActionType::DrawRectangle | ActionType::DrawHorizontalLine => {
            let r1 = execution.click_element("ai-chart", &p1)?;
            thread::sleep(Duration::from_millis(80));
            let r2 = execution.click_element("ai-chart", &p2)?;
            r1.ok && r2.ok
        }
        ActionType::DrawText | ActionType::DrawPriceLabel => {
            let r = execution.click_element("ai-chart", &p1)?;
            if let Some(serde_json::Value::String(text)) = action.params.get("text") {
                let _ = execution.type_into_focused("ai-chart", text)?;
            }
            r.ok
        }
        ActionType::DeleteObject => {
            let r = execution.click_element("ai-chart", &p1)?;
            r.ok
        }
        _ => {
            let r = execution.click_element("ai-chart", &p1)?;
            r.ok
        }
    };

    if !click_ok {
        *last_click_failed = true;
        return Ok(false);
    }

    // Visual verification: chart pixels must change after the draw.
    thread::sleep(Duration::from_millis(220));
    let (_, after_img) = vision.observe()?;
    let after_fp = chart_region_fingerprint(&after_img, &chart);
    let verified = before_fp != 0 && after_fp != 0 && before_fp != after_fp;
    *last_click_failed = !verified;
    Ok(verified)
}

fn maybe_execute_trade(
    runtime: &SharedRuntime,
    memory: &MemoryEngine,
    positions: &PositionManager,
    execution: &mut ExecutionEngine,
    vision: &mut VisionEngine,
    ocr: &OcrEngine,
    action: &projectx_configuration::ProposedAction,
    signal_label: &str,
    before: &projectx_configuration::ScreenSnapshot,
    last_click_failed: &mut bool,
    mode: WorkMode,
) -> Result<()> {
    if mode == WorkMode::Analysis {
        return Ok(());
    }
    if before.account_mode == projectx_configuration::AccountMode::Live && mode == WorkMode::Demo {
        warn!("screen shows LIVE but mode is DEMO — refusing trade");
        return Ok(());
    }
    if mode == WorkMode::Live {
        if let Err(reason) = live_reverify_before_execute(runtime, positions, before, action) {
            runtime.write().status_line = format!("LIVE blocked: {reason}");
            warn!(%reason, "LIVE execute blocked by re-verify");
            return Ok(());
        }
    }

    // User rule: robot-initiated close requires positive on-screen P&L (no invented exceptions).
    if action.action_type == ActionType::ClosePosition {
        let pnl = before
            .pnl
            .value
            .or_else(|| before.open_positions.first().and_then(|p| p.pnl.value))
            .or_else(|| positions.primary_side_pnl().1);
        match pnl {
            Some(p) if p > 0.0 => {}
            _ => {
                runtime.write().status_line =
                    "Close blocked — on-screen P&L is not positive".into();
                return Ok(());
            }
        }
    }

    let fingerprint = format!("{:?}-{}", action.action_type, signal_label);
    if !positions.begin_action(&fingerprint) {
        return Ok(());
    }
    // Persistent anti-replay across restarts for identical logical keys without uuid.
    let stable_key = format!("{:?}-{:?}", action.action_type, before.instrument);
    if !memory.try_claim_action_key(&format!("{stable_key}-{}", before.captured_at.timestamp()))? {
        return Ok(());
    }

    // SL / TP: click the detected Capital.com field and type the value — then OCR-verify.
    if matches!(
        action.action_type,
        ActionType::SetStopLoss | ActionType::SetTakeProfit
    ) {
        return execute_sl_tp_ui(
            runtime,
            memory,
            positions,
            execution,
            vision,
            ocr,
            action,
            signal_label,
            before,
            last_click_failed,
        );
    }

    let target = before.elements.iter().find(|e| match action.action_type {
        ActionType::OpenBuy => e.kind == projectx_configuration::UiElementKind::BuyButton,
        ActionType::OpenSell => e.kind == projectx_configuration::UiElementKind::SellButton,
        ActionType::ClosePosition => {
            e.kind == projectx_configuration::UiElementKind::ClosePositionButton
        }
        _ => false,
    });

    let Some(el) = target else {
        // Close may use position row close button from observed positions.
        if action.action_type == ActionType::ClosePosition {
            if let Some(p) = positions.primary_broker() {
                if let Some(rect) = p.close_button {
                    positions.mark_pending_close();
                    let res = execution.click_element("scalping", &rect)?;
                    memory.record_action("close", &json!({}), &res.detail, false)?;
                    return Ok(());
                }
            }
        }
        runtime.write().status_line = "Trade control not found dynamically — rescanning".into();
        vision.invalidate_regions();
        return Ok(());
    };

    match action.action_type {
        ActionType::OpenBuy | ActionType::OpenSell => positions.mark_pending_open(),
        ActionType::ClosePosition => positions.mark_pending_close(),
        _ => {}
    }

    let res = execution.click_element("scalping", &el.region)?;
    memory.record_action(
        &format!("{:?}", action.action_type),
        &json!({"signal": signal_label}),
        &res.detail,
        false,
    )?;

    // Verify against screen.
    thread::sleep(Duration::from_millis(350));
    let (mut after, image) = vision.observe()?;
    let regions = vision.regions().read().clone();
    let _ = ocr.enrich(
        &mut after,
        &image,
        &regions,
        /* allow_fixture_hints */ !cfg!(windows),
    )?;
    let verification = match action.action_type {
        ActionType::OpenBuy => VerificationEngine::verify_open(before, &after, TradeSide::Buy),
        ActionType::OpenSell => VerificationEngine::verify_open(before, &after, TradeSide::Sell),
        ActionType::ClosePosition => VerificationEngine::verify_close(before, &after),
        other => VerificationEngine::verify_click_changed(before, &after, other),
    };
    *last_click_failed = !verification.ok;
    memory.record_action(
        "verify",
        &json!({"detail": verification.detail}),
        if verification.ok { "ok" } else { "fail" },
        verification.ok,
    )?;
    if verification.ok {
        positions.clear_pending();
        runtime.set_module(
            "verification",
            ModuleStatus::Ready,
            verification.detail.clone(),
        );
        if matches!(
            action.action_type,
            ActionType::OpenBuy | ActionType::OpenSell
        ) {
            let side = if action.action_type == ActionType::OpenBuy {
                TradeSide::Buy
            } else {
                TradeSide::Sell
            };
            let trade = positions.open_trade_record(
                side,
                before.instrument.as_deref().unwrap_or("US100"),
                runtime.read().lot_size,
                before.last_price.value,
                mode,
                "scalping",
            );
            memory.save_trade(&trade)?;
        }
    } else {
        runtime.set_module("verification", ModuleStatus::Degraded, verification.detail);
        // Do not retry open until clarified.
    }
    positions.update_from_snapshot(&after);
    Ok(())
}

fn action_price_param(action: &projectx_configuration::ProposedAction) -> Option<String> {
    action
        .params
        .get("price")
        .or_else(|| action.params.get("value"))
        .or_else(|| action.params.get("level"))
        .and_then(|v| match v {
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::String(s) => Some(s.clone()),
            _ => None,
        })
}

/// Click Capital.com SL/TP field, type the value, OCR-verify the on-screen field changed.
fn execute_sl_tp_ui(
    runtime: &SharedRuntime,
    memory: &MemoryEngine,
    positions: &PositionManager,
    execution: &mut ExecutionEngine,
    vision: &mut VisionEngine,
    ocr: &OcrEngine,
    action: &projectx_configuration::ProposedAction,
    signal_label: &str,
    before: &projectx_configuration::ScreenSnapshot,
    last_click_failed: &mut bool,
) -> Result<()> {
    let want_kind = match action.action_type {
        ActionType::SetStopLoss => projectx_configuration::UiElementKind::StopLoss,
        ActionType::SetTakeProfit => projectx_configuration::UiElementKind::TakeProfit,
        _ => unreachable!(),
    };
    let Some(field) = before.elements.iter().find(|e| e.kind == want_kind) else {
        runtime.write().status_line = format!(
            "{:?} field not found on screen — rescanning",
            action.action_type
        );
        vision.invalidate_regions();
        *last_click_failed = true;
        return Ok(());
    };
    let Some(value) = action_price_param(action) else {
        runtime.write().status_line = format!(
            "{:?} missing price/value param — not inventing",
            action.action_type
        );
        *last_click_failed = true;
        return Ok(());
    };

    let before_val = before
        .open_positions
        .first()
        .and_then(|p| match action.action_type {
            ActionType::SetStopLoss => p.stop_loss.value,
            ActionType::SetTakeProfit => p.take_profit.value,
            _ => None,
        });

    let click = execution.click_element("sl-tp", &field.region)?;
    if !click.ok {
        *last_click_failed = true;
        memory.record_action(
            &format!("{:?}", action.action_type),
            &json!({"signal": signal_label, "value": value}),
            "click-failed",
            false,
        )?;
        return Ok(());
    }
    let typed = execution.replace_focused_value("sl-tp", &value)?;

    memory.record_action(
        &format!("{:?}", action.action_type),
        &json!({"signal": signal_label, "value": value}),
        &typed.detail,
        false,
    )?;

    thread::sleep(Duration::from_millis(400));
    let (mut after, image) = vision.observe()?;
    let regions = vision.regions().read().clone();
    let _ = ocr.enrich(
        &mut after,
        &image,
        &regions,
        /* allow_fixture_hints */ !cfg!(windows),
    )?;

    let after_val = after
        .open_positions
        .first()
        .and_then(|p| match action.action_type {
            ActionType::SetStopLoss => p.stop_loss.value,
            ActionType::SetTakeProfit => p.take_profit.value,
            _ => None,
        });
    let expected: Option<f64> = value.parse().ok();
    let verified = match (expected, after_val) {
        (Some(exp), Some(got)) => (got - exp).abs() < 0.51,
        // Typed a concrete value but OCR could not read it back — not verified.
        (Some(_), None) => false,
        // No numeric expectation: require OCR change or generic screen delta.
        _ => {
            let changed = after_val.is_some() && after_val != before_val;
            changed
                || VerificationEngine::verify_click_changed(before, &after, action.action_type).ok
        }
    };

    *last_click_failed = !verified;
    memory.record_action(
        "verify-sl-tp",
        &json!({
            "detail": format!("before={before_val:?} after={after_val:?} typed={value}"),
        }),
        if verified { "ok" } else { "fail" },
        verified,
    )?;
    if verified {
        positions.clear_pending();
        runtime.set_module(
            "verification",
            ModuleStatus::Ready,
            format!("{:?} applied in UI ({value})", action.action_type),
        );
        runtime.write().status_line =
            format!("{:?} executed in Capital.com UI", action.action_type);
    } else {
        runtime.set_module(
            "verification",
            ModuleStatus::Degraded,
            format!("{:?} typed but OCR did not confirm", action.action_type),
        );
        runtime.write().status_line = format!(
            "{:?} not visually confirmed — will retry",
            action.action_type
        );
    }
    positions.update_from_snapshot(&after);
    Ok(())
}

fn set_all_ready(runtime: &SharedRuntime) {
    for name in [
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
    ] {
        runtime.set_module(name, ModuleStatus::Ready, "online");
    }
}

fn extract_number(text: &str) -> Option<f64> {
    let re = regex_lite_number(text)?;
    re.parse().ok()
}

fn regex_lite_number(text: &str) -> Option<String> {
    let mut buf = String::new();
    let mut seen = false;
    for c in text.chars() {
        if c.is_ascii_digit() || (seen && (c == '.' || c == ',')) {
            buf.push(if c == ',' { '.' } else { c });
            seen = true;
        } else if seen {
            break;
        }
    }
    if seen {
        Some(buf)
    } else {
        None
    }
}

fn crop_image(
    image: &image::RgbaImage,
    rect: &projectx_configuration::Rect,
) -> Option<image::RgbaImage> {
    let x0 = rect.x.max(0) as u32;
    let y0 = rect.y.max(0) as u32;
    if x0 >= image.width() || y0 >= image.height() {
        return None;
    }
    let w = rect.width.min(image.width() - x0);
    let h = rect.height.min(image.height() - y0);
    let mut out = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            out.put_pixel(x, y, *image.get_pixel(x0 + x, y0 + y));
        }
    }
    Some(out)
}

fn dummy_snap() -> projectx_configuration::ScreenSnapshot {
    projectx_configuration::ScreenSnapshot {
        captured_at: Utc::now(),
        width: 0,
        height: 0,
        capture_ms: 0,
        window_found: false,
        account_mode: projectx_configuration::AccountMode::Unknown,
        instrument: None,
        timeframe_seconds: None,
        bid: projectx_configuration::MeasuredValue::missing(),
        ask: projectx_configuration::MeasuredValue::missing(),
        last_price: projectx_configuration::MeasuredValue::missing(),
        balance: projectx_configuration::MeasuredValue::missing(),
        equity: projectx_configuration::MeasuredValue::missing(),
        pnl: projectx_configuration::MeasuredValue::missing(),
        lot_size: projectx_configuration::MeasuredValue::missing(),
        elements: vec![],
        candles: vec![],
        open_positions: vec![],
        popups: vec![],
        errors: vec![],
        regions_reliable: false,
    }
}

// silence unused import in some cfg
#[allow(dead_code)]
fn _scalp_interval() -> u32 {
    SCALP_INTERVAL_SECONDS
}
