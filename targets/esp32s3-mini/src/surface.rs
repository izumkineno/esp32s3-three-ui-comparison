//! Tier-2 mirui `Surface` + `FramebufferAccess` for the ESP32-S3 board.
//!
//! Hardware dependencies: ST77916 QSPI panel (`display`), CST816S touch
//! (`touch`), LEDC backlight (`backlight`), and one PSRAM framebuffer
//! allocated from the esp-alloc PSRAM heap. The surface owns all four;
//! `board.rs` constructs them and passes them to [`BoardSurface::new`].
//!
//! Framebuffer (single-buffer, plan Option A1): 360x360 RGB565 =
//! 259,200 B, 32 B-aligned, allocated via `alloc_zeroed` + `Layout`
//! ONLY — an `AlignedFb` is never constructed by value
//! (`AlignedFb([0; 259200])` on the stack would smash it, plan §4.6f).
//! At this size first-fit lands it in External (PSRAM) regardless of
//! heap registration order; boot asserts pin alignment + the
//! `free_caps(External)` drop band [FB_LEN, FB_LEN + 4 KiB]. The buffer
//! is intentionally leaked for the process lifetime.
//!
//! Single-buffer rationale: `buffer_count() == 1` makes mirui's
//! `mirror_buffers` a no-op and the software renderer draws dirty
//! rects straight into this buffer (`persistence() == Persistent`).
//! The dashboard repaints ~1 Hz in small rects over a blocking,
//! vsync-less transport, so the theoretical mid-flush tear is
//! accepted in exchange for halving framebuffer PSRAM (259,200 B).
//!
//! Cache-coherence invariant (plan §4.2 / Step 5): v1 transport is
//! CPU-driven blocking SPI with NO DMA channel, so the CPU reads
//! cache-coherent memory directly and no Clean D-Cache is required. If
//! the async-DMA follow-up (plan B2, trigger: measured `full_est` >
//! 50 ms) is ever adopted, `begin_flush` must Clean D-Cache over the
//! dirty rect and wait for the previous transfer before starting DMA
//! (mirui porting.md D-Cache rules).
//!
//! Porting notes (migration): this module is the mirui-facing seam —
//! `Surface`/`FramebufferAccess` impls, the `poll_event`
//! read-once-per-drain machine, PointerUp->backlight cycling, and the
//! `FLUSH_MS`/`FLUSH_ERR` instrumentation. Swapping a panel/touch
//! *controller* touches this file as well as the driver file: the
//! concrete `St77916Display`/`Cst816Touch`/`Backlight` fields on
//! `BoardSurface`, the `BoardSurface::new` constructor parameters, and
//! the `flush` (`display.write_window`) / `poll_event` (`touch.read()`
//! + `backlight.cycle()`) call sites. Swapping the transport to DMA
//! starts at `begin_flush`/`flush` here.
//!
//! Firmware-target policy (not shared `app/` behaviour): PointerUp ->
//! backlight-cycle (in `poll_event`) and the round-panel safe-area
//! insets (`safe_area_insets`) are this target's policy. The desktop
//! target has no tap-to-cycle policy; when a second panel size
//! arrives, parameterize the insets instead of hard-coding them here.

use alloc::alloc::{alloc_zeroed, Layout};
use alloc::vec::Vec;

use esp_hal::time::Instant;
use mirui::{
    core::cache::InspectCaches,
    render::{
        texture::{ColorFormat, Texture},
        RenderError,
    },
    surface::{
        BackbufferPersistence, DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy,
        SafeAreaInsets, Surface,
    },
    types::{Fixed, PhysicalRect},
};

use crate::{
    backlight::Backlight,
    display::{self, St77916Display},
    touch::{map_touch_sample, Cst816Touch},
};

const PHYS_W: u16 = display::LCD_WIDTH as u16;
const PHYS_H: u16 = display::LCD_HEIGHT as u16;
/// Bottom button strip (the HIGH REFRESH button row in the dashboard):
/// releases landing at or below this y belong to the button and must
/// not also cycle the backlight. Mirrors the Slint target's zone guard.
const BUTTON_ZONE_Y0: u16 = 272;

/// One framebuffer: 360*360*2 = 259,200 bytes, RGB565Swapped.
pub const FB_LEN: usize = display::LCD_WIDTH * display::LCD_HEIGHT * 2;

/// Full-frame chunk count used to scale a measured rect flush time into
/// the `full_est` B2-trigger estimate (plan Step 3 instrumentation:
/// `full_est` = rect time * 4050 / rect chunks; a scaled extrapolation,
/// not a measured full-frame time).
const FULL_FRAME_CHUNKS: u64 = 4050;

const FLUSH_LOG_INTERVAL_US: u64 = 1_000_000;

#[repr(C, align(32))]
struct AlignedFb(pub [u8; FB_LEN]);

/// Allocates one zeroed, 32 B-aligned framebuffer from the heap
/// (PSRAM by size; see module docs). Never constructs `AlignedFb` by
/// value. The allocation is intentionally never freed.
///
/// # Safety (internal)
/// `alloc_zeroed` returns unique, zeroed storage valid for `layout`
/// (or null); the returned `&'static mut` is the sole accessor and
/// lives for the process lifetime.
fn alloc_framebuffer() -> &'static mut AlignedFb {
    let layout = Layout::from_size_align(FB_LEN, 32).expect("SURFACE: framebuffer layout");
    let ptr = unsafe { alloc_zeroed(layout) };
    assert!(
        !ptr.is_null(),
        "SURFACE: framebuffer alloc_zeroed returned null (PSRAM heap registered before surface?)"
    );
    assert_eq!(ptr as usize % 32, 0, "SURFACE: framebuffer not 32B aligned");
    unsafe { &mut *(ptr as *mut AlignedFb) }
}

/// Tier-2 board surface: single PSRAM framebuffer presented through
/// the blocking QSPI display, polled CST816S touch in, LEDC backlight
/// cycled on touch release.
pub struct BoardSurface {
    display: St77916Display,
    touch: Cst816Touch<'static>,
    backlight: Backlight<'static>,
    buffer: &'static mut AlignedFb,
    pending_events: [Option<InputEvent>; 8],
    event_head: usize,
    event_len: usize,
    was_touching: bool,
    drain_exhausted: bool,
    /// Last contact coordinates, reused for the PointerUp event coords
    /// (a no-touch `read()` carries no coordinates).
    last_x: u16,
    last_y: u16,
    /// `board_uptime` micros of the last `FLUSH_MS` log line (1 s throttle).
    last_flush_log_us: u64,
    /// Idle-drain counter for the every-16th failsafe touch poll.
    idle_polls: u32,
}

impl BoardSurface {
    /// Allocates the one PSRAM framebuffer (+ placement assert) and
    /// logs the one-time `SURFACE buffer_count=1` boot line. Backlight
    /// is already at its 100 % init duty (tier 0, `backlight::init`), so
    /// the first tap cycles 100 % -> 50 %.
    ///
    /// Heap totals must have been captured before this call (board.rs
    /// does, pre-allocation) so the drop-band assert below measures
    /// exactly this allocation.
    pub fn new(
        display: St77916Display,
        touch: Cst816Touch<'static>,
        backlight: Backlight<'static>,
    ) -> Self {
        let external_before =
            esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into());
        let fb = alloc_framebuffer();
        let external_after =
            esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into());
        let drop = external_before.saturating_sub(external_after);
        assert!(
            (FB_LEN..=FB_LEN + 4096).contains(&drop),
            "SURFACE: framebuffer placement drop {} outside [{}..={}] (PSRAM heap?)",
            drop,
            FB_LEN,
            FB_LEN + 4096
        );
        esp_println::println!(
            "[INFO][{}] SURFACE buffer_count=1 fb_len={} align=32 psram_drop={}",
            module_path!(),
            FB_LEN,
            drop
        );

        Self {
            display,
            touch,
            backlight,
            buffer: fb,
            pending_events: [const { None }; 8],
            event_head: 0,
            event_len: 0,
            was_touching: false,
            drain_exhausted: false,
            last_x: 0,
            last_y: 0,
            last_flush_log_us: 0,
            idle_polls: 0,
        }
    }

    /// Queues one input event (ring drops when full; by construction at
    /// most one event is queued per drain, so the ring never fills).
    /// Pattern from mirui porting.md `push_input`.
    fn push_input(&mut self, event: InputEvent) {
        // Ring-full is unreachable by construction (at most one event
        // queued per drain; see `poll_event`), so a full ring in debug
        // builds is a programming error worth surfacing; release builds
        // keep the documented drop rather than overwriting queued input.
        debug_assert!(
            self.event_len < self.pending_events.len(),
            "SURFACE: push_input ring full (unreachable by construction)"
        );
        if self.event_len < self.pending_events.len() {
            let slot = (self.event_head + self.event_len) % self.pending_events.len();
            self.pending_events[slot] = Some(event);
            self.event_len += 1;
        }
    }

    /// Pops the oldest queued event, if any (no hardware access).
    fn pop_input(&mut self) -> Option<InputEvent> {
        if self.event_len == 0 {
            return None;
        }
        let event = self.pending_events[self.event_head].take();
        self.event_head = (self.event_head + 1) % self.pending_events.len();
        self.event_len -= 1;
        event
    }
}

impl InspectCaches for BoardSurface {}

impl Surface for BoardSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo {
            width: PHYS_W,
            height: PHYS_H,
            scale: Fixed::ONE,
            format: ColorFormat::RGB565Swapped,
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        (u32::from(PHYS_W), u32::from(PHYS_H))
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        // Round-panel safe area (plan Step 3).
        SafeAreaInsets {
            top: Fixed::from_int(12),
            right: Fixed::ZERO,
            bottom: Fixed::from_int(12),
            left: Fixed::ZERO,
        }
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        // Blocking CPU-driven transport: no outstanding transfer to wait
        // for, and no DMA => no D-Cache Clean either (see module docs
        // for the invariant the future B2 DMA path must add here).
        Ok(())
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if area.is_empty() {
            return Ok(());
        }

        let fb = &self.buffer.0;
        let t0 = Instant::now();
        let result = self.display.write_window(area, fb);
        let dt_us = Instant::now().duration_since_epoch().as_micros()
            - t0.duration_since_epoch().as_micros();

        match result {
            Ok(()) => {
                // FLUSH_MS instrumentation (plan Step 3): at most one
                // aggregate line per second. `full_est` scales this
                // rect's measured time by FULL_FRAME_CHUNKS / chunks.
                let now_us = t0.duration_since_epoch().as_micros();
                if now_us >= self.last_flush_log_us + FLUSH_LOG_INTERVAL_US {
                    self.last_flush_log_us = now_us;
                    let chunks = (area.height() as u64) * ((area.width() as u64 * 2 + 63) / 64);
                    let full_est_us = dt_us.saturating_mul(FULL_FRAME_CHUNKS) / chunks.max(1);
                    esp_println::println!(
                        "FLUSH_MS last={}ms full_est={}ms chunks={}",
                        dt_us / 1000,
                        full_est_us / 1000,
                        chunks
                    );
                }
                Ok(())
            }
            Err(e) => {
                // Never swallowed silently: a silent retry loop would be
                // indistinguishable from a byte-order fault (plan §4.1).
                // `PhysicalRect` has no `byte_len()` (mirui
                // types/physical_rect.rs); RGB565 bytes = w*h*2.
                let byte_len = area.width() as usize * area.height() as usize * 2;
                esp_println::println!(
                    "[WARN][{}] FLUSH_ERR area={:?} len={} err={:?}",
                    module_path!(),
                    area,
                    byte_len,
                    e
                );
                Err(RenderError::BackendFailure)
            }
        }
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        // Single buffer: the frame is already in place when `flush`
        // returns (mirui's mirror step is a no-op at count 1), so
        // there is no presentation swap to do here.
        Ok(())
    }

    fn abort_flush(&mut self) {
        // Blocking transport: nothing in flight to release. Already
        // written pixels are not rolled back; the App retains the dirty
        // rect and retries next frame.
    }

    /// Reset-on-`None` read-once-per-drain machine (plan Step 3 / §9;
    /// the host drains `poll_event` to `None` in a loop and the trait
    /// has no drain-begin hook, so the `None` return is the only
    /// drain-boundary signal):
    /// (a) ring non-empty -> pop, return one event (no HW access);
    /// (b) ring empty + `drain_exhausted == false` -> set it true,
    ///     exactly one CST816 I2C read + edge-detect, queue the event
    ///     (if any) and return the first queued event — or, if the read
    ///     queued nothing (idle no-touch, or I2C `Err`), clear the flag
    ///     (clear-on-no-event) and return `None`. On `Err` the flag was
    ///     still set true for the attempt, `was_touching` is held
    ///     unchanged (no false PointerUp / spurious brightness cycle),
    ///     and nothing is queued, then clear-on-no-event applies.
    /// (b) is gated: when idle (not `was_touching`, TP_INT not asserted)
    /// only every 16th drain performs the hardware read; other drains
    /// return `None` immediately (input-phase cost without I2C).
    /// (c) ring empty + `drain_exhausted == true` -> clear, return
    ///     `None` (host stops draining this step).
    /// The flag is cleared ONLY on a `None`-returning call ((b) no-event
    /// or (c)), so the next drain's first call reads hardware again:
    /// <= 1 HW read per drain, always terminates in `None`, one idle
    /// sample per idle drain.
    fn poll_event(&mut self) -> Option<InputEvent> {
        // (a) Ring non-empty: pop without touching hardware.
        if self.event_len > 0 {
            return self.pop_input();
        }

        // (c) Ring empty and exhausted: end this drain.
        if self.drain_exhausted {
            self.drain_exhausted = false;
            return None;
        }

        // (b) Exactly one hardware read for this drain.
        self.drain_exhausted = true;
        // Interrupt/decimation gate: skip the I2C sample on idle drains
        // unless TP_INT asserts, a finger is already down, or the
        // every-16th-drain failsafe poll fires (covers short INT pulses
        // missed between drains).
        self.idle_polls = self.idle_polls.wrapping_add(1);
        if !self.was_touching
            && self.idle_polls % 16 != 0
            && !self.touch.interrupt_asserted()
        {
            self.drain_exhausted = false;
            return None;
        }
        match self.touch.read() {
            Ok(sample) => {
                let (touching, x, y) = match sample {
                    Some(point) => {
                        self.last_x = point.x;
                        self.last_y = point.y;
                        (true, point.x, point.y)
                    }
                    None => (false, self.last_x, self.last_y),
                };
                match map_touch_sample(touching, self.was_touching, i32::from(x), i32::from(y)) {
                    Some(event) => {
                        let is_up = matches!(event, InputEvent::PointerUp { .. });
                        self.push_input(event);
                        self.was_touching = touching;
                        if is_up && self.last_y < BUTTON_ZONE_Y0 {
                            // Release edge outside the button strip:
                            // cycle backlight 100->50->20 (one duty log
                            // line inside `cycle`).
                            self.backlight.cycle();
                        }
                        self.pop_input()
                    }
                    None => {
                        self.was_touching = touching;
                        self.drain_exhausted = false;
                        None
                    }
                }
            }
            Err(e) => {
                // Hold `was_touching`, queue nothing; clear-on-no-event.
                esp_println::println!(
                    "[WARN][{}] TOUCH: read failed: {:?} (was_touching held)",
                    module_path!(),
                    e
                );
                self.drain_exhausted = false;
                None
            }
        }
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }

    fn buffer_count(&self) -> usize {
        1
    }
}

impl FramebufferAccess for BoardSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buffer.0,
            PHYS_W,
            PHYS_H,
            ColorFormat::RGB565Swapped,
        )
        .expect("static buffer matches PHYS_W * PHYS_H * 2")
    }

    fn all_buffers(&mut self) -> Vec<Texture<'_>> {
        // Single-buffer surface: mirui guards `mirror_buffers` with
        // `buffer_count() <= 1` (render/factory.rs) and never calls
        // this; return the one buffer for trait completeness.
        alloc::vec![Texture::new(
            &mut self.buffer.0,
            PHYS_W,
            PHYS_H,
            ColorFormat::RGB565Swapped,
        )
        .expect("static buffer matches PHYS_W * PHYS_H * 2")]
    }
}
