//! Dashboard: watch-face layout for the round 360x360 panel —
//! title, big uptime clock, and one label/value row plus progress
//! bar per metric, centred inside the circular safe area.

use alloc::format;

use mirui::prelude::backend::{ColorFormat, Texture};
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::Paint;
use mirui::ui::theme::{ColorToken, ThemedColor};

use crate::model::SystemMonitorModel;

/// Split uptime seconds into `(hours, minutes, seconds)` for `h:mm:ss`.
pub(crate) fn split_uptime(uptime_s: u64) -> (u64, u64, u64) {
    (uptime_s / 3600, (uptime_s / 60) % 60, uptime_s % 60)
}

/// Format uptime as `h:mm:ss` (ASCII, built-in font safe).
pub(crate) fn format_uptime(uptime_s: u64) -> alloc::string::String {
    let (h, m, s) = split_uptime(uptime_s);
    format!("{h}:{m:02}:{s:02}")
}

/// Sparkline bar heights (px): `24 + 18*sin(i * 2pi/32)` rounded,
/// mirrored by the embedded-graphics twin's `SPARK_H` table.
const SPARK_H: [i32; 32] = [
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6, 6,
    6, 7, 9, 11, 14, 17, 20,
];

/// Height of sparkline bar `idx` at animation percent `pct` (0..=99):
/// the sine profile shifts by one bar every 5 pct.
pub(crate) fn spark_height(idx: usize, pct: u8) -> i32 {
    let shift = (usize::from(pct) / 5) % 32;
    SPARK_H[(idx + shift) % 32]
}

/// Triangle-wave percentage (0..=100) for complex-page metric row
/// `idx`, driven by the animation percent (0..=99).
pub(crate) fn complex_pct(pct: u8, idx: u8) -> i32 {
    let phase = (i32::from(pct) + i32::from(idx) * 25) % 100;
    if phase < 50 {
        phase * 2
    } else {
        (100 - phase) * 2
    }
}

/// Tile colour for complex-page tile `idx`: cycles four theme tokens
/// every 10 animation pct (mirrors the eg twin's palette cycle).
pub(crate) fn tile_color(idx: usize, pct: u8) -> ColorToken {
    let step = (usize::from(pct) / 10) % 4;
    match (idx + step) % 4 {
        0 => ColorToken::Primary,
        1 => ColorToken::Success,
        2 => ColorToken::SurfaceVariant,
        _ => ColorToken::Outline,
    }
}

// Round 360x360 panel layout: content is vertically centred
// (`justify: Center`) inside a 256 px-wide column (52 px side
// padding), so every row stays inside the circular chord — the
// outermost rows sit mid-panel where the chord is widest. (The
// original top-left anchoring at padding 28 clipped glyphs at
// the curved bezel.)
// Safe-area-aware symmetric vertical padding: 24 px + the target's
// 12 px top/bottom round-panel inset leaves the same 0.5 px centering
// slack as desktop's 28 px, so the 230 px page starts at y=36.5 on
// both surface kinds (image at y=36.5+2.5=39). Horizontal stays 52.
#[compose]
pub(crate) fn build_dashboard(model: model!(SystemMonitorModel)) {
    ui! {
        Column (grow: 1.0, padding: Padding::hv_px(52, 24), gap: 6, justify: JustifyContent::Center, align: AlignItems::Center) {
            View (width: 256, height: 230) {
                Column (visible: ${ !model.high_refresh() }, width: 256, height: Dimension::FULL, gap: 6, justify: JustifyContent::Center, align: AlignItems::Center) {
            Text ("ESP32-S3 MONITOR", font_size: 13, text_color: ColorToken::OnSurfaceVariant)
            Text (text: ${ format_uptime(model.uptime_s()) }, capacity: 16, font_size: 30)
            View (width: 190, height: 2, bg_color: ColorToken::Outline)
            // Bars are plain Views, not ProgressBar: ProgressBar is
            // touch-interactive — a tap sets its value, which then
            // sticks forever for never-changing fields (CPU1 = 0).
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("CPU0", font_size: 13)
                    Text (text: ${ format!("{}%", model.core0_pct()) }, capacity: 16, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(i32::from(model.core0_pct()) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("CPU1", font_size: 13)
                    Text (text: ${ format!("{}%", model.core1_pct()) }, capacity: 16, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(i32::from(model.core1_pct()) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("HEAP", font_size: 13)
                    Text (text: ${ format!("{}/{} KiB", model.heap_used_kib(), model.heap_total_kib()) }, capacity: 32, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(((model.heap_used_kib() * 256) / model.heap_total_kib()) as i32) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("PSRAM", font_size: 13)
                    Text (text: ${ format!("{}/{} KiB", model.psram_used_kib(), model.psram_total_kib()) }, capacity: 32, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(((model.psram_used_kib() * 256) / model.psram_total_kib()) as i32) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("FLASH", font_size: 13)
                    Text (text: ${ format!("{}/{} KiB", model.flash_used_kib(), model.flash_total_kib()) }, capacity: 32, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(((model.flash_used_kib() * 256) / model.flash_total_kib()) as i32) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
            Column (width: 256, gap: 2) {
                Row (width: 256, justify: JustifyContent::SpaceBetween) {
                    Text ("FPS", font_size: 13)
                    Text (text: ${ format!("{}", model.fps()) }, capacity: 16, font_size: 13)
                }
                View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                    View (width: ${ Dimension::px(i32::from(model.fps().min(60)) * 256 / 60) }, height: 6, bg_color: ColorToken::Primary)
                }
            }
                }
                Column (visible: ${ model.high_refresh() }, width: 256, height: Dimension::FULL, gap: 10, justify: JustifyContent::Center, align: AlignItems::Center) {
                    Stack (visible: ${ model.test_ring() && !model.test_complex() && !model.test_image() }, width: 230, height: 230) {
                        Column (width: 230, height: 230) {
                            Row (width: 230, height: 115) {
                                QuadrantRing (width: 115, height: 115, start_deg: ${ Fixed::from_int(270) }, from: ${ quadrant_overlap(model.anim_pct(), 270).0 }, to: ${ quadrant_overlap(model.anim_pct(), 270).1 })
                                QuadrantRing (width: 115, height: 115, start_deg: ${ Fixed::from_int(0) }, from: ${ quadrant_overlap(model.anim_pct(), 0).0 }, to: ${ quadrant_overlap(model.anim_pct(), 0).1 })
                            }
                            Row (width: 230, height: 115) {
                                QuadrantRing (width: 115, height: 115, start_deg: ${ Fixed::from_int(180) }, from: ${ quadrant_overlap(model.anim_pct(), 180).0 }, to: ${ quadrant_overlap(model.anim_pct(), 180).1 })
                                QuadrantRing (width: 115, height: 115, start_deg: ${ Fixed::from_int(90) }, from: ${ quadrant_overlap(model.anim_pct(), 90).0 }, to: ${ quadrant_overlap(model.anim_pct(), 90).1 })
                            }
                        }
                        Column (width: 230, height: Dimension::FULL, gap: 4, justify: JustifyContent::Center, align: AlignItems::Center) {
                            Text ("FPS", font_size: 16, text_color: ColorToken::OnSurfaceVariant)
                            Text (text: ${ format!("{}", model.fps()) }, capacity: 16, font_size: 72)
                            Text (text: ${ if model.fps() > 0 { format!("{:.1} ms / frame", 1000.0 / f32::from(model.fps())) } else { format!("-- ms / frame") } }, capacity: 32, font_size: 10)
                        }
                    }
                    Column (visible: ${ !model.test_ring() && !model.test_complex() && !model.test_image() }, width: 256, gap: 6, align: AlignItems::Center) {
                        Text ("FPS", font_size: 16, text_color: ColorToken::OnSurfaceVariant)
                        Text (text: ${ format!("{}", model.fps()) }, capacity: 16, font_size: 72)
                        Text (text: ${ if model.fps() > 0 { format!("{:.1} ms / frame", 1000.0 / f32::from(model.fps())) } else { format!("-- ms / frame") } }, capacity: 32, font_size: 10)
                        BarProgress (width: 256, height: 14, anim: ${ Fixed::ZERO })
                    }
                    Column (visible: ${ model.test_complex() && !model.test_image() }, width: 256, height: Dimension::FULL, gap: 4, justify: JustifyContent::Center, align: AlignItems::Center) {
                        Row (width: 256, justify: JustifyContent::SpaceBetween) {
                            Text ("COMPLEX TEST", font_size: 13, text_color: ColorToken::OnSurfaceVariant)
                            Text (text: ${ format!("F{} FPS{}", i32::from(model.anim_pct()) * 10, model.fps()) }, capacity: 16, font_size: 13)
                        }
                        SparkArt (width: 256, height: 48, anim: ${ Fixed::from_int(i32::from(model.anim_pct())) })
                        Column (width: 256, gap: 2) {
                            Row (width: 256, justify: JustifyContent::SpaceBetween) {
                                Text ("CPU0", font_size: 13)
                                Text (text: ${ format!("{}%", complex_pct(model.anim_pct(), 0)) }, capacity: 16, font_size: 13)
                            }
                            View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                                View (width: ${ Dimension::px(complex_pct(model.anim_pct(), 0) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                            }
                        }
                        Column (width: 256, gap: 2) {
                            Row (width: 256, justify: JustifyContent::SpaceBetween) {
                                Text ("HEAP", font_size: 13)
                                Text (text: ${ format!("{}%", complex_pct(model.anim_pct(), 1)) }, capacity: 16, font_size: 13)
                            }
                            View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                                View (width: ${ Dimension::px(complex_pct(model.anim_pct(), 1) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                            }
                        }
                        Column (width: 256, gap: 2) {
                            Row (width: 256, justify: JustifyContent::SpaceBetween) {
                                Text ("PSRAM", font_size: 13)
                                Text (text: ${ format!("{}%", complex_pct(model.anim_pct(), 2)) }, capacity: 16, font_size: 13)
                            }
                            View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                                View (width: ${ Dimension::px(complex_pct(model.anim_pct(), 2) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                            }
                        }
                        Column (width: 256, gap: 2) {
                            Row (width: 256, justify: JustifyContent::SpaceBetween) {
                                Text ("FPS", font_size: 13)
                                Text (text: ${ format!("{}%", complex_pct(model.anim_pct(), 3)) }, capacity: 16, font_size: 13)
                            }
                            View (width: 256, height: 6, bg_color: ColorToken::SurfaceVariant) {
                                View (width: ${ Dimension::px(complex_pct(model.anim_pct(), 3) * 256 / 100) }, height: 6, bg_color: ColorToken::Primary)
                            }
                        }
                        TileArt (width: 256, height: 44, anim: ${ Fixed::from_int(i32::from(model.anim_pct())) })
                    }
                    Column (visible: ${ model.test_image() }, width: 256, height: Dimension::FULL) {
                        // The vertically centred page View starts at
                        // y=36.5 in this layout, so a 2.5 px top inset
                        // lands the frame at absolute y=39 (x=52+15=67)
                        // per the 225x225 at (67,39) contract. The
                        // 1/6..6/6 frame badge is painted inside FrameArt
                        // so the changing label never triggers text layout.
                        FrameArt (id: "frame_art", left: 15, top: ${ Dimension::Px(Fixed::from_f32(2.5)) }, width: 225, height: 225, frame_index: ${ Fixed::from_int(i32::from(model.image_frame())) })
                    }
                }
            }
            Row (gap: 8, align: AlignItems::Center) {
                Button (visible: ${ model.high_refresh() }, width: 130, height: 34, normal_color: ColorToken::SurfaceVariant, pressed_color: ColorToken::Primary, text_color: ColorToken::OnSurface) on Tap { model.toggle_test_mode(); } {
                    Text (text: ${ if model.test_image() { "BAR TEST" } else if model.test_complex() { "IMAGE TEST" } else if model.test_ring() { "COMPLEX" } else { "RING TEST" } }, font_size: 13, text_color: ColorToken::OnSurface)
                }
                Button (normal_color: ColorToken::SurfaceVariant, pressed_color: ColorToken::Primary, text_color: ColorToken::OnSurface) on Tap { model.toggle_high_refresh(); } {
                    Text (text: ${ if model.high_refresh() { "DASHBOARD" } else { "FPS TEST" } }, font_size: 13)
                }
            }
            Text ("TAP FOR BACKLIGHT", font_size: 11, text_color: ColorToken::OnSurfaceVariant)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::{
        complex_pct, format_uptime, spark_height, split_uptime, tile_color, FRAMES, FRAME_BYTES,
        FRAME_COUNT, FRAME_SIDE,
    };
    use mirui::prelude::backend::{ColorFormat, Texture};
    use mirui::ui::theme::ColorToken;

    #[test]
    fn splits_uptime() {
        assert_eq!(split_uptime(0), (0, 0, 0));
        assert_eq!(split_uptime(59), (0, 0, 59));
        assert_eq!(split_uptime(60), (0, 1, 0));
        assert_eq!(split_uptime(3661), (1, 1, 1));
        assert_eq!(split_uptime(86399), (23, 59, 59));
        assert_eq!(split_uptime(90061), (25, 1, 1));
    }

    #[test]
    fn formats_uptime_h_mm_ss() {
        assert_eq!(format_uptime(0), "0:00:00");
        assert_eq!(format_uptime(3661), "1:01:01");
        assert_eq!(format_uptime(36000), "10:00:00");
    }

    #[test]
    fn complex_helpers_follow_animation() {
        assert_eq!(spark_height(0, 0), 24);
        assert_eq!(spark_height(8, 0), 42);
        assert_eq!(spark_height(0, 5), 28);
        assert_eq!(complex_pct(0, 0), 0);
        assert_eq!(complex_pct(25, 0), 50);
        assert_eq!(complex_pct(50, 0), 100);
        assert_eq!(complex_pct(75, 0), 50);
        assert_eq!(complex_pct(0, 1), 50);
        assert_eq!(tile_color(0, 0), ColorToken::Primary);
        assert_eq!(tile_color(1, 0), ColorToken::Success);
        assert_eq!(tile_color(0, 10), ColorToken::Success);
    }

    #[test]
    fn frame_asset_is_six_225_square_rgb565_frames() {
        assert_eq!(FRAME_COUNT, usize::from(crate::IMAGE_FRAME_COUNT));
        assert_eq!(FRAMES.len(), FRAME_BYTES * FRAME_COUNT);
        for frame in 0..FRAME_COUNT {
            let start = frame * FRAME_BYTES;
            assert!(Texture::from_static(
                &FRAMES[start..start + FRAME_BYTES],
                FRAME_SIDE,
                FRAME_SIDE,
                ColorFormat::RGB565Swapped,
            )
            .is_ok());
        }
    }

    #[test]
    fn image_page_places_at_67_39_and_renders_frames() {
        use crate::MonitorSnapshot;
        use alloc::{rc::Rc, vec::Vec};
        use core::cell::RefCell;
        use mirui::app::{App, StepOutcome};
        use mirui::surface::framebuf::FramebufSurface;
        use mirui::surface::SafeAreaInsets;
        use mirui::types::{Fixed, PhysicalRect, Rect, Viewport};
        use mirui::ui::render_system::try_update_layout;
        use mirui::ui::ComputedRect;

        let captured = Rc::new(RefCell::new(Vec::<u8>::new()));
        let sink = Rc::clone(&captured);
        let surface = FramebufSurface::with_format(
            360,
            360,
            ColorFormat::RGB565Swapped,
            move |buf: &[u8], _area: PhysicalRect| {
                *sink.borrow_mut() = buf.to_vec();
            },
        );
        let mut app = App::builder(surface)
            .with_fonts(crate::font_manager())
            .build();
        app.with_default_systems();
        let snapshot = MonitorSnapshot {
            heap_total_kib: 320,
            psram_total_kib: 8192,
            flash_total_kib: 16384,
            ..MonitorSnapshot::default()
        };
        let handle = crate::install(&mut app, snapshot);

        // Desktop/headless has no insets; the target BoardSurface reserves
        // 12 px top/bottom. Both must center the page so the 2.5 px inset
        // puts FrameArt at integer absolute (67, 39, 225, 225).
        for insets in [
            SafeAreaInsets::default(),
            SafeAreaInsets {
                top: Fixed::from_int(12),
                right: Fixed::ZERO,
                bottom: Fixed::from_int(12),
                left: Fixed::ZERO,
            },
        ] {
            app.world.insert_resource(insets);
            let root = app.root.expect("root");
            try_update_layout(&mut app.world, root, &Viewport::new(360, 360, Fixed::ONE)).unwrap();
            let frame = app.world.find_by_id("frame_art").expect("frame_art entity");
            let rect = app.world.get::<ComputedRect>(frame).unwrap().0;
            assert_eq!(
                rect,
                Rect {
                    x: Fixed::from_int(67),
                    y: Fixed::from_int(39),
                    w: Fixed::from_int(225),
                    h: Fixed::from_int(225),
                },
                "insets={insets:?}"
            );
        }

        let mut presented = false;
        for _ in 0..8 {
            if matches!(app.try_step(), Ok(StepOutcome::Presented)) {
                presented = true;
                break;
            }
        }
        assert!(presented, "boot image page must present");
        let px = |x: usize, y: usize| -> u16 {
            let fb = captured.borrow();
            let off = (y * 360 + x) * 2;
            u16::from_be_bytes([fb[off], fb[off + 1]])
        };
        assert_eq!(px(67, 39), 0x1863, "frame_01 top-left pixel");
        assert_eq!(px(67 + 112, 39 + 112), 0x62ed, "frame_01 center pixel");
        assert_eq!(px(72, 52), 0x10a3, "frame badge surface pixel");
        assert_ne!(px(76, 45), 0x10a3, "frame badge '1' glyph pixel");

        handle.set_image_frame(1);
        let mut presented = false;
        for _ in 0..8 {
            if matches!(app.try_step(), Ok(StepOutcome::Presented)) {
                presented = true;
                break;
            }
        }
        assert!(presented, "frame update must present");
        assert_eq!(px(67, 39), 0x2083, "frame_02 top-left pixel");
        assert_eq!(px(67 + 112, 39 + 112), 0xa494, "frame_02 center pixel");
        // Root background still fills the panel after removing the
        // redundant page-Column fill (#17171d -> RGB565 0x10a3).
        assert_eq!(px(0, 0), 0x10a3, "root background pixel");
    }
}

/// Lit-segment overlap with one quadrant, as `(from, to)` fractions of
/// the quadrant's 90-degree range. The segment is 90 degrees starting
/// at `pct` * 3.6 degrees (clockwise from top). Quadrants whose
/// overlap is unchanged evaluate to the same fractions, so their
/// paint-only props do not invalidate - only head/tail quadrants
/// repaint per frame.
fn quadrant_overlap(pct: u8, q_start: i32) -> (Fixed, Fixed) {
    let head = Fixed::from_int(i32::from(pct)) * Fixed::from_f32(3.6);
    let qs = Fixed::from_int(q_start);
    let qe = qs + Fixed::from_int(90);
    for cand in [head, head - Fixed::from_int(360)] {
        let s = if cand > qs { cand } else { qs };
        let seg_end = cand + Fixed::from_int(90);
        let e = if seg_end < qe { seg_end } else { qe };
        if e > s {
            let span = Fixed::from_int(90);
            return ((s - qs) / span, (e - qs) / span);
        }
    }
    (Fixed::ZERO, Fixed::ZERO)
}

/// One quadrant (90 degrees) of the FPS test ring: track sector plus
/// the lit sub-sector between `from` and `to` (fractions of the
/// quadrant range from `start_deg`, clockwise). Paint-only props; the
/// circle center is the quadrant corner nearest the ring center, and
/// the widget rect clips the sector to this quadrant.
#[component]
#[derive(Default)]
struct QuadrantRing {
    #[property]
    pub start_deg: Fixed,
    #[property]
    pub from: Fixed,
    #[property]
    pub to: Fixed,
}

#[view(component = QuadrantRing, name = "QuadrantRing", priority = 60)]
pub(crate) fn quadrant_ring_render(
    ring: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let state = paint.state();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let (cx, cy) = if ring.start_deg < Fixed::from_int(1) {
        (rect.x, rect.y + rect.h)
    } else if ring.start_deg < Fixed::from_int(91) {
        (rect.x, rect.y)
    } else if ring.start_deg < Fixed::from_int(181) {
        (rect.x + rect.w, rect.y)
    } else {
        (rect.x + rect.w, rect.y + rect.h)
    };
    let outer = Fixed::from_int(106);
    let inner = Fixed::from_int(94);
    let pt = |r: Fixed, deg: Fixed| Point {
        x: cx + r * Fixed::cos_deg(deg - Fixed::from_int(90)),
        y: cy + r * Fixed::sin_deg(deg - Fixed::from_int(90)),
    };
    let sector = |a0: Fixed, a1: Fixed| -> Path {
        let span = a1 - a0;
        let steps = (span / Fixed::from_f32(7.5)).to_int().max(1);
        let mut path = Path::new();
        for i in 0..=steps {
            let a = a0 + span * Fixed::from_int(i) / Fixed::from_int(steps);
            if i == 0 {
                path.move_to(pt(outer, a));
            } else {
                path.line_to(pt(outer, a));
            }
        }
        for i in (0..=steps).rev() {
            let a = a0 + span * Fixed::from_int(i) / Fixed::from_int(steps);
            path.line_to(pt(inner, a));
        }
        path.close();
        path
    };
    let track_path = sector(ring.start_deg, ring.start_deg + Fixed::from_int(90));
    paint.draw(&DrawCommand::FillPath {
        path: &track_path,
        transform: paint.transform(),
        paint: &Paint::Color(track.into()),
        opa: 255,
        fill_rule: FillRule::EvenOdd,
    });
    if ring.to > ring.from {
        let a0 = ring.start_deg + ring.from * Fixed::from_int(90);
        let a1 = ring.start_deg + ring.to * Fixed::from_int(90);
        let seg_path = sector(a0, a1);
        paint.draw(&DrawCommand::FillPath {
            path: &seg_path,
            transform: paint.transform(),
            paint: &Paint::Color(fill.into()),
            opa: 255,
            fill_rule: FillRule::EvenOdd,
        });
    }
}

/// Complex-page sparkline as one paint-only component (32 bars drawn
/// with `DrawCommand::Fill` primitives in a single view): one layout
/// node and one binding instead of 32 `View`s with 32 bindings, so
/// the page stays out of the per-node layout/binding path (and out
/// of the xtensa ICE trigger zone — see the complex benchmark doc).
/// `anim` is the animation percent 0..=99.
#[component]
#[derive(Default)]
struct SparkArt {
    #[property]
    pub anim: Fixed,
}

#[view(component = SparkArt, name = "SparkArt", priority = 60)]
pub(crate) fn spark_art_render(art: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let pct = art.anim.to_int().clamp(0, 99) as u8;
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: None,
        color: track,
        radius: Fixed::ZERO,
        opa: 255,
    });
    for i in 0..32usize {
        let mut area = rect;
        area.x = rect.x + Fixed::from_int(1 + i as i32 * 8);
        area.y = rect.y + rect.h - Fixed::from_int(spark_height(i, pct));
        area.w = Fixed::from_int(6);
        area.h = Fixed::from_int(spark_height(i, pct));
        paint.draw(&DrawCommand::Fill {
            area,
            transform: paint.transform(),
            quad: None,
            color: fill,
            radius: Fixed::ZERO,
            opa: 255,
        });
    }
}

/// Complex-page tile grid as one paint-only component: 16 rounded
/// rects (radius 4) colour-cycled by `tile_color`, drawn as `Fill`
/// primitives in a single view (one node, one binding — the
/// 16-`View` version ICEs the esp toolchain, see the doc).
#[component]
#[derive(Default)]
struct TileArt {
    #[property]
    pub anim: Fixed,
}

#[view(component = TileArt, name = "TileArt", priority = 60)]
pub(crate) fn tile_art_render(art: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let pct = art.anim.to_int().clamp(0, 99) as u8;
    for idx in 0..16usize {
        let color = ThemedColor::Token(tile_color(idx, pct)).resolve_in(&theme, state);
        let mut area = rect;
        area.x = rect.x + Fixed::from_int(2 + (idx % 8) as i32 * 32);
        area.y = rect.y + Fixed::from_int((idx / 8) as i32 * 24);
        area.w = Fixed::from_int(28);
        area.h = Fixed::from_int(20);
        paint.draw(&DrawCommand::Fill {
            area,
            transform: paint.transform(),
            quad: None,
            color,
            radius: Fixed::from_int(4),
            opa: 255,
        });
    }
}

/// 225x225 RGB565 big-endian animation frames (6 frames, MSB-first).
const FRAMES: &[u8] = include_bytes!("../../assets/frames_225_rgb565be.bin");
const FRAME_SIDE: u16 = 225;
const FRAME_BYTES: usize = FRAME_SIDE as usize * FRAME_SIDE as usize * 2;
const FRAME_COUNT: usize = 6;

/// Boot-loaded copy of the six raw frames. The 607,500 B allocation
/// lands in PSRAM on the target (larger than internal heaps) so each
/// frame blit is a PSRAM-to-PSRAM row copy instead of a slow XIP flash
/// read. Flashed asset stays the compile-time source of truth.
pub(crate) struct FrameCache {
    bytes: alloc::vec::Vec<u8>,
}

impl FrameCache {
    pub(crate) fn load() -> Self {
        Self {
            bytes: FRAMES.to_vec(),
        }
    }
}

/// 5x7 bitmap rows for the frame badge's variable leading digit.
fn badge_digit_rows(digit: u8) -> [u8; 7] {
    match digit {
        1 => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        2 => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        3 => [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
        4 => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        5 => [0x1f, 0x10, 0x10, 0x1e, 0x01, 0x01, 0x1e],
        _ => [0x0e, 0x10, 0x10, 0x1e, 0x11, 0x11, 0x0e],
    }
}

const BADGE_SLASH_ROWS: [u8; 7] = [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10];

/// Image-test page as one paint-only component: blits the selected
/// 225x225 RGB565 frame 1:1 into the widget rect (one node, one
/// binding; the blit hits the row memcpy fast path on the sw backend)
/// and paints the 1/6..6/6 frame badge over its top-left corner.
#[component]
#[derive(Default)]
struct FrameArt {
    #[property]
    pub frame_index: Fixed,
}

#[view(component = FrameArt, name = "FrameArt", priority = 60)]
pub(crate) fn frame_art_render(
    art: component!(),
    frames: res!(FrameCache),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let frame = art.frame_index.to_int().clamp(0, (FRAME_COUNT - 1) as i32) as usize;
    let start = frame * FRAME_BYTES;
    let bytes = &frames.bytes[start..start + FRAME_BYTES];
    if let Ok(texture) =
        Texture::from_ref(bytes, FRAME_SIDE, FRAME_SIDE, ColorFormat::RGB565Swapped)
    {
        paint.draw(&DrawCommand::Blit {
            pos: Point {
                x: rect.x,
                y: rect.y,
            },
            size: Point {
                x: rect.w,
                y: rect.h,
            },
            transform: paint.transform(),
            quad: paint.quad(),
            texture: &texture,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
    }

    // Frame-number badge inset 4 px at the image's top-left corner
    // (absolute 71,43,34x18), painted after the blit so it overlays the
    // pixels and stays inside the image's dirty rect. The 5x7 glyphs
    // are drawn as Fill runs (2x scale), avoiding per-frame text layout.
    let state = paint.state();
    let badge_bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let badge_fg = ThemedColor::Token(ColorToken::OnSurface).resolve_in(&theme, state);
    let badge = Rect {
        x: rect.x + Fixed::from_int(4),
        y: rect.y + Fixed::from_int(4),
        w: Fixed::from_int(34),
        h: Fixed::from_int(18),
    };
    paint.draw(&DrawCommand::Fill {
        area: badge,
        transform: paint.transform(),
        quad: None,
        color: badge_bg,
        radius: Fixed::from_int(3),
        opa: 255,
    });
    let glyphs = [
        badge_digit_rows((frame + 1) as u8),
        BADGE_SLASH_ROWS,
        badge_digit_rows(6),
    ];
    let text_x = badge.x + Fixed::from_int(1);
    let text_y = badge.y + Fixed::from_int(2);
    for (glyph_index, rows) in glyphs.iter().enumerate() {
        let origin_x = text_x + Fixed::from_int(glyph_index as i32 * 11);
        for (row, bits) in rows.iter().enumerate() {
            let row_y = text_y + Fixed::from_int(row as i32 * 2);
            let mut col = 0i32;
            while col < 5 {
                if bits & (1 << (4 - col)) == 0 {
                    col += 1;
                    continue;
                }
                let run_start = col;
                while col < 5 && (bits & (1 << (4 - col))) != 0 {
                    col += 1;
                }
                let run = col - run_start;
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: origin_x + Fixed::from_int(run_start * 2),
                        y: row_y,
                        w: Fixed::from_int(run * 2),
                        h: Fixed::from_int(2),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: badge_fg,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            }
        }
    }
}

/// Bar-test progress fill as one paint-only node (ui1 transplant):
/// the shell pokes `anim` (permille 0..9999) directly — world prop
/// write + visual invalidate — instead of flowing the animation
/// through a model binding effect every step (~0.8 ms/step measured
/// on ui1). The ui! binding stays constant ZERO; geometry is fixed
/// (256x14) and the fill width is computed in paint from the node's
/// own rect, so no layout binding is involved.
#[component]
#[derive(Default)]
pub struct BarProgress {
    #[property]
    pub anim: Fixed,
}

#[view(component = BarProgress, name = "BarProgress", priority = 60)]
pub(crate) fn bar_progress_render(bar: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill_color = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: None,
        color: track,
        radius: Fixed::ZERO,
        opa: 255,
    });
    let permille = bar.anim.to_int().clamp(0, 9_999);
    let filled = Rect {
        x: rect.x,
        y: rect.y,
        w: rect.w * Fixed::from_int(permille) / Fixed::from_int(10_000),
        h: rect.h,
    };
    if filled.w > Fixed::ZERO {
        paint.draw(&DrawCommand::Fill {
            area: filled,
            transform: paint.transform(),
            quad: None,
            color: fill_color,
            radius: Fixed::ZERO,
            opa: 255,
        });
    }
}

/// Direct anim poke for the shell loop: writes the prop and issues
/// the same visual invalidation the binding commit would, without
/// the per-step reactive effect chain. Returns true when changed.
pub fn set_bar_anim(
    world: &mut mirui::ecs::World,
    entity: mirui::ecs::Entity,
    anim: Fixed,
) -> bool {
    match world.get_mut::<BarProgress>(entity) {
        Some(bar) if bar.anim != anim => {
            bar.anim = anim;
            world.invalidate_visual(entity);
            true
        }
        _ => false,
    }
}

/// The (single) BarProgress entity, resolved once after install.
pub fn bar_progress_entity(world: &mirui::ecs::World) -> Option<mirui::ecs::Entity> {
    world.query::<BarProgress>().iter().next().map(|(entity, _)| entity)
}
