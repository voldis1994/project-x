//! Agent-owned Capital.com workspace window.
//!
//! PROJECT X opens and uses a dedicated browser profile under `data/browser-profile/…`
//! so the agent has its own DEMO/LIVE window and does not hijack the user's personal browser.

use anyhow::{bail, Context, Result};
use projectx_configuration::{ProjectPaths, Settings, WorkMode};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tracing::{info, warn};

static LAST_LAUNCH: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub struct WorkspaceLaunch {
    pub browser: String,
    pub profile_dir: PathBuf,
    pub url: String,
    pub already_open: bool,
}

/// True when a visible Capital.com-like window is already present (Windows only).
pub fn capital_window_open() -> bool {
    #[cfg(windows)]
    {
        find_capital_hwnd().is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Ensure the agent's Capital.com workspace window exists; open it if missing.
pub fn ensure_capital_workspace(
    paths: &ProjectPaths,
    settings: &Settings,
    mode: WorkMode,
) -> Result<WorkspaceLaunch> {
    if !settings.workspace.auto_open_capital {
        bail!("workspace.auto_open_capital is disabled in settings");
    }

    let profile_dir = paths.browser_profile_dir(&settings.workspace.profile_dirname);
    fs::create_dir_all(&profile_dir)
        .with_context(|| format!("create browser profile {}", profile_dir.display()))?;

    // Marker file so the profile is identifiable on disk.
    let marker = profile_dir.join("PROJECTX_WORKSPACE.txt");
    if !marker.exists() {
        fs::write(
            &marker,
            format!(
                "PROJECT X Capital.com workspace\nmarker={}\nDo not use this profile for personal browsing.\n",
                settings.workspace.window_marker
            ),
        )?;
    }

    if capital_window_open() {
        info!("Capital.com workspace window already open");
        return Ok(WorkspaceLaunch {
            browser: "existing".into(),
            profile_dir,
            url: url_for_mode(settings, mode).to_string(),
            already_open: true,
        });
    }

    // Avoid spawning a new browser every recovery tick.
    if let Ok(guard) = LAST_LAUNCH.lock() {
        if let Some(t) = *guard {
            if t.elapsed() < Duration::from_secs(20) {
                return Ok(WorkspaceLaunch {
                    browser: "pending".into(),
                    profile_dir,
                    url: url_for_mode(settings, mode).to_string(),
                    already_open: false,
                });
            }
        }
    }

    let url = url_for_mode(settings, mode).to_string();
    let browser = resolve_browser(&settings.workspace.browser)?;
    launch_browser(
        &browser,
        &profile_dir,
        &url,
        &settings.workspace.window_marker,
    )?;
    if let Ok(mut guard) = LAST_LAUNCH.lock() {
        *guard = Some(Instant::now());
    }

    // Wait briefly for the window to appear.
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if capital_window_open() {
            info!(%browser, %url, "Capital.com workspace window opened");
            return Ok(WorkspaceLaunch {
                browser,
                profile_dir,
                url,
                already_open: false,
            });
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    warn!("browser launched but Capital.com window not detected yet — login may be required");
    Ok(WorkspaceLaunch {
        browser,
        profile_dir,
        url,
        already_open: false,
    })
}

fn url_for_mode(settings: &Settings, mode: WorkMode) -> &str {
    match mode {
        WorkMode::Live => settings.workspace.live_url.as_str(),
        _ => settings.workspace.demo_url.as_str(),
    }
}

fn resolve_browser(preference: &str) -> Result<String> {
    let pref = preference.to_ascii_lowercase();
    let candidates: Vec<&str> = match pref.as_str() {
        "msedge" | "edge" => vec!["msedge"],
        "chrome" => vec!["chrome", "google-chrome", "google-chrome-stable"],
        "brave" => vec!["brave", "brave-browser"],
        _ => vec![
            "msedge",
            "chrome",
            "google-chrome",
            "brave",
            "brave-browser",
        ],
    };

    #[cfg(windows)]
    {
        for name in &candidates {
            if which_windows(name).is_some() {
                return Ok((*name).to_string());
            }
        }
        // Common absolute paths.
        let program_files =
            std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let program_files_x86 =
            std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let abs = [
            PathBuf::from(&program_files).join(r"Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(&program_files_x86).join(r"Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(&program_files).join(r"Google\Chrome\Application\chrome.exe"),
            PathBuf::from(&local).join(r"Google\Chrome\Application\chrome.exe"),
            PathBuf::from(&program_files)
                .join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ];
        for p in abs {
            if p.exists() {
                return Ok(p.to_string_lossy().to_string());
            }
        }
        bail!("no Edge/Chrome/Brave found — install a browser for the agent workspace");
    }

    #[cfg(not(windows))]
    {
        for name in &candidates {
            if Command::new("which")
                .arg(name)
                .output()
                .ok()
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                return Ok((*name).to_string());
            }
        }
        bail!("no supported browser found on this host");
    }
}

#[cfg(windows)]
fn which_windows(name: &str) -> Option<PathBuf> {
    let output = Command::new("where.exe").arg(name).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(PathBuf::from(line))
    }
}

fn launch_browser(browser: &str, profile_dir: &Path, url: &str, marker: &str) -> Result<()> {
    let profile = profile_dir.to_string_lossy().to_string();
    // --app gives a dedicated window; dedicated --user-data-dir is the agent firm workspace.
    let mut cmd = Command::new(browser);
    cmd.arg(format!("--user-data-dir={profile}"))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-session-crashed-bubble")
        .arg(format!("--app={url}"))
        .arg(format!("--projectx-workspace={marker}"));

    info!(%browser, %url, profile = %profile, "launching agent Capital.com workspace");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        const DETACHED_PROCESS: u32 = 0x00000008;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    }
    cmd.spawn()
        .with_context(|| format!("spawn browser {browser}"))?;
    Ok(())
}

#[cfg(windows)]
pub(crate) fn find_capital_hwnd() -> Option<isize> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsWindowVisible,
    };

    let mut found: windows_sys::Win32::Foundation::HWND = ptr::null_mut();
    unsafe extern "system" fn enum_proc(
        hwnd: windows_sys::Win32::Foundation::HWND,
        lparam: LPARAM,
    ) -> windows_sys::Win32::Foundation::BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
        let hit = title.contains("capital.com")
            || title.contains("capital com")
            || (title.contains("capital") && title.contains("trading"))
            || (title.contains("platform") && title.contains("capital"))
            || title.contains("project-x-capital")
            || title.contains("project x");
        if hit {
            let out = lparam as *mut windows_sys::Win32::Foundation::HWND;
            *out = hwnd;
            return 0;
        }
        1
    }
    unsafe {
        EnumWindows(Some(enum_proc), &mut found as *mut _ as LPARAM);
    }
    if found.is_null() {
        None
    } else {
        Some(found as isize)
    }
}
