//! The window's caption on Windows 11: DWM paints the title bar in CRAM's ground, ink and hairline instead of the
//! system's. Older Windows ignores these attributes and keeps its dark frame, so a refusal is not an error.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};

/// The ground under the UI.
const GROUND: COLORREF = rgb(6, 8, 12);
/// The primary ink.
const INK: COLORREF = rgb(236, 240, 246);
/// The hairline (rgba(214, 224, 240, .09)) over the ground, as DWM wants an opaque colour.
const HAIRLINE: COLORREF = rgb(25, 27, 33);

/// A `COLORREF` is `0x00BBGGRR`.
const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | g << 8 | b << 16)
}

/// Colours the caption of `window`.
pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let hwnd = window.hwnd()?;
    set(hwnd, DWMWA_CAPTION_COLOR, GROUND);
    set(hwnd, DWMWA_TEXT_COLOR, INK);
    set(hwnd, DWMWA_BORDER_COLOR, HAIRLINE);
    Ok(())
}

fn set(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, color: COLORREF) {
    // SAFETY: `hwnd` is the live window, and the pointer is to a `COLORREF` that outlives the call, of the size given.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const color).cast(), size_of::<COLORREF>() as u32) };
}
