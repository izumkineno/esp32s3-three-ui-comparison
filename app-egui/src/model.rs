//! Platform-neutral monitor data, page state and display formatting
//! for the embedded-gui UI twin.
//!
//! Mirrors the fields of the mirui `MonitorSnapshot`, the Slint
//! `MonitorData` and the embedded-graphics twin's `MonitorData` by
//! design (same dashboard, four UI backends); kept as a separate type
//! so the UI crates stay decoupled.

use alloc::{format, string::String};

/// One sampled instant of system resource usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonitorData {
    pub core0_pct: u8,
    pub core1_pct: u8,
    pub heap_used_kib: u32,
    pub heap_total_kib: u32,
    pub psram_used_kib: u32,
    pub psram_total_kib: u32,
    pub flash_used_kib: u32,
    pub flash_total_kib: u32,
    pub uptime_s: u64,
    pub fps: u16,
}

/// Single-view page indices (embedded-gui rebuilds the widget tree per
/// page, like the ui1 state machine).
pub const PAGE_DASHBOARD: u8 = 0;
pub const PAGE_BAR: u8 = 1;
pub const PAGE_RING: u8 = 2;
pub const PAGE_COMPLEX: u8 = 3;
pub const PAGE_IMAGE: u8 = 4;

/// Boot page. For per-page benchmark captures, flip this constant,
/// rebuild and reflash (same procedure as app-mirui-core).
pub const BOOT_PAGE: u8 = PAGE_DASHBOARD;

/// Next test page in the bar -> ring -> complex -> image -> bar cycle
/// (dashboard enters the cycle at bar).
pub fn next_test_page(page: u8) -> u8 {
    match page {
        PAGE_BAR => PAGE_RING,
        PAGE_RING => PAGE_COMPLEX,
        PAGE_COMPLEX => PAGE_IMAGE,
        _ => PAGE_BAR,
    }
}

/// Left footer button label: names the next test page to open.
pub fn mode_button_label(page: u8) -> &'static str {
    match page {
        PAGE_DASHBOARD => "FPS TEST",
        PAGE_BAR => "RING TEST",
        PAGE_RING => "COMPLEX",
        PAGE_COMPLEX => "IMAGE TEST",
        _ => "BAR TEST",
    }
}

/// Split uptime seconds into `(hours, minutes, seconds)` for `h:mm:ss`.
pub fn split_uptime(uptime_s: u64) -> (u64, u64, u64) {
    (uptime_s / 3600, (uptime_s / 60) % 60, uptime_s % 60)
}

/// Format uptime as `h:mm:ss` (hours unpadded, can exceed 24).
pub fn format_uptime(uptime_s: u64) -> String {
    let (h, m, s) = split_uptime(uptime_s);
    format!("{h}:{m:02}:{s:02}")
}

/// Format the frame time line shown on the FPS test pages.
///
/// Integer-only rounding to one decimal (`1000 / fps`): avoids pulling
/// float formatting into the no_std firmware image.
pub fn format_frame_ms(fps: u16) -> String {
    if fps == 0 {
        String::from("-- ms / frame")
    } else {
        let tenths = (10_000u32 + u32::from(fps) / 2) / u32::from(fps);
        format!("{}.{} ms / frame", tenths / 10, tenths % 10)
    }
}

/// Fill width in pixels out of `total_px` for `used / total`, clamped
/// to `0..=total_px`; a zero total yields 0 rather than a panic.
pub fn ratio_px(used: u32, total: u32, total_px: u16) -> u16 {
    if total == 0 {
        0
    } else {
        let px = u64::from(used) * u64::from(total_px) / u64::from(total);
        px.min(u64::from(total_px)) as u16
    }
}

/// Fill width in pixels for a percentage clamped to 0..=100.
pub fn pct_px(pct: u8, total_px: u16) -> u16 {
    let pct = u32::from(pct.min(100));
    (pct * u32::from(total_px) / 100) as u16
}

/// Fill width in pixels for the FPS bar: `min(fps, 60) / 60`.
pub fn fps_px(fps: u16, total_px: u16) -> u16 {
    let fps = u32::from(fps.min(60));
    (fps * u32::from(total_px) / 60) as u16
}

/// Triangle-wave percentage (0..=100) for complex-page metric row
/// `idx`, driven by the 0..=1000 animation phase.
pub fn complex_pct(anim_milli: u16, idx: u16) -> u8 {
    let phase = (u32::from(anim_milli.min(1000)) + u32::from(idx) * 250) % 1000;
    if phase < 500 {
        (phase / 5) as u8
    } else {
        ((1000 - phase) / 5) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_helpers() {
        assert_eq!(format_uptime(0), "0:00:00");
        assert_eq!(format_uptime(3661), "1:01:01");
        assert_eq!(format_frame_ms(0), "-- ms / frame");
        assert_eq!(format_frame_ms(60), "16.7 ms / frame");
        assert_eq!(ratio_px(1, 0, 256), 0);
        assert_eq!(pct_px(150, 256), 256);
        assert_eq!(fps_px(120, 256), 256);
        assert_eq!(complex_pct(0, 0), 0);
        assert_eq!(complex_pct(250, 0), 50);
        assert_eq!(next_test_page(PAGE_DASHBOARD), PAGE_BAR);
        assert_eq!(next_test_page(PAGE_IMAGE), PAGE_BAR);
    }
}
