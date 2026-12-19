//! Optional render-operation counters for the bar-test benchmark.
//!
//! Compiled only with the `diag` feature (the firmware target forwards
//! its own `diag` feature here). Counters are swapped/reset by the
//! target's `[EGDIAG]` log line; default firmware builds compile these
//! hooks out entirely.

use core::sync::atomic::{AtomicU32, Ordering};

/// Counters sampled by the firmware between log windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiagSnapshot {
    pub fill_solid_calls: u32,
    pub fill_solid_empty: u32,
    pub fill_solid_pixels: u32,
    pub draw_iter_calls: u32,
    pub draw_iter_pixels: u32,
    pub text_calls: u32,
    pub scaled_glyphs: u32,
    pub scaled_cells: u32,
    pub scaled_runs: u32,
    pub render_rects: u32,
    /// Render section timings, summed in microseconds per window.
    pub clear_us: u32,
    pub bar_label_us: u32,
    pub bar_scaled_us: u32,
    pub bar_frame_text_us: u32,
    pub bar_draw_us: u32,
    pub footer_us: u32,
}

static FILL_SOLID_CALLS: AtomicU32 = AtomicU32::new(0);
static FILL_SOLID_EMPTY: AtomicU32 = AtomicU32::new(0);
static FILL_SOLID_PIXELS: AtomicU32 = AtomicU32::new(0);
static DRAW_ITER_CALLS: AtomicU32 = AtomicU32::new(0);
static DRAW_ITER_PIXELS: AtomicU32 = AtomicU32::new(0);
static TEXT_CALLS: AtomicU32 = AtomicU32::new(0);
static SCALED_GLYPHS: AtomicU32 = AtomicU32::new(0);
static SCALED_CELLS: AtomicU32 = AtomicU32::new(0);
static SCALED_RUNS: AtomicU32 = AtomicU32::new(0);
static RENDER_RECTS: AtomicU32 = AtomicU32::new(0);
static CLEAR_US: AtomicU32 = AtomicU32::new(0);
static BAR_LABEL_US: AtomicU32 = AtomicU32::new(0);
static BAR_SCALED_US: AtomicU32 = AtomicU32::new(0);
static BAR_FRAME_TEXT_US: AtomicU32 = AtomicU32::new(0);
static BAR_DRAW_US: AtomicU32 = AtomicU32::new(0);
static FOOTER_US: AtomicU32 = AtomicU32::new(0);

/// Installed by the firmware target so section timers can read the
/// board microsecond clock without adding a HAL dependency to app-eg.
static CLOCK_US: AtomicU32 = AtomicU32::new(0);

pub fn set_clock_us(clock: fn() -> u64) {
    CLOCK_US.store(clock as usize as u32, Ordering::Relaxed);
}

#[inline]
pub(crate) fn now_us() -> u64 {
    let raw = CLOCK_US.load(Ordering::Relaxed);
    if raw == 0 {
        return 0;
    }
    // Function pointers fit in u32 on the 32-bit firmware target. Host
    // tests never install a clock, so this branch is unreachable there.
    let clock: fn() -> u64 = unsafe { core::mem::transmute(raw as usize) };
    clock()
}

pub(crate) fn add_clear_us(us: u64) {
    CLEAR_US.fetch_add(us as u32, Ordering::Relaxed);
}

pub(crate) fn add_bar_step_us(label_us: u64, scaled_us: u64, frame_us: u64, bar_us: u64) {
    BAR_LABEL_US.fetch_add(label_us as u32, Ordering::Relaxed);
    BAR_SCALED_US.fetch_add(scaled_us as u32, Ordering::Relaxed);
    BAR_FRAME_TEXT_US.fetch_add(frame_us as u32, Ordering::Relaxed);
    BAR_DRAW_US.fetch_add(bar_us as u32, Ordering::Relaxed);
}

pub(crate) fn add_footer_us(us: u64) {
    FOOTER_US.fetch_add(us as u32, Ordering::Relaxed);
}

pub(crate) fn record_fill_solid(pixels: u32, empty: bool) {
    FILL_SOLID_CALLS.fetch_add(1, Ordering::Relaxed);
    if empty {
        FILL_SOLID_EMPTY.fetch_add(1, Ordering::Relaxed);
    } else {
        FILL_SOLID_PIXELS.fetch_add(pixels, Ordering::Relaxed);
    }
}

pub(crate) fn record_draw_iter(calls: u32, pixels: u32) {
    DRAW_ITER_CALLS.fetch_add(calls, Ordering::Relaxed);
    DRAW_ITER_PIXELS.fetch_add(pixels, Ordering::Relaxed);
}

pub(crate) fn record_text_call() {
    TEXT_CALLS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn record_scaled(glyphs: u32, cells: u32, runs: u32) {
    SCALED_GLYPHS.fetch_add(glyphs, Ordering::Relaxed);
    SCALED_CELLS.fetch_add(cells, Ordering::Relaxed);
    SCALED_RUNS.fetch_add(runs, Ordering::Relaxed);
}

pub(crate) fn record_render_rect() {
    RENDER_RECTS.fetch_add(1, Ordering::Relaxed);
}

/// Read and reset all counters.
pub fn take() -> DiagSnapshot {
    DiagSnapshot {
        fill_solid_calls: FILL_SOLID_CALLS.swap(0, Ordering::Relaxed),
        fill_solid_empty: FILL_SOLID_EMPTY.swap(0, Ordering::Relaxed),
        fill_solid_pixels: FILL_SOLID_PIXELS.swap(0, Ordering::Relaxed),
        draw_iter_calls: DRAW_ITER_CALLS.swap(0, Ordering::Relaxed),
        draw_iter_pixels: DRAW_ITER_PIXELS.swap(0, Ordering::Relaxed),
        text_calls: TEXT_CALLS.swap(0, Ordering::Relaxed),
        scaled_glyphs: SCALED_GLYPHS.swap(0, Ordering::Relaxed),
        scaled_cells: SCALED_CELLS.swap(0, Ordering::Relaxed),
        scaled_runs: SCALED_RUNS.swap(0, Ordering::Relaxed),
        render_rects: RENDER_RECTS.swap(0, Ordering::Relaxed),
        clear_us: CLEAR_US.swap(0, Ordering::Relaxed),
        bar_label_us: BAR_LABEL_US.swap(0, Ordering::Relaxed),
        bar_scaled_us: BAR_SCALED_US.swap(0, Ordering::Relaxed),
        bar_frame_text_us: BAR_FRAME_TEXT_US.swap(0, Ordering::Relaxed),
        bar_draw_us: BAR_DRAW_US.swap(0, Ordering::Relaxed),
        footer_us: FOOTER_US.swap(0, Ordering::Relaxed),
    }
}
