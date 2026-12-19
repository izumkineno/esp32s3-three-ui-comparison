//! Platform-neutral monitor data and display formatting for the
//! embedded-graphics UI twin.

use alloc::{format, string::String};

/// One sampled instant of system resource usage.
///
/// Mirrors the fields of the mirui `MonitorSnapshot` and the Slint
/// `MonitorData` by design (same dashboard, three UI backends); kept as
/// a separate type so the UI crates stay decoupled.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_uptime() {
        assert_eq!(split_uptime(0), (0, 0, 0));
        assert_eq!(split_uptime(59), (0, 0, 59));
        assert_eq!(split_uptime(60), (0, 1, 0));
        assert_eq!(split_uptime(3661), (1, 1, 1));
        assert_eq!(split_uptime(86399), (23, 59, 59));
        assert_eq!(split_uptime(90061), (25, 1, 1));
    }

    #[test]
    fn formats_uptime_h_mm_ss() {
        assert_eq!(format_uptime(0), "0:00:00");
        assert_eq!(format_uptime(3661), "1:01:01");
        assert_eq!(format_uptime(36000), "10:00:00");
    }

    #[test]
    fn formats_frame_ms() {
        assert_eq!(format_frame_ms(0), "-- ms / frame");
        assert_eq!(format_frame_ms(40), "25.0 ms / frame");
        assert_eq!(format_frame_ms(155), "6.5 ms / frame");
        assert_eq!(format_frame_ms(1000), "1.0 ms / frame");
    }

    #[test]
    fn bars_clamp_and_guard_zero_total() {
        assert_eq!(ratio_px(0, 0, 256), 0);
        assert_eq!(ratio_px(50, 100, 256), 128);
        assert_eq!(ratio_px(150, 100, 256), 256);
        assert_eq!(pct_px(0, 256), 0);
        assert_eq!(pct_px(50, 256), 128);
        assert_eq!(pct_px(150, 256), 256);
        assert_eq!(fps_px(0, 256), 0);
        assert_eq!(fps_px(30, 256), 128);
        assert_eq!(fps_px(100, 256), 256);
    }
}
