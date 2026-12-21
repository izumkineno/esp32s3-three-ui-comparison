//! ESP32-S3 core-only single-view demo firmware: the SAME five demo
//! pages as targets/esp32s3-mini (dashboard + bar/ring/complex/image)
//! but rendered by ONE paint-only component with bitmap-font text
//! (app-mirui-core crate). Trimmed shell: no Perf/Phase plugins, no sampler
//! task — the main loop publishes the 1 s snapshot itself, advances
//! anim_pct on animation pages and image_frame on the image page.
//! Tap anywhere cycles pages (model.next_page via on Tap).

#![no_std]
#![no_main]

extern crate alloc;

mod backlight;
mod board;
mod display;
mod surface;
mod touch;

use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::clock::CpuClock;
use mirui::app::StepOutcome;
use mirui::prelude::*;
use wsesp32_app_mirui_core::{next_image_frame, CoreSnapshot, PAGE_BAR, PAGE_BIND, PAGE_IMAGE, PAGE_LAYOUT, PAGE_RING};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[ERROR][{}] PANIC: {}", module_path!(), info);
    loop {}
}

// This creates the application descriptor required by the esp-idf bootloader.
esp_bootloader_esp_idf::esp_app_desc!();

fn used_kib(total: u32, cap: esp_alloc::MemoryCapability) -> u32 {
    let free = esp_alloc::HEAP.free_caps(cap.into()) as u32;
    total.saturating_sub(free) / 1024
}

/// Diagnostic snapshot dump (`walk-probe` only): ECS storage
/// accounting + text residency + drained walk counters, via mirui's
/// diagnostics API. Allocation is diagnostic-only.
#[cfg(feature = "walk-probe")]
fn print_diagnostics<B: mirui::surface::Surface>(
    app: &mirui::app::App<B>,
    tag: &str,
    heap_internal_total: u32,
) {
    let snap = app.diagnostics_snapshot();
    let mut buf = alloc::string::String::new();
    let _ = snap.format(&mut buf);
    esp_println::println!(
        "[UI1] {} heap_used={} KiB\n{}",
        tag,
        used_kib(heap_internal_total, esp_alloc::MemoryCapability::Internal),
        buf.trim_end()
    );
}

/// Walk-probe accumulator (`walk-probe` feature only): phase-ns sums
/// plus exact `WalkProbeStats` counter sums over the counted frames.
/// Printed once as a single `[WALK]` line; never used otherwise.
#[cfg(feature = "walk-probe")]
#[derive(Default)]
struct WalkProbeAgg {
    input_ns: u64,
    systems_ns: u64,
    layout_ns: u64,
    render_ns: u64,
    flush_ns: u64,
    seed_prev_ns: u64,
    visible_dirty_candidates: u64,
    visible_dirty_ancestor_steps: u64,
    collect_full_calls: u64,
    collect_full_nodes: u64,
    collect_subtree_scan_nodes: u64,
    collect_paint_only_calls: u64,
    collect_paint_only_candidates: u64,
    collect_paint_only_updates: u64,
    ack_full_calls: u64,
    ack_full_nodes: u64,
    ack_paint_only_calls: u64,
    ack_paint_only_updates: u64,
    layout_refresh_nodes: u64,
    render_regions: u64,
    render_node_entries: u64,
    render_skipped_nodes: u64,
    render_view_paints: u64,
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
        "[INFO][{}] BOOT ui1 heap_total={} psram_total={} bytes",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    let mut app = match App::builder(board_parts.surface)
        .with_config(AppConfig::mcu_standard().with_motion_policy(MotionPolicy::Reduced))
        .with_fonts(wsesp32_app_mirui_core::font_manager())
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

    let initial = CoreSnapshot {
        heap_total_kib: heap_internal_total / 1024,
        psram_total_kib: psram_total / 1024,
        flash_total_kib: board::FLASH_TOTAL_BYTES / 1024,
        ..CoreSnapshot::default()
    };
    let handle = wsesp32_app_mirui_core::install(&mut app, initial);
    let bar_prog_entity = wsesp32_app_mirui_core::bar_prog_entity(&app.world);
    let ring_quad_entities = wsesp32_app_mirui_core::ring_quad_entities(&app.world);
    // Digit textures in a PSRAM (External) backing allocation:
    // rodata blits read through XIP flash (render 24 ms measured)
    // and a plain heap Vec lands in internal DRAM.
    let digit_layout =
        core::alloc::Layout::from_size_align(70_000, 16).expect("digit backing layout");
    let digit_ptr = unsafe {
        esp_alloc::HEAP.alloc_caps(esp_alloc::MemoryCapability::External.into(), digit_layout)
    };
    assert!(!digit_ptr.is_null(), "digit backing allocation failed");
    let digit_backing: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(digit_ptr, 70_000) };
    app.world
        .insert_resource(wsesp32_app_mirui_core::DigitCache::bake_into(digit_backing));

    esp_println::println!(
        "[UI1] built heap_used={} KiB psram_used={} KiB",
        used_kib(heap_internal_total, esp_alloc::MemoryCapability::Internal),
        used_kib(psram_total, esp_alloc::MemoryCapability::External),
    );
    #[cfg(feature = "walk-probe")]
    print_diagnostics(&app, "diag(built)", heap_internal_total);
    // Walk probe (diagnostic-only, `walk-probe` feature): request
    // phase timings, boot straight to the BAR page (one advance:
    // dashboard -> BAR), then aggregate 30 steady-state Presented
    // BAR frames in the loop below. The first Presented frame is
    // discarded as warmup (see the Presented arm). No reporter
    // plugin is installed; firmware behavior is otherwise unchanged.
    #[cfg(feature = "walk-probe")]
    app.request_timings(true);
    // boot-bar: same single dashboard -> BAR advance, no request_timings.
    #[cfg(any(feature = "walk-probe", feature = "boot-bar"))]
    handle.next_page();
    // boot-ring/complex/image: advance dashboard -> ... -> target page
    // (mutually exclusive with boot-bar; use one boot-* feature per build).
    #[cfg(feature = "boot-ring")]
    for _ in 0..2 {
        handle.next_page();
    }
    #[cfg(feature = "boot-complex")]
    for _ in 0..3 {
        handle.next_page();
    }
    #[cfg(feature = "boot-image")]
    for _ in 0..4 {
        handle.next_page();
    }
    #[cfg(feature = "walk-probe")]
    let mut walk_agg = WalkProbeAgg::default();
    #[cfg(feature = "walk-probe")]
    let mut walk_ops: u32 = 0;
    #[cfg(feature = "walk-probe")]
    let mut walk_windows: u8 = 0;
    #[cfg(feature = "walk-probe")]
    let mut walk_warmed = false;
    #[cfg(feature = "walk-probe")]
    let walk_done = false;

    let mut steps: u64 = 0;
    let mut window_presented: u64 = 0;
    let mut window_busy_us: u64 = 0;
    let mut last_snap_us = board::board_uptime_ns() / 1000;
    let mut ring_poked_pct: u8 = 0;
    let mut ring_poked_valid = false;
    loop {
        let step_start_us = board::board_uptime_ns() / 1000;
        let result = app.try_step();
        #[cfg(feature = "walk-probe")]
        let walk_frame_stats = mirui::core::perf::take_walk_probe_stats();
        let step_us = (board::board_uptime_ns() / 1000).saturating_sub(step_start_us);
        window_busy_us += step_us;
        match result {
            Ok(StepOutcome::Presented) => {
                steps += 1;
                window_presented += 1;
                #[cfg(feature = "walk-probe")]
                if !walk_done {
                    if !walk_warmed {
                        // First BAR frame is the page-switch/full
                        // first paint (plus any install-time work):
                        // discard its timings and drain the counters
                        // so the 30 counted frames are steady-state
                        // BAR animation frames only.
                        walk_warmed = true;
                        print_diagnostics(&app, "diag(first-frame)", heap_internal_total);
                    } else {
                        if let Some(timings) =
                            app.world.resource::<mirui::ecs::FrameTimings>()
                        {
                            walk_agg.input_ns += timings.input_ns().unwrap_or(0);
                            walk_agg.systems_ns += timings.systems_ns().unwrap_or(0);
                            walk_agg.layout_ns += timings.layout_ns().unwrap_or(0);
                            walk_agg.render_ns += timings.render_ns().unwrap_or(0);
                            walk_agg.flush_ns += timings.flush_ns().unwrap_or(0);
                            walk_agg.seed_prev_ns += timings.seed_prev_ns().unwrap_or(0);
                        }
                        let stats = walk_frame_stats;
                        walk_agg.visible_dirty_candidates +=
                            u64::from(stats.visible_dirty_candidates);
                        walk_agg.visible_dirty_ancestor_steps +=
                            u64::from(stats.visible_dirty_ancestor_steps);
                        walk_agg.collect_full_calls += u64::from(stats.collect_full_calls);
                        walk_agg.collect_full_nodes += u64::from(stats.collect_full_nodes);
                        walk_agg.collect_subtree_scan_nodes +=
                            u64::from(stats.collect_subtree_scan_nodes);
                        walk_agg.collect_paint_only_calls +=
                            u64::from(stats.collect_paint_only_calls);
                        walk_agg.collect_paint_only_candidates +=
                            u64::from(stats.collect_paint_only_candidates);
                        walk_agg.collect_paint_only_updates +=
                            u64::from(stats.collect_paint_only_updates);
                        walk_agg.ack_full_calls += u64::from(stats.ack_full_calls);
                        walk_agg.ack_full_nodes += u64::from(stats.ack_full_nodes);
                        walk_agg.ack_paint_only_calls +=
                            u64::from(stats.ack_paint_only_calls);
                        walk_agg.ack_paint_only_updates +=
                            u64::from(stats.ack_paint_only_updates);
                        walk_agg.layout_refresh_nodes +=
                            u64::from(stats.layout_refresh_nodes);
                        walk_agg.render_regions += u64::from(stats.render_regions);
                        walk_agg.render_node_entries +=
                            u64::from(stats.render_node_entries);
                        walk_agg.render_skipped_nodes +=
                            u64::from(stats.render_skipped_nodes);
                        walk_agg.render_view_paints +=
                            u64::from(stats.render_view_paints);
                        walk_ops += 1;
                        if walk_ops >= 30 {
                            walk_windows += 1;
                            esp_println::println!(
                                "[WALK] window={} ops={} input_ns={} systems_ns={} layout_ns={} render_ns={} flush_ns={} seed_prev_ns={} visible_dirty_candidates={} visible_dirty_ancestor_steps={} collect_full_calls={} collect_full_nodes={} collect_subtree_scan_nodes={} collect_paint_only_calls={} collect_paint_only_candidates={} collect_paint_only_updates={} ack_full_calls={} ack_full_nodes={} ack_paint_only_calls={} ack_paint_only_updates={} layout_refresh_nodes={} render_regions={} render_node_entries={} render_skipped_nodes={} render_view_paints={}",
                                walk_windows,
                                walk_ops,
                                walk_agg.input_ns,
                                walk_agg.systems_ns,
                                walk_agg.layout_ns,
                                walk_agg.render_ns,
                                walk_agg.flush_ns,
                                walk_agg.seed_prev_ns,
                                walk_agg.visible_dirty_candidates,
                                walk_agg.visible_dirty_ancestor_steps,
                                walk_agg.collect_full_calls,
                                walk_agg.collect_full_nodes,
                                walk_agg.collect_subtree_scan_nodes,
                                walk_agg.collect_paint_only_calls,
                                walk_agg.collect_paint_only_candidates,
                                walk_agg.collect_paint_only_updates,
                                walk_agg.ack_full_calls,
                                walk_agg.ack_full_nodes,
                                walk_agg.ack_paint_only_calls,
                                walk_agg.ack_paint_only_updates,
                                walk_agg.layout_refresh_nodes,
                                walk_agg.render_regions,
                                walk_agg.render_node_entries,
                                walk_agg.render_skipped_nodes,
                                walk_agg.render_view_paints,
                            );
                            walk_ops = 0;
                            walk_agg = WalkProbeAgg::default();
                            if walk_windows >= 6 {
                                walk_windows = 0;
                            }
                        }
                    }
                }
            }
            Ok(StepOutcome::Idle) => {
                Timer::after_millis(5).await;
            }
            Ok(StepOutcome::Quit) => break,
            Err(e) => {
                esp_println::println!("[WARN][{}] STEP_ERR {:?}", module_path!(), e);
                Timer::after_millis(50).await;
            }
        }
        let now_us = board::board_uptime_ns() / 1000;
        // Animation drivers: frame advance on the image page,
        // sawtooth anim on bar/ring/complex, static on dashboard.
        let page = handle.page();
        if page != PAGE_RING {
            ring_poked_valid = false;
        }
        if page == PAGE_IMAGE {
            let next = next_image_frame(handle.image_frame());
            handle.set_image_frame(next);
        } else if page == PAGE_LAYOUT {
            // Layout page: rotate the row width tables every 1.6 s so the
            // Column/Row containers visibly reflow the cells.
            let mode = ((now_us / 1_600_000) % 3) as u8;
            if mode != handle.layout_mode() {
                handle.set_layout_mode(mode);
            }
        } else if page != 0 {
            // Fractional sawtooth (no 16 ms tick): permille of the
            // 1.6 s sweep quantized to 0.16 ms steps, so the bar
            // band invalidates every step and presented rate is
            // step-cost limited. anim_pct (ring/complex) derives
            // from it and still changes only every 16 ms by value.
            let permille = ((now_us % 1_600_000) * 10_000 / 1_600_000) as u16;
            // Bar anim bypasses the reactive binding effect chain
            // (~0.8 ms/step measured): poke the prop + visual
            // invalidation directly, same as the binding commit.
            if page == PAGE_BAR {
                if let Some(bar_prog) = bar_prog_entity {
                    wsesp32_app_mirui_core::set_bar_anim(
                        &mut app.world,
                        bar_prog,
                        Fixed::from_int(i32::from(permille)),
                    );
                }
            }
            if page == PAGE_RING {
                let rpct = (permille / 100) as u8;
                if !ring_poked_valid || ring_poked_pct != rpct {
                    let cur = wsesp32_app_mirui_core::ring_active_quadrants(rpct);
                    let prev = if ring_poked_valid {
                        wsesp32_app_mirui_core::ring_active_quadrants(ring_poked_pct)
                    } else {
                        [true; 4]
                    };
                    for (i, ent) in ring_quad_entities.iter().enumerate() {
                        if prev[i] || cur[i] {
                            if let Some(ent) = ent {
                                wsesp32_app_mirui_core::set_ring_anim(
                                    &mut app.world,
                                    *ent,
                                    Fixed::from_int(i32::from(rpct)),
                                );
                            }
                        }
                    }
                    ring_poked_pct = rpct;
                    ring_poked_valid = true;
                }
            }
            let pct = (permille / 100) as u8;
            if pct != handle.anim_pct() {
                handle.set_anim_pct(pct);
                if page == PAGE_BIND {
                    handle.set_bind_anim(u16::from(pct) * 7);
                }
            }
        }
        // 1 s snapshot publish (replaces the demo's sampler task).
        let elapsed_us = now_us.saturating_sub(last_snap_us);
        if elapsed_us >= 1_000_000 {
            let cpu0 = (window_busy_us * 100 / elapsed_us).min(100) as u8;
            let snapshot = CoreSnapshot {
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
                "[UI1] steps={} fps={} heap_used={} KiB psram_used={} KiB",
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
