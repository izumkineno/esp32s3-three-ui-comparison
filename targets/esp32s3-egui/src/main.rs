//! ESP32-S3 firmware: embedded-gui system-resource-monitor demo.
//!
//! Same board, sampler, snapshots and five pages as the mirui
//! (`targets/esp32s3`), mirui-core (`targets/esp32s3-mirui-core`) and
//! embedded-graphics (`targets/esp32s3-eg`) twins — only the UI
//! backend differs (`wsesp32-app-egui`, the `embedded-gui` crate): a
//! retained widget tree with dirty-region rendering pushed straight
//! to the QSPI panel through a scratch row buffer
//! (`render_dirty_buffered`), no full-screen framebuffer.
//!
//! Boot page is `BOOT_PAGE` in `wsesp32-app-egui` (dashboard by
//! default); the footer buttons cycle the test pages, and for
//! per-page benchmark captures flip `BOOT_PAGE`, rebuild, reflash.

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
use static_cell::StaticCell;
use embassy_time::Timer;
use embedded_graphics_core::pixelcolor::RgbColor;
use embedded_gui::{
    prelude::*,
    style::Theme,
};
use esp_hal::clock::CpuClock;
use wsesp32_app_egui::{
    build_page, clicked_id, next_test_page, update_dashboard_values, DemoGui, DemoState,
    MonitorData, WidgetIds, Widgets, BOOT_PAGE, FRAME_COUNT, PAGE_BAR, PAGE_DASHBOARD, PAGE_IMAGE,
};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("PANIC {}", info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

fn used_kib(total: u32, cap: esp_alloc::MemoryCapability) -> u32 {
    total.saturating_sub(esp_alloc::HEAP.free_caps(cap.into()) as u32) / 1024
}

/// Push a fresh snapshot into the dashboard widgets: value texts via
/// `update_dashboard_values`, bar fractions via `set_progress`.
fn refresh_dashboard(gui: &mut DemoGui, state: &DemoState, ids: &WidgetIds, data: &MonitorData) {
    let fracs = update_dashboard_values(state, data);
    for (bar, frac) in ids.dash_bars.iter().zip(fracs.iter()) {
        if let Some(id) = bar {
            if gui.set_progress(*id, *frac).is_err() {
                esp_println::println!("[EGUI_ERR] set_progress failed");
            }
        }
    }
    if let Some(id) = ids.uptime {
        let _ = gui.mark_widget_dirty(id);
    }
    for value in ids.dash_values.iter() {
        if let Some(id) = value {
            let _ = gui.mark_widget_dirty(*id);
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // Board bring-up: identical to the other twins (internal-first
    // heaps, PSRAM, unconditional `esp_rtos::start`, panel/touch/
    // backlight).
    let parts = board::init(peripherals);
    let heap_internal_total = parts.heap_internal_total;
    let psram_total = parts.psram_total;
    let mut display = parts.display;
    let mut touch = parts.touch;
    let mut backlight = parts.backlight;
    esp_println::println!(
        "[INFO][{}] BOOT: board initialized heap_total={} psram_total={} bytes (EMBEDDED-GUI)",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // Demo state + widget singletons in static storage (the no_std
    // `LazyLock` equivalent): the async main future cannot hold
    // borrows across `.await`, and the widget tree needs 'static
    // refs. Both structs are a few hundred bytes of .bss; the 607 KiB
    // frame data itself lands in PSRAM via the `Vec` inside.
    static STATE: StaticCell<DemoState> = StaticCell::new();
    static WIDGETS: StaticCell<Widgets> = StaticCell::new();
    let psram_before =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    let state: &'static DemoState = STATE.init(DemoState::new());
    let widgets: &'static Widgets = WIDGETS.init(Widgets::new(state));
    let psram_after =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    esp_println::println!(
        "[INFO][{}] UI: embedded-gui frame cache bytes={} psram_drop={}",
        module_path!(),
        state.frames.byte_len(),
        psram_before.saturating_sub(psram_after)
    );

    // Retained widget tree + dark theme; the scratch row buffer is
    // the only render RAM (no full framebuffer).
    let mut gui: alloc::boxed::Box<DemoGui> =
        alloc::boxed::Box::new(DemoGui::new(Rect::new(0, 0, 360, 360)));
    if let Err(e) = gui.set_theme(Theme::dark()) {
        esp_println::println!("[EGUI_ERR] set_theme {:?}", e);
    }
    let mut scratch = alloc::vec![Rgb565::BLACK; 360 * 8];
    let mut ids = WidgetIds::default();
    if let Err(e) = build_page(&mut gui, state, widgets, &mut ids) {
        esp_println::println!("[EGUI_ERR] build_page {:?}", e);
    }
    let mut page = state.page.get();
    esp_println::println!(
        "[INFO][{}] UI: embedded-gui boot page={} (BOOT_PAGE={})",
        module_path!(),
        page,
        BOOT_PAGE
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
    state.set_fps(0);
    state.set_image_frame(0);
    if page == PAGE_DASHBOARD {
        refresh_dashboard(&mut gui, state, &ids, &initial);
    }

    // Same-executor invariant as the eg twin: the shared cell is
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
    let mut last_spawn_warn_us = board::board_uptime_ns() / 1000;

    let mut touch_down = false;
    let mut last_x: u16 = 0;
    let mut last_y: u16 = 0;
    let mut release_none_streak: u8 = 0;
    let mut prev_fps: u16 = u16::MAX;
    let mut last_uptime_s: u64 = u64::MAX;

    // Diagnostic windows: `[EGUIPHASE]` every 60 presented frames,
    // `[EGUI]` once per second (ui1-style steps/fps/heap line).
    let mut stat_frames: u32 = 0;
    let mut stat_iters: u32 = 0;
    let mut stat_touch_us: u64 = 0;
    let mut stat_sys_us: u64 = 0;
    let mut stat_render_us: u64 = 0;
    let mut stat_work_us: u64 = 0;
    let mut stat_period_us: u64 = 0;
    let mut stat_period_n: u32 = 0;
    let mut stat_bytes: u64 = 0;
    let mut presented_total: u64 = 0;
    let mut last_frame_start_us: Option<u64> = None;
    let mut last_log_us: u64 = 0;
    let mut prev_step_us: u32 = 5;
    let now_us = || board::board_uptime_ns() / 1000;

    loop {
        let step_start_us = now_us();
        stat_iters = stat_iters.wrapping_add(1);
        if sampler_spawn_failed && step_start_us >= last_spawn_warn_us + 1_000_000 {
            last_spawn_warn_us = step_start_us;
            esp_println::println!("[WARN][{}] SAMPLER_SPAWN_ERR still degraded: monitor values stale (initial snapshot)", module_path!());
        }

        let sys_t0 = now_us();
        let data = *shared.borrow();

        // FPS text refresh (1 s sampler cadence): update state texts
        // and re-dirty the animated readout widget, if any.
        if data.fps != prev_fps {
            prev_fps = data.fps;
            state.set_fps(data.fps);
            if let Some(id) = ids.animated {
                let _ = gui.mark_widget_dirty(id);
            }
        }

        page = state.page.get();
        let high_refresh = page != PAGE_DASHBOARD;
        if high_refresh && page != PAGE_IMAGE {
            let now_ms = board::board_uptime_ns() / 1_000_000;
            let anim = ((now_ms % 1600) * 1000 / 1600) as u16;
            state.anim_milli.set(anim);
            if page == PAGE_BAR {
                if let Some(id) = ids.anim_progress {
                    let _ = gui.set_progress(id, f32::from(anim) / 1000.0);
                }
            } else if let Some(id) = ids.animated {
                let _ = gui.mark_widget_dirty(id);
            }
        }
        if page == PAGE_DASHBOARD && data.uptime_s != last_uptime_s {
            last_uptime_s = data.uptime_s;
            refresh_dashboard(&mut gui, state, &ids, &data);
        }

        // Touch poll: 2-consecutive-None release debounce (same as
        // the eg twin). First contact -> Pointer Pressed; debounced
        // release -> Pointer Released at the last position, plus the
        // backlight tap-cycle outside the button strip.
        let touch_t0 = now_us();
        let touch_sample = touch.read();
        let frame_touch_us = now_us().saturating_sub(touch_t0);
        match touch_sample {
            Ok(Some(point)) => {
                if !touch_down {
                    touch_down = true;
                    let _ = gui.handle_input(InputEvent::Pointer {
                        x: i32::from(point.x),
                        y: i32::from(point.y),
                        state: PointerState::Pressed,
                        button: PointerButton::Primary,
                    });
                }
                release_none_streak = 0;
                last_x = point.x;
                last_y = point.y;
            }
            Ok(None) => {
                if touch_down {
                    release_none_streak += 1;
                    if release_none_streak >= 2 {
                        touch_down = false;
                        release_none_streak = 0;
                        let _ = gui.handle_input(InputEvent::Pointer {
                            x: i32::from(last_x),
                            y: i32::from(last_y),
                            state: PointerState::Released,
                            button: PointerButton::Primary,
                        });
                        if last_y < 272 {
                            backlight.cycle();
                        }
                    }
                }
            }
            Err(_) => {}
        }

        // Timers/animation bookkeeping, then semantic events (button
        // clicks drive page switches; the tree is rebuilt per page).
        let _ = gui.tick_input(prev_step_us.clamp(1, 50));
        let mut page_changed = false;
        while let Some(event) = gui.pop_event() {
            if let Some(id) = clicked_id(&event) {
                if Some(id) == ids.mode_btn {
                    state.page.set(next_test_page(page));
                    page_changed = true;
                } else if Some(id) == ids.dash_btn {
                    state.page.set(PAGE_DASHBOARD);
                    page_changed = true;
                }
            }
        }
        if page_changed {
            page = state.page.get();
            if let Err(e) = build_page(&mut gui, state, widgets, &mut ids) {
                esp_println::println!("[EGUI_ERR] build_page {:?}", e);
            }
            if page == PAGE_DASHBOARD {
                last_uptime_s = u64::MAX; // force refresh below
            }
            esp_println::println!("[EGUI] page -> {}", page);
        }
        if page == PAGE_DASHBOARD && data.uptime_s != last_uptime_s {
            last_uptime_s = data.uptime_s;
            refresh_dashboard(&mut gui, state, &ids, &data);
        }
        let frame_sys_us = now_us().saturating_sub(sys_t0).saturating_sub(frame_touch_us);

        // Buffered dirty render straight to the panel.
        let dirty_bytes: u64 = gui
            .dirty_regions()
            .iter()
            .map(|r| u64::from(r.w) * u64::from(r.h) * 2)
            .sum();
        let mut rendered = false;
        let mut flush_failed = false;
        let mut frame_render_us: u64 = 0;
        if !gui.dirty_regions().is_empty() {
            let render_t0 = now_us();
            match gui.render_dirty_buffered(&mut display, &mut scratch) {
                Ok(()) => {
                    gui.clear_dirty();
                    rendered = true;
                }
                Err(e) => {
                    esp_println::println!("[EGUI_FLUSH_ERR] {:?}", e);
                    gui.clear_dirty();
                    flush_failed = true;
                }
            }
            frame_render_us = now_us().saturating_sub(render_t0);
        }

        let step_us = now_us().saturating_sub(step_start_us).min(u32::MAX as u64) as u32;
        if rendered && !flush_failed {
            monitor::add_frame();
            monitor::add_main_busy_us(step_us);
            presented_total += 1;
            stat_frames += 1;
            stat_touch_us += frame_touch_us;
            stat_sys_us += frame_sys_us;
            stat_render_us += frame_render_us;
            stat_work_us += u64::from(step_us);
            stat_bytes += dirty_bytes;
            if let Some(prev) = last_frame_start_us {
                stat_period_us += step_start_us.saturating_sub(prev);
                stat_period_n += 1;
            }
            last_frame_start_us = Some(step_start_us);
            // Image page: advance one frame per presented frame.
            if page == PAGE_IMAGE {
                let next = (state.image_frame.get() + 1) % FRAME_COUNT as u8;
                state.set_image_frame(next);
                if let Some(id) = ids.image {
                    let _ = gui.mark_widget_dirty(id);
                }
            }
            if stat_frames >= 60 {
                let n = u64::from(stat_frames);
                let work = stat_work_us / n;
                let period = if stat_period_n > 0 {
                    stat_period_us / u64::from(stat_period_n)
                } else {
                    0
                };
                esp_println::println!(
                    "[EGUIPHASE] frames={} iters={} touch={}us sys={}us render={}us work={}us period={}us wait={}us dirty_bytes={}",
                    stat_frames,
                    stat_iters,
                    stat_touch_us / n,
                    stat_sys_us / n,
                    stat_render_us / n,
                    work,
                    period,
                    period.saturating_sub(work),
                    stat_bytes / n
                );
                stat_frames = 0;
                stat_iters = 0;
                stat_touch_us = 0;
                stat_sys_us = 0;
                stat_render_us = 0;
                stat_work_us = 0;
                stat_period_us = 0;
                stat_period_n = 0;
                stat_bytes = 0;
                last_frame_start_us = None;
            }
        } else if flush_failed {
            monitor::add_main_busy_us(step_us);
        }

        if step_start_us >= last_log_us + 1_000_000 {
            last_log_us = step_start_us;
            esp_println::println!(
                "[EGUI] steps={} fps={} heap_used={} KiB psram_used={} KiB page={}",
                presented_total,
                data.fps,
                used_kib(heap_internal_total, esp_alloc::MemoryCapability::Internal),
                used_kib(psram_total, esp_alloc::MemoryCapability::External),
                page
            );
        }

        prev_step_us = step_us;
        Timer::after_millis(if high_refresh { 1 } else { 5 }).await;
    }
}
