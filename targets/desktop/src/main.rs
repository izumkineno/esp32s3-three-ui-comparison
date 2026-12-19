//! Desktop SDL smoke target: same `install` + compose path as the
//! firmware, with a fake sampler thread publishing demo snapshots
//! once per second.
//!
//! The model handle is `!Send` (mirui `ModelRef` wraps
//! `Rc<Weak<dyn ModelAccess>>` with no `Send`/`Sync` bounds — true
//! even with mirui's `sync` feature, which only retargets resource
//! storage), so the sampler thread cannot own the handle. Instead
//! the thread produces snapshots into an `Arc<Mutex<…>>` (the same
//! "sampler builds a `MonitorSnapshot`" half of the firmware flow)
//! and the main thread publishes them via `handle.update(&snapshot)`
//! between `try_step()` calls — the same synchronous write the
//! firmware sampler task performs on its executor thread.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mirui::app::plugins::StdInstantClockPlugin;
use mirui::app::StepOutcome;
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use wsesp32_app::{install, MonitorSnapshot};

/// Labelled DEMO constants for the smoke window (not measured values);
/// `uptime_s` and `core0_pct` tick so the 1 s refresh path is visible.
fn demo_snapshot(uptime_s: u64) -> MonitorSnapshot {
    MonitorSnapshot {
        core0_pct: ((23 + uptime_s * 3) % 100) as u8,
        core1_pct: 0,
        heap_used_kib: 41,
        heap_total_kib: 320,
        psram_used_kib: 506,
        psram_total_kib: 8192,
        flash_used_kib: 2800,
        flash_total_kib: 16384,
        uptime_s,
        fps: 60,
    }
}

/// Latest snapshot produced by the fake sampler, plus a sequence
/// counter so the main thread publishes each sample exactly once.
struct SharedSnapshot {
    snapshot: MonitorSnapshot,
    seq: u64,
}

fn main() {
    // 360x360 mirrors the firmware geometry (`display::LCD_WIDTH` /
    // `LCD_HEIGHT` in targets/esp32s3/src/display.rs) — keep in sync
    // manually; a size change must update both (see the size/flash
    // checklist in targets/esp32s3/src/board.rs).
    let surface = SdlSurface::new("wsesp32 monitor", 360, 360);
    let mut app = App::builder(surface)
        .with_fonts(wsesp32_app::font_manager())
        .build();
    app.add_plugin(StdInstantClockPlugin);
    app.with_default_systems();

    let handle = install(&mut app, demo_snapshot(0));

    let shared = Arc::new(Mutex::new(SharedSnapshot {
        snapshot: demo_snapshot(0),
        seq: 0,
    }));
    let producer = Arc::clone(&shared);
    thread::spawn(move || {
        let mut uptime_s = 0u64;
        loop {
            thread::sleep(Duration::from_secs(1));
            uptime_s += 1;
            let mut guard = producer.lock().expect("snapshot mutex poisoned");
            guard.snapshot = demo_snapshot(uptime_s);
            guard.seq += 1;
        }
    });

    let mut published_seq = 0u64;
    loop {
        {
            let guard = shared.lock().expect("snapshot mutex poisoned");
            if guard.seq != published_seq {
                handle.update(&guard.snapshot);
                published_seq = guard.seq;
            }
        }
        match app.try_step() {
            Ok(StepOutcome::Presented) => {}
            Ok(StepOutcome::Idle) => thread::sleep(Duration::from_millis(5)),
            Ok(StepOutcome::Quit) => break,
            Err(e) => {
                eprintln!("wsesp32-desktop: step error: {e:?}");
                break;
            }
        }
    }
}
