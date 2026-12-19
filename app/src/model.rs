//! Platform-neutral monitor data: one snapshot is the single truth for
//! both the screen and the serial log (sampled once per second by the
//! target's sampler, copied here, formatted from the same instance).

/// One sampled instant of system resource usage.
///
/// Plain `Copy` data with no HAL/Embassy types, so the shared UI crate
/// stays target-independent: firmware and desktop samplers both build
/// this struct and hand it to [`SystemMonitorModel::update`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonitorSnapshot {
    pub core0_pct: u8,
    pub core1_pct: u8,
    pub heap_used_kib: u32,
    pub heap_total_kib: u32,
    pub psram_used_kib: u32,
    pub psram_total_kib: u32,
    pub flash_used_kib: u32,
    pub flash_total_kib: u32,
    pub uptime_s: u64,
    pub fps: u16,
}

/// The `#[model]` behind the dashboard. `#[observe]` fields generate
/// `field()` getters on [`SystemMonitorModelHandle`]; the `&mut self`
/// [`update`](SystemMonitorModel::update) below publishes atomically.
/// Fields are `pub` so the generated handle getters are usable from
/// the sibling `ui` module (private fields generate private getters).
#[mirui::prelude::model]
pub struct SystemMonitorModel {
    #[observe]
    pub core0_pct: u8,
    #[observe]
    pub core1_pct: u8,
    #[observe]
    pub heap_used_kib: u32,
    #[observe]
    pub heap_total_kib: u32,
    #[observe]
    pub psram_used_kib: u32,
    #[observe]
    pub psram_total_kib: u32,
    #[observe]
    pub flash_used_kib: u32,
    #[observe]
    pub flash_total_kib: u32,
    #[observe]
    pub uptime_s: u64,
    #[observe]
    pub fps: u16,
    #[observe]
    pub high_refresh: bool,
    #[observe]
    pub anim_pct: u8,
    #[observe]
    pub test_ring: bool,
    #[observe]
    pub test_complex: bool,
    #[observe]
    pub test_image: bool,
    #[observe]
    pub image_frame: u8,
}

/// Number of frames in the frame-loop image test asset.
pub const IMAGE_FRAME_COUNT: u8 = 6;

/// Advance the image-test frame index with wrap-around.
pub fn next_image_frame(frame: u8) -> u8 {
    frame.wrapping_add(1) % IMAGE_FRAME_COUNT
}

impl SystemMonitorModel {
    /// Build the initial model value from a snapshot (pre-registration;
    /// plain constructor, not a model proxy).
    pub fn from_snapshot(s: &MonitorSnapshot) -> Self {
        Self {
            core0_pct: s.core0_pct,
            core1_pct: s.core1_pct,
            heap_used_kib: s.heap_used_kib,
            heap_total_kib: s.heap_total_kib,
            psram_used_kib: s.psram_used_kib,
            psram_total_kib: s.psram_total_kib,
            flash_used_kib: s.flash_used_kib,
            flash_total_kib: s.flash_total_kib,
            uptime_s: s.uptime_s,
            fps: s.fps,
            // Boot straight into the image test page (benchmark
            // convenience, user request 2026-12-19): no manual tap
            // through dashboard + test pages. Set `test_image: false`
            // (keeping `test_complex`/`test_ring` false) for bar-first
            // boot.
            high_refresh: true,
            anim_pct: 0,
            test_ring: false,
            test_complex: false,
            test_image: true,
            image_frame: 0,
        }
    }
}

#[mirui::prelude::model]
impl SystemMonitorModel {
    /// Publish a fresh snapshot into the model.
    ///
    /// Load-bearing invariant (plan Option C): this never awaits — the
    /// firmware sampler task calls it directly on the shared executor,
    /// and mirui model writes go through a `RefCell`/`Cell` guard, so
    /// the update must be a short synchronous body.
    pub fn update(&mut self, s: &MonitorSnapshot) {
        self.core0_pct = s.core0_pct;
        self.core1_pct = s.core1_pct;
        self.heap_used_kib = s.heap_used_kib;
        self.heap_total_kib = s.heap_total_kib;
        self.psram_used_kib = s.psram_used_kib;
        self.psram_total_kib = s.psram_total_kib;
        self.flash_used_kib = s.flash_used_kib;
        self.flash_total_kib = s.flash_total_kib;
        self.uptime_s = s.uptime_s;
        self.fps = s.fps;
    }
    /// Flip the high-refresh display mode (dashboard button handler).
    pub fn toggle_high_refresh(&mut self) {
        self.high_refresh = !self.high_refresh;
    }
    /// Cycle bar -> ring -> complex -> image -> bar test page mode
    /// (mode button handler).
    pub fn toggle_test_mode(&mut self) {
        if self.test_image {
            self.test_image = false;
        } else if self.test_complex {
            self.test_complex = false;
            self.test_ring = false;
            self.test_image = true;
        } else if self.test_ring {
            self.test_ring = false;
            self.test_complex = true;
        } else {
            self.test_ring = true;
        }
    }

    /// Set the ping-pong animation position (main-loop 30 FPS tick).
    pub fn set_anim_pct(&mut self, pct: u8) {
        self.anim_pct = pct;
    }

    /// Set the frame-loop image test frame (0..5).
    pub fn set_image_frame(&mut self, frame: u8) {
        self.image_frame = frame;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_frame_advances_with_wrap() {
        assert_eq!(next_image_frame(0), 1);
        assert_eq!(next_image_frame(4), 5);
        assert_eq!(next_image_frame(5), 0);
    }

    #[test]
    fn boots_into_image_page_and_cycles_all_test_pages() {
        let mut model = SystemMonitorModel::from_snapshot(&MonitorSnapshot::default());
        assert!(model.high_refresh);
        assert!(model.test_image);
        assert!(!model.test_ring);
        assert!(!model.test_complex);
        assert_eq!(model.image_frame, 0);

        model.toggle_test_mode();
        assert!(!model.test_image && !model.test_ring && !model.test_complex);
        model.toggle_test_mode();
        assert!(model.test_ring && !model.test_complex && !model.test_image);
        model.toggle_test_mode();
        assert!(!model.test_ring && model.test_complex && !model.test_image);
        model.toggle_test_mode();
        assert!(model.test_image && !model.test_ring && !model.test_complex);

        model.set_image_frame(3);
        assert_eq!(model.image_frame, 3);
    }
}
