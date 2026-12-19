//! Dashboard: watch-face layout for the round 360x360 panel —
//! title, big uptime clock, and one label/value row plus progress
//! bar per metric, centred inside the circular safe area.

use alloc::format;

use mirui::prelude::*;
use mirui::prelude::draw::*;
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
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6,
    6, 6, 7, 9, 11, 14, 17, 20,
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
#[compose]
pub(crate) fn build_dashboard(model: model!(SystemMonitorModel)) {
    ui! {
        Column (grow: 1.0, padding: Padding::hv_px(52, 28), gap: 6, justify: JustifyContent::Center, align: AlignItems::Center, bg_color: ColorToken::Surface) {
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
                    Stack (visible: ${ model.test_ring() && !model.test_complex() }, width: 230, height: 230) {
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
                    Column (visible: ${ !model.test_ring() && !model.test_complex() }, width: 256, gap: 6, align: AlignItems::Center) {
                        Text ("FPS", font_size: 16, text_color: ColorToken::OnSurfaceVariant)
                        Text (text: ${ format!("{}", model.fps()) }, capacity: 16, font_size: 72)
                        Text (text: ${ if model.fps() > 0 { format!("{:.1} ms / frame", 1000.0 / f32::from(model.fps())) } else { format!("-- ms / frame") } }, capacity: 32, font_size: 10)
                        ProgressBar (width: 256, height: 14, value: ${ Fixed::from_int(i32::from(model.anim_pct())) / Fixed::from_int(100) })
                    }
                    Column (visible: ${ model.test_complex() }, width: 256, height: Dimension::FULL, gap: 4, justify: JustifyContent::Center, align: AlignItems::Center) {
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
                }
            }
            Row (gap: 8, align: AlignItems::Center) {
                Button (visible: ${ model.high_refresh() }, width: 130, height: 34, normal_color: ColorToken::SurfaceVariant, pressed_color: ColorToken::Primary, text_color: ColorToken::OnSurface) on Tap { model.toggle_test_mode(); } {
                    Text (text: ${ if model.test_complex() { "BAR TEST" } else if model.test_ring() { "COMPLEX" } else { "RING TEST" } }, font_size: 13, text_color: ColorToken::OnSurface)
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
    use super::{complex_pct, format_uptime, spark_height, split_uptime, tile_color};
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
pub(crate) fn spark_art_render(
    art: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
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
pub(crate) fn tile_art_render(
    art: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let state = paint.state();
    let pct = art.anim.to_int().clamp(0, 99) as u8;
    for idx in 0..16usize {
        let color =
            ThemedColor::Token(tile_color(idx, pct)).resolve_in(&theme, state);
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

