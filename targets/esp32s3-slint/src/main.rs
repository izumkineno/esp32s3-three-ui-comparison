//! ESP32-S3 firmware: Slint system-resource-monitor demo.
//!
//! Boot: `esp_hal::init` -> `board::init` (internal-first heaps,
//! PSRAM, totals capture, `esp_rtos::start`, panel/touch/backlight)
//! -> `MinimalSoftwareWindow` platform install -> `Dashboard::new`
//! -> sampler task on this same executor -> main loop: apply fresh
//! snapshots, poll touch (Slint pointer events + backlight tap
//! cycle), `draw_if_needed` line rendering, feeding the CPU busy-US
//! accumulators in `monitor`.
//!
//! Slint counterpart of `targets/esp32s3` (mirui): same board, same
//! sampler/MON log, same dashboard content — only the UI backend
//! differs (`wsesp32-app-slint` vs `wsesp32-app`), and rendering is
//! Slint's row-buffer software renderer instead of a PSRAM
//! framebuffer (no framebuffer allocation at all).

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod monitor;
mod platform;
mod touch;

use alloc::{rc::Rc, vec};
use core::cell::RefCell;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;
use slint::platform::{
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel},
    PointerEventButton, WindowEvent,
};
use slint::{LogicalPosition, PhysicalPosition, PhysicalSize};
use wsesp32_app_slint::{apply, apply_complex, next_image_frame, Dashboard, MonitorData};

use display::{LCD_HEIGHT, LCD_WIDTH};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[ERROR][{}] PANIC: {}", module_path!(), info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // Board bring-up: internal-first heaps + PSRAM (totals captured
    // pre-allocation), unconditional `esp_rtos::start`, panel/touch/
    // backlight (plan Step 3, otherwise identical to the mirui target).
    let parts = board::init(peripherals);
    let heap_internal_total = parts.heap_internal_total;
    let psram_total = parts.psram_total;
    let mut display = parts.display;
    let mut touch = parts.touch;
    let mut backlight = parts.backlight;
    esp_println::println!(
        "[INFO][{}] BOOT: board initialized heap_total={} psram_total={} bytes (SLINT)",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // Slint platform: reused row buffer (single 360-pixel line, no
    // full framebuffer), sized to the panel before `Dashboard::new`
    // binds its window adapter (esp_slint `main.rs:57-62,301`).
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    window.set_size(PhysicalSize::new(LCD_WIDTH as u32, LCD_HEIGHT as u32));
    platform::install_platform(window.clone());
    esp_println::println!("[INFO][{}] UI: Slint platform installed", module_path!());

    let ui = match Dashboard::new() {
        Ok(ui) => ui,
        Err(e) => {
            esp_println::println!("[ERROR][{}] UI_CREATE_ERR {:?}", module_path!(), e);
            loop {
                Timer::after_secs(1).await;
            }
        }
    };
    #[cfg(feature = "boot-bar")]
    {
        // Boot straight into the BAR page for frame-period measurement
        // (mirrors mirui-core boot-bar); default stays on the image page.
        ui.set_test_image(false);
    }
    #[cfg(feature = "boot-ring")]
    {
        // Boot straight into the RING page for frame-period measurement;
        // mutually exclusive with boot-bar by convention.
        ui.set_test_image(false);
        ui.set_test_ring(true);
    }
    esp_println::println!("[INFO][{}] UI: Dashboard created", module_path!());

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
    apply(&ui, &initial);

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

    let mut line_buffer: alloc::vec::Vec<Rgb565Pixel> = vec![Rgb565Pixel(0); LCD_WIDTH];
    let mut last_applied: Option<MonitorData> = None;
    let mut touch_down = false;
    let mut last_point = LogicalPosition::new(0.0, 0.0);
    let mut release_none_streak: u8 = 0;
    // Looping image-test frame index (0..=5), mirrored into Slint's
    // `image-frame` property each step while the image page is shown.
    let mut image_frame: i32 = 0;

    let mut touch_us: u64 = 0;
    let mut draw_us: u64 = 0;
    let mut phase_frames: u32 = 0;
    let mut phase_period_us: u64 = 0;
    let mut phase_period_n: u32 = 0;
    let mut last_frame_start_us: Option<u64> = None;
    let mut presented_since_yield: u32 = 0;
    loop {
        let step_start_us = board::board_uptime_ns() / 1000;
        if sampler_spawn_failed && step_start_us >= last_spawn_warn_us + 1_000_000 {
            last_spawn_warn_us = step_start_us;
            esp_println::println!("[WARN][{}] SAMPLER_SPAWN_ERR still degraded: monitor values stale (initial snapshot)", module_path!());
        }

        // Publish-on-change: the sampler refreshes the shared cell
        // every second; apply to Slint properties only when the
        // snapshot actually changed (screen == MON log, same values).
        let snapshot = *shared.borrow();
        if last_applied != Some(snapshot) {
            apply(&ui, &snapshot);
            last_applied = Some(snapshot);
        }

        // Touch poll: edge-detect into Slint pointer events (esp_slint
        // `ui_logic/input.rs` pattern). A confirmed release — 2
        // consecutive no-touch samples, guarding the contact-bounce
        // strobe seen on the mirui build — cycles the backlight once.
        let touch_t0 = esp_hal::time::Instant::now()
            .duration_since_epoch()
            .as_micros();
        let touch_sample = touch.read();
        touch_us += (esp_hal::time::Instant::now()
            .duration_since_epoch()
            .as_micros()
            - touch_t0) as u64;
        match touch_sample {
            Ok(Some(point)) => {
                release_none_streak = 0;
                let position = PhysicalPosition::new(i32::from(point.x), i32::from(point.y))
                    .to_logical(window.scale_factor());
                if !touch_down {
                    touch_down = true;
                    window.dispatch_event(WindowEvent::PointerPressed {
                        position,
                        button: PointerEventButton::Left,
                    });
                } else if position != last_point {
                    window.dispatch_event(WindowEvent::PointerMoved { position });
                }
                last_point = position;
            }
            Ok(None) => {
                if touch_down {
                    release_none_streak += 1;
                    if release_none_streak >= 2 {
                        touch_down = false;
                        release_none_streak = 0;
                        window.dispatch_event(WindowEvent::PointerReleased {
                            position: last_point,
                            button: PointerEventButton::Left,
                        });
                        window.dispatch_event(WindowEvent::PointerExited);
                        // Releases in the bottom button strip belong
                        // to the HIGH REFRESH TouchArea (zone mirrors
                        // the mirui surface guard): skip the cycle.
                        if last_point.y < 272.0 {
                            backlight.cycle();
                        }
                    }
                }
            }
            Err(_) => {}
        }
        // High-refresh mode: on the other test pages drive the ring's
        // rotating segment from wall-clock phase (1.6 s/rev sawtooth);
        // the image page advances after each rendered frame below so
        // the first presented frame is index 0. The property change
        // dirties the page, so draw_if_needed renders — FPS rises to
        // the draw-cost limit.
        if ui.get_high_refresh() && !ui.get_test_image() {
            let now_ms = esp_hal::time::Instant::now()
                .duration_since_epoch()
                .as_millis();
            let frac = (now_ms % 1600) as f32 / 1600.0;
            ui.set_anim_pct(frac);
            if ui.get_test_complex() {
                let anim_milli = ((now_ms % 1600) * 1000 / 1600) as u16;
                apply_complex(&ui, anim_milli, snapshot.fps);
            }
        }

        let draw_t0 = esp_hal::time::Instant::now()
            .duration_since_epoch()
            .as_micros();
        let rendered = window.draw_if_needed(|renderer| {
            renderer.render_by_line(platform::DisplayLineBuffer {
                display: &mut display,
                buffer: &mut line_buffer,
            });
        });

        let step_us = (board::board_uptime_ns() / 1000)
            .saturating_sub(step_start_us)
            .min(u32::MAX as u64) as u32;
        if rendered {
            monitor::add_frame();
            monitor::add_main_busy_us(step_us);
            draw_us += (esp_hal::time::Instant::now()
                .duration_since_epoch()
                .as_micros()
                - draw_t0) as u64;
            if let Some(prev) = last_frame_start_us {
                phase_period_us += step_start_us.saturating_sub(prev);
                phase_period_n += 1;
            }
            last_frame_start_us = Some(step_start_us);
            phase_frames += 1;
            if phase_frames >= 60 {
                let render_us = platform::RENDER_US.swap(0, core::sync::atomic::Ordering::Relaxed);
                let write_us = platform::WRITE_US.swap(0, core::sync::atomic::Ordering::Relaxed);
                let lines = platform::LINE_COUNT.swap(0, core::sync::atomic::Ordering::Relaxed);
                let pixels = platform::SPAN_PIXELS.swap(0, core::sync::atomic::Ordering::Relaxed);
                let chunks = platform::SPI_CHUNKS.swap(0, core::sync::atomic::Ordering::Relaxed);
                let n = u64::from(phase_frames);
                let draw_avg = draw_us / n;
                let render_avg = u64::from(render_us) / n;
                let write_avg = u64::from(write_us) / n;
                let internal_avg = draw_avg.saturating_sub(render_avg + write_avg);
                let period_avg = if phase_period_n > 0 {
                    phase_period_us / u64::from(phase_period_n)
                } else {
                    0
                };
                esp_println::println!(
                    "[SPHASE] touch={}us/fr draw={}us/fr render_fn={}us/fr write={}us/fr internal={}us/fr lines={}/fr pixels={}/fr chunks={}/fr bytes={}/fr period={}us/fr",
                    touch_us / n,
                    draw_avg,
                    render_us / phase_frames,
                    write_us / phase_frames,
                    internal_avg,
                    lines / phase_frames,
                    pixels / phase_frames,
                    chunks / phase_frames,
                    (u64::from(pixels) * 2) / n,
                    period_avg
                );
                touch_us = 0;
                draw_us = 0;
                phase_frames = 0;
                phase_period_us = 0;
                phase_period_n = 0;
                last_frame_start_us = None;
            }
        }
        // Image page: loop one frame per rendered frame (no wall-clock
        // pacing); the property change schedules the next draw.
        if rendered && ui.get_high_refresh() && ui.get_test_image() {
            image_frame = next_image_frame(image_frame);
            ui.set_image_frame(image_frame);
        }
        // High-refresh (mirui/ui1 transplant): yield every 16th
        // loop iteration with a 1 us timer instead of 1 ms every
        // iteration (~1 ms dead time per frame at 180 FPS).
        // Sampler liveness verified by MON lines in capture.
        if ui.get_high_refresh() {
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
