#[cfg(windows)]
use anyhow::bail;
use anyhow::{Context, Result};
use image::{ImageBuffer, Rgba, RgbaImage};
use projectx_configuration::CaptureBackend;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tracing::{debug, warn};

#[derive(Debug, Clone)]
pub struct Frame {
    pub image: RgbaImage,
    pub capture_ms: u64,
    pub backend: String,
}

pub trait ScreenCapturer: Send {
    fn capture(&mut self) -> Result<Frame>;
    fn name(&self) -> &str;
}

pub struct CaptureBackendImpl;

impl CaptureBackendImpl {
    pub fn create(
        preferred: CaptureBackend,
        fixture_path: Option<PathBuf>,
    ) -> Result<Box<dyn ScreenCapturer>> {
        match preferred {
            CaptureBackend::Fixture => {
                let path = fixture_path
                    .unwrap_or_else(|| PathBuf::from("tests/fixtures/sample_terminal.png"));
                Ok(Box::new(FixtureCapturer::new(path)?))
            }
            CaptureBackend::Auto => {
                #[cfg(windows)]
                {
                    match WindowsCapturer::new() {
                        Ok(c) => return Ok(Box::new(c)),
                        Err(e) => warn!(error = %e, "Windows capture unavailable, falling back"),
                    }
                }
                if let Some(path) = fixture_path {
                    return Ok(Box::new(FixtureCapturer::new(path)?));
                }
                Ok(Box::new(NullCapturer))
            }
            CaptureBackend::WindowsGraphicsCapture
            | CaptureBackend::DesktopDuplication
            | CaptureBackend::Gdi => {
                #[cfg(windows)]
                {
                    Ok(Box::new(WindowsCapturer::new()?))
                }
                #[cfg(not(windows))]
                {
                    warn!("requested Windows capture backend on non-Windows host");
                    if let Some(path) = fixture_path {
                        return Ok(Box::new(FixtureCapturer::new(path)?));
                    }
                    Ok(Box::new(NullCapturer))
                }
            }
        }
    }
}

pub struct FixtureCapturer {
    path: PathBuf,
    cached: RgbaImage,
}

impl FixtureCapturer {
    pub fn new(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let img = if path.exists() {
            image::open(&path)
                .with_context(|| format!("open fixture {}", path.display()))?
                .to_rgba8()
        } else {
            synthesize_fixture(1280, 720)
        };
        Ok(Self { path, cached: img })
    }
}

impl ScreenCapturer for FixtureCapturer {
    fn capture(&mut self) -> Result<Frame> {
        let start = Instant::now();
        let image = self.cached.clone();
        Ok(Frame {
            image,
            capture_ms: start.elapsed().as_millis() as u64,
            backend: format!("fixture:{}", self.path.display()),
        })
    }

    fn name(&self) -> &str {
        "fixture"
    }
}

struct NullCapturer;

impl ScreenCapturer for NullCapturer {
    fn capture(&mut self) -> Result<Frame> {
        let start = Instant::now();
        Ok(Frame {
            image: synthesize_fixture(1280, 720),
            capture_ms: start.elapsed().as_millis() as u64,
            backend: "null-synthetic".into(),
        })
    }

    fn name(&self) -> &str {
        "null"
    }
}

#[cfg(windows)]
mod windows_capture {
    use super::*;
    use std::ptr;
    use std::sync::Mutex;

    /// Best-effort GDI BitBlt capture. Prefers the Capital.com window when found.
    pub struct WindowsCapturer {
        screen_w: i32,
        screen_h: i32,
        last_hwnd: Mutex<isize>,
    }

    impl WindowsCapturer {
        pub fn new() -> Result<Self> {
            unsafe {
                let hdc = windows_sys::Win32::Graphics::Gdi::GetDC(ptr::null_mut());
                if hdc.is_null() {
                    bail!("GetDC failed");
                }
                let width = windows_sys::Win32::Graphics::Gdi::GetDeviceCaps(
                    hdc,
                    windows_sys::Win32::Graphics::Gdi::HORZRES as i32,
                );
                let height = windows_sys::Win32::Graphics::Gdi::GetDeviceCaps(
                    hdc,
                    windows_sys::Win32::Graphics::Gdi::VERTRES as i32,
                );
                windows_sys::Win32::Graphics::Gdi::ReleaseDC(ptr::null_mut(), hdc);
                if width <= 0 || height <= 0 {
                    bail!("invalid screen size");
                }
                Ok(Self {
                    screen_w: width,
                    screen_h: height,
                    last_hwnd: Mutex::new(0),
                })
            }
        }
    }

    impl ScreenCapturer for WindowsCapturer {
        fn capture(&mut self) -> Result<Frame> {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::Graphics::Gdi::*;

            let start = Instant::now();
            unsafe {
                let hwnd = crate::workspace::find_capital_hwnd()
                    .map(|h| h as windows_sys::Win32::Foundation::HWND)
                    .unwrap_or(ptr::null_mut());
                let (src_dc, width, height, origin_x, origin_y, release_hwnd) = if !hwnd.is_null() {
                    let mut rect = windows_sys::Win32::Foundation::RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
                    let mut tl = windows_sys::Win32::Foundation::POINT {
                        x: rect.left,
                        y: rect.top,
                    };
                    windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut tl);
                    let w = (rect.right - rect.left).max(1);
                    let h = (rect.bottom - rect.top).max(1);
                    if let Ok(mut slot) = self.last_hwnd.lock() {
                        *slot = hwnd as isize;
                    }
                    let dc = GetDC(hwnd);
                    (dc, w, h, tl.x, tl.y, hwnd)
                } else {
                    let dc = GetDC(ptr::null_mut());
                    (dc, self.screen_w, self.screen_h, 0, 0, ptr::null_mut())
                };
                if src_dc.is_null() {
                    bail!("GetDC failed");
                }
                let hdc_mem = CreateCompatibleDC(src_dc);
                let hbmp = CreateCompatibleBitmap(src_dc, width, height);
                let old = SelectObject(hdc_mem, hbmp as _);
                // Window DC BitBlt from (0,0); desktop uses absolute origin already via screen DC.
                let (sx, sy) = if release_hwnd.is_null() {
                    (origin_x, origin_y)
                } else {
                    (0, 0)
                };
                BitBlt(hdc_mem, 0, 0, width, height, src_dc, sx, sy, SRCCOPY);
                let mut bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height, // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [RGBQUAD {
                        rgbBlue: 0,
                        rgbGreen: 0,
                        rgbRed: 0,
                        rgbReserved: 0,
                    }],
                };
                let mut buffer = vec![0u8; (width * height * 4) as usize];
                let got = GetDIBits(
                    hdc_mem,
                    hbmp,
                    0,
                    height as u32,
                    buffer.as_mut_ptr() as *mut _,
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                SelectObject(hdc_mem, old);
                DeleteObject(hbmp as _);
                DeleteDC(hdc_mem);
                ReleaseDC(release_hwnd as HWND, src_dc);
                if got == 0 {
                    bail!("GetDIBits failed");
                }
                // BGRA -> RGBA
                for chunk in buffer.as_chunks_mut::<4>().0 {
                    chunk.swap(0, 2);
                }
                let image =
                    ImageBuffer::<Rgba<u8>, _>::from_raw(width as u32, height as u32, buffer)
                        .context("create image buffer")?;
                let backend = if release_hwnd.is_null() {
                    "gdi-bitblt-screen"
                } else {
                    "gdi-bitblt-capital-window"
                };
                Ok(Frame {
                    image,
                    capture_ms: start.elapsed().as_millis() as u64,
                    backend: backend.into(),
                })
            }
        }

        fn name(&self) -> &str {
            "windows-gdi"
        }
    }
}

#[cfg(windows)]
pub use windows_capture::WindowsCapturer;

/// Synthetic Capital.com-like layout used when no fixture is present.
pub fn synthesize_fixture(width: u32, height: u32) -> RgbaImage {
    let mut img = ImageBuffer::from_pixel(width, height, Rgba([18, 22, 30, 255]));
    // Header bar
    fill_rect(&mut img, 0, 0, width, 48, Rgba([28, 34, 48, 255]));
    // Instrument label area (left)
    fill_rect(&mut img, 16, 12, 120, 24, Rgba([40, 48, 64, 255]));
    draw_text_proxy(&mut img, 24, 16, b"US100", Rgba([240, 240, 240, 255]));
    // DEMO badge
    fill_rect(&mut img, width - 120, 12, 90, 24, Rgba([30, 90, 60, 255]));
    draw_text_proxy(
        &mut img,
        width - 108,
        16,
        b"DEMO",
        Rgba([220, 255, 220, 255]),
    );
    // Chart area
    fill_rect(
        &mut img,
        40,
        70,
        width - 280,
        height - 160,
        Rgba([12, 16, 24, 255]),
    );
    // Synthetic candles
    let chart_x = 60i32;
    let chart_y = 100i32;
    let base = chart_y + 220;
    for i in 0..40 {
        let x = chart_x + i * 18;
        let bull = i % 3 != 0;
        let body = 20 + (i % 7) * 4;
        let color = if bull {
            Rgba([40, 180, 100, 255])
        } else {
            Rgba([200, 70, 70, 255])
        };
        let top = base - body - (i % 5) * 3;
        fill_rect(&mut img, x as u32, top as u32, 10, body as u32, color);
    }
    // Price panel
    fill_rect(&mut img, width - 220, 70, 200, 200, Rgba([24, 30, 42, 255]));
    draw_text_proxy(
        &mut img,
        width - 200,
        90,
        b"21450.5",
        Rgba([255, 255, 255, 255]),
    );
    draw_text_proxy(
        &mut img,
        width - 200,
        120,
        b"21451.0",
        Rgba([80, 220, 120, 255]),
    );
    draw_text_proxy(
        &mut img,
        width - 200,
        150,
        b"21450.0",
        Rgba([220, 90, 90, 255]),
    );
    // BUY / SELL buttons
    fill_rect(&mut img, width - 210, 190, 80, 36, Rgba([30, 140, 70, 255]));
    draw_text_proxy(
        &mut img,
        width - 190,
        200,
        b"BUY",
        Rgba([255, 255, 255, 255]),
    );
    fill_rect(&mut img, width - 120, 190, 80, 36, Rgba([160, 50, 50, 255]));
    draw_text_proxy(
        &mut img,
        width - 100,
        200,
        b"SELL",
        Rgba([255, 255, 255, 255]),
    );

    // Positions panel (used for open_positions detection and ClosePosition button).
    let panel_x: u32 = 40;
    let panel_y: u32 = height.saturating_sub(140);
    let panel_w: u32 = width.saturating_sub(280);
    let panel_h: u32 = 60;
    fill_rect(
        &mut img,
        panel_x,
        panel_y,
        panel_w,
        panel_h,
        Rgba([22, 28, 38, 255]),
    );
    // Large green area to indicate an open BUY-like position row.
    fill_rect(
        &mut img,
        panel_x + panel_w.saturating_mul(2) / 3,
        panel_y + 10,
        panel_w.saturating_div(4),
        panel_h.saturating_sub(20),
        Rgba([80, 220, 120, 255]),
    );
    // Smaller red close button area.
    fill_rect(
        &mut img,
        panel_x + panel_w.saturating_mul(4) / 5,
        panel_y + 16,
        panel_w.saturating_div(8).max(40),
        panel_h.saturating_div(3).max(18),
        Rgba([190, 60, 60, 255]),
    );
    // Balance / equity / pnl
    fill_rect(
        &mut img,
        40,
        height - 70,
        width - 80,
        50,
        Rgba([22, 28, 38, 255]),
    );
    draw_text_proxy(
        &mut img,
        60,
        height - 50,
        b"BAL 10000.00",
        Rgba([220, 220, 220, 255]),
    );
    draw_text_proxy(
        &mut img,
        260,
        height - 50,
        b"EQ 10025.50",
        Rgba([220, 220, 220, 255]),
    );
    draw_text_proxy(
        &mut img,
        460,
        height - 50,
        b"PNL +25.50",
        Rgba([80, 220, 120, 255]),
    );
    draw_text_proxy(
        &mut img,
        680,
        height - 50,
        b"LOT 0.10",
        Rgba([220, 220, 220, 255]),
    );
    draw_text_proxy(&mut img, 860, height - 50, b"5s", Rgba([200, 200, 80, 255]));
    let _ = img;
    debug!(width, height, "synthetic fixture generated");
    img
}

fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: Rgba<u8>) {
    for yy in y..y.saturating_add(h).min(img.height()) {
        for xx in x..x.saturating_add(w).min(img.width()) {
            img.put_pixel(xx, yy, color);
        }
    }
}

/// Tiny 5x7 bitmap font proxy so OCR/fixture tests have glyph-like blobs.
fn draw_text_proxy(img: &mut RgbaImage, x: u32, y: u32, text: &[u8], color: Rgba<u8>) {
    for (i, _) in text.iter().enumerate() {
        let ox = x + (i as u32) * 8;
        fill_rect(img, ox, y, 6, 10, color);
    }
}
