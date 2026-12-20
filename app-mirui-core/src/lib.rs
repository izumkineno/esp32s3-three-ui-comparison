//! Core-only single-view demo UI: ONE paint-only component renders
//! all five demo pages (dashboard / bar / ring / complex / image) as
//! immediate-mode fills selected by a page scalar, with bitmap-font
//! text. No layout tree of pages, no Text widgets, no per-page
//! bindings — the anti-thesis of the `app` crate's retained tree,
//! kept side by side to measure the B-tier floor for identical
//! content.

#![no_std]

extern crate alloc;

pub mod model;
pub mod ui;
pub use ui::DigitCache;
pub use ui::{bar_prog_entity, ring_active_quadrants, ring_quad_entities, set_bar_anim, set_ring_anim};

pub use model::{
    next_image_frame, CoreModelHandle, CoreSnapshot, PAGE_BAR, PAGE_BIND, PAGE_COMPLEX,
    PAGE_DASHBOARD, PAGE_IMAGE, PAGE_LAYOUT, PAGE_RING,
};

use mirui::core::cache::MaxSize;
use mirui::core::resource::ResourceManager;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager};

/// Bounded font manager (32 KiB byte bound). Registered for parity
/// with the demo shell; the single view draws bitmap glyphs and
/// never shapes text, so the cache stays empty.
pub fn font_manager() -> FontManager {
    ResourceManager::new(MaxSize::Bytes(32 * 1024), Font::default())
}

/// Register the model seeded with `initial`, load the frame cache,
/// and compose the single full-area view. Returns the model handle
/// (the main loop's write path for snapshots and animation).
pub fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    initial: CoreSnapshot,
) -> CoreModelHandle {
    let handle = app.add_model(model::CoreModel::from_snapshot(&initial)).finish();
    app.world.insert_resource(ui::FrameCache::load());
    app.with_widget(ui::core_demo_render::view());
    app.with_widget(ui::bar_digits_render::view());
    app.with_widget(ui::bar_prog_render::view());
    app.with_widget(ui::bar_top_render::view());
    app.with_widget(ui::bar_bottom_render::view());
    app.with_widget(ui::ring_quad_render::view());
    app.with_widget(ui::ring_center_render::view());
    app.with_widget(ui::image_blit_render::view());
    app.with_widget(ui::image_badge_render::view());
    app.with_widget(ui::layout_cell_render::view());
    app.with_widget(ui::bind_cell_render::view());
    let root = app.spawn_root().id();
    app.compose(root, ui::build_core(handle.clone()));
    app.compose(root, ui::build_pages_extra(handle.clone()));
    app.compose(root, ui::build_bind(handle.clone()));
    handle
}
