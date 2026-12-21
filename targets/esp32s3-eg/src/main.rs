//! ESP32-S3 firmware: embedded-graphics system-resource-monitor demo.
//!
//! Boot: `esp_hal::init` -> `board::init` (internal-first heaps, PSRAM,
//! totals capture, `esp_rtos::start`, panel/touch/backlight) -> allocate
//! the PSRAM RGB565 framebuffer -> sampler task on this same executor ->
//! main loop: refresh snapshot + anim phase, poll touch (2-sample
//! release debounce -> UiButton dispatch + backlight tap cycle), compute
//! dirty rects, render them with `wsesp32_app_eg::render_rect` and flush
//! each rect via `display::write_rect`, feeding the CPU busy-US
//! accumulators in `monitor`.
//!
//! embedded-graphics counterpart of `targets/esp32s3` (mirui) and
//! `targets/esp32s3-slint` (Slint): same board, same sampler/MON log,
//! same dashboard content — only the UI backend differs
//! (`wsesp32-app-eg`), rendering into a full 360x360 u16 framebuffer
//! instead of Slint's row buffer.

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod monitor;
mod touch;

use alloc::rc::Rc;
use core::cell::RefCell;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;
use wsesp32_app_eg::{
    apply_button, dirty_rects, hit_button, render_rect_with_cache, FrameCache, MonitorData, Scene,
    UiState, BUTTON_ZONE_Y0,
};

use display::{LCD_HEIGHT, LCD_WIDTH};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[ERROR][{}] PANIC: {}", module_path!(), info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[cfg(feature = "diag")]
fn board_uptime_us() -> u64 {
    board::board_uptime_ns() / 1000
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    #[cfg(feature = "diag")]
    {
        wsesp32_app_eg::diag::set_clock_us(board_uptime_us);
    }
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // Board bring-up: internal-first heaps + PSRAM (totals captured
    // pre-framebuffer), unconditional `esp_rtos::start`, panel/touch/
    // backlight (identical to the mirui/Slint targets).
    let parts = board::init(peripherals);
    let heap_internal_total = parts.heap_internal_total;
    let psram_total = parts.psram_total;
    let mut display = parts.display;
    let mut touch = parts.touch;
    let mut backlight = parts.backlight;
    esp_println::println!(
        "[INFO][{}] BOOT: board initialized heap_total={} psram_total={} bytes (EMBEDDED-GRAPHICS)",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // Full RGB565 framebuffer, allocated AFTER board init so the captured
    // heap/PSRAM totals stay the pre-framebuffer baseline. Too large for
    // internal DRAM, so it lands in PSRAM.
    let psram_before =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    let framebuffer_pixels = LCD_WIDTH * LCD_HEIGHT;
    let mut framebuffer = alloc::vec![0u16; framebuffer_pixels];
    let psram_after =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    let psram_drop = psram_before.saturating_sub(psram_after);
    esp_println::println!(
        "[INFO][{}] UI: embedded-graphics framebuffer pixels={} bytes={} psram_drop={}",
        module_path!(),
        framebuffer_pixels,
        framebuffer_pixels * core::mem::size_of::<u16>(),
        psram_drop
    );
    // Boot-load the six raw frames into PSRAM so per-frame image blits
    // are row copies from RAM instead of slow XIP flash reads.
    let cache_before =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    let frame_cache = FrameCache::load();
    let cache_after =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    esp_println::println!(
        "[INFO][{}] UI: image frame cache bytes={} psram_drop={}",
        module_path!(),
        frame_cache.byte_len(),
        cache_before.saturating_sub(cache_after)
    );

    // Initial snapshot: captured heap/PSRAM totals; the sampler fills
    // the used/CPU/flash/uptime fields from the first tick on.
    let initial = MonitorData {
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

    // Same-executor invariant (plan Option C): the shared cell is
    // `!Send` and the plain non-`Send` `Spawner` keeps sampler + UI on
    // one executor, so publishing is a synchronous borrow, no locking.
    let shared = Rc::new(RefCell::new(initial));
    let inputs = monitor::SamplerInputs {
        heap_internal_total,
        psram_total,
    };
    let sampler_spawn_failed = match monitor::sampler_task(shared.clone(), inputs) {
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

    let mut scene = Scene {
        data: initial,
        ui: UiState::default(),
    };
    #[cfg(feature = "boot-bar")]
    {
        // Boot straight into the BAR page for frame-period measurement
        // (mirrors mirui-core boot-bar); default stays on the image page.
        scene.ui.test_image = false;
    }
    #[cfg(feature = "boot-ring")]
    {
        // Boot straight into the RING page for frame-period measurement;
        // mutually exclusive with boot-bar by convention.
        scene.ui.test_image = false;
        scene.ui.test_ring = true;
    }
    let mut last_scene: Option<Scene> = None;
    let mut touch_down = false;
    let mut last_x: u16 = 0;
    let mut last_y: u16 = 0;
    let mut release_none_streak: u8 = 0;

    // Diagnostic window (mirrors Slint `[SPHASE]`): averages per
    // presented frame over 60 frames.
    let mut stat_frames: u32 = 0;
    let mut stat_iters: u32 = 0;
    let mut stat_touch_us: u64 = 0;
    let mut stat_sys_us: u64 = 0;
    let mut stat_render_us: u64 = 0;
    let mut stat_flush_us: u64 = 0;
    let mut stat_work_us: u64 = 0;
    let mut stat_period_us: u64 = 0;
    let mut stat_period_n: u32 = 0;
    let mut stat_bytes: u64 = 0;
    let mut stat_chunks: u64 = 0;
    let mut last_frame_start_us: Option<u64> = None;
    let now_us = || board::board_uptime_ns() / 1000;

    let mut presented_since_yield: u32 = 0;
    loop {
        let step_start_us = now_us();
        stat_iters = stat_iters.wrapping_add(1);
        if sampler_spawn_failed && step_start_us >= last_spawn_warn_us + 1_000_000 {
            last_spawn_warn_us = step_start_us;
            esp_println::println!("[WARN][{}] SAMPLER_SPAWN_ERR still degraded: monitor values stale (initial snapshot)", module_path!());
        }

        let sys_t0 = now_us();
        scene.data = *shared.borrow();

        // High-refresh mode: other pages drive the animation phase
        // every loop iteration from wall-clock time (1.6 s/rev
        // sawtooth). The image page advances after each presented
        // frame below, so the first frame on boot is index 0.
        if scene.ui.high_refresh && !scene.ui.test_image {
            let now_ms = board::board_uptime_ns() / 1_000_000;
            scene.ui.anim_milli = ((now_ms % 1600) * 1000 / 1600) as u16;
        }
        let frame_prep_us = now_us().saturating_sub(sys_t0);

        // Touch poll: same 2-consecutive-None release debounce as the
        // Slint target (guards the contact-bounce strobe). On a confirmed
        // release, dispatch to app-eg hit-testing and tap-cycle the
        // backlight outside the bottom button strip.
        let touch_t0 = now_us();
        let touch_sample = touch.read();
        let frame_touch_us = now_us().saturating_sub(touch_t0);
        match touch_sample {
            Ok(Some(point)) => {
                release_none_streak = 0;
                touch_down = true;
                last_x = point.x;
                last_y = point.y;
            }
            Ok(None) => {
                if touch_down {
                    release_none_streak += 1;
                    if release_none_streak >= 2 {
                        touch_down = false;
                        release_none_streak = 0;
                        if let Some(button) = hit_button(&scene.ui, last_x, last_y) {
                            apply_button(&mut scene.ui, button);
                        }
                        // Releases in the bottom button strip belong to
                        // the button UI: skip the backlight cycle.
                        if last_y < BUTTON_ZONE_Y0 {
                            backlight.cycle();
                        }
                    }
                }
            }
            Err(_) => {}
        }

        let dirty_t0 = now_us();
        let dirty = dirty_rects(last_scene.as_ref(), &scene);
        let frame_sys_us = frame_prep_us.saturating_add(now_us().saturating_sub(dirty_t0));
        let mut rendered = false;
        let mut flush_failed = false;
        let mut frame_render_us: u64 = 0;
        let mut frame_flush_us: u64 = 0;
        let mut frame_bytes: u64 = 0;
        let mut frame_chunks: u64 = 0;
        for rect in dirty.as_slice() {
            let render_t0 = now_us();
            render_rect_with_cache(&mut framebuffer, &scene, *rect, &frame_cache);
            frame_render_us += now_us().saturating_sub(render_t0);
            let flush_t0 = now_us();
            let flush_result = display.write_rect(
                rect.x as usize,
                rect.y as usize,
                rect.width as usize,
                rect.height as usize,
                &framebuffer,
            );
            frame_flush_us += now_us().saturating_sub(flush_t0);
            match flush_result {
                Ok(()) => {
                    rendered = true;
                    frame_bytes += u64::from(rect.width) * u64::from(rect.height) * 2;
                    frame_chunks +=
                        u64::from(rect.height) * ((u64::from(rect.width) * 2 + 63) / 64);
                }
                Err(err) => {
                    flush_failed = true;
                    esp_println::println!(
                        "[WARN][{}] FLUSH_ERR rect={}x{}+{}+{} area={} len={} err={:?}",
                        module_path!(),
                        rect.width,
                        rect.height,
                        rect.x,
                        rect.y,
                        usize::from(rect.width) * usize::from(rect.height),
                        framebuffer.len(),
                        err
                    );
                }
            }
        }

        let step_us = now_us().saturating_sub(step_start_us).min(u32::MAX as u64) as u32;
        if rendered && !flush_failed {
            monitor::add_frame();
            monitor::add_main_busy_us(step_us);
            stat_frames += 1;
            stat_touch_us += frame_touch_us;
            stat_sys_us += frame_sys_us;
            stat_render_us += frame_render_us;
            stat_flush_us += frame_flush_us;
            stat_work_us += u64::from(step_us);
            stat_bytes += frame_bytes;
            stat_chunks += frame_chunks;
            if let Some(prev) = last_frame_start_us {
                stat_period_us += step_start_us.saturating_sub(prev);
                stat_period_n += 1;
            }
            last_frame_start_us = Some(step_start_us);
            if stat_frames >= 60 {
                let n = u64::from(stat_frames);
                let work = stat_work_us / n;
                let period = if stat_period_n > 0 {
                    stat_period_us / u64::from(stat_period_n)
                } else {
                    0
                };
                esp_println::println!(
                    "[EGPHASE] frames={} iters={} touch={}us sys={}us render={}us flush={}us work={}us period={}us wait={}us bytes={} chunks={}",
                    stat_frames,
                    stat_iters,
                    stat_touch_us / n,
                    stat_sys_us / n,
                    stat_render_us / n,
                    stat_flush_us / n,
                    work,
                    period,
                    period.saturating_sub(work),
                    stat_bytes / n,
                    stat_chunks / n
                );
                #[cfg(feature = "diag")]
                {
                    let d = wsesp32_app_eg::diag::take();
                    let n = u64::from(stat_frames);
                    esp_println::println!(
                        "[EGDIAG] frames={} fill_calls={} fill_empty={} fill_px={} iter_calls={} iter_px={} text_calls={} glyphs={} cells={} runs={} rects={} clear_us={} label_us={} scaled_us={} frame_us={} bar_us={} footer_us={}",
                        stat_frames,
                        u64::from(d.fill_solid_calls) / n,
                        u64::from(d.fill_solid_empty) / n,
                        u64::from(d.fill_solid_pixels) / n,
                        u64::from(d.draw_iter_calls) / n,
                        u64::from(d.draw_iter_pixels) / n,
                        u64::from(d.text_calls) / n,
                        u64::from(d.scaled_glyphs) / n,
                        u64::from(d.scaled_cells) / n,
                        u64::from(d.scaled_runs) / n,
                        u64::from(d.render_rects) / n,
                        u64::from(d.clear_us) / n,
                        u64::from(d.bar_label_us) / n,
                        u64::from(d.bar_scaled_us) / n,
                        u64::from(d.bar_frame_text_us) / n,
                        u64::from(d.bar_draw_us) / n,
                        u64::from(d.footer_us) / n
                    );
                }
                stat_frames = 0;
                stat_iters = 0;
                stat_touch_us = 0;
                stat_sys_us = 0;
                stat_render_us = 0;
                stat_flush_us = 0;
                stat_work_us = 0;
                stat_period_us = 0;
                stat_period_n = 0;
                stat_bytes = 0;
                stat_chunks = 0;
                last_frame_start_us = None;
            }
        } else if rendered || flush_failed {
            monitor::add_main_busy_us(step_us);
        }
        // Only commit the presented scene when every dirty rect flushed;
        // on a flush failure `last_scene` stays stale so the next loop
        // retries the same dirty rects.
        if rendered && !flush_failed {
            last_scene = Some(scene);
            // Image page: loop one frame per presented frame (no
            // wall-clock pacing); the next loop dirties IMAGE_RECT.
            if scene.ui.high_refresh && scene.ui.test_image {
                scene.ui.image_frame = (scene.ui.image_frame + 1) % 6;
            }
        }

        // High-refresh (mirui/ui1 transplant): yield every 16th
        // loop iteration with a 1 us timer instead of 1 ms every
        // iteration. Sampler liveness verified by 1 s prints.
        if scene.ui.high_refresh {
            presented_since_yield += 1;
            if presented_since_yield >= 16 {
                presented_since_yield = 0;
                Timer::after_micros(1).await;
            }
        } else {
            Timer::after_millis(5).await;
        }
    }
}
