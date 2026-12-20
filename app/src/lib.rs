//! Shared UI for the wsesp32-rs system-resource-monitor demo.
//!
//! Pure UI: this crate is `#![no_std]`, depends only on mirui, and
//! contains no HAL/Embassy types. Targets (firmware, desktop SDL smoke)
//! own the surface and the sampler; both feed the same
//! [`MonitorSnapshot`] into the same model via [`install`].

#![no_std]

extern crate alloc;

pub mod model;
pub mod ui;

pub use model::{
    next_image_frame, MonitorSnapshot, SystemMonitorModel, SystemMonitorModelHandle,
    IMAGE_FRAME_COUNT,
};
pub use ui::{bar_progress_entity, set_bar_anim};

use mirui::core::cache::MaxSize;
use mirui::core::resource::ResourceManager;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager};

/// Bounded font manager for the built-in ASCII font.
///
/// The default constructor is `Unbound`; the spec forbids that on MCU,
/// so the cache gets an explicit 32 KiB byte bound (starting budget —
/// the embedded ASCII atlas itself is borrowed from rodata).
pub fn font_manager() -> FontManager {
    ResourceManager::new(MaxSize::Bytes(32 * 1024), Font::default())
}

/// Register the monitor model seeded with `initial`, compose the
/// dashboard under a fresh root, and return the model handle.
///
/// The returned [`SystemMonitorModelHandle`] is the sampler's write
/// path: the firmware sampler task (plain non-`Send` `Spawner`, plan
/// Option C) and the desktop fake-sampler thread both call
/// `handle.update(&snapshot)` once per second.
pub fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    initial: MonitorSnapshot,
) -> SystemMonitorModelHandle {
    let handle = app
        .add_model(SystemMonitorModel::from_snapshot(&initial))
        .finish();
    app.world.insert_resource(crate::ui::FrameCache::load());
    app.with_widget(crate::ui::quadrant_ring_render::view());
    app.with_widget(crate::ui::spark_art_render::view());
    app.with_widget(crate::ui::tile_art_render::view());
    app.with_widget(crate::ui::frame_art_render::view());
    app.with_widget(crate::ui::bar_progress_render::view());
    let root = app.spawn_root().id();
    app.compose(root, ui::build_dashboard(handle.clone()));
    handle
}
