//! Shared UI for the wsesp32-rs system-resource-monitor demo, rendered
//! with `embedded-graphics` 0.8 into a 360x360 RGB565 framebuffer.
//!
//! Decoupled triple of the mirui `wsesp32-app` and Slint
//! `wsesp32-app-slint` crates: owns its [`MonitorData`] snapshot type,
//! the dashboard and the bar/ring/complex/image FPS test pages, plus the
//! dirty-rect and touch-hit logic the target needs. No HAL/ESP/Slint/mirui
//! types.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod model;
mod ui;

#[cfg(feature = "diag")]
pub mod diag;

pub use model::{
    format_frame_ms, format_uptime, fps_px, pct_px, ratio_px, split_uptime, MonitorData,
};
pub use ui::{
    apply_button, dirty_rects, hit_button, render, render_rect, render_rect_with_cache,
    render_with_cache, DirtyRects, FrameCache, PixelRect, Scene, UiButton, UiState, BUTTON_ZONE_Y0,
    FULL_FRAME, IMAGE_RECT, IMAGE_SIZE, IMAGE_X, IMAGE_Y, LCD_HEIGHT, LCD_WIDTH,
};
