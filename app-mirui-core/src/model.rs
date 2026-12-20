//! Lean scalar model for the core-only single-view demo: one page
//! enum instead of bool page flags, metric fields as plain scalars.
//! No sampler handle split beyond the standard `#[model]` handle.

/// One sampled instant of system metrics, published by the firmware
/// main loop once per second (no sampler task).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoreSnapshot {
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

/// Page indices for the single-view state machine: tap cycles
/// dashboard -> bar -> ring -> complex -> image -> layout ->
/// dashboard.
pub const PAGE_DASHBOARD: u8 = 0;
pub const PAGE_BAR: u8 = 1;
pub const PAGE_RING: u8 = 2;
pub const PAGE_COMPLEX: u8 = 3;
pub const PAGE_IMAGE: u8 = 4;
pub const PAGE_LAYOUT: u8 = 5;
pub const PAGE_LIST: u8 = 6;
pub const PAGE_TEXT: u8 = 7;
pub const PAGE_BIND: u8 = 8;
pub const PAGE_DRAG: u8 = 9;
pub const PAGE_TRANSFORM: u8 = 10;
pub const PAGE_FULL: u8 = 11;
pub const PAGE_COUNT: u8 = 12;

/// Number of frames in the frame-loop image test asset.
pub const IMAGE_FRAME_COUNT: u8 = 6;

/// Advance the image-test frame index with wrap-around.
pub fn next_image_frame(frame: u8) -> u8 {
    frame.wrapping_add(1) % IMAGE_FRAME_COUNT
}

#[mirui::prelude::model]
pub struct CoreModel {
    #[observe]
    pub page: u8,
    #[observe]
    pub anim_pct: u8,
    #[observe]
    pub anim_permille: u16,
    #[observe]
    pub bind_anim: u16,
    #[observe]
    pub image_frame: u8,
    #[observe]
    pub layout_mode: u8,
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
}

impl CoreModel {
    /// Build the initial model value from a snapshot (plain
    /// constructor, not a model proxy). Boots into the dashboard so
    /// the bitmap-font metrics are the first thing on screen; taps
    /// cycle bar -> ring -> complex -> image.
    pub fn from_snapshot(s: &CoreSnapshot) -> Self {
        Self {
            page: PAGE_DASHBOARD,
            anim_pct: 0,
            anim_permille: 0,
            bind_anim: 0,
            image_frame: 0,
            layout_mode: 0,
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
        }
    }
}

#[mirui::prelude::model]
impl CoreModel {
    /// Publish a fresh snapshot (metric fields only; page/anim/frame
    /// are driven by taps and the main loop respectively).
    pub fn update(&mut self, s: &CoreSnapshot) {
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

    /// Tap anywhere on the single view: advance to the next page.
    pub fn next_page(&mut self) {
        self.page = (self.page + 1) % PAGE_COUNT;
    }

    pub fn set_anim_pct(&mut self, pct: u8) {
        self.anim_pct = pct;
    }

    pub fn set_anim_permille(&mut self, v: u16) {
        self.anim_permille = v;
    }

    pub fn set_bind_anim(&mut self, v: u16) {
        self.bind_anim = v;
    }

    pub fn set_image_frame(&mut self, frame: u8) {
        self.image_frame = frame;
    }
    pub fn set_layout_mode(&mut self, mode: u8) {
        self.layout_mode = mode % 3;
    }
}
