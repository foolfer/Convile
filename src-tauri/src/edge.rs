//! The "edge sensor": watches the mouse and, when the user drags something to
//! the right edge of the screen, slides in the (transparent) drop panel under
//! the cursor. Normally the panel window is hidden, so Convile never covers
//! scrollbars or anything else at the screen edge.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Width of the drop panel, in logical pixels.
pub const PANEL_W: f64 = 420.0;
/// Size of the result toast, in logical pixels.
pub const TOAST_W: f64 = 420.0;
pub const TOAST_H: f64 = 150.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Window hidden, waiting for a drag to reach the edge.
    Hidden,
    /// Panel shown because something is being dragged at the edge.
    Armed,
    /// Converting, or showing a result: the watcher leaves the window alone.
    Busy,
}

static MODE: Mutex<Mode> = Mutex::new(Mode::Hidden);

pub fn mode() -> Mode {
    *MODE.lock().unwrap()
}

pub fn set_mode(m: Mode) {
    *MODE.lock().unwrap() = m;
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Shows the drop panel along the right edge of the monitor under `(x, y)`.
pub fn show_panel(app: &AppHandle, x: f64, y: f64) {
    let Some(win) = main_window(app) else { return };
    let monitor = app
        .monitor_from_point(x, y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(mon) = monitor else { return };

    let scale = mon.scale_factor();
    let work = mon.work_area();
    let right = mon.position().x + mon.size().width as i32;
    let w = (PANEL_W * scale).round() as u32;

    let _ = win.set_size(PhysicalSize::new(w, work.size.height));
    let _ = win.set_position(PhysicalPosition::new(right - w as i32, work.position.y));
    let _ = win.set_always_on_top(true);
    let _ = win.show();
    let _ = app.emit("panel-armed", ());
}

/// Shrinks the window to a toast at the right edge, vertically centred on
/// `center_y` (CSS pixels inside the current window), or on the screen centre.
pub fn show_toast(app: &AppHandle, center_y: Option<f64>) {
    let Some(win) = main_window(app) else { return };
    let mon = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(mon) = mon else { return };

    let scale = mon.scale_factor();
    let work = mon.work_area();
    let right = mon.position().x + mon.size().width as i32;
    let w = (TOAST_W * scale).round() as u32;
    let h = (TOAST_H * scale).round() as u32;

    let top = work.position.y;
    let bottom = top + work.size.height as i32;
    let cy = match (center_y, win.outer_position()) {
        (Some(cy), Ok(pos)) => pos.y + (cy * scale).round() as i32,
        _ => top + work.size.height as i32 / 2,
    };
    let y = (cy - h as i32 / 2).clamp(top, (bottom - h as i32).max(top));

    let _ = win.set_size(PhysicalSize::new(w, h));
    let _ = win.set_position(PhysicalPosition::new(right - w as i32, y));
    let _ = win.set_always_on_top(true);
    let _ = win.show();
}

pub fn hide(app: &AppHandle) {
    set_mode(Mode::Hidden);
    if let Some(win) = main_window(app) {
        let _ = win.hide();
    }
    let _ = app.emit("panel-hidden", ());
}

/// Starts the background thread that watches for drags reaching the edge.
pub fn start_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut was_down = false;
        // Only drags that *started* away from the edge count, so clicking a
        // scrollbar that sits at the edge never pops the panel up.
        let mut pressed_away = false;
        let mut released_at: Option<Instant> = None;

        loop {
            std::thread::sleep(Duration::from_millis(16));
            let Some(m) = platform::sample() else { continue };

            if m.down && !was_down {
                pressed_away = m.dist_to_edge > 48;
            }
            was_down = m.down;

            match mode() {
                Mode::Hidden => {
                    if m.down && pressed_away && m.dist_to_edge <= 2 && m.outermost {
                        set_mode(Mode::Armed);
                        released_at = None;
                        show_panel(&app, m.x as f64, m.y as f64);
                    }
                }
                Mode::Armed => {
                    if m.down {
                        released_at = None;
                    } else {
                        // Give a drop the chance to start a conversion
                        // (which switches us to Busy) before hiding.
                        let t = *released_at.get_or_insert_with(Instant::now);
                        if t.elapsed() > Duration::from_millis(700) && mode() == Mode::Armed {
                            hide(&app);
                        }
                    }
                }
                Mode::Busy => {}
            }
        }
    });
}

pub struct MouseSample {
    pub x: i32,
    pub y: i32,
    /// Either mouse button is held (Explorer allows right-button drags too).
    pub down: bool,
    /// Physical pixels between the cursor and the right edge of its monitor.
    pub dist_to_edge: i32,
    /// No other monitor continues to the right of this edge.
    pub outermost: bool,
}

#[cfg(windows)]
mod platform {
    use super::MouseSample;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTONULL,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    pub fn sample() -> Option<MouseSample> {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) == 0 {
                return None;
            }
            let down = (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0;

            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) == 0 {
                return None;
            }
            let right = info.rcMonitor.right - 1;
            let beyond = POINT { x: right + 2, y: pt.y };
            let outermost = MonitorFromPoint(beyond, MONITOR_DEFAULTTONULL).is_null();

            Some(MouseSample {
                x: pt.x,
                y: pt.y,
                down,
                dist_to_edge: right - pt.x,
                outermost,
            })
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::MouseSample;

    /// The edge sensor is Windows-only; elsewhere the panel never appears.
    pub fn sample() -> Option<MouseSample> {
        None
    }
}
