//! LVGL port: driver init, PARTIAL display + synchronous flush, pointer
//! indev fed by the CST816S touch driver, and presented/flush statistics.
//!
//! LVGL is driven from exactly one context (the main loop calling
//! [`Port::handler`]); the flush and indev-read callbacks only run inside
//! `lv_timer_handler`, so the display/touch handles they reach through
//! the statics below are never touched concurrently with anything else.
//!
//! Display path: `LvglDriver::init` (lv_init + log bridge + heap-pool
//! application) -> tick callback overridden to `board_uptime_ns` ->
//! `lv_display_create(360, 360)` with two PSRAM draw buffers (360x36
//! RGB565, PARTIAL) registered through `oxivgl-sys`; the flush callback
//! synchronously streams the area via `St77916Display::write_area` and
//! immediately calls `lv_display_flush_ready`.
//!
//! Heap: `lv_conf.h` selects `LV_STDLIB_BUILTIN` (upstream esp32 example
//!口径), and a 512 KiB PSRAM region allocated through esp-alloc's
//! external-memory caps is handed to LVGL via `oxivgl::mem::reserve_pool`
//! before driver init (registered during `LvglDriver::init`).

use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU32, Ordering};

use oxivgl::driver::LvglDriver;
use oxivgl::indev::{PointerIndev, PointerState};
use oxivgl_sys::*;

use crate::board;
use crate::display::{LCD_HEIGHT, LCD_WIDTH, St77916Display};
use crate::touch::Cst816Touch;

/// Draw-buffer rows for PARTIAL mode (360x36 RGB565 per buffer).
pub const DRAW_LINES: usize = 36;
const DRAW_BUF_BYTES: usize = LCD_WIDTH * DRAW_LINES * 2;
/// LVGL heap pool size handed over from PSRAM (matches
/// `LV_MEM_POOL_EXPAND_SIZE` in lv_conf.h).
const LVGL_POOL_BYTES: usize = 512 * 1024;
/// Touch poll interval in the handler (eg pops the same debounce at poll
/// rate; 20 ms keeps the 2-sample release debounce at ~40 ms).
const TOUCH_POLL_MS: u32 = 20;

// ── Flush statistics (written in the flush callback, read by main) ─────

/// Total presented frames (last flush of a refresh), never reset.
static PRESENTED_TOTAL: AtomicU32 = AtomicU32::new(0);
/// Presented frames since the last `take_flush_stats`.
static STAT_PRESENTED: AtomicU32 = AtomicU32::new(0);
/// Accumulated synchronous flush time (µs) since the last take.
static STAT_FLUSH_US: AtomicU32 = AtomicU32::new(0);
/// Accumulated pixel bytes streamed since the last take.
static STAT_BYTES: AtomicU32 = AtomicU32::new(0);
/// Accumulated ≤64 B SPI chunks since the last take.
static STAT_CHUNKS: AtomicU32 = AtomicU32::new(0);

/// The one display handle, reached from the C flush callback.
static mut FLUSH_DISPLAY: Option<*mut St77916Display> = None;

/// Shared pointer state read by LVGL's indev timer (oxivgl PointerIndev).
static TOUCH_STATE: PointerState = PointerState::new();

// ── Tick ─────────────────────────────────────────────────────────────────

/// LVGL tick source: board monotonic uptime in milliseconds.
extern "C" fn tick_ms_cb() -> u32 {
    (board::board_uptime_ns() / 1_000_000) as u32
}

// ── Flush callback ───────────────────────────────────────────────────────

/// Synchronous PARTIAL flush: stream the area to the panel, count stats,
/// then immediately signal readiness (no DMA completion to wait for).
unsafe extern "C" fn flush_cb(
    disp: *mut lv_display_t,
    area: *const lv_area_t,
    px_map: *mut u8,
) {
    let t0_us = board::board_uptime_ns() / 1000;
    if !area.is_null() && !px_map.is_null() {
        // SAFETY: LVGL guarantees `area`/`px_map` valid for the call and
        // `px_map` holds (x2-x1+1) * (y2-y1+1) RGB565 pixels row-major.
        let a = unsafe { &*area };
        let x = a.x1.max(0) as usize;
        let y = a.y1.max(0) as usize;
        let w = (a.x2 - a.x1 + 1).max(0) as usize;
        let h = (a.y2 - a.y1 + 1).max(0) as usize;
        if w > 0 && h > 0 {
            let bytes = w * h * 2;
            // SAFETY: see above; the slice is consumed synchronously by
            // write_area before LVGL reuses the buffer.
            let pixels = unsafe { core::slice::from_raw_parts(px_map, bytes) };
            // SAFETY: FLUSH_DISPLAY is set once in `init` to a leaked
            // handle; the flush callback only runs on the LVGL task.
            let display_ptr = unsafe { FLUSH_DISPLAY };
            if let Some(ptr) = display_ptr {
                // SAFETY: single-task invariant above.
                let display = unsafe { &mut *ptr };
                if let Err(err) = display.write_area(x, y, w, h, pixels) {
                    esp_println::println!(
                        "[WARN][{}] LVGL flush write_area failed: {:?}",
                        module_path!(),
                        err
                    );
                }
            }
            STAT_BYTES.fetch_add(bytes as u32, Ordering::Relaxed);
            // ≤64 B FIFO chunks per row, same arithmetic as eg main.
            let chunks = h * ((w * 2 + 63) / 64);
            STAT_CHUNKS.fetch_add(chunks as u32, Ordering::Relaxed);
        }
    }
    let flush_us = (board::board_uptime_ns() / 1000).saturating_sub(t0_us);
    STAT_FLUSH_US.fetch_add(flush_us as u32, Ordering::Relaxed);
    // A presented frame completes on the last flush of a refresh.
    if unsafe { lv_display_flush_is_last(disp) } {
        PRESENTED_TOTAL.fetch_add(1, Ordering::Relaxed);
        STAT_PRESENTED.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: synchronous transfer above is complete; LVGL requires the
    // ready signal before it can reuse/flip the draw buffer.
    unsafe { lv_display_flush_ready(disp) };
}

// ── PSRAM allocation helper ──────────────────────────────────────────────

/// Allocate `bytes` (16-byte aligned) from PSRAM via esp-alloc's external
/// memory capability and leak it for the process lifetime. Panics on OOM —
/// at boot there is nothing sensible to fall back to.
fn psram_alloc(bytes: usize) -> *mut u8 {
    let layout = core::alloc::Layout::from_size_align(bytes, 16)
        .expect("LVGL port: PSRAM allocation layout invalid");
    // SAFETY: layout is valid (checked above); returned pointer is
    // null-checked below and never aliased afterwards.
    let ptr = unsafe { esp_alloc::HEAP.alloc_caps(esp_alloc::MemoryCapability::External.into(), layout) };
    assert!(!ptr.is_null(), "LVGL port: PSRAM allocation failed");
    ptr
}

// ── Port ─────────────────────────────────────────────────────────────────

/// Owns the LVGL driver token, the pointer indev, and the touch driver.
/// The display handle lives in a `Box` inside `Port`: the heap address is
/// stable across `Port` moves, so the flush callback can reach it through
/// a raw pointer for exactly as long as `Port` lives (the whole boot).
pub struct Port<'d> {
    _driver: LvglDriver,
    _pointer: PointerIndev,
    _display: alloc::boxed::Box<St77916Display>,
    touch: Cst816Touch<'d>,
    touch_down: bool,
    none_streak: u8,
    last_poll_ms: u32,
    released_edge: bool,
}

impl<'d> Port<'d> {
    /// Initialise LVGL and create the 360x360 PARTIAL display + pointer
    /// indev. Must be called once, after `board::init` (heaps registered,
    /// esp_rtos running) and after the log crate has a logger.
    pub fn init(display: St77916Display, touch: Cst816Touch<'d>) -> Self {
        // LVGL heap pool in PSRAM (BUILTIN TLSF backend; see lv_conf.h).
        // Reserved before driver init so `LvglDriver::init` applies it
        // right after lv_init, before the first allocation.
        let pool_ptr = psram_alloc(LVGL_POOL_BYTES);
        // SAFETY: pool region is exclusively owned here, leaked for the
        // process lifetime, and only reinterpreted as MaybeUninit bytes
        // (same layout); TLSF owns it from here on.
        let pool =
            unsafe { core::slice::from_raw_parts_mut(pool_ptr as *mut MaybeUninit<u8>, LVGL_POOL_BYTES) };
        oxivgl::mem::reserve_pool(pool).expect("LVGL port: PSRAM pool reserve failed");

        // lv_init + log bridge + tick (embassy) via the safe driver token;
        // the tick source is then overridden with board uptime below.
        let driver = LvglDriver::init(LCD_WIDTH as i32, LCD_HEIGHT as i32);
        // SAFETY: lv_init() has run (driver token exists); replacing the
        // tick callback before any timer handler runs is the documented
        // lv_tick_set_cb contract.
        unsafe { lv_tick_set_cb(Some(tick_ms_cb)) };

        let mut display = alloc::boxed::Box::new(display);
        // SAFETY: single writer at init; only the LVGL task reads it after.
        // The Box heap address is stable even though `Port` may move.
        unsafe { FLUSH_DISPLAY = Some(display.as_mut() as *mut St77916Display) };

        // PARTIAL draw buffers in PSRAM (CPU-driven flush, no DMA), each
        // 360*36*2 bytes; zeroed so the first flush is deterministic.
        let buf1 = psram_alloc(DRAW_BUF_BYTES);
        let buf2 = psram_alloc(DRAW_BUF_BYTES);
        // SAFETY: freshly allocated, exclusively owned, sized as above.
        unsafe {
            core::ptr::write_bytes(buf1, 0, DRAW_BUF_BYTES);
            core::ptr::write_bytes(buf2, 0, DRAW_BUF_BYTES);
        }

        // SAFETY: lv_init() ran; buffers stay alive (leaked) and are
        // 16-byte aligned (>= LV_DRAW_BUF_ALIGN); disp is non-null
        // (asserted) and the flush callback matches LVGL's signature.
        unsafe {
            let disp = lv_display_create(LCD_WIDTH as i32, LCD_HEIGHT as i32);
            assert!(!disp.is_null(), "lv_display_create returned NULL");
            lv_display_set_color_format(
                disp,
                lv_color_format_t_LV_COLOR_FORMAT_RGB565,
            );
            lv_display_set_buffers(
                disp,
                buf1 as *mut c_void,
                buf2 as *mut c_void,
                DRAW_BUF_BYTES as u32,
                lv_display_render_mode_t_LV_DISPLAY_RENDER_MODE_PARTIAL,
            );
            lv_display_set_flush_cb(disp, Some(flush_cb));
        }

        let pointer = PointerIndev::new(&TOUCH_STATE)
            .expect("LVGL port: pointer indev create failed");

        esp_println::println!(
            "[INFO][{}] LVGL port: display {}x{} PARTIAL buf={}B x2 psram_pool={}B",
            module_path!(),
            LCD_WIDTH,
            LCD_HEIGHT,
            DRAW_BUF_BYTES,
            LVGL_POOL_BYTES
        );

        Self {
            _driver: driver,
            _pointer: pointer,
            _display: display,
            touch,
            touch_down: false,
            none_streak: 0,
            last_poll_ms: u32::MAX,
            released_edge: false,
        }
    }

    /// Poll touch (rate-limited, 2-sample release debounce copied from eg
    /// main), then run one `lv_timer_handler`. Returns LVGL's recommended
    /// delay in ms until the next call (`u32::MAX` = LV_NO_TIMER_READY).
    pub fn handler(&mut self) -> u32 {
        let now_ms = tick_ms_cb();
        if self.last_poll_ms == u32::MAX
            || now_ms.wrapping_sub(self.last_poll_ms) >= TOUCH_POLL_MS
        {
            self.last_poll_ms = now_ms;
            self.poll_touch();
        }
        self._driver.timer_handler()
    }

    /// One CST816S sample -> pointer state, with the eg 2-consecutive-None
    /// release debounce. A confirmed release latches `released_edge` for
    /// [`Self::touch_released_edge`] and releases the point at the last
    /// known coordinates (PointerState keeps them on release).
    fn poll_touch(&mut self) {
        match self.touch.read() {
            Ok(Some(point)) => {
                self.none_streak = 0;
                self.touch_down = true;
                TOUCH_STATE.touch(point.x, point.y);
            }
            Ok(None) => {
                if self.touch_down {
                    self.none_streak += 1;
                    if self.none_streak >= 2 {
                        self.touch_down = false;
                        self.none_streak = 0;
                        TOUCH_STATE.release();
                        self.released_edge = true;
                    }
                }
            }
            Err(_) => {}
        }
    }

    /// Total presented frames since boot (never reset).
    pub fn presented(&self) -> u32 {
        PRESENTED_TOTAL.load(Ordering::Relaxed)
    }

    /// `(presented, flush_us, bytes, chunks)` accumulated since the last
    /// call (each counter is swapped back to zero).
    pub fn take_flush_stats(&self) -> (u32, u32, u32, u32) {
        (
            STAT_PRESENTED.swap(0, Ordering::Relaxed),
            STAT_FLUSH_US.swap(0, Ordering::Relaxed),
            STAT_BYTES.swap(0, Ordering::Relaxed),
            STAT_CHUNKS.swap(0, Ordering::Relaxed),
        )
    }

    /// True exactly once per debounced touch release (consumes the edge).
    pub fn touch_released_edge(&mut self) -> bool {
        let edge = self.released_edge;
        self.released_edge = false;
        edge
    }
}
