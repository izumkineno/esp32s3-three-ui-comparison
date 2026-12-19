//! ESP32-S3 minimal-shell mirui firmware running the full demo UI:
//! the resource dashboard plus bar/ring/complex/image test pages
//! (ported `app` crate content: SystemMonitorModel + build_dashboard
//! + QuadrantRing/SparkArt/TileArt/FrameArt), but on the trimmed mini
//! shell — no Perf/Phase diagnostic plugins, no sampler task (the
//! main loop publishes a 1 s snapshot itself), Reduced motion policy.
//! Path capacity stays at the mcu_standard default (32) because the
//! ring page draws FillPath sectors.
//!
//! Boot: `esp_hal::init` -> `board::init` -> minimal `App` -> demo
//! model/widgets/tree -> `try_step` loop. Boots into the image test
//! page (model default).

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod model;
mod surface;
mod touch;
mod ui;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;
use mirui::app::StepOutcome;
use mirui::core::cache::MaxSize;
use mirui::core::resource::ResourceManager;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager};

use model::{next_image_frame, MonitorSnapshot, SystemMonitorModel};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[ERROR][{}] PANIC: {}", module_path!(), info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

/// Bounded font manager (32 KiB byte bound), same as the demo firmware.
fn font_manager() -> FontManager {
    ResourceManager::new(MaxSize::Bytes(32 * 1024), Font::default())
}

fn used_kib(total: u32, cap: esp_alloc::MemoryCapability) -> u32 {
    let free = esp_alloc::HEAP.free_caps(cap.into()) as u32;
    total.saturating_sub(free) / 1024
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    let board_parts = board::init(peripherals);
    let heap_internal_total = board_parts.heap_internal_total;
    let psram_total = board_parts.psram_total;
    esp_println::println!(
        "[INFO][{}] BOOT mini-demo heap_total={} psram_total={} bytes",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    let mut app = match App::builder(board_parts.surface)
        .with_config(AppConfig::mcu_standard().with_motion_policy(MotionPolicy::Reduced))
        .with_fonts(font_manager())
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
    app.with_default_systems();

    // Demo install, minus the sampler task: the loop below publishes
    // the snapshot itself once per second.
    let initial = MonitorSnapshot {
        heap_total_kib: heap_internal_total / 1024,
        psram_total_kib: psram_total / 1024,
        flash_total_kib: board::FLASH_TOTAL_BYTES / 1024,
        ..MonitorSnapshot::default()
    };
    let handle = app
        .add_model(SystemMonitorModel::from_snapshot(&initial))
        .finish();
    app.world.insert_resource(ui::FrameCache::load());
    app.with_widget(ui::quadrant_ring_render::view());
    app.with_widget(ui::spark_art_render::view());
    app.with_widget(ui::tile_art_render::view());
    app.with_widget(ui::frame_art_render::view());
    let root = app.spawn_root().id();
    app.compose(root, ui::build_dashboard(handle.clone()));

    esp_println::println!(
        "[MINI] built heap_used={} KiB psram_used={} KiB",
        used_kib(heap_internal_total, esp_alloc::MemoryCapability::Internal),
        used_kib(psram_total, esp_alloc::MemoryCapability::External),
    );

    let mut steps: u64 = 0;
    let mut window_presented: u64 = 0;
    let mut window_busy_us: u64 = 0;
    let mut last_snap_us = board::board_uptime_ns() / 1000;
    loop {
        let step_start_us = board::board_uptime_ns() / 1000;
        let result = app.try_step();
        let step_us = (board::board_uptime_ns() / 1000).saturating_sub(step_start_us);
        window_busy_us += step_us;
        match result {
            Ok(StepOutcome::Presented) => {
                steps += 1;
                window_presented += 1;
                if handle.high_refresh() {
                    // No sampler task to starve, but keep the demo's
                    // 1 ms yield so touch polling stays responsive.
                    Timer::after_millis(1).await;
                }
            }
            Ok(StepOutcome::Idle) => {
                if handle.high_refresh() {
                    Timer::after_millis(1).await;
                } else {
                    Timer::after_millis(5).await;
                }
            }
            Ok(StepOutcome::Quit) => break,
            Err(e) => {
                esp_println::println!("[WARN][{}] STEP_ERR {:?}", module_path!(), e);
                Timer::after_millis(50).await;
            }
        }
        let now_us = board::board_uptime_ns() / 1000;
        // Animation drivers, same as the demo firmware main loop.
        if handle.high_refresh() {
            if handle.test_image() {
                let next = next_image_frame(handle.image_frame());
                handle.set_image_frame(next);
            } else {
                let pct = ((now_us / 16_000) % 100) as u8;
                if pct != handle.anim_pct() {
                    handle.set_anim_pct(pct);
                }
            }
        }
        // 1 s snapshot publish (replaces the demo's sampler task):
        // uptime/heap/psram from the allocator, FPS + a busy-fraction
        // CPU estimate from this loop's own step accounting.
        let elapsed_us = now_us.saturating_sub(last_snap_us);
        if elapsed_us >= 1_000_000 {
            let cpu0 = (window_busy_us * 100 / elapsed_us).min(100) as u8;
            let snapshot = MonitorSnapshot {
                core0_pct: cpu0,
                core1_pct: 0,
                heap_used_kib: used_kib(heap_internal_total, esp_alloc::MemoryCapability::Internal),
                heap_total_kib: heap_internal_total / 1024,
                psram_used_kib: used_kib(psram_total, esp_alloc::MemoryCapability::External),
                psram_total_kib: psram_total / 1024,
                flash_used_kib: 0,
                flash_total_kib: board::FLASH_TOTAL_BYTES / 1024,
                uptime_s: now_us / 1_000_000,
                fps: window_presented.min(u16::MAX as u64) as u16,
            };
            handle.update(&snapshot);
            esp_println::println!(
                "[MINI] steps={} fps={} heap_used={} KiB psram_used={} KiB",
                steps,
                snapshot.fps,
                snapshot.heap_used_kib,
                snapshot.psram_used_kib,
            );
            last_snap_us = now_us;
            window_presented = 0;
            window_busy_us = 0;
        }
    }

    loop {
        Timer::after_secs(3600).await;
    }
}
