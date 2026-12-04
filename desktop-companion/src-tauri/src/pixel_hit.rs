//! Per-pixel hit testing for the transparent pet window.
//!
//! `set_ignore_cursor_events(true)` makes the whole window a ghost: useful as an
//! escape hatch, but it also hides the character. The other way to let clicks
//! through the transparent margin without replacing the window is to answer
//! `WM_NCHITTEST` with `HTTRANSPARENT` for points the app knows are empty. The
//! OS then routes that click to the window below while the WebView keeps
//! painting normally.
//!
//! The knowledge comes from the frontend: it reads the rendered alpha channel
//! (plus the rectangles of the opaque UI chrome) a few times per second and
//! sends a packed bit mask here. Rust only maps a client point into that mask;
//! it never touches the scene, the bones or the renderer.
//!
//! Everything fails open. If the mask is missing, stale or malformed, the
//! window stays clickable, because an unclickable pet is worse than a click that
//! lands on a transparent corner.

#![allow(non_snake_case)]

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub type Hwnd = isize;

const WM_NCHITTEST: u32 = 0x0084;
const GWLP_WNDPROC: i32 = -4;
const HTTRANSPARENT: isize = -1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: isize, hwnd: Hwnd, message: u32, w: usize, l: isize) -> isize;
    fn DefWindowProcW(hwnd: Hwnd, message: u32, w: usize, l: isize) -> isize;
    fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> i32;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
}

/// A rectangle in normalised window coordinates (`0..=1`).
///
/// Normalised rather than pixels so a DPI change or a mode switch does not
/// require a new message from the frontend before the mask is useful again.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct HitRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitMaskPayload {
    pub width: u32,
    pub height: u32,
    /// Packed bits, row-major, least-significant bit first, as lowercase hex.
    pub bits: String,
    #[serde(default)]
    pub rects: Vec<HitRect>,
}

#[derive(Clone, Debug)]
struct HitMask {
    width: u32,
    height: u32,
    bits: Vec<u8>,
    rects: Vec<HitRect>,
}

impl HitMask {
    fn from_payload(payload: HitMaskPayload) -> Result<Self, String> {
        if payload.width == 0 || payload.height == 0 || payload.width > 1024 || payload.height > 1024
        {
            return Err("hit mask dimensions are invalid".into());
        }
        let expected = ((payload.width as usize * payload.height as usize) + 7) / 8;
        let bits = decode_hex(&payload.bits)?;
        if bits.len() != expected {
            return Err(format!(
                "hit mask has {} bytes, expected {expected}",
                bits.len()
            ));
        }
        Ok(Self {
            width: payload.width,
            height: payload.height,
            bits,
            rects: payload.rects,
        })
    }

    /// `nx`/`ny` are client coordinates divided by the client size.
    fn hits(&self, nx: f32, ny: f32) -> bool {
        if !(0.0..1.0).contains(&nx) || !(0.0..1.0).contains(&ny) {
            return false;
        }
        for rect in &self.rects {
            if nx >= rect.x0 && nx <= rect.x1 && ny >= rect.y0 && ny <= rect.y1 {
                return true;
            }
        }
        let x = ((nx * self.width as f32) as usize).min(self.width as usize - 1);
        let y = ((ny * self.height as f32) as usize).min(self.height as usize - 1);
        let index = y * self.width as usize + x;
        self.bits[index / 8] & (1 << (index % 8)) != 0
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("hit mask hex has an odd length".into());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let high = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| "hit mask hex is not hexadecimal".to_string())?;
        let low = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| "hit mask hex is not hexadecimal".to_string())?;
        out.push(((high << 4) | low) as u8);
    }
    Ok(out)
}

static OLD_PROC: AtomicIsize = AtomicIsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static MASK: Mutex<Option<HitMask>> = Mutex::new(None);

/// Install the subclass. Must run on the window's owning thread.
pub fn install(hwnd: Hwnd) {
    if hwnd == 0 || INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hit_proc as *const () as isize) };
    OLD_PROC.store(previous, Ordering::SeqCst);
}

/// Remove the subclass and restore the original window procedure.
pub fn uninstall(hwnd: Hwnd) {
    if hwnd == 0 || !INSTALLED.swap(false, Ordering::SeqCst) {
        return;
    }
    let previous = OLD_PROC.swap(0, Ordering::SeqCst);
    if previous != 0 {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, previous);
        }
    }
}

pub fn set_enabled(hwnd: Hwnd, enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    if enabled {
        install(hwnd);
    } else {
        uninstall(hwnd);
    }
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

pub fn set_mask(payload: HitMaskPayload) -> Result<(), String> {
    let mask = HitMask::from_payload(payload)?;
    if let Ok(mut guard) = MASK.lock() {
        *guard = Some(mask);
    }
    Ok(())
}

pub fn clear_mask() {
    if let Ok(mut guard) = MASK.lock() {
        *guard = None;
    }
}

/// True when a fresh mask has been received. Exposed so acceptance runs can
/// wait for the first frame instead of racing the frontend.
pub fn has_mask() -> bool {
    MASK.lock().map(|guard| guard.is_some()).unwrap_or(false)
}

/// The answer for one client point, or `None` when the mask is unusable.
pub fn client_hit(hwnd: Hwnd, x: i32, y: i32) -> Option<bool> {
    let mut rect = Rect::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return None;
    }
    let nx = (x - rect.left) as f32 / width as f32;
    let ny = (y - rect.top) as f32 / height as f32;
    let guard = MASK.lock().ok()?;
    guard.as_ref().map(|mask| mask.hits(nx, ny))
}

unsafe extern "system" fn hit_proc(hwnd: Hwnd, message: u32, w: usize, l: isize) -> isize {
    if message == WM_NCHITTEST && ENABLED.load(Ordering::SeqCst) {
        let mut point = Point {
            x: (l & 0xffff) as i16 as i32,
            y: ((l >> 16) & 0xffff) as i16 as i32,
        };
        if ScreenToClient(hwnd, &mut point) != 0 {
            if client_hit(hwnd, point.x, point.y) == Some(false) {
                return HTTRANSPARENT;
            }
        }
    }

    let previous = OLD_PROC.load(Ordering::SeqCst);
    if previous != 0 {
        CallWindowProcW(previous, hwnd, message, w, l)
    } else {
        DefWindowProcW(hwnd, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask() -> HitMask {
        // 4×4, only the centre 2×2 block is solid.
        HitMask::from_payload(HitMaskPayload {
            width: 4,
            height: 4,
            bits: "6006".into(),
            rects: vec![HitRect {
                x0: 0.0,
                y0: 0.9,
                x1: 1.0,
                y1: 1.0,
            }],
        })
        .unwrap()
    }

    #[test]
    fn transparent_corners_miss_and_the_character_hits() {
        let mask = mask();
        assert!(!mask.hits(0.02, 0.02));
        assert!(mask.hits(0.5, 0.5));
    }

    #[test]
    fn normalised_ui_rectangles_are_always_hit() {
        let mask = mask();
        assert!(mask.hits(0.5, 0.95));
    }

    #[test]
    fn a_mask_with_the_wrong_length_is_rejected() {
        let error = HitMask::from_payload(HitMaskPayload {
            width: 4,
            height: 4,
            bits: "00".into(),
            rects: Vec::new(),
        })
        .unwrap_err();
        assert!(error.contains("expected"));
    }

    #[test]
    fn out_of_bounds_points_miss() {
        let mask = mask();
        assert!(!mask.hits(-0.1, 0.5));
        assert!(!mask.hits(1.0, 0.5));
    }
}
