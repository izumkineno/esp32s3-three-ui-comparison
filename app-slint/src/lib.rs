//! Slint dashboard UI for the system-resource monitor.
//!
//! Deliberately decoupled from the mirui `wsesp32-app` crate: this
//! crate owns its own plain [`MonitorData`] snapshot type and the
//! `.slint` layout, so the firmware target can swap UI backends
//! (mirui vs Slint) by only changing which crate it depends on. The
//! target samples the hardware once per second, fills a
//! [`MonitorData`], and calls [`apply`]; the same values are logged
//! to serial by the target (single-source-of-truth, like the mirui
//! dashboard).
//!
//! Construction contract: [`Dashboard::new`] must be called after the
//! target installs its `MinimalSoftwareWindow` platform (see
//! esp_slint's `ui::install_platform` pattern). This crate never
//! touches platform/window handling itself.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::{format, string::String};

use slint::SharedString;

slint::include_modules!();

/// Number of frames on the looping image test page (`frame_01.png`
/// .. `frame_06.png`, indexed by `image-frame` 0..=5).
pub const IMAGE_FRAME_COUNT: i32 = 6;

/// One sampled instant of system resource usage — the plain-data
/// contract between a firmware sampler and this UI. Mirrors the
/// field set of the mirui app's `MonitorSnapshot` by design (same
/// dashboard, two UI backends); kept as a separate type so neither
/// crate depends on the other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

/// Push one snapshot into the dashboard's Slint properties: display
/// strings are formatted here, bar fractions are clamped to `0..=1`
/// (a zero total yields 0.0 rather than NaN).
pub fn apply(ui: &Dashboard, d: &MonitorData) {
    ui.set_uptime_text(SharedString::from(format_uptime(d.uptime_s)));
    ui.set_cpu0_text(SharedString::from(format!("{}%", d.core0_pct)));
    ui.set_cpu0_frac(f32::from(d.core0_pct) / 100.0);
    ui.set_cpu1_text(SharedString::from(format!("{}%", d.core1_pct)));
    ui.set_cpu1_frac(f32::from(d.core1_pct) / 100.0);
    ui.set_heap_text(SharedString::from(format!(
        "{}/{} KiB",
        d.heap_used_kib, d.heap_total_kib
    )));
    ui.set_heap_frac(ratio(d.heap_used_kib, d.heap_total_kib));
    ui.set_psram_text(SharedString::from(format!(
        "{}/{} KiB",
        d.psram_used_kib, d.psram_total_kib
    )));
    ui.set_psram_frac(ratio(d.psram_used_kib, d.psram_total_kib));
    ui.set_flash_text(SharedString::from(format!(
        "{}/{} KiB",
        d.flash_used_kib, d.flash_total_kib
    )));
    ui.set_flash_frac(ratio(d.flash_used_kib, d.flash_total_kib));
    ui.set_fps_text(SharedString::from(format!("{}", d.fps)));
    ui.set_fps_frac((f32::from(d.fps.min(60)) / 60.0).clamp(0.0, 1.0));
    ui.set_frame_ms_text(SharedString::from(if d.fps > 0 {
        format!("{:.1} ms / frame", 1000.0 / f32::from(d.fps))
    } else {
        format!("-- ms / frame")
    }));
}

/// Triangle-wave percentage (0..=100) for complex-page metric row
/// `idx`, driven by the 0..=1000 animation phase (mirrors the
/// embedded-graphics twin's `complex_pct`).
pub fn complex_pct(anim_milli: u16, idx: u16) -> u8 {
    let phase = (u32::from(anim_milli.min(1000)) + u32::from(idx) * 250) % 1000;
    if phase < 500 {
        (phase / 5) as u8
    } else {
        ((1000 - phase) / 5) as u8
    }
}

/// Push one per-frame animation instant into the complex-page
/// properties (header counter + 4 metric rows). Called every loop
/// iteration in high-refresh mode when the complex page is shown.
pub fn apply_complex(ui: &Dashboard, anim_milli: u16, fps: u16) {
    let anim = anim_milli.min(1000);
    ui.set_complex_right_text(SharedString::from(format!("F{anim} FPS{fps}")));
    let pcts: [u8; 4] = [
        complex_pct(anim, 0),
        complex_pct(anim, 1),
        complex_pct(anim, 2),
        complex_pct(anim, 3),
    ];
    ui.set_c0_text(SharedString::from(format!("{}%", pcts[0])));
    ui.set_c0_frac(f32::from(pcts[0]) / 100.0);
    ui.set_c1_text(SharedString::from(format!("{}%", pcts[1])));
    ui.set_c1_frac(f32::from(pcts[1]) / 100.0);
    ui.set_c2_text(SharedString::from(format!("{}%", pcts[2])));
    ui.set_c2_frac(f32::from(pcts[2]) / 100.0);
    ui.set_c3_text(SharedString::from(format!("{}%", pcts[3])));
    ui.set_c3_frac(f32::from(pcts[3]) / 100.0);
}

/// Advance the looping image-test frame index, wrapping `5 -> 0`.
pub fn next_image_frame(frame: i32) -> i32 {
    (frame + 1).rem_euclid(IMAGE_FRAME_COUNT)
}

fn ratio(used: u32, total: u32) -> f32 {
    if total == 0 {
        0.0
    } else {
        (used as f32 / total as f32).clamp(0.0, 1.0)
    }
}

/// Split uptime seconds into `(hours, minutes, seconds)` for an
/// `h:mm:ss` clock (ASCII, built-in font safe).
pub(crate) fn split_uptime(uptime_s: u64) -> (u64, u64, u64) {
    let h = uptime_s / 3600;
    let m = (uptime_s / 60) % 60;
    let s = uptime_s % 60;
    (h, m, s)
}

/// Format uptime as `h:mm:ss` (hours unpadded, can exceed 24).
pub fn format_uptime(uptime_s: u64) -> String {
    let (h, m, s) = split_uptime(uptime_s);
    format!("{h}:{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::{
        complex_pct, format_uptime, next_image_frame, ratio, split_uptime, IMAGE_FRAME_COUNT,
    };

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
    fn ratio_clamps_and_guards_zero_total() {
        assert_eq!(ratio(0, 0), 0.0);
        assert_eq!(ratio(50, 100), 0.5);
        assert_eq!(ratio(150, 100), 1.0);
        assert_eq!(ratio(0, 100), 0.0);
    }

    #[test]
    fn complex_pct_is_triangle_wave() {
        assert_eq!(complex_pct(0, 0), 0);
        assert_eq!(complex_pct(250, 0), 50);
        assert_eq!(complex_pct(500, 0), 100);
        assert_eq!(complex_pct(750, 0), 50);
        assert_eq!(complex_pct(0, 1), 50);
        assert_eq!(complex_pct(0, 4), 0);
    }

    #[test]
    fn next_image_frame_cycles_zero_to_five() {
        let mut frame = 0;
        for expected in 1..IMAGE_FRAME_COUNT {
            frame = next_image_frame(frame);
            assert_eq!(frame, expected);
        }
        assert_eq!(next_image_frame(IMAGE_FRAME_COUNT - 1), 0);
        assert_eq!(next_image_frame(-1), 0);
    }
}
