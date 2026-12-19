//! ESP32-S3 firmware: mirui system-resource-monitor demo (plan Steps 3-4).
//!
//! Boot: `esp_hal::init` -> `board::init` (heaps internal-first, PSRAM,
//! totals capture, `esp_rtos::start`, panel/touch/backlight, surface) ->
//! mirui `App` (`mcu_standard` config, bounded fonts, `BoardClockPlugin`,
//! default systems) -> `wsesp32_app::install` dashboard -> sampler task
//! on this same executor (plan Option C: the `!Send` model handle is
//! spawned and written only here; `update` never awaits) -> `try_step`
//! loop feeding the CPU busy-US accumulators in `monitor`.

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod monitor;
mod surface;
mod touch;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;
use mirui::app::StepOutcome;
use mirui::prelude::*;
use wsesp32_app::MonitorSnapshot;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[ERROR][{}] PANIC: {}", module_path!(), info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

fn perf_report_sink(report: &mirui::app::plugins::PerfReport) {
    esp_println::println!("[PERF] ops={}", report.operations);
    for s in report.stage_stats {
        let avg_us = if s.count == 0 {
            0
        } else {
            s.total_ns / u64::from(s.count) / 1000
        };
        esp_println::println!(
            "[PERF] {} count={} avg={}us last={}us",
            s.name,
            s.count,
            avg_us,
            s.last_ns / 1000
        );
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // Board bring-up: internal-first heaps + PSRAM (totals captured
    // pre-framebuffer), unconditional `esp_rtos::start`, panel/touch/
    // backlight, and the single-buffered surface (plan Step 3).
    let board_parts = board::init(peripherals);
    let heap_internal_total = board_parts.heap_internal_total;
    let psram_total = board_parts.psram_total;
    esp_println::println!(
        "[INFO][{}] BOOT: board initialized heap_total={} psram_total={} bytes",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // `try_build` avoids the panic path in `build` (docs/mirui-guide.md):
    // on Err, log and halt — never panic, never silent spin.
    let mut app = match App::builder(board_parts.surface)
        .with_config(AppConfig::mcu_standard())
        .with_fonts(wsesp32_app::font_manager())
        .try_build()
    {
        Ok(app) => app,
        Err(e) => {
            esp_println::println!("[ERROR][{}] APP_BUILD_ERR {:?}", module_path!(), e);
            loop {
                Timer::after_secs(1).await;
            }
        }
    };
    app.add_plugin(board::BoardClockPlugin);
    app.add_plugin(mirui::app::plugins::PerfReportPlugin::new(60).with_sink(perf_report_sink));
    app.add_plugin(board::PhaseLogPlugin::default());
    app.with_default_systems();

    // Initial snapshot: captured heap/PSRAM totals; the sampler fills
    // the used/CPU/flash/uptime fields from the first tick on.
    let initial = MonitorSnapshot {
        core0_pct: 0,
        core1_pct: 0,
        heap_used_kib: 0,
        heap_total_kib: heap_internal_total / 1024,
        psram_used_kib: 0,
        psram_total_kib: psram_total / 1024,
        flash_used_kib: 0,
        flash_total_kib: board::FLASH_TOTAL_BYTES / 1024,
        uptime_s: 0,
        fps: 0,
    };
    let handle = wsesp32_app::install(&mut app, initial);

    // Same-executor invariant (plan Option C): the handle is `!Send` and
    // the plain non-`Send` `Spawner` keeps sampler + UI on one executor,
    // so `handle.update` needs no awaiting or locking.
    let inputs = monitor::SamplerInputs {
        heap_internal_total,
        psram_total,
    };
    // Second handle for the main loop's animation driver (high-refresh
    // mode); clones share the one model instance with the sampler's.
    let mut anim_handle = handle.clone();
    let sampler_spawn_failed = match monitor::sampler_task(handle, inputs) {
        Ok(token) => {
            spawner.spawn(token);
            false
        }
        Err(e) => {
            esp_println::println!("[WARN][{}] SAMPLER_SPAWN_ERR {:?}", module_path!(), e);
            true
        }
    };
    // Degraded mode (spawn failure is permanent for this boot): the UI
    // keeps running on the stale initial snapshot, so re-warn at most
    // once per second from the main loop instead of a single boot line.
    let mut last_spawn_warn_us = board::board_uptime_ns() / 1000;

    loop {
        let step_start_us = board::board_uptime_ns() / 1000;
        if sampler_spawn_failed && step_start_us >= last_spawn_warn_us + 1_000_000 {
            last_spawn_warn_us = step_start_us;
            esp_println::println!("[WARN][{}] SAMPLER_SPAWN_ERR still degraded: monitor values stale (initial snapshot)", module_path!());
        }
        let result = app.try_step();
        let step_us = (board::board_uptime_ns() / 1000)
            .saturating_sub(step_start_us)
            .min(u32::MAX as u64) as u32;
        match result {
            Ok(StepOutcome::Presented) => {
                monitor::add_frame();
                monitor::add_main_busy_us(step_us);
                // Yield every presented frame in high-refresh mode:
                // back-to-back Presented steps contain no await, which
                // would starve the sampler task on this executor.
                if anim_handle.high_refresh() {
                    Timer::after_millis(1).await;
                }
            }
            Ok(StepOutcome::Idle) => {
                // High-refresh: yield only 1 ms so the sampler and
                // touch polling keep running without capping the
                // frame rate; normal mode keeps the 5 ms poll.
                if anim_handle.high_refresh() {
                    Timer::after_millis(1).await;
                } else {
                    Timer::after_millis(5).await;
                }
            }
            Ok(StepOutcome::Quit) => break,
            Err(e) => {
                // A doomed flush must never present as a silent black
                // screen (plan Step 3): busy-counted like Presented.
                monitor::add_main_busy_us(step_us);
                esp_println::println!("[WARN][{}] STEP_ERR {:?}", module_path!(), e);
                Timer::after_millis(50).await;
            }
        }
        // High-refresh mode: on the image test page advance one frame
        // per loop iteration (wrapping at 6) and leave anim_pct
        // static so hidden ring/complex bindings do not dirty. Other
        // test pages drive the ring's rotating segment from
        // wall-clock phase (1.6 s/rev sawtooth).
        if anim_handle.high_refresh() {
            if anim_handle.test_image() {
                let next = wsesp32_app::next_image_frame(anim_handle.image_frame());
                anim_handle.set_image_frame(next);
            } else {
                let now_us = board::board_uptime_ns() / 1000;
                let pct = ((now_us / 16_000) % 100) as u8;
                if pct != anim_handle.anim_pct() {
                    anim_handle.set_anim_pct(pct);
                }
            }
        }
    }

    // Quit serviced: park forever (the `#[esp_rtos::main]` future is `!`).
    loop {
        Timer::after_secs(3600).await;
    }
}
