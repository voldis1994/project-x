use crate::lock::{InputGuard, InputLock};
use anyhow::{bail, Result};
use projectx_configuration::{ActionType, ProposedAction, Rect};
use serde::{Deserialize, Serialize};
use std::thread;
use std::time::Duration;
use tracing::info;
#[cfg(not(windows))]
use tracing::warn;

pub trait InputBackend: Send {
    fn move_to(&mut self, x: i32, y: i32) -> Result<()>;
    fn click(&mut self, x: i32, y: i32) -> Result<()>;
    fn double_click(&mut self, x: i32, y: i32) -> Result<()>;
    fn type_text(&mut self, text: &str) -> Result<()>;
    fn key_chord(&mut self, keys: &[&str]) -> Result<()>;
    fn scroll(&mut self, delta: i32) -> Result<()>;
    fn name(&self) -> &str;
}

/// Records intended actions without moving the real cursor — used in CI / ANALYSIS dry-run.
#[derive(Default)]
pub struct SimulatedBackend {
    pub log: Vec<String>,
}

impl InputBackend for SimulatedBackend {
    fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        self.log.push(format!("move:{x},{y}"));
        Ok(())
    }
    fn click(&mut self, x: i32, y: i32) -> Result<()> {
        self.log.push(format!("click:{x},{y}"));
        Ok(())
    }
    fn double_click(&mut self, x: i32, y: i32) -> Result<()> {
        self.log.push(format!("dblclick:{x},{y}"));
        Ok(())
    }
    fn type_text(&mut self, text: &str) -> Result<()> {
        self.log.push(format!("type:{text}"));
        Ok(())
    }
    fn key_chord(&mut self, keys: &[&str]) -> Result<()> {
        self.log.push(format!("keys:{}", keys.join("+")));
        Ok(())
    }
    fn scroll(&mut self, delta: i32) -> Result<()> {
        self.log.push(format!("scroll:{delta}"));
        Ok(())
    }
    fn name(&self) -> &str {
        "simulated"
    }
}

#[cfg(windows)]
mod windows_input {
    use super::*;
    use std::mem::size_of;

    pub struct WindowsBackend;

    impl WindowsBackend {
        pub fn new() -> Self {
            Self
        }
    }

    impl InputBackend for WindowsBackend {
        fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
            unsafe {
                if windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y) == 0 {
                    bail!("SetCursorPos failed");
                }
            }
            Ok(())
        }

        fn click(&mut self, x: i32, y: i32) -> Result<()> {
            self.move_to(x, y)?;
            thread::sleep(Duration::from_millis(30));
            send_mouse_flag(windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTDOWN)?;
            send_mouse_flag(windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTUP)?;
            Ok(())
        }

        fn double_click(&mut self, x: i32, y: i32) -> Result<()> {
            self.click(x, y)?;
            thread::sleep(Duration::from_millis(50));
            self.click(x, y)
        }

        fn type_text(&mut self, text: &str) -> Result<()> {
            for ch in text.chars() {
                send_unicode(ch)?;
                thread::sleep(Duration::from_millis(8));
            }
            Ok(())
        }

        fn key_chord(&mut self, keys: &[&str]) -> Result<()> {
            // Minimal: support Escape / Enter / Ctrl+A style via virtual key names.
            for k in keys {
                let vk = map_vk(k);
                key_event(vk, false)?;
            }
            for k in keys.iter().rev() {
                let vk = map_vk(k);
                key_event(vk, true)?;
            }
            Ok(())
        }

        fn scroll(&mut self, delta: i32) -> Result<()> {
            unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::mouse_event(
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_WHEEL,
                    0,
                    0,
                    delta.saturating_mul(120),
                    0,
                );
            }
            Ok(())
        }

        fn name(&self) -> &str {
            "windows"
        }
    }

    fn send_mouse_flag(flag: u32) -> Result<()> {
        unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::mouse_event(flag, 0, 0, 0, 0);
        }
        Ok(())
    }

    fn send_unicode(ch: char) -> Result<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: ch as u16,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &mut input, size_of::<INPUT>() as i32);
            input.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
            SendInput(1, &mut input, size_of::<INPUT>() as i32);
        }
        Ok(())
    }

    fn key_event(vk: u16, up: bool) -> Result<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let flags = if up { KEYEVENTF_KEYUP } else { 0 };
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &mut input, size_of::<INPUT>() as i32);
        }
        Ok(())
    }

    fn map_vk(name: &str) -> u16 {
        match name.to_ascii_lowercase().as_str() {
            "esc" | "escape" => 0x1B,
            "enter" | "return" => 0x0D,
            "tab" => 0x09,
            "ctrl" | "control" => 0x11,
            "alt" => 0x12,
            "shift" => 0x10,
            "a" => 0x41,
            _ => 0x1B,
        }
    }
}

pub struct ExecutionEngine {
    lock: InputLock,
    backend: Box<dyn InputBackend>,
    dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub ok: bool,
    pub detail: String,
    pub backend: String,
}

impl ExecutionEngine {
    pub fn new(dry_run: bool) -> Self {
        let backend: Box<dyn InputBackend> = if dry_run {
            Box::new(SimulatedBackend::default())
        } else {
            #[cfg(windows)]
            {
                Box::new(windows_input::WindowsBackend::new())
            }
            #[cfg(not(windows))]
            {
                warn!("non-Windows host: using simulated input backend");
                Box::new(SimulatedBackend::default())
            }
        };
        Self {
            lock: InputLock::new(),
            backend,
            dry_run,
        }
    }

    pub fn lock(&self) -> &InputLock {
        &self.lock
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn click_element(&mut self, owner: &str, rect: &Rect) -> Result<ExecutionResult> {
        let _guard: InputGuard = self.lock.try_acquire(owner)?;
        let (x, y) = rect.center();
        self.backend.move_to(x, y)?;
        thread::sleep(Duration::from_millis(20));
        self.backend.click(x, y)?;
        Ok(ExecutionResult {
            ok: true,
            detail: format!("clicked {},{}", x, y),
            backend: self.backend.name().into(),
        })
    }

    pub fn type_into_focused(&mut self, owner: &str, text: &str) -> Result<ExecutionResult> {
        let _guard = self.lock.try_acquire(owner)?;
        self.backend.type_text(text)?;
        Ok(ExecutionResult {
            ok: true,
            detail: format!("typed {} chars", text.chars().count()),
            backend: self.backend.name().into(),
        })
    }

    /// Replace the focused Capital.com numeric field (Ctrl+A, type, Enter).
    pub fn replace_focused_value(&mut self, owner: &str, value: &str) -> Result<ExecutionResult> {
        let _guard = self.lock.try_acquire(owner)?;
        self.backend.key_chord(&["ctrl", "a"])?;
        thread::sleep(Duration::from_millis(30));
        self.backend.type_text(value)?;
        thread::sleep(Duration::from_millis(30));
        self.backend.key_chord(&["enter"])?;
        Ok(ExecutionResult {
            ok: true,
            detail: format!("replaced focused value with {value}"),
            backend: self.backend.name().into(),
        })
    }

    pub fn execute_action(
        &mut self,
        owner: &str,
        action: &ProposedAction,
        target: Option<&Rect>,
    ) -> Result<ExecutionResult> {
        match action.action_type {
            ActionType::Wait | ActionType::None | ActionType::ReportBlocked => {
                return Ok(ExecutionResult {
                    ok: true,
                    detail: format!("no-op {:?}", action.action_type),
                    backend: self.backend.name().into(),
                });
            }
            ActionType::RequestUserAuth => {
                return Ok(ExecutionResult {
                    ok: false,
                    detail: "live authorization required".into(),
                    backend: self.backend.name().into(),
                });
            }
            _ => {}
        }

        let Some(rect) = target else {
            bail!("dynamic target rect required for {:?}", action.action_type);
        };

        let result = self.click_element(owner, rect)?;
        if let Some(serde_json::Value::String(text)) = action.params.get("text") {
            let _ = self.type_into_focused(owner, text)?;
        }
        if let Some(serde_json::Value::Number(n)) = action.params.get("value") {
            let _ = self.type_into_focused(owner, &n.to_string())?;
        }
        info!(
            action = ?action.action_type,
            detail = %result.detail,
            "execution completed"
        );
        Ok(result)
    }
}
