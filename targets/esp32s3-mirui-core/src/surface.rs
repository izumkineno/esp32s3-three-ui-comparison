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
//! Flush path is a compile-time split (2026-12-20): `flush-shadow`
//! builds (boot-bar tests) always take the S3 shadow-diff scan in
//! its own `#[inline(never)]` function (`flush_scan`) — a second
//! PSRAM buffer (`shadow`) retains the last successfully flushed
//! bytes, gated by per-64B-block validity bits (`shadow_valid`);
//! `flush` memcmps the rect against it and writes only the changed
//! bbox when that suffices. All other builds push mirui's dirty
//! rect directly (`flush_direct`): measured scan+copy cost
//! ~7.9 ms/101 KiB while every large frame pushed full-area anyway
//! (IMAGE 24.23 -> 16.46 ms, COMPLEX 33.50 -> 25.27, RING
//! 18.70 -> 16.71; BAR pure-scan 1.302 ms vs pure-direct 1.47 ms).
//! Runtime selection between the paths (area threshold, page
//! flag, split functions with corrected IRAM patterns,
//! tail-ordered direct symbols) measured BAR at 1.62-1.76 ms
//! across six structures — a both-path binary
//! loses the pure-scan layout — so the split stays compile-time,
//! per test build. The shadow is updated ONLY after a successful
//! write; there is no fullscreen-clear hook on this surface: a
//! clear is drawn into the framebuffer by the renderer and reaches
//! `flush` as dirty rects.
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
/// Framebuffer row stride in bytes (RGB565, 2 B/px; mirrors the
/// `row_stride` walk in `display::write_window`).
const ROW_STRIDE_BYTES: usize = display::LCD_WIDTH * 2;

/// Diff-scan block size in bytes: `display.rs` streams rows in
/// <= 64 B SPI chunks (`SPI_CHUNK_BYTES`, the esp-hal FIFO limit);
/// the S3 scan compares the pushed rect in the same 64 B
/// granularity (absolute row blocks, so validity survives rects
/// pushed at different origins).
const SCAN_CHUNK_BYTES: usize = 64;

/// 64 B blocks per framebuffer row (720 B -> 11 full blocks + one
/// trailing 16 B block).
const BLOCKS_PER_ROW: usize =
    (ROW_STRIDE_BYTES + SCAN_CHUNK_BYTES - 1) / SCAN_CHUNK_BYTES;

/// `shadow_valid` storage: one bit per scan block,
/// ceil(12 * 360 / 64) = 68 words = 544 B, PSRAM in `new`.
const SHADOW_VALID_WORDS: usize =
    (BLOCKS_PER_ROW * display::LCD_HEIGHT + 63) / 64;
const SHADOW_VALID_BYTES: usize = SHADOW_VALID_WORDS * 8;

/// Byte range `[lo, hi)` of scan block `k` within a framebuffer row
/// (the last block is the short 16 B tail).
fn block_range(k: usize) -> (usize, usize) {
    let lo = k * SCAN_CHUNK_BYTES;
    (lo, (lo + SCAN_CHUNK_BYTES).min(ROW_STRIDE_BYTES))
}

/// Per-rect 64 B chunk count as pushed by `display::write_window`:
/// per row, ceil(row bytes / 64). Used for the `FLUSH_MS` scanned /
/// pushed accounting and the `full_est` scaling denominator.
fn rect_chunks(area: PhysicalRect) -> u64 {
    (area.height() as u64) * ((area.width() as u64 * 2 + 63) / 64)
}

/// Full-frame chunk count used to scale a measured scanned-area
/// flush time into the `full_est` B2-trigger estimate (plan Step 3
/// instrumentation: `full_est` = write time * 4050 / scanned
/// chunks; a scaled extrapolation, not a measured full-frame time).
const FULL_FRAME_CHUNKS: u64 = 4050;

const FLUSH_LOG_INTERVAL_US: u64 = 1_000_000;

#[repr(C, align(32))]
struct AlignedFb(pub [u8; FB_LEN]);

/// Allocates one zeroed, 32 B-aligned `FB_LEN` block from the heap
/// (PSRAM by size; see module docs). Never constructs `AlignedFb`
/// by value. The allocation is intentionally never freed.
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
/// Allocates the zeroed `shadow_valid` bitset from PSRAM via
/// `alloc_caps(External)` — at 544 B a plain `alloc_zeroed` could
/// land in internal DRAM (same forced-External pattern as the ui1
/// digit backing in `main.rs`). All bits clear at boot: every
/// scan block starts invalid, so the first flush touching a block
/// always writes it. Intentionally never freed.
///
/// # Safety (internal)
/// As `alloc_framebuffer`: unique, zeroed storage valid for
/// `layout` (or null); the returned `&'static mut` is the sole
/// accessor and lives for the process lifetime.
fn alloc_shadow_valid() -> &'static mut [u64; SHADOW_VALID_WORDS] {
    let layout =
        Layout::from_size_align(SHADOW_VALID_BYTES, 32).expect("SURFACE: shadow-valid layout");
    let ptr = unsafe {
        esp_alloc::HEAP.alloc_caps(esp_alloc::MemoryCapability::External.into(), layout)
    };
    assert!(
        !ptr.is_null(),
        "SURFACE: shadow-valid alloc_caps returned null (PSRAM heap registered before surface?)"
    );
    assert_eq!(ptr as usize % 32, 0, "SURFACE: shadow-valid not 32B aligned");
    unsafe { &mut *(ptr as *mut [u64; SHADOW_VALID_WORDS]) }
}

/// Tier-2 board surface: single PSRAM framebuffer presented through
/// the blocking QSPI display, polled CST816S touch in, LEDC backlight
/// cycled on touch release.
pub struct BoardSurface {
    display: St77916Display,
    touch: Cst816Touch<'static>,
    backlight: Backlight<'static>,
    buffer: &'static mut AlignedFb,
    /// S3 shadow: PSRAM copy of the last successfully flushed
    /// bytes (259,200 B, same allocation pattern as `buffer`).
    /// Only scan-path (small) flushes read/write it; direct-push
    /// areas invalidate their blocks instead of copying.
    shadow: &'static mut AlignedFb,
    /// Per-scan-block validity bits for `shadow` (bit
    /// `row * BLOCKS_PER_ROW + k`); clear = the block's shadow
    /// bytes are unknown/stale, so the block counts as changed.
    shadow_valid: &'static mut [u64; SHADOW_VALID_WORDS],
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
    /// Allocates the PSRAM framebuffer, S3 shadow buffer, and
    /// shadow-valid bitset (each with its placement assert) and
    /// logs the one-time `SURFACE buffer_count=1` boot line.
    /// Backlight is already at its 100 % init duty (tier 0,
    /// `backlight::init`), so the first tap cycles 100 % -> 50 %.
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

        // S3 shadow + validity bits, measured/asserted separately
        // so the framebuffer drop-band assert/log above stay
        // byte-identical and every PSRAM placement is pinned on
        // its own (a shadow landing in internal DRAM fails loudly
        // here instead of silently never matching the panel).
        let shadow_before =
            esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into());
        let shadow = alloc_framebuffer();
        let shadow_valid = alloc_shadow_valid();
        let shadow_after =
            esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into());
        let shadow_drop = shadow_before.saturating_sub(shadow_after);
        let shadow_bytes = FB_LEN + SHADOW_VALID_BYTES;
        assert!(
            (shadow_bytes..=shadow_bytes + 4096).contains(&shadow_drop),
            "SURFACE: shadow placement drop {} outside [{}..={}] (PSRAM heap?)",
            shadow_drop,
            shadow_bytes,
            shadow_bytes + 4096
        );
        esp_println::println!(
            "[INFO][{}] SURFACE shadow_len={} shadow_valid_bytes={} psram_drop={}",
            module_path!(),
            FB_LEN,
            SHADOW_VALID_BYTES,
            shadow_drop
        );

        Self {
            display,
            touch,
            backlight,
            buffer: fb,
            shadow,
            shadow_valid,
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

    /// S3: copies `rect` from the framebuffer into the shadow and
    /// marks every scan block fully covered by the rect valid.
    /// Called ONLY after `write_window(rect)` succeeded, so the
    /// shadow never claims bytes the panel did not receive; edge
    /// blocks only partially covered keep their previous bit
    /// (conservative: a later flush re-sends them).
    fn copy_to_shadow(&mut self, rect: PhysicalRect) {
        if rect.is_empty() {
            return;
        }
        let x0 = rect.x() as usize;
        let y0 = rect.y() as usize;
        let w = rect.width() as usize;
        let h = rect.height() as usize;
        let seg_lo = x0 * 2;
        let seg_hi = seg_lo + w * 2;
        {
            let fb = &self.buffer.0;
            let shadow = &mut self.shadow.0;
            for row in 0..h {
                let start = (y0 + row) * ROW_STRIDE_BYTES + seg_lo;
                shadow[start..start + w * 2].copy_from_slice(&fb[start..start + w * 2]);
            }
        }
        let first_k = seg_lo / SCAN_CHUNK_BYTES;
        let last_k = (seg_hi - 1) / SCAN_CHUNK_BYTES;
        for row in 0..h {
            let y = y0 + row;
            for k in first_k..=last_k {
                let (blk_lo, blk_hi) = block_range(k);
                if blk_lo >= seg_lo && blk_hi <= seg_hi {
                    let bit = y * BLOCKS_PER_ROW + k;
                    self.shadow_valid[bit >> 6] |= 1u64 << (bit & 63);
                }
            }
        }
    }

    /// S3: clears the validity bits of every scan block intersecting
    /// `rect`, word-wise (a rect row spans at most
    /// BLOCKS_PER_ROW = 12 bits, i.e. <= 2 words). The direct-push
    /// path uses this instead of `copy_to_shadow`: cleared bits
    /// force the next small-area scan to re-send those blocks,
    /// preserving the invariant that a scan may only skip blocks
    /// whose shadow bytes the panel provably shows. Clearing is
    /// always safe (worst case: a redundant re-send), so unlike
    /// `copy_to_shadow` it does not need the write to have
    /// succeeded — it is still called from the Ok arm for symmetry.
    fn invalidate_rect(&mut self, rect: PhysicalRect) {
        if rect.is_empty() {
            return;
        }
        let seg_lo = rect.x() as usize * 2;
        let seg_hi = seg_lo + rect.width() as usize * 2;
        let first_k = seg_lo / SCAN_CHUNK_BYTES;
        let last_k = (seg_hi - 1) / SCAN_CHUNK_BYTES;
        for row in 0..rect.height() as usize {
            let y = rect.y() as usize + row;
            let bit_lo = y * BLOCKS_PER_ROW + first_k;
            let bit_hi = y * BLOCKS_PER_ROW + last_k;
            let (w0, w1) = (bit_lo >> 6, bit_hi >> 6);
            for wi in w0..=w1 {
                let lo_bit = if wi == w0 { bit_lo & 63 } else { 0 };
                let hi_bit = if wi == w1 { bit_hi & 63 } else { 63 };
                let mask = if lo_bit == 0 && hi_bit == 63 {
                    u64::MAX
                } else {
                    ((1u64 << (hi_bit - lo_bit + 1)) - 1) << lo_bit
                };
                self.shadow_valid[wi] &= !mask;
            }
        }
    }

}

impl BoardSurface {
    /// Scan path of `flush`, split into its own `#[inline(never)]`
    /// function so the scan/copy hot loop keeps the pure-scan code
    /// layout (measured 1.302 ms) inside a binary that also
    /// contains the direct path. IRAM placement via build.rs
    /// patterns (`flush_scan`/`write_pushed`/`copy_to_shadow`).
    #[inline(never)]
    fn flush_scan(
        &mut self,
        area: PhysicalRect,
        scanned_chunks: u64,
    ) -> Result<(), RenderError> {
        let x0 = area.x() as usize;
        let y0 = area.y() as usize;
        let w = area.width() as usize;
        let h = area.height() as usize;
        let scanned_bytes = w * h * 2;
        // S3 scan: memcmp the pushed rect against the shadow in
        // 64 B blocks (the chunk size display.rs streams, per
        // row, at ROW_STRIDE_BYTES). A block counts as changed
        // when its validity bit is clear or its bytes differ.
        let mut changed_bytes = 0usize;
        let mut bbox: Option<(usize, usize, usize, usize)> = None;
        {
            let fb = &self.buffer.0;
            let shadow = &self.shadow.0;
            for row in 0..h {
                let y = y0 + row;
                let seg_lo = x0 * 2;
                let seg_hi = seg_lo + w * 2;
                let row_base = y * ROW_STRIDE_BYTES;
                let first_k = seg_lo / SCAN_CHUNK_BYTES;
                let last_k = (seg_hi - 1) / SCAN_CHUNK_BYTES;
                for k in first_k..=last_k {
                    let (blk_lo, blk_hi) = block_range(k);
                    let lo = blk_lo.max(seg_lo);
                    let hi = blk_hi.min(seg_hi);
                    let bit = y * BLOCKS_PER_ROW + k;
                    let valid = (self.shadow_valid[bit >> 6] >> (bit & 63)) & 1 == 1;
                    if !valid
                        || fb[row_base + lo..row_base + hi]
                            != shadow[row_base + lo..row_base + hi]
                    {
                        changed_bytes += hi - lo;
                        let px_lo = lo / 2;
                        let px_hi = hi / 2;
                        bbox = Some(match bbox {
                            None => (px_lo, y, px_hi, y + 1),
                            Some((bx0, by0, bx1, by1)) => (
                                bx0.min(px_lo),
                                by0.min(y),
                                bx1.max(px_hi),
                                by1.max(y + 1),
                            ),
                        });
                    }
                }
            }
        }
        // Write decision: nothing changed -> skip SPI entirely;
        // changed >= 7/8 -> legacy full-area write; otherwise a
        // single bbox write. `t0` brackets only the write.
        let t0 = Instant::now();
        let (write_rect, pushed_chunks) = if changed_bytes == 0 {
            (None, 0)
        } else if changed_bytes * 8 >= scanned_bytes * 7 {
            (Some(area), scanned_chunks)
        } else {
            match bbox {
                Some((bx0, by0, bx1, by1)) => match PhysicalRect::new(
                    bx0 as u16,
                    by0 as u16,
                    (bx1 - bx0) as u16,
                    (by1 - by0) as u16,
                ) {
                    Some(rect) => (Some(rect), rect_chunks(rect)),
                    None => (Some(area), scanned_chunks),
                },
                None => (Some(area), scanned_chunks),
            }
        };
        self.write_pushed(area, write_rect, pushed_chunks, scanned_chunks, t0, false)
    }

    /// Direct path of `flush`: push mirui's dirty rect as-is.
    #[inline(never)]
    fn flush_direct(
        &mut self,
        area: PhysicalRect,
        scanned_chunks: u64,
    ) -> Result<(), RenderError> {
        let t0 = Instant::now();
        self.write_pushed(area, Some(area), scanned_chunks, scanned_chunks, t0, true)
    }

    /// Shared write tail for both flush paths: stream the rect,
    /// maintain the shadow on success (copy for scan, invalidate
    /// for direct), and emit the throttled FLUSH_MS log line.
    fn write_pushed(
        &mut self,
        area: PhysicalRect,
        write_rect: Option<PhysicalRect>,
        pushed_chunks: u64,
        scanned_chunks: u64,
        t0: Instant,
        direct: bool,
    ) -> Result<(), RenderError> {
        let result = match write_rect {
            Some(rect) => {
                let fb = &self.buffer.0;
                self.display.write_window(rect, fb)
            }
            None => Ok(()),
        };
        let dt_us = Instant::now().duration_since_epoch().as_micros()
            - t0.duration_since_epoch().as_micros();
        match result {
            Ok(()) => {
                // Shadow maintenance ONLY here, after a successful
                // write: a partial SPI error leaves the shadow
                // untouched (no partial marking either), so the
                // stale bytes still compare as changed and mirui's
                // retry re-sends them. Direct-push areas invalidate
                // their blocks instead of copying (see the callers).
                if let Some(rect) = write_rect {
                    if direct {
                        self.invalidate_rect(rect);
                    } else {
                        self.copy_to_shadow(rect);
                    }
                }
                // FLUSH_MS instrumentation (plan Step 3): at most one
                // aggregate line per second. `full_est` scales this
                // write's measured time by FULL_FRAME_CHUNKS /
                // scanned chunks; `chunks` reports what was actually
                // pushed (0 on a diff-skip, bbox chunks on a bbox
                // write, scanned chunks on a direct/full write).
                let now_us = t0.duration_since_epoch().as_micros();
                if now_us >= self.last_flush_log_us + FLUSH_LOG_INTERVAL_US {
                    self.last_flush_log_us = now_us;
                    let full_est_us =
                        dt_us.saturating_mul(FULL_FRAME_CHUNKS) / scanned_chunks.max(1);
                    esp_println::println!(
                        "FLUSH_MS last={}ms full_est={}ms chunks={} scanned={}",
                        dt_us / 1000,
                        full_est_us / 1000,
                        pushed_chunks,
                        scanned_chunks
                    );
                }
                Ok(())
            }
            Err(e) => {
                // Never swallowed silently: a silent retry loop would be
                // indistinguishable from a byte-order fault (plan §4.1).
                // `PhysicalRect` has no `byte_len()` (mirui
                // types/physical_rect.rs); RGB565 bytes = w*h*2.
                // Scan path: shadow deliberately NOT updated, so the
                // retry re-sends. Direct path: nothing recorded.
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
        // Synchronous GDMA transport (`display.rs` SpiDmaBus): no
        // transfer is ever outstanding when this runs, so nothing to
        // wait for. No D-Cache Clean either: the DMA source is the
        // DRAM bounce buffer the CPU filled this call, never the
        // PSRAM framebuffer directly. (An async path reading PSRAM
        // directly would have to Clean here or at issue time.)
        Ok(())
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if area.is_empty() {
            return Ok(());
        }
        debug_assert!(
            area.x() as u32 + area.width() as u32 <= PHYS_W as u32
                && area.y() as u32 + area.height() as u32 <= PHYS_H as u32,
            "SURFACE: flush area outside panel bounds"
        );

        let scanned_chunks = rect_chunks(area);
        // Compile-time split (2026-12-20): `flush-shadow` builds
        // (boot-bar tests) take the scan path in its own
        // #[inline(never)] function; every other build pushes
        // directly. Runtime selection between the paths was
        // measured at 1.62-1.76 ms for BAR in six structures
        // (both-path binaries lose the pure-scan layout), so the
        // split is compile-time, per test build.
        if cfg!(feature = "flush-shadow") {
            self.flush_scan(area, scanned_chunks)
        } else {
            self.flush_direct(area, scanned_chunks)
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
