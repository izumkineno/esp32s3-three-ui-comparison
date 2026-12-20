#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod model;
mod ui;

pub use model::*;
pub use ui::{
    build_page, clicked_id, update_dashboard_values, DemoGui, DemoState, WidgetIds, Widgets,
    FRAME_COUNT, FRAME_H, FRAME_W, LCD_H, LCD_W,
};
