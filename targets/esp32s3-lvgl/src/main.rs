//! ESP32-S3 firmware: LVGL (oxivgl) four-page test firmware.
//!
//! Boot: `esp_hal::init` -> `board::init` (internal-first heaps, PSRAM,
//! totals capture, `esp_rtos::start`, panel/touch/backlight) ->
//! `lvgl_port::init` (LVGL heap pool + draw buffers in PSRAM, PARTIAL
//! display, pointer indev) -> `Ui::new(initial)` (boot page selected by
//! `boot-bar|boot-ring|boot-complex|boot-image`, default BAR) -> loop:
//! wall-clock permille/pct poke, touch-release page flip, one
//! `lv_timer_handler`, [LVPHASE] every 60 presented frames, [LVGL] fps
//! every 1 s. Same board and same data口径 as the eg/mirui/Slint twins;
//! only the UI backend differs.

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod lvgl_port;
mod touch;
mod ui;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;

use ui::{Dash, Page, Ui, UiTick};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[PANIC] {info}");
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

/// Boot page from cargo features (default BAR when none is selected).
fn initial_page() -> Page {
    #[cfg(feature = "boot-ring")]
    {
        return Page::Ring;
    }
    #[cfg(feature = "boot-complex")]
    {
        return Page::Complex;
    }
    #[cfg(feature = "boot-image")]
    {
        return Page::Image;
    }
    #[cfg(feature = "boot-dashboard")]
    {
        return Page::Dashboard;
    }
    #[allow(unreachable_code)]
    Page::Bar
}

fn page_name(page: Page) -> &'static str {
    match page {
        Page::Bar => "BAR",
        Page::Ring => "RING",
        Page::Complex => "COMPLEX",
        Page::Image => "IMAGE",
        Page::Dashboard => "DASHBOARD",
    }
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // Board bring-up identical to the eg/mirui/Slint targets: heaps
    // registered before any large allocation, totals captured as the
    // pre-allocation baseline for the 1 s heap log.
    let parts = board::init(peripherals);
    let heap_internal_total = parts.heap_internal_total;
    let psram_total = parts.psram_total;
    // Backlight stays at its init duty for the whole run: in this
    // firmware a touch release flips the page (eg cycles the backlight
    // instead), so the LEDC channel is held, never driven again.
    let _backlight = parts.backlight;
    esp_println::println!(
        "[INFO][{}] BOOT: board initialized heap_total={} psram_total={} bytes (LVGL)",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // LVGL port init allocates its PSRAM pool/draw buffers internally,
    // after heap registration (same post-board allocation habit as eg).
    let mut port = lvgl_port::Port::init(parts.display, parts.touch);

    let initial = initial_page();
    let mut ui = Ui::new(initial);
    esp_println::println!("[LVGL] built page={}", page_name(initial));

    let now_us = || board::board_uptime_ns() / 1000;

    // 1 s fps window: presented frames counted per window.
    let mut fps: u32 = 0;
    let mut fps_window_start_us = now_us();
    let mut fps_window_presented = port.presented();
    let mut dash = Dash::default();

    // Image page: one frame per presented frame, starting at index 0
    // for the first presented frame (eg口径).
    let mut image_frame: u32 = 0;
    let mut last_presented_seen = port.presented();

    // [LVPHASE] accumulators over the current 60-presented window.
    let mut stat_frames: u32 = 0;
    let mut stat_handler_us: u64 = 0;
    let mut stat_flush_us: u64 = 0;
    let mut stat_bytes: u64 = 0;
    let mut stat_chunks: u64 = 0;
    let mut stat_window_start_us = now_us();
    let mut window_handler_us: u64 = 0;

    // High-refresh yield pacing copied from eg: every 16th loop
    // iteration yields for 1 µs instead of sleeping per iteration.
    let mut since_yield: u32 = 0;

    loop {
        let now = now_us();

        // Presented-frame edges advance the image page (delta, modulo 6).
        let presented_now = port.presented();
        if presented_now != last_presented_seen {
            let delta = presented_now.wrapping_sub(last_presented_seen);
            image_frame = (image_frame + delta) % 6;
            last_presented_seen = presented_now;
        }

        // Data口径 shared with the twins: 1.6 s wall-clock sawtooth.
        let permille = ((now % 1_600_000) / 160) as u32;
        let tick = UiTick {
            permille,
            pct: permille / 100,
            fps,
            image_frame,
            dash,
        };

        if port.touch_released_edge() {
            ui.next_page();
        }
        ui.update(&tick);

        let handler_t0 = now_us();
        let _delay_ms = port.handler();
        let handler_us = now_us().saturating_sub(handler_t0);

        let (p_delta, flush_us, bytes, chunks) = port.take_flush_stats();
        stat_frames += p_delta;
        stat_handler_us += handler_us;
        window_handler_us += handler_us;
        stat_flush_us += u64::from(flush_us);
        stat_bytes += u64::from(bytes);
        stat_chunks += u64::from(chunks);
        if stat_frames >= 60 {
            let n = u64::from(stat_frames);
            let render_us = stat_handler_us.saturating_sub(stat_flush_us) / n;
            let period_us = now_us().saturating_sub(stat_window_start_us) / n;
            esp_println::println!(
                "[LVPHASE] frames={} render={}us flush={}us period={}us bytes={} chunks={}",
                stat_frames,
                render_us,
                stat_flush_us / n,
                period_us,
                stat_bytes / n,
                stat_chunks / n
            );
            stat_frames = 0;
            stat_handler_us = 0;
            stat_flush_us = 0;
            stat_bytes = 0;
            stat_chunks = 0;
            stat_window_start_us = now_us();
        }

        // 1 s window: fps + heap usage (eg/mirui-core free_caps style).
        if now.saturating_sub(fps_window_start_us) >= 1_000_000 {
            let window_us = now.saturating_sub(fps_window_start_us).max(1);
            fps = presented_now.saturating_sub(fps_window_presented);
            fps_window_presented = presented_now;
            fps_window_start_us = now;
            let heap_used_kib = heap_internal_total.saturating_sub(
                esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::Internal.into()) as u32,
            ) / 1024;
            let psram_used_kib = psram_total.saturating_sub(
                esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32,
            ) / 1024;
            let heap_total_kib = heap_internal_total / 1024;
            let psram_total_kib = psram_total / 1024;
            // LVGL TLSF pool usage (percent computed by LVGL itself).
            let mut mon = oxivgl_sys::lv_mem_monitor_t::default();
            // SAFETY: mon is a valid out-param; LVGL heap is initialized.
            unsafe { oxivgl_sys::lv_mem_monitor(&mut mon) };
            dash = Dash {
                fps,
                heap_int_pct: heap_used_kib * 100 / heap_total_kib.max(1),
                heap_int_used_kib: heap_used_kib,
                heap_int_total_kib: heap_total_kib,
                psram_pct: psram_used_kib * 100 / psram_total_kib.max(1),
                psram_used_kib,
                psram_total_kib,
                lvgl_pct: u32::from(mon.used_pct),
                busy_pct: ((window_handler_us * 100 / window_us).min(100)) as u32,
            };
            window_handler_us = 0;
            esp_println::println!(
                "[LVGL] fps={} heap_used={} KiB psram_used={} KiB",
                fps,
                heap_used_kib,
                psram_used_kib
            );
        }

        since_yield += 1;
        if since_yield >= 16 {
            since_yield = 0;
            Timer::after_micros(1).await;
        }
    }
}
