use anyhow::Result;
use projectx_core::Orchestrator;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .with_writer(std::io::stderr)
        .init();
    let orch = Orchestrator::bootstrap()?;
    let report = orch.run_headless_diagnostics()?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
