use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use projectx_configuration::{ensure_dirs, ProjectPaths, Settings, APP_NAME};
use projectx_core::Orchestrator;
use std::fs::OpenOptions;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "projectx", about = APP_NAME)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the fullscreen control panel and CORE.
    Run,
    /// Run built-in diagnostics suite.
    Diagnostics,
    /// Print resolved paths and settings summary.
    Doctor,
    /// Initialize directories and default settings without starting.
    Init,
    /// Open the agent's dedicated Capital.com DEMO/LIVE browser workspace.
    OpenWorkspace,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let cmd = cli.command.unwrap_or(Commands::Run);

    // TUI owns the terminal — never write tracing to stderr during `run`,
    // or Windows CMD/Terminal garbles the panel and keys look dead.
    match &cmd {
        Commands::Run => init_file_logging()?,
        _ => {
            tracing_subscriber::fmt()
                .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse()?))
                .with_writer(std::io::stderr)
                .init();
        }
    }

    match cmd {
        Commands::Init => {
            let paths = ProjectPaths::discover()?;
            ensure_dirs(&paths)?;
            let settings = Settings::load_or_create(&paths)?;
            println!("Initialized {}", paths.root.display());
            println!("settings: {}", paths.settings_file().display());
            println!("database: {}", paths.database_file().display());
            println!("model_id: {}", settings.ai.model_id);
            Ok(())
        }
        Commands::Doctor => {
            let paths = ProjectPaths::discover()?;
            ensure_dirs(&paths)?;
            let settings = Settings::load_or_create(&paths)?;
            println!("{APP_NAME}");
            println!("root={}", paths.root.display());
            println!("os={}", std::env::consts::OS);
            println!("arch={}", std::env::consts::ARCH);
            println!("instrument={}", settings.instrument);
            println!("lot_size={}", settings.lot_size);
            println!("breakout_points={:?}", settings.scalping.breakout_points);
            println!("model_id={}", settings.ai.model_id);
            match projectx_reasoning::find_model(&settings.ai)? {
                Some(m) => println!("model_found={} ({})", m.path.display(), m.source),
                None => {
                    println!("model_found=NO");
                    println!("hint=run FETCH_MODEL.bat or place OpenVINO export under models\\Qwen3-VL-8B-Instruct-int4-ov");
                    println!("url=https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov");
                    for loc in projectx_reasoning::searched_locations(&settings.ai) {
                        println!("searched={loc}");
                    }
                }
            }
            Ok(())
        }
        Commands::Diagnostics => {
            let orch = Orchestrator::bootstrap()?;
            let report = orch.run_headless_diagnostics()?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            let fail = report
                .tests
                .iter()
                .any(|t| t.status == projectx_configuration::TestStatus::Fail);
            if fail {
                std::process::exit(1);
            }
            Ok(())
        }
        Commands::OpenWorkspace => {
            let paths = ProjectPaths::discover()?;
            ensure_dirs(&paths)?;
            let settings = Settings::load_or_create(&paths)?;
            let mode = match settings.work_mode {
                projectx_configuration::WorkModeSetting::Live => {
                    projectx_configuration::WorkMode::Live
                }
                projectx_configuration::WorkModeSetting::Demo => {
                    projectx_configuration::WorkMode::Demo
                }
                projectx_configuration::WorkModeSetting::Analysis => {
                    projectx_configuration::WorkMode::Analysis
                }
            };
            let launch =
                projectx_vision::ensure_capital_workspace_ex(&paths, &settings, mode, true)?;
            println!("browser={}", launch.browser);
            println!("profile={}", launch.profile_dir.display());
            println!("url={}", launch.url);
            println!("already_open={}", launch.already_open);
            println!("Look for a new Edge/Chrome window titled Capital.com");
            Ok(())
        }
        Commands::Run => {
            let orch = Orchestrator::bootstrap()?;
            if let Ok(pid) = write_pid(orch.paths()) {
                tracing::info!(pid, "wrote pid file");
            }
            tracing::info!("TUI starting — logs go to logs/projectx.log (not the panel)");
            let result = orch.run();
            let _ = std::fs::remove_file(orch.paths().pid_file());
            result
        }
    }
}

fn init_file_logging() -> Result<()> {
    let paths = ProjectPaths::discover().unwrap_or_else(|_| ProjectPaths::from_root(".".into()));
    let _ = ensure_dirs(&paths);
    let log_path = paths.logs_dir.join("projectx.log");
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("open log {}", log_path.display()))?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse()?))
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .init();
    Ok(())
}

fn write_pid(paths: &ProjectPaths) -> Result<u32> {
    ensure_dirs(paths)?;
    let pid = std::process::id();
    std::fs::write(paths.pid_file(), pid.to_string())?;
    Ok(pid)
}
