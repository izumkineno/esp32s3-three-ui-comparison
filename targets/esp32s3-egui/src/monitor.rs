//! 1 s sampler task + CPU% bookkeeping (plan Step 4).
//!
//! Hardware dependencies: none directly — heap free space comes from
//! `esp_alloc::HEAP.free_caps`, uptime from `board::board_uptime_ns`, and
//! CPU busy time from the DRAM `AtomicU32` accumulators below (fed by the
//! main loop (render iterations) and by this sampler's own body).
//!
//! Porting notes (migration): this module is the board-specific sampler —
//! swap the provider calls (`free_caps`, `board_uptime_ns`, the flash
//! `flash_usage` source) to port. An other-MCU port rewrites
//! `build_snapshot` wholesale (its heap/uptime/flash/CPU providers are
//! chip-level, not injected), keeping the snapshot -> publish -> `MON` log flow unchanged.
//! The same-executor invariant (plan Option C:
//! the handle lives and is written only on this executor, and `update`
//! never awaits) stays.
//!
//! CPU% definition (plan §4.4, pre-committed): `core0_pct` = executor
//! busy-fraction over the trailing 1 s window — busy µs from rendered
//! main-loop iterations plus sampler body execution (excluding
//! its deadline await), divided by wall µs. `core1_pct` = 0 by structural
//! definition: `esp_rtos::start` pins the main task to core0 and nothing
//! here schedules work on core1 (constant 0 is the defined honest value,
//! not a placeholder). Definitional exclusion (accepted, plan Step 4):
//! unrendered-loop poll cost is uncounted, so the baseline reads low; the V3
//! gate is relative (+20 points under `DEBUG_FORCE_BUSY`).

use core::sync::atomic::{AtomicU32, Ordering};

use alloc::rc::Rc;
use core::cell::RefCell;
use embassy_time::{Duration, Instant, Timer};

use wsesp32_app_egui::MonitorData;

/// The sampler's snapshot type is the app-eg crate's `MonitorData`
/// (decoupled twin of the mirui app's `MonitorSnapshot`); the alias
/// keeps `build_snapshot`'s body unchanged from the mirui target.
type MonitorSnapshot = MonitorData;

use crate::board;

/// Totals captured pre-framebuffer in `board::init` (plan Step 3 capture
/// point), passed at spawn — never duplicated constants.
pub struct SamplerInputs {
    pub heap_internal_total: u32,
    pub psram_total: u32,
}

/// Busy-microsecond accumulators in DRAM (plan Step 4 / N4): plain
/// `static`s, never heap/PSRAM-allocated `AtomicU32` instances (a PSRAM
/// landing would hit the esp-alloc PSRAM-atomic warning, plan §4.6b).
/// The main loop adds `try_step` durations; the sampler adds its own body
/// duration and drains both each tick via `swap(0, Relaxed)`.
pub static BUSY_US_MAIN: AtomicU32 = AtomicU32::new(0);
pub static BUSY_US_SAMPLER: AtomicU32 = AtomicU32::new(0);
/// Presented-frame counter for the FPS metric: the main loop adds one
/// per frame it presents/renders; the sampler drains it each tick
/// (`fps` = frames in the trailing ~1 s window). DRAM static like
/// the busy accumulators (never heap/PSRAM-allocated atomics).
pub static FRAME_COUNT: AtomicU32 = AtomicU32::new(0);

/// Records one presented frame. Called from the firmware main loop only.
pub fn add_frame() {
    FRAME_COUNT.fetch_add(1, Ordering::Relaxed);
}

/// Adds one rendered main-loop iteration duration (µs) to the main accumulator.
/// Called from the firmware main loop only.
pub fn add_main_busy_us(us: u32) {
    BUSY_US_MAIN.fetch_add(us, Ordering::Relaxed);
}

fn add_sampler_busy_us(us: u32) {
    BUSY_US_SAMPLER.fetch_add(us, Ordering::Relaxed);
}

/// Drains both busy accumulators and returns `(core0_pct, core1_pct)`
/// over `window_us` wall µs (the trailing sampler window, nominally 1 s).
/// `core1_pct` is always 0 by structural definition (module docs).
/// Package-private to this module's sampler; the main loop only feeds
/// [`BUSY_US_MAIN`] via [`add_main_busy_us`].
fn sample_core_usage(window_us: u32) -> (u8, u8) {
    let main_us = BUSY_US_MAIN.swap(0, Ordering::Relaxed);
    let sampler_us = BUSY_US_SAMPLER.swap(0, Ordering::Relaxed);
    if window_us == 0 {
        return (0, 0);
    }
    let busy = u64::from(main_us) + u64::from(sampler_us);
    let pct = busy.saturating_mul(100) / u64::from(window_us);
    ((pct.min(100)) as u8, 0)
}

/// `(used_bytes, total_bytes)` flash usage per the plan §4.5 decision
/// tree. That tree is spike-gated: first a linker `PROVIDE` extent symbol
/// proven against the built `.bin` size within ±4 KiB (host-side evidence,
/// needs a flashed/built image cross-check), else app-partition capacity
/// via `read_partition_table` over a whole-flash `embedded_storage`
/// adapter — neither spike fits this compile-gate wave (no flashing, and
/// esp-hal 1.1.1 ships no ready whole-flash `Storage` impl, §4.5). Until
/// one path is proven, `used` reports 0 rather than silently mislabeling
/// partition capacity as bytes used (§4.5: "never silently labeled as
/// bytes-written"); `total` is 16 MiB (`board::FLASH_TOTAL_BYTES`) either way.
pub fn flash_usage() -> (u32, u32) {
    (0, board::FLASH_TOTAL_BYTES)
}

fn now_us() -> u64 {
    board::board_uptime_ns() / 1000
}

/// Builds one snapshot from the live providers. `window_us` is the wall
/// µs since the previous tick (1 s nominal) for the CPU% denominator.
fn build_snapshot(inputs: &SamplerInputs, window_us: u32) -> MonitorSnapshot {
    let free_internal =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::Internal.into()) as u32;
    let free_external =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    let heap_used = inputs.heap_internal_total.saturating_sub(free_internal);
    let psram_used = inputs.psram_total.saturating_sub(free_external);
    let (flash_used_bytes, flash_total_bytes) = flash_usage();
    let (core0_pct, core1_pct) = sample_core_usage(window_us);
    let fps_count = FRAME_COUNT.swap(0, Ordering::Relaxed);
    let fps =
        (fps_count.saturating_mul(1_000_000) / window_us.max(1)).min(u32::from(u16::MAX)) as u16;
    MonitorSnapshot {
        core0_pct,
        core1_pct,
        heap_used_kib: heap_used / 1024,
        heap_total_kib: inputs.heap_internal_total / 1024,
        psram_used_kib: psram_used / 1024,
        psram_total_kib: inputs.psram_total / 1024,
        flash_used_kib: flash_used_bytes / 1024,
        flash_total_kib: flash_total_bytes / 1024,
        uptime_s: board::board_uptime_ns() / 1_000_000_000,
        fps,
    }
}

/// Named inducing load for CPU% verification (plan Step 4 / §5-V3): when
/// true, the sampler busy-spins 400 ms per tick (in addition to its
/// normal work) before publishing — flipping this one const is the V3
/// load induction. Ships `false`. (Moved here from firmware `main`,
/// its only consumer; see `debug_force_busy_spin`.)
pub const DEBUG_FORCE_BUSY: bool = false;

/// Busy-spins 400 ms when [`DEBUG_FORCE_BUSY`] is true (see the const
/// above); no-op in the shipped configuration.
fn debug_force_busy_spin() {
    if DEBUG_FORCE_BUSY {
        let start_us = now_us();
        while now_us().saturating_sub(start_us) < 400_000 {
            core::hint::spin_loop();
        }
    }
}

/// 1 s sampler on the shared executor (plan Option C): absolute-deadline
/// loop (no drift); each tick builds the snapshot, publishes it into
/// the shared cell (synchronous borrow, never awaits), then logs the
/// same values as one `MON` line — screen and serial read the same
/// instance (plan Step 4 acceptance).
#[embassy_executor::task]
pub async fn sampler_task(handle: Rc<RefCell<MonitorData>>, inputs: SamplerInputs) {
    let mut deadline = Instant::now() + Duration::from_secs(1);
    let mut prev_tick_us: Option<u64> = None;
    loop {
        Timer::at(deadline).await;
        deadline += Duration::from_secs(1);
        let now = Instant::now();
        if deadline < now {
            // Resync after a stall instead of bursting catch-up ticks.
            deadline = now + Duration::from_secs(1);
        }

        let body_start_us = now_us();
        debug_force_busy_spin();
        let window_us = match prev_tick_us {
            Some(prev) => body_start_us.saturating_sub(prev).min(u32::MAX as u64) as u32,
            None => 1_000_000,
        };
        let snapshot = build_snapshot(&inputs, window_us);
        prev_tick_us = Some(body_start_us);

        *handle.borrow_mut() = snapshot;
        esp_println::println!(
            "[INFO][{}] MON up={}s CPU0 {}% CPU1 {}% HEAP {}/{} KiB PSRAM {}/{} KiB FLASH {}/{} KiB FPS {}",
            module_path!(),
            snapshot.uptime_s,
            snapshot.core0_pct,
            snapshot.core1_pct,
            snapshot.heap_used_kib,
            snapshot.heap_total_kib,
            snapshot.psram_used_kib,
            snapshot.psram_total_kib,
            snapshot.flash_used_kib,
            snapshot.flash_total_kib,
            snapshot.fps,
        );

        // Sampler body busy time (excluding the deadline await above),
        // drained by the next tick's `sample_core_usage`.
        let body_us = now_us().saturating_sub(body_start_us).min(u32::MAX as u64) as u32;
        add_sampler_busy_us(body_us);
    }
}
