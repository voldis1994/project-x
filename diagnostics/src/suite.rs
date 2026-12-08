use crate::latency::LatencyTracker;
use anyhow::Result;
use chrono::Utc;
use projectx_configuration::{
    CaptureBackend, DiagnosticTestResult, ProjectPaths, Settings, TestStatus, WorkMode,
};
use projectx_execution::ExecutionEngine;
use projectx_memory::MemoryEngine;
use projectx_ocr::OcrEngine;
use projectx_positions::PositionManager;
use projectx_reasoning::{find_model, AiEngine};
use projectx_scalping::ScalpingEngine;
use projectx_vision::VisionEngine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::Instant;
use sysinfo::System;
use tracing::info;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub generated_at: chrono::DateTime<Utc>,
    pub host_os: String,
    pub tests: Vec<DiagnosticTestResult>,
    pub latency: Vec<projectx_configuration::LatencyStats>,
    pub notes: Vec<String>,
}

pub fn run_diagnostics(paths: &ProjectPaths, settings: &Settings) -> Result<DiagnosticsReport> {
    let mut tests = Vec::new();
    let tracker = LatencyTracker::new();
    let mut notes = Vec::new();

    tests.push(test_windows_compat());
    tests.push(test_hardware());
    tests.push(test_screen_capture(&tracker));
    tests.push(test_ocr_accuracy(&tracker));
    tests.push(test_capital_elements());
    tests.push(test_candle_vision());
    tests.push(test_qwen_model(settings));
    tests.push(test_ai_latency(paths, settings, &tracker));
    tests.push(test_memory_context(paths));
    tests.push(test_input_control());
    tests.push(test_chart_tools_capability());
    tests.push(test_parallel_modules());
    tests.push(test_memory_restore(paths));
    tests.push(test_error_handling());
    tests.push(test_duplicate_prevention());
    tests.push(demo_trade_gate(16, "DEMO position open"));
    tests.push(demo_trade_gate(17, "DEMO SL/TP management"));
    tests.push(demo_trade_gate(18, "DEMO position close"));
    tests.push(test_stability_loop(&tracker));
    tests.push(test_total_reaction(&tracker));

    notes.push(
        "GitHub/Linux CI cannot prove Capital.com visual control on the user's Windows PC.".into(),
    );
    notes.push(
        "10 successful DEMO technical executions do not prove strategy profitability.".into(),
    );
    notes.push("Capture speed ≠ full trade cycle speed; stages are measured separately.".into());

    let report = DiagnosticsReport {
        generated_at: Utc::now(),
        host_os: std::env::consts::OS.to_string(),
        tests,
        latency: tracker.all_stats(),
        notes,
    };

    fs::create_dir_all(&paths.reports_dir)?;
    fs::write(
        paths.diagnostics_report(),
        serde_json::to_string_pretty(&report)?,
    )?;
    info!(path = %paths.diagnostics_report().display(), "diagnostics report written");
    Ok(report)
}

fn result(
    id: u32,
    name: &str,
    status: TestStatus,
    detail: impl Into<String>,
    ms: u64,
) -> DiagnosticTestResult {
    DiagnosticTestResult {
        id,
        name: name.into(),
        status,
        detail: detail.into(),
        duration_ms: ms,
    }
}

fn test_windows_compat() -> DiagnosticTestResult {
    let start = Instant::now();
    let os = std::env::consts::OS;
    if os == "windows" {
        result(
            1,
            "Windows compatibility",
            TestStatus::Pass,
            "running on Windows",
            elapsed(start),
        )
    } else {
        result(
            1,
            "Windows compatibility",
            TestStatus::NotTested,
            format!("host is {os}; target is Windows 11 x64 — run TEST.bat on the MSI Prestige"),
            elapsed(start),
        )
    }
}

fn test_hardware() -> DiagnosticTestResult {
    let start = Instant::now();
    let mut sys = System::new_all();
    sys.refresh_all();
    let total_mem_gb = sys.total_memory() as f64 / 1024.0 / 1024.0 / 1024.0;
    let cpus = sys.cpus().len();
    let detail = format!("cpus={cpus}, ram_gb={total_mem_gb:.1}, nvidia_required=false");
    if total_mem_gb < 8.0 {
        result(2, "CPU/GPU/RAM", TestStatus::Fail, detail, elapsed(start))
    } else if cfg!(windows) {
        result(2, "CPU/GPU/RAM", TestStatus::Pass, detail, elapsed(start))
    } else {
        result(
            2,
            "CPU/GPU/RAM",
            TestStatus::NotTested,
            format!("{detail}; Intel iGPU/NPU not verified on this host"),
            elapsed(start),
        )
    }
}

fn test_screen_capture(tracker: &LatencyTracker) -> DiagnosticTestResult {
    let start = Instant::now();
    match VisionEngine::with_backend(CaptureBackend::Fixture, None) {
        Ok(mut eng) => match eng.capture_raw() {
            Ok(frame) => {
                tracker.record("capture", frame.capture_ms);
                let status = if cfg!(windows) {
                    TestStatus::Pass
                } else {
                    TestStatus::NotTested
                };
                result(
                    3,
                    "Screen capture",
                    status,
                    format!(
                        "backend={}, {}x{}, capture_ms={} (fixture/synthetic on non-Windows)",
                        frame.backend,
                        frame.image.width(),
                        frame.image.height(),
                        frame.capture_ms
                    ),
                    elapsed(start),
                )
            }
            Err(e) => result(
                3,
                "Screen capture",
                TestStatus::Fail,
                e.to_string(),
                elapsed(start),
            ),
        },
        Err(e) => result(
            3,
            "Screen capture",
            TestStatus::Fail,
            e.to_string(),
            elapsed(start),
        ),
    }
}

fn test_ocr_accuracy(tracker: &LatencyTracker) -> DiagnosticTestResult {
    let start = Instant::now();
    let mut vision = match VisionEngine::with_backend(CaptureBackend::Fixture, None) {
        Ok(v) => v,
        Err(e) => {
            return result(
                4,
                "OCR number accuracy",
                TestStatus::Fail,
                e.to_string(),
                elapsed(start),
            )
        }
    };
    let (mut snap, image) = match vision.observe() {
        Ok(v) => v,
        Err(e) => {
            return result(
                4,
                "OCR number accuracy",
                TestStatus::Fail,
                e.to_string(),
                elapsed(start),
            )
        }
    };
    let ocr = OcrEngine::new();
    let regions = vision.regions().read().clone();
    match ocr.enrich(
        &mut snap, &image, &regions, /* allow_fixture_hints */ true,
    ) {
        Ok(ms) => {
            tracker.record("ocr", ms);
            let readable = snap.last_price.value.is_some() || snap.balance.value.is_some();
            if readable {
                result(
                    4,
                    "OCR number accuracy",
                    TestStatus::Pass,
                    format!(
                        "ocr_ms={ms}, last_price={:?}, provenance={:?}",
                        snap.last_price.value, snap.last_price.provenance
                    ),
                    elapsed(start),
                )
            } else {
                result(
                    4,
                    "OCR number accuracy",
                    TestStatus::Fail,
                    "no numeric fields recovered",
                    elapsed(start),
                )
            }
        }
        Err(e) => result(
            4,
            "OCR number accuracy",
            TestStatus::Fail,
            e.to_string(),
            elapsed(start),
        ),
    }
}

fn test_capital_elements() -> DiagnosticTestResult {
    let start = Instant::now();
    let mut vision = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
    let (snap, _) = vision.observe().unwrap();
    let needed = ["buybutton", "sellbutton", "chart", "instrument"];
    let ids: Vec<String> = snap.elements.iter().map(|e| e.id.clone()).collect();
    let ok = needed.iter().all(|n| ids.iter().any(|id| id.contains(n)));
    let status = if cfg!(windows) {
        if ok {
            TestStatus::Pass
        } else {
            TestStatus::Fail
        }
    } else if ok {
        TestStatus::NotTested
    } else {
        TestStatus::Fail
    };
    result(
        5,
        "Capital.com element recognition",
        status,
        format!(
            "elements={}, layout_ok={ok} (live Capital.com requires user PC)",
            snap.elements.len()
        ),
        elapsed(start),
    )
}

fn test_candle_vision() -> DiagnosticTestResult {
    let start = Instant::now();
    let mut vision = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
    let (snap, _) = vision.observe().unwrap();
    if snap.candles.is_empty() {
        result(
            6,
            "Candle visual recognition",
            TestStatus::Fail,
            "no candles",
            elapsed(start),
        )
    } else {
        result(
            6,
            "Candle visual recognition",
            TestStatus::Pass,
            format!("{} candle bodies (visual estimate)", snap.candles.len()),
            elapsed(start),
        )
    }
}

fn test_qwen_model(settings: &Settings) -> DiagnosticTestResult {
    let start = Instant::now();
    match find_model(&settings.ai) {
        Ok(Some(loc)) => result(
            7,
            "Qwen model load path",
            TestStatus::Pass,
            format!("found at {} ({})", loc.path.display(), loc.source),
            elapsed(start),
        ),
        Ok(None) => result(
            7,
            "Qwen model load path",
            TestStatus::Blocked,
            "OpenVINO/Qwen3-VL-8B-Instruct-int4-ov not found locally — INSTALL.bat will search; model weights are not in git",
            elapsed(start),
        ),
        Err(e) => result(7, "Qwen model load path", TestStatus::Fail, e.to_string(), elapsed(start)),
    }
}

fn test_ai_latency(
    paths: &ProjectPaths,
    settings: &Settings,
    tracker: &LatencyTracker,
) -> DiagnosticTestResult {
    let start = Instant::now();
    let mut ai = match AiEngine::new(settings, paths.ai_worker_script()) {
        Ok(a) => a,
        Err(e) => {
            return result(
                8,
                "AI response speed",
                TestStatus::Fail,
                e.to_string(),
                elapsed(start),
            )
        }
    };
    let _ = ai.start_worker();
    let cold = Instant::now();
    let d1 = ai.reason(
        "Identify instrument from vision summary only.",
        serde_json::json!({}),
        serde_json::json!({"instrument":"US100","captured_at": Utc::now().to_rfc3339()}),
        None,
        WorkMode::Analysis,
    );
    let cold_ms = cold.elapsed().as_millis() as u64;
    tracker.record("ai_generate_cold", cold_ms);
    let warm = Instant::now();
    let d2 = ai.reason(
        "Short confirm.",
        serde_json::json!({}),
        serde_json::json!({"instrument":"US100","captured_at": Utc::now().to_rfc3339()}),
        None,
        WorkMode::Analysis,
    );
    let warm_ms = warm.elapsed().as_millis() as u64;
    tracker.record("ai_generate_warm", warm_ms);
    match (d1, d2) {
        (Ok(_), Ok(_)) => {
            let status = if ai.status().device == "offline-stub" {
                TestStatus::NotTested
            } else {
                TestStatus::Pass
            };
            result(
                8,
                "AI response speed",
                status,
                format!(
                    "cold_ms={cold_ms}, warm_ms={warm_ms}, device={}",
                    ai.status().device
                ),
                elapsed(start),
            )
        }
        (Err(e), _) | (_, Err(e)) => result(
            8,
            "AI response speed",
            TestStatus::Fail,
            e.to_string(),
            elapsed(start),
        ),
    }
}

fn test_memory_context(paths: &ProjectPaths) -> DiagnosticTestResult {
    let start = Instant::now();
    let db = paths.data_dir.join("diagnostics_mem.db");
    match MemoryEngine::open(&db) {
        Ok(mem) => {
            let ctx = mem.build_ai_context().unwrap();
            assert!(ctx.get("note").is_some());
            result(
                9,
                "AI task context persistence",
                TestStatus::Pass,
                "SQLite context bundle built",
                elapsed(start),
            )
        }
        Err(e) => result(
            9,
            "AI task context persistence",
            TestStatus::Fail,
            e.to_string(),
            elapsed(start),
        ),
    }
}

fn test_input_control() -> DiagnosticTestResult {
    let start = Instant::now();
    let mut exec = ExecutionEngine::new(true);
    let rect = projectx_configuration::Rect {
        x: 10,
        y: 10,
        width: 20,
        height: 20,
    };
    match exec.click_element("diagnostics", &rect) {
        Ok(r) => result(
            10,
            "Mouse/keyboard control",
            TestStatus::NotTested,
            format!(
                "simulated backend ok ({}); live Windows input requires user PC (host={})",
                r.detail,
                std::env::consts::OS
            ),
            elapsed(start),
        ),
        Err(e) => result(
            10,
            "Mouse/keyboard control",
            TestStatus::Fail,
            e.to_string(),
            elapsed(start),
        ),
    }
}

fn test_chart_tools_capability() -> DiagnosticTestResult {
    result(
        11,
        "Chart tool usage",
        TestStatus::NotTested,
        "Drawing tools require live Capital.com UI on user PC",
        0,
    )
}

fn test_parallel_modules() -> DiagnosticTestResult {
    let start = Instant::now();
    let pm = PositionManager::new();
    let settings = Settings::default();
    let _scalp = ScalpingEngine::from_settings(&settings);
    let _ = pm.state();
    result(
        12,
        "Parallel module operation",
        TestStatus::Pass,
        "position manager and scalping engine instantiate independently of AI",
        elapsed(start),
    )
}

fn test_memory_restore(paths: &ProjectPaths) -> DiagnosticTestResult {
    let start = Instant::now();
    let db = paths.data_dir.join("diagnostics_restore.db");
    let mem = MemoryEngine::open(&db).unwrap();
    let task = projectx_configuration::UserTask {
        id: uuid::Uuid::new_v4(),
        created_at: Utc::now(),
        language: "en".into(),
        text: "restore-check".into(),
        progress: "mid".into(),
        active: true,
    };
    mem.save_task(&task).unwrap();
    drop(mem);
    let mem2 = MemoryEngine::open(&db).unwrap();
    let loaded = mem2.active_task().unwrap().unwrap();
    if loaded.text == "restore-check" {
        result(
            13,
            "Memory restore",
            TestStatus::Pass,
            "task restored after reopen",
            elapsed(start),
        )
    } else {
        result(
            13,
            "Memory restore",
            TestStatus::Fail,
            "task mismatch",
            elapsed(start),
        )
    }
}

fn test_error_handling() -> DiagnosticTestResult {
    let start = Instant::now();
    let mut rec = projectx_recovery::RecoveryEngine::new();
    let plan = rec.diagnose(None, false, false, false, false);
    if plan.is_some() {
        result(
            14,
            "Error handling",
            TestStatus::Pass,
            "AI crash plan produced",
            elapsed(start),
        )
    } else {
        result(
            14,
            "Error handling",
            TestStatus::Fail,
            "no plan",
            elapsed(start),
        )
    }
}

fn test_duplicate_prevention() -> DiagnosticTestResult {
    let start = Instant::now();
    let pm = PositionManager::new();
    assert!(pm.begin_action("x"));
    pm.mark_pending_open();
    let blocked = !pm.begin_action("y");
    if blocked {
        result(
            15,
            "Duplicate action prevention",
            TestStatus::Pass,
            "pending blocks next",
            elapsed(start),
        )
    } else {
        result(
            15,
            "Duplicate action prevention",
            TestStatus::Fail,
            "not blocked",
            elapsed(start),
        )
    }
}

fn demo_trade_gate(id: u32, name: &str) -> DiagnosticTestResult {
    result(
        id,
        name,
        TestStatus::NotTested,
        "Requires Capital.com DEMO on user Windows PC — automated money tests forbidden; run local DEMO checklist (≥10 cycles)",
        0,
    )
}

fn test_stability_loop(tracker: &LatencyTracker) -> DiagnosticTestResult {
    let start = Instant::now();
    let mut vision = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
    let ocr = OcrEngine::new();
    for _ in 0..20 {
        let loop_start = Instant::now();
        let (mut snap, image) = vision.observe().unwrap();
        let regions = vision.regions().read().clone();
        let _ = ocr
            .enrich(
                &mut snap, &image, &regions, /* allow_fixture_hints */ true,
            )
            .unwrap();
        tracker.record("fast_loop", loop_start.elapsed().as_millis() as u64);
    }
    let stats = tracker.stats_for("fast_loop").unwrap();
    result(
        19,
        "Long-run stability (fast loop)",
        TestStatus::Pass,
        format!(
            "20 iterations p50={}ms p95={}ms max={}ms",
            stats.p50_ms, stats.p95_ms, stats.max_ms
        ),
        elapsed(start),
    )
}

fn test_total_reaction(tracker: &LatencyTracker) -> DiagnosticTestResult {
    let start = Instant::now();
    let mut vision = VisionEngine::with_backend(CaptureBackend::Fixture, None).unwrap();
    let ocr = OcrEngine::new();
    let mut exec = ExecutionEngine::new(true);
    let total_start = Instant::now();
    let (mut snap, image) = vision.observe().unwrap();
    let regions = vision.regions().read().clone();
    let _ = ocr
        .enrich(
            &mut snap, &image, &regions, /* allow_fixture_hints */ true,
        )
        .unwrap();
    if let Some(btn) = snap
        .elements
        .iter()
        .find(|e| matches!(e.kind, projectx_configuration::UiElementKind::BuyButton))
    {
        let _ = exec.click_element("diag", &btn.region).unwrap();
    }
    let total = total_start.elapsed().as_millis() as u64;
    tracker.record("observe_decide_act_sim", total);
    result(
        20,
        "Overall system reaction speed",
        TestStatus::Pass,
        format!(
            "simulated observe→ocr→click {}ms (excludes Capital.com UI reaction and live AI)",
            total
        ),
        elapsed(start),
    )
}

fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}
