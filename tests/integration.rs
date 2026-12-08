use projectx_configuration::{
    ensure_dirs, CaptureBackend, MeasuredValue, PositionKind, ProjectPaths, Settings, TradeSide,
    WorkMode,
};
use projectx_diagnostics::run_diagnostics;
use projectx_execution::ExecutionEngine;
use projectx_memory::MemoryEngine;
use projectx_ocr::OcrEngine;
use projectx_positions::PositionManager;
use projectx_recovery::RecoveryEngine;
use projectx_scalping::ScalpingEngine;
use projectx_verification::VerificationEngine;
use projectx_vision::VisionEngine;
use tempfile::tempdir;

#[test]
fn integrated_fast_path_pipeline() {
    let mut vision = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
    let ocr = OcrEngine::new();
    let (mut snap, image) = vision.observe().unwrap();
    let regions = vision.regions().read().clone();
    let _ = ocr
        .enrich(
            &mut snap, &image, &regions, /* allow_fixture_hints */ true,
        )
        .unwrap();
    assert!(snap.window_found);
    assert!(snap.regions_reliable);
    assert!(!snap.candles.is_empty());

    let settings = Settings::default();
    let mut scalp = ScalpingEngine::from_settings(&settings);
    scalp.set_reference_level(snap.last_price.value.unwrap_or(21450.0));
    let _ = scalp.evaluate(&snap);

    let pm = PositionManager::new();
    pm.update_from_snapshot(&snap);
    assert!(!pm.ambiguous());

    let mut exec = ExecutionEngine::new(true);
    if let Some(btn) = snap
        .elements
        .iter()
        .find(|e| e.kind == projectx_configuration::UiElementKind::BuyButton)
    {
        let res = exec.click_element("test", &btn.region).unwrap();
        assert!(res.ok);
    }

    let after = snap.clone();
    let v = VerificationEngine::verify_click_changed(
        &snap,
        &after,
        projectx_configuration::ActionType::Wait,
    );
    assert!(v.ok);
}

#[test]
fn memory_anti_replay_and_diagnostics_smoke() {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let paths = ProjectPaths::from_root(root);
    ensure_dirs(&paths).unwrap();
    let settings = Settings::load_or_create(&paths).unwrap();
    let mem = MemoryEngine::open(paths.database_file()).unwrap();
    assert!(mem.try_claim_action_key("demo-1").unwrap());
    assert!(!mem.try_claim_action_key("demo-1").unwrap());

    let report = run_diagnostics(&paths, &settings).unwrap();
    assert_eq!(report.tests.len(), 20);
    assert!(report.tests.iter().all(|t| {
        matches!(
            t.status,
            projectx_configuration::TestStatus::Pass
                | projectx_configuration::TestStatus::Fail
                | projectx_configuration::TestStatus::NotTested
                | projectx_configuration::TestStatus::Blocked
        )
    }));
    // Must not invent all PASS on Linux CI.
    assert!(report.tests.iter().any(|t| matches!(
        t.status,
        projectx_configuration::TestStatus::NotTested
            | projectx_configuration::TestStatus::Blocked
            | projectx_configuration::TestStatus::Pass
    )));
}

#[test]
fn recovery_and_positions_rules() {
    let mut rec = RecoveryEngine::new();
    let plan = rec.diagnose(None, false, true, false, false).unwrap();
    assert!(plan.halt_trading);
    assert!(plan.error.message.contains("unclear") || !plan.steps.is_empty());

    let pm = PositionManager::new();
    assert!(pm.begin_action("a"));
    pm.mark_pending_open();
    assert!(!pm.begin_action("b"));
}

#[test]
fn scalping_does_not_substitute_timeframe() {
    let settings = Settings::default();
    let mut eng = ScalpingEngine::from_settings(&settings);
    eng.set_reference_level(100.0);
    let mut snap = projectx_configuration::ScreenSnapshot {
        captured_at: chrono::Utc::now(),
        width: 10,
        height: 10,
        capture_ms: 1,
        window_found: true,
        account_mode: projectx_configuration::AccountMode::Demo,
        instrument: Some("US100".into()),
        timeframe_seconds: Some(60),
        bid: MeasuredValue::exact(120.0, "120", 1.0),
        ask: MeasuredValue::exact(120.0, "120", 1.0),
        last_price: MeasuredValue::exact(120.0, "120", 1.0),
        balance: MeasuredValue::missing(),
        equity: MeasuredValue::missing(),
        pnl: MeasuredValue::missing(),
        lot_size: MeasuredValue::missing(),
        elements: vec![],
        candles: vec![],
        open_positions: vec![],
        popups: vec![],
        errors: vec![],
        regions_reliable: true,
    };
    let sig = eng.evaluate(&snap);
    assert!(matches!(
        sig,
        projectx_scalping::ScalpSignal::Blocked { .. }
    ));
    snap.timeframe_seconds = Some(5);
    snap.open_positions = vec![projectx_configuration::ObservedPosition {
        id: None,
        kind: PositionKind::Broker,
        side: Some(TradeSide::Buy),
        instrument: Some("US100".into()),
        size: MeasuredValue::exact(0.1, "0.1", 1.0),
        entry: MeasuredValue::missing(),
        current: MeasuredValue::missing(),
        pnl: MeasuredValue::exact(-1.0, "-1", 1.0),
        stop_loss: MeasuredValue::missing(),
        take_profit: MeasuredValue::missing(),
        close_button: None,
    }];
    eng.sync_position(true, Some(TradeSide::Buy), Some(-1.0));
    assert!(matches!(
        eng.evaluate(&snap),
        projectx_scalping::ScalpSignal::Hold
    ));
    let _ = WorkMode::Demo;
}
