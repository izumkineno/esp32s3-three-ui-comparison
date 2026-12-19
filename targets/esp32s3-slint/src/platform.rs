//! Slint platform glue for the ESP32-S3 target: a
//! `MinimalSoftwareWindow` (reused row buffer, no full framebuffer)
//! and a `LineBufferProvider` streaming each rendered line span to
//! the ST77916 via `display::St77916Display::write_line`.
//!
//! Adapted from esp_slint `src/ui/platform.rs` (sole deviations: this
//! target's display type and direct `esp_println` logging). Slint is
//! used through its `unsafe-single-threaded` API only, on this
//! executor's main-loop task — the same task that installs the
//! platform, creates the `Dashboard`, and pumps `draw_if_needed`.

use alloc::{boxed::Box, rc::Rc};
use core::ops::Range;

use esp_hal::time::Instant;
use slint::platform::{
    software_renderer::{LineBufferProvider, MinimalSoftwareWindow, Rgb565Pixel},
    Platform,
};

use crate::display::St77916Display;
use core::sync::atomic::{AtomicU32, Ordering};

/// Diagnosis counters (phase research): accumulated inside
/// `process_line`, swapped/reset by the main loop every 60 frames.
pub static RENDER_US: AtomicU32 = AtomicU32::new(0);
pub static WRITE_US: AtomicU32 = AtomicU32::new(0);
pub static LINE_COUNT: AtomicU32 = AtomicU32::new(0);
/// Total pixel spans and 32-pixel SPI chunks pushed per diagnostic window.
pub static SPAN_PIXELS: AtomicU32 = AtomicU32::new(0);
pub static SPI_CHUNKS: AtomicU32 = AtomicU32::new(0);

pub struct EspPlatform {
    window: Rc<MinimalSoftwareWindow>,
}

impl Platform for EspPlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> core::time::Duration {
        core::time::Duration::from_millis(Instant::now().duration_since_epoch().as_millis())
    }
}

/// Renders one Slint line into the reused row buffer span and flushes
/// it to the panel immediately (esp_slint `platform.rs:33-46`).
pub struct DisplayLineBuffer<'a> {
    pub display: &'a mut St77916Display,
    pub buffer: &'a mut [Rgb565Pixel],
}

impl LineBufferProvider for DisplayLineBuffer<'_> {
    type TargetPixel = Rgb565Pixel;

    fn process_line(
        &mut self,
        line: usize,
        range: Range<usize>,
        render_fn: impl FnOnce(&mut [Self::TargetPixel]),
    ) {
        let pixels = &mut self.buffer[range.clone()];
        let span_pixels = range.end.saturating_sub(range.start) as u32;
        let t0 = Instant::now().duration_since_epoch().as_micros();
        render_fn(pixels);
        let t1 = Instant::now().duration_since_epoch().as_micros();
        // `write_line` logs SPI failures itself; a failed span is
        // repainted on the next dirty frame instead of panicking the
        // render loop.
        let _ = self.display.write_line(line, range, pixels);
        let t2 = Instant::now().duration_since_epoch().as_micros();
        RENDER_US.fetch_add(t1.saturating_sub(t0) as u32, Ordering::Relaxed);
        WRITE_US.fetch_add(t2.saturating_sub(t1) as u32, Ordering::Relaxed);
        LINE_COUNT.fetch_add(1, Ordering::Relaxed);
        SPAN_PIXELS.fetch_add(span_pixels, Ordering::Relaxed);
        SPI_CHUNKS.fetch_add((span_pixels + 31) / 32, Ordering::Relaxed);
    }
}

pub fn install_platform(window: Rc<MinimalSoftwareWindow>) {
    slint::platform::set_platform(Box::new(EspPlatform { window })).unwrap();
    esp_println::println!(
        "[INFO][{}] UI: ESP Slint platform installed",
        module_path!()
    );
}
