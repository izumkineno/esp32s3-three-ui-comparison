//! Dashboard + bar/ring FPS test page layout, dirty rects, hit testing
//! and `embedded-graphics` rendering for the round 360x360 panel.

use core::convert::Infallible;

use alloc::format;

use embedded_graphics::{
    draw_target::{DrawTarget, DrawTargetExt},
    geometry::{Dimensions, Point, Size},
    image::GetPixel,
    mono_font::{
        ascii::{FONT_10X20, FONT_6X10, FONT_8X13, FONT_9X15},
        MonoFont, MonoTextStyle,
    },
    pixelcolor::{
        raw::{RawData, RawU16},
        BinaryColor, Rgb565,
    },
    primitives::{Primitive, PrimitiveStyle, Rectangle, RoundedRectangle},
    text::{Baseline, Text},
    Drawable, Pixel,
};

use crate::model::{format_frame_ms, format_uptime, fps_px, pct_px, ratio_px, MonitorData};

pub const LCD_WIDTH: u16 = 360;
pub const LCD_HEIGHT: u16 = 360;

/// Releases landing at or below this y belong to the bottom button
/// strip and must not also cycle the backlight (matches both twins).
pub const BUTTON_ZONE_Y0: u16 = 272;

/// Layout mirror of `app-slint/ui/dashboard.slint` and mirui's
/// `app/src/ui.rs` on the round 360x360 panel:
/// - 256 px column, 52 px side padding
/// - fixed 230 px page area
/// - 34 px button row + 10 px hint, content block vertically centred
///   in the 304 px padded height (top offset 9 => page starts at 37)
const PAGE_X: i32 = 52;
const PAGE_W: i32 = 256;
const PAGE_H: i32 = 230;
const OUTER_PAD_Y: i32 = 28;
const OUTER_GAP: i32 = 6;
const BUTTON_H: i32 = 34;
const HINT_H: i32 = 10;
const PAGE_Y: i32 = OUTER_PAD_Y
    + (LCD_HEIGHT as i32 - 2 * OUTER_PAD_Y - (PAGE_H + OUTER_GAP + BUTTON_H + OUTER_GAP + HINT_H))
        / 2;
const BUTTON_Y: i32 = PAGE_Y + PAGE_H + OUTER_GAP;
const BUTTON_SPACING: i32 = 8;
const HINT_Y: i32 = BUTTON_Y + BUTTON_H + OUTER_GAP;

const PAGE_CENTER_X: i32 = PAGE_X + PAGE_W / 2;
const PAGE_RIGHT: i32 = PAGE_X + PAGE_W;

// Dashboard page layout: title 13 + uptime 40 + divider 2 +
// 6*(text 13 + gap 2 + bar 6) + 8*6 gaps = 229 px.
const DASH_TITLE_H: i32 = 13;
const DASH_UPTIME_H: i32 = 40;
const DASH_DIVIDER_H: i32 = 2;
const DASH_METRIC_TEXT_H: i32 = 13;
const DASH_METRIC_GAP: i32 = 2;
const DASH_METRIC_BAR_H: i32 = 6;
const DASH_ROW_H: i32 = DASH_METRIC_TEXT_H + DASH_METRIC_GAP + DASH_METRIC_BAR_H;
const DASH_TOTAL_H: i32 =
    DASH_TITLE_H + DASH_UPTIME_H + DASH_DIVIDER_H + 6 * DASH_ROW_H + 8 * OUTER_GAP;
const DASH_TOP: i32 = PAGE_Y + (PAGE_H - DASH_TOTAL_H) / 2;
const DASH_TITLE_Y: i32 = DASH_TOP;
const DASH_UPTIME_Y: i32 = DASH_TITLE_Y + DASH_TITLE_H + OUTER_GAP;
const DASH_DIVIDER_Y: i32 = DASH_UPTIME_Y + DASH_UPTIME_H + OUTER_GAP;
const DASH_METRICS_Y: i32 = DASH_DIVIDER_Y + DASH_DIVIDER_H + OUTER_GAP;

// Bar FPS test page: label 15 + gap10 + big 80 + gap10 + frame 10 +
// gap10 + bar 14 = 149 px, vertically centred in the 230 px page.
const TEST_CONTENT_H: i32 = 15 + 10 + 80 + 10 + 10 + 10 + 14;
const TEST_TOP: i32 = PAGE_Y + (PAGE_H - TEST_CONTENT_H) / 2;
const BAR_LABEL_Y: i32 = TEST_TOP;
const BAR_FPS_Y: i32 = BAR_LABEL_Y + 15 + 10;
const BAR_FRAME_Y: i32 = BAR_FPS_Y + 80 + 10;
const BAR_Y: i32 = BAR_FRAME_Y + 10 + 10;
const BAR_W: i32 = 256;
const BAR_H: i32 = 14;

// Ring FPS test page: 230x230 box, inner stack label 15 + gap4 + big
// 80 + gap4 + frame 10 = 113 px.
const RING_X: i32 = PAGE_X + (PAGE_W - 230) / 2;
const RING_Y: i32 = PAGE_Y;
const RING_SIZE: i32 = 230;
const RING_INNER_H: i32 = 15 + 4 + 80 + 4 + 10;
const RING_TOP: i32 = RING_Y + (RING_SIZE - RING_INNER_H) / 2;
const RING_FPS_Y: i32 = RING_TOP + 15 + 4;
const RING_FRAME_Y: i32 = RING_FPS_Y + 80 + 4;
// Complex stress page: header text + 32-bar sparkline + 4 animated
// metric rows + 16 colour-cycling tiles, all inside the 230 px page.
// Every element derives from `anim_milli`, so the whole page is dirty
// on every presented frame (worst-case animated dashboard).
const COMPLEX_CONTENT_H: i32 = 13 + 4 + 48 + 6 + 4 * 21 + 3 * 4 + 6 + 44;
const COMPLEX_TOP: i32 = PAGE_Y + (PAGE_H - COMPLEX_CONTENT_H) / 2;
const COMPLEX_HEADER_Y: i32 = COMPLEX_TOP;
const COMPLEX_SPARK_Y: i32 = COMPLEX_HEADER_Y + 13 + 4;
const COMPLEX_SPARK_H: i32 = 48;
const COMPLEX_METRICS_Y: i32 = COMPLEX_SPARK_Y + COMPLEX_SPARK_H + 6;
const COMPLEX_TILES_Y: i32 = COMPLEX_METRICS_Y + 4 * 21 + 3 * 4 + 6;

/// Sparkline bar heights (px): `24 + 18*sin(i * 2pi/32)` rounded,
/// mirrored by the Slint (`sin()`) and mirui twins.
const SPARK_H: [i32; 32] = [
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6,
    6, 6, 7, 9, 11, 14, 17, 20,
];

/// Full-panel dirty rect (initial frame, page switches, dashboard tick).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl PixelRect {
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

pub const FULL_FRAME: PixelRect = PixelRect::new(0, 0, LCD_WIDTH, LCD_HEIGHT);

const TEST_TEXT_RECT: PixelRect = PixelRect::new(
    PAGE_X as u16,
    (BAR_LABEL_Y - 2) as u16,
    PAGE_W as u16,
    ((BAR_FRAME_Y + 10 + 2) - (BAR_LABEL_Y - 2)) as u16,
);
const BAR_RECT: PixelRect =
    PixelRect::new(PAGE_X as u16, BAR_Y as u16, PAGE_W as u16, BAR_H as u16);
const RING_RECT: PixelRect = PixelRect::new(
    RING_X as u16,
    RING_Y as u16,
    RING_SIZE as u16,
    RING_SIZE as u16,
);
const PAGE_RECT: PixelRect = PixelRect::new(PAGE_X as u16, PAGE_Y as u16, PAGE_W as u16, PAGE_H as u16);

/// Touch buttons in the bottom strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiButton {
    /// Left button in test mode: toggle bar/ring test page.
    ModeToggle,
    /// Right button in test mode / only button on dashboard: toggle page.
    PageToggle,
}

/// UI-owned state, excluded from sampler snapshots (like the twins).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiState {
    /// Boot straight into the complex stress page (matches the twins).
    pub high_refresh: bool,
    pub test_ring: bool,
    /// Third test page alongside bar/ring: the complex stress page.
    /// ModeToggle cycles bar -> ring -> complex -> bar.
    pub test_complex: bool,
    /// 0..=1000 animation phase (1.6 s sawtooth); clamped when drawn.
    pub anim_milli: u16,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            high_refresh: true,
            test_ring: false,
            test_complex: true,
            anim_milli: 0,
        }
    }
}

/// Everything needed to draw one frame: sampler data + UI state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub data: MonitorData,
    pub ui: UiState,
}

/// Small fixed-size dirty rect list (at most two rects per frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirtyRects {
    rects: [PixelRect; 2],
    len: usize,
}

impl DirtyRects {
    pub const EMPTY: Self = Self {
        rects: [PixelRect::new(0, 0, 0, 0); 2],
        len: 0,
    };

    fn one(rect: PixelRect) -> Self {
        Self {
            rects: [rect, PixelRect::new(0, 0, 0, 0)],
            len: 1,
        }
    }

    fn two(first: PixelRect, second: PixelRect) -> Self {
        Self {
            rects: [first, second],
            len: 2,
        }
    }

    pub fn as_slice(&self) -> &[PixelRect] {
        &self.rects[..self.len]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn len(&self) -> usize {
        self.len
    }
}

/// Region(s) that must be redrawn to move from `prev` to `next`.
///
/// - Initial frame and page/mode switches: full frame.
/// - Dashboard: data changes only (1 Hz).
/// - Bar test page: FPS text rect on snapshot change, bar rect on
///   animation change (both possible in one frame).
/// - Ring test page: the 230x230 ring box on either FPS or animation
///   change (covers dots + inner text).
/// - Complex test page: the whole 256x230 page on either FPS or
///   animation change (every element derives from the phase).
pub fn dirty_rects(prev: Option<&Scene>, next: &Scene) -> DirtyRects {
    let Some(prev) = prev else {
        return DirtyRects::one(FULL_FRAME);
    };

    if prev.ui.high_refresh != next.ui.high_refresh {
        return DirtyRects::one(FULL_FRAME);
    }

    if next.ui.high_refresh {
        if prev.ui.test_ring != next.ui.test_ring
            || prev.ui.test_complex != next.ui.test_complex
        {
            return DirtyRects::one(FULL_FRAME);
        }
        if next.ui.test_complex {
            if prev.data.fps != next.data.fps || prev.ui.anim_milli != next.ui.anim_milli {
                return DirtyRects::one(PAGE_RECT);
            }
            return DirtyRects::EMPTY;
        }
        if next.ui.test_ring {
            if prev.data.fps != next.data.fps || prev.ui.anim_milli != next.ui.anim_milli {
                return DirtyRects::one(RING_RECT);
            }
            return DirtyRects::EMPTY;
        }
        let fps_changed = prev.data.fps != next.data.fps;
        let anim_changed = prev.ui.anim_milli != next.ui.anim_milli;
        match (fps_changed, anim_changed) {
            (true, true) => DirtyRects::two(TEST_TEXT_RECT, BAR_RECT),
            (true, false) => DirtyRects::one(TEST_TEXT_RECT),
            (false, true) => DirtyRects::one(BAR_RECT),
            (false, false) => DirtyRects::EMPTY,
        }
    } else if prev.data != next.data {
        DirtyRects::one(FULL_FRAME)
    } else {
        DirtyRects::EMPTY
    }
}

/// Hit-test the bottom button strip for a tap release at `(x, y)`.
pub fn hit_button(ui: &UiState, x: u16, y: u16) -> Option<UiButton> {
    let x = i32::from(x);
    let y = i32::from(y);
    if y < BUTTON_Y || y >= BUTTON_Y + BUTTON_H {
        return None;
    }
    if ui.high_refresh {
        let left_right = PAGE_X + 130;
        let right_left = left_right + BUTTON_SPACING;
        if x >= PAGE_X && x < left_right {
            Some(UiButton::ModeToggle)
        } else if x >= right_left && x < PAGE_RIGHT {
            Some(UiButton::PageToggle)
        } else {
            None
        }
    } else if x >= PAGE_X && x < PAGE_RIGHT {
        Some(UiButton::PageToggle)
    } else {
        None
    }
}

/// Apply a button tap to the UI state.
pub fn apply_button(ui: &mut UiState, button: UiButton) {
    match button {
        UiButton::ModeToggle => {
            // Cycle bar -> ring -> complex -> bar.
            if ui.test_complex {
                ui.test_complex = false;
                ui.test_ring = false;
            } else if ui.test_ring {
                ui.test_complex = true;
            } else {
                ui.test_ring = true;
            }
        }
        UiButton::PageToggle => ui.high_refresh = !ui.high_refresh,
    }
}

/// Triangle-wave percentage (0..=100) for complex-page metric row
/// `idx`, driven by the 0..=1000 animation phase.
pub fn complex_pct(anim_milli: u16, idx: u16) -> u8 {
    let phase = (u32::from(anim_milli.min(1000)) + u32::from(idx) * 250) % 1000;
    if phase < 500 {
        (phase / 5) as u8
    } else {
        ((1000 - phase) / 5) as u8
    }
}

// Theme colors (Slint dashboard palette, rounded 8-bit -> RGB565).
const fn rgb565_8(r: u8, g: u8, b: u8) -> Rgb565 {
    let r5 = ((r as u16 * 31 + 127) / 255) as u8;
    let g6 = ((g as u16 * 63 + 127) / 255) as u8;
    let b5 = ((b as u16 * 31 + 127) / 255) as u8;
    Rgb565::new(r5, g6, b5)
}

const BG: Rgb565 = rgb565_8(0x17, 0x17, 0x1d);
const SURFACE_VARIANT: Rgb565 = rgb565_8(0x33, 0x33, 0x3f);
const PRIMARY: Rgb565 = rgb565_8(0x4d, 0xa3, 0xff);
const ON_SURFACE: Rgb565 = rgb565_8(0xe8, 0xe8, 0xee);
const MUTED: Rgb565 = rgb565_8(0x9a, 0x9a, 0xa6);
const OUTLINE: Rgb565 = rgb565_8(0x3d, 0x3d, 0x49);
const WHITE: Rgb565 = rgb565_8(0xff, 0xff, 0xff);
const ACCENT: Rgb565 = rgb565_8(0x3d, 0xdc, 0x84);

fn raw(color: Rgb565) -> u16 {
    RawU16::from(color).into_inner()
}

/// Row-major u16 RGB565 framebuffer as an `embedded-graphics` target.
struct FrameTarget<'a> {
    pixels: &'a mut [u16],
}

impl Dimensions for FrameTarget<'_> {
    fn bounding_box(&self) -> Rectangle {
        Rectangle::new(
            Point::zero(),
            Size::new(u32::from(LCD_WIDTH), u32::from(LCD_HEIGHT)),
        )
    }
}

impl DrawTarget for FrameTarget<'_> {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let width = usize::from(LCD_WIDTH);
        let height = usize::from(LCD_HEIGHT);
        #[cfg(feature = "diag")]
        let mut written = 0u32;
        for Pixel(point, color) in pixels {
            if point.x >= 0 && point.y >= 0 {
                let x = point.x as usize;
                let y = point.y as usize;
                if x < width && y < height {
                    self.pixels[y * width + x] = raw(color);
                    #[cfg(feature = "diag")]
                    {
                        written += 1;
                    }
                }
            }
        }
        #[cfg(feature = "diag")]
        crate::diag::record_draw_iter(1, written);
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Rgb565) -> Result<(), Self::Error> {
        let area = area.intersection(&self.bounding_box());
        let Some(bottom_right) = area.bottom_right() else {
            #[cfg(feature = "diag")]
            crate::diag::record_fill_solid(0, true);
            return Ok(());
        };
        let width = usize::from(LCD_WIDTH);
        let x0 = area.top_left.x.max(0) as usize;
        let y0 = area.top_left.y.max(0) as usize;
        let x1 = (bottom_right.x + 1).max(0) as usize;
        let y1 = (bottom_right.y + 1).max(0) as usize;
        if x1 <= x0 || y1 <= y0 {
            #[cfg(feature = "diag")]
            crate::diag::record_fill_solid(0, true);
            return Ok(());
        }
        let value = raw(color);
        for y in y0..y1 {
            let row_start = y * width;
            self.pixels[row_start + x0..row_start + x1].fill(value);
        }
        #[cfg(feature = "diag")]
        crate::diag::record_fill_solid(
            ((x1 - x0) * (y1 - y0)).min(u32::MAX as usize) as u32,
            false,
        );
        Ok(())
    }

    fn clear(&mut self, color: Rgb565) -> Result<(), Self::Error> {
        self.fill_solid(&self.bounding_box(), color)
    }
}

/// Draw the whole scene into a full 360x360 RGB565 framebuffer.
pub fn render(pixels: &mut [u16], scene: &Scene) {
    render_rect(pixels, scene, FULL_FRAME);
}

/// Draw the scene clipped to `rect` into a full 360x360 RGB565
/// framebuffer (same layout as `render`; pixels outside `rect` are
/// left untouched).
pub fn render_rect(pixels: &mut [u16], scene: &Scene, rect: PixelRect) {
    assert!(
        pixels.len() >= usize::from(LCD_WIDTH) * usize::from(LCD_HEIGHT),
        "app-eg: framebuffer must hold 360x360 u16 pixels"
    );
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    #[cfg(feature = "diag")]
    crate::diag::record_render_rect();
    let mut target = FrameTarget { pixels };
    let clip = Rectangle::new(
        Point::new(i32::from(rect.x), i32::from(rect.y)),
        Size::new(u32::from(rect.width), u32::from(rect.height)),
    );
    let mut clipped = target.clipped(&clip);
    let _ = draw_scene(&mut clipped, scene);
}

fn draw_scene<D>(target: &mut D, scene: &Scene) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    #[cfg(feature = "diag")]
    let clear_t0 = crate::diag::now_us();
    target.clear(BG)?;
    #[cfg(feature = "diag")]
    crate::diag::add_clear_us(crate::diag::now_us().saturating_sub(clear_t0));
    if scene.ui.high_refresh {
        if scene.ui.test_complex {
            draw_complex_page(target, scene)?;
        } else if scene.ui.test_ring {
            draw_ring_page(target, scene)?;
        } else {
            draw_bar_page(target, scene)?;
        }
    } else {
        draw_dashboard(target, scene)?;
    }
    #[cfg(feature = "diag")]
    let footer_t0 = crate::diag::now_us();
    draw_footer(target, &scene.ui)?;
    #[cfg(feature = "diag")]
    crate::diag::add_footer_us(crate::diag::now_us().saturating_sub(footer_t0));
    Ok(())
}

fn fill_rect<D>(
    target: &mut D,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    if width <= 0 || height <= 0 {
        return Ok(());
    }
    target.fill_solid(
        &Rectangle::new(Point::new(x, y), Size::new(width as u32, height as u32)),
        color,
    )
}

fn fill_rounded_rect<D>(
    target: &mut D,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    if width <= 0 || height <= 0 {
        return Ok(());
    }
    let rect = Rectangle::new(Point::new(x, y), Size::new(width as u32, height as u32));
    let radius = radius.max(0).min(width / 2).min(height / 2) as u32;
    let style = PrimitiveStyle::with_fill(color);
    if radius == 0 {
        rect.into_styled(style).draw(target)?;
    } else {
        RoundedRectangle::with_equal_corners(rect, Size::new(radius, radius))
            .into_styled(style)
            .draw(target)?;
    }
    Ok(())
}

fn text_width(font: &MonoFont<'_>, text: &str) -> i32 {
    let count = text.chars().count() as u32;
    if count == 0 {
        return 0;
    }
    let char_advance = font.character_size.width + font.character_spacing;
    (count * char_advance - font.character_spacing) as i32
}

fn draw_text<D>(
    target: &mut D,
    font: &MonoFont<'_>,
    text: &str,
    x: i32,
    y: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let style = MonoTextStyle::new(font, color);
    #[cfg(feature = "diag")]
    crate::diag::record_text_call();
    Text::with_baseline(text, Point::new(x, y), style, Baseline::Top).draw(target)?;
    Ok(())
}

fn draw_text_centered<D>(
    target: &mut D,
    font: &MonoFont<'_>,
    text: &str,
    center_x: i32,
    y: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let x = center_x - text_width(font, text) / 2;
    draw_text(target, font, text, x, y, color)
}

fn scaled_text_width(font: &MonoFont<'_>, text: &str, scale: i32, gap: i32) -> i32 {
    let count = text.chars().count() as i32;
    if count == 0 {
        return 0;
    }
    let char_w = font.character_size.width as i32 * scale;
    count * (char_w + gap) - gap
}

/// Draw text by scaling the built-in `FONT_10X20` glyph bitmap by an
/// integer factor (embedded-graphics has no font-size scaling API).
fn draw_scaled_text<D>(
    target: &mut D,
    font: &MonoFont<'_>,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    gap: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let char_w = font.character_size.width as i32;
    let char_h = font.character_size.height as i32;
    let glyphs_per_row = (font.image.bounding_box().size.width / font.character_size.width) as u32;
    let advance = char_w * scale + gap;

    #[cfg(feature = "diag")]
    let mut diag_runs: u32 = 0;
    let mut cursor_x = x;
    for ch in text.chars() {
        let index = font.glyph_mapping.index(ch) as u32;
        let glyph_col = index % glyphs_per_row;
        let glyph_row = index / glyphs_per_row;
        let origin_x = (glyph_col * font.character_size.width) as i32;
        let origin_y = (glyph_row * font.character_size.height) as i32;

        for gy in 0..char_h {
            let mut gx = 0;
            while gx < char_w {
                let px = font.image.pixel(Point::new(origin_x + gx, origin_y + gy));
                if px == Some(BinaryColor::On) {
                    let run_start = gx;
                    while gx < char_w
                        && font.image.pixel(Point::new(origin_x + gx, origin_y + gy))
                            == Some(BinaryColor::On)
                    {
                        gx += 1;
                    }
                    let run_width = (gx - run_start) * scale;
                    #[cfg(feature = "diag")]
                    {
                        diag_runs += 1;
                    }
                    target.fill_solid(
                        &Rectangle::new(
                            Point::new(cursor_x + run_start * scale, y + gy * scale),
                            Size::new(run_width as u32, scale as u32),
                        ),
                        color,
                    )?;
                } else {
                    gx += 1;
                }
            }
        }
        cursor_x += advance;
    }
    #[cfg(feature = "diag")]
    {
        let glyphs = text.chars().count() as u32;
        crate::diag::record_scaled(
            glyphs,
            glyphs * (char_w as u32) * (char_h as u32),
            diag_runs,
        );
    }
    Ok(())
}

fn draw_scaled_text_centered<D>(
    target: &mut D,
    font: &MonoFont<'_>,
    text: &str,
    center_x: i32,
    y: i32,
    scale: i32,
    gap: i32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let width = scaled_text_width(font, text, scale, gap);
    draw_scaled_text(
        target,
        font,
        text,
        center_x - width / 2,
        y,
        scale,
        gap,
        color,
    )
}

fn draw_dashboard<D>(target: &mut D, scene: &Scene) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let d = &scene.data;
    draw_text_centered(
        target,
        &FONT_8X13,
        "ESP32-S3 MONITOR",
        PAGE_CENTER_X,
        DASH_TITLE_Y,
        MUTED,
    )?;

    let uptime = format_uptime(d.uptime_s);
    draw_scaled_text_centered(
        target,
        &FONT_10X20,
        &uptime,
        PAGE_CENTER_X,
        DASH_UPTIME_Y,
        2,
        2,
        WHITE,
    )?;

    fill_rect(
        target,
        PAGE_X + (PAGE_W - 190) / 2,
        DASH_DIVIDER_Y,
        190,
        DASH_DIVIDER_H,
        OUTLINE,
    )?;

    let rows: [(&str, alloc::string::String, u16); 6] = [
        (
            "CPU0",
            format!("{}%", d.core0_pct),
            pct_px(d.core0_pct, 256),
        ),
        (
            "CPU1",
            format!("{}%", d.core1_pct),
            pct_px(d.core1_pct, 256),
        ),
        (
            "HEAP",
            format!("{}/{} KiB", d.heap_used_kib, d.heap_total_kib),
            ratio_px(d.heap_used_kib, d.heap_total_kib, 256),
        ),
        (
            "PSRAM",
            format!("{}/{} KiB", d.psram_used_kib, d.psram_total_kib),
            ratio_px(d.psram_used_kib, d.psram_total_kib, 256),
        ),
        (
            "FLASH",
            format!("{}/{} KiB", d.flash_used_kib, d.flash_total_kib),
            ratio_px(d.flash_used_kib, d.flash_total_kib, 256),
        ),
        ("FPS", format!("{}", d.fps), fps_px(d.fps, 256)),
    ];

    for (index, (label, value, fill_px)) in rows.iter().enumerate() {
        let y = DASH_METRICS_Y + index as i32 * (DASH_ROW_H + OUTER_GAP);
        draw_text(target, &FONT_8X13, label, PAGE_X, y, ON_SURFACE)?;
        let value_width = text_width(&FONT_8X13, value);
        draw_text(
            target,
            &FONT_8X13,
            value,
            PAGE_RIGHT - value_width,
            y,
            ON_SURFACE,
        )?;
        let bar_y = y + DASH_METRIC_TEXT_H + DASH_METRIC_GAP;
        fill_rect(
            target,
            PAGE_X,
            bar_y,
            PAGE_W,
            DASH_METRIC_BAR_H,
            SURFACE_VARIANT,
        )?;
        if *fill_px > 0 {
            fill_rect(
                target,
                PAGE_X,
                bar_y,
                i32::from(*fill_px),
                DASH_METRIC_BAR_H,
                PRIMARY,
            )?;
        }
    }
    Ok(())
}

fn draw_complex_page<D>(target: &mut D, scene: &Scene) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let d = &scene.data;
    let anim = scene.ui.anim_milli.min(1000);
    draw_text(
        target,
        &FONT_8X13,
        "COMPLEX TEST",
        PAGE_X,
        COMPLEX_HEADER_Y,
        MUTED,
    )?;
    let header_right = format!("F{} FPS{}", anim, d.fps);
    draw_text(
        target,
        &FONT_8X13,
        &header_right,
        PAGE_RIGHT - text_width(&FONT_8X13, &header_right),
        COMPLEX_HEADER_Y,
        ON_SURFACE,
    )?;
    fill_rect(
        target,
        PAGE_X,
        COMPLEX_SPARK_Y,
        PAGE_W,
        COMPLEX_SPARK_H,
        SURFACE_VARIANT,
    )?;
    let shift = ((anim / 50) % 32) as usize;
    for i in 0..32usize {
        let h = SPARK_H[(i + shift) % 32];
        fill_rect(
            target,
            PAGE_X + 1 + i as i32 * 8,
            COMPLEX_SPARK_Y + COMPLEX_SPARK_H - h,
            6,
            h,
            PRIMARY,
        )?;
    }
    const LABELS: [&str; 4] = ["CPU0", "HEAP", "PSRAM", "FPS"];
    for (index, label) in LABELS.iter().enumerate() {
        let y = COMPLEX_METRICS_Y + index as i32 * (DASH_ROW_H + 4);
        let pct = complex_pct(anim, index as u16);
        let value = format!("{}%", pct);
        draw_text(target, &FONT_8X13, label, PAGE_X, y, ON_SURFACE)?;
        draw_text(
            target,
            &FONT_8X13,
            &value,
            PAGE_RIGHT - text_width(&FONT_8X13, &value),
            y,
            ON_SURFACE,
        )?;
        let bar_y = y + DASH_METRIC_TEXT_H + DASH_METRIC_GAP;
        fill_rect(target, PAGE_X, bar_y, PAGE_W, DASH_METRIC_BAR_H, SURFACE_VARIANT)?;
        let fill_px = pct_px(pct, 256);
        if fill_px > 0 {
            fill_rect(
                target,
                PAGE_X,
                bar_y,
                i32::from(fill_px),
                DASH_METRIC_BAR_H,
                PRIMARY,
            )?;
        }
    }
    let step = ((anim / 100) % 4) as u16;
    for idx in 0..16u16 {
        let color = match (idx + step) % 4 {
            0 => PRIMARY,
            1 => ACCENT,
            2 => SURFACE_VARIANT,
            _ => OUTLINE,
        };
        fill_rounded_rect(
            target,
            PAGE_X + 2 + i32::from(idx % 8) * 32,
            COMPLEX_TILES_Y + i32::from(idx / 8) * 24,
            28,
            20,
            4,
            color,
        )?;
    }
    Ok(())
}

fn draw_bar_page<D>(target: &mut D, scene: &Scene) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let d = &scene.data;
    #[cfg(feature = "diag")]
    let label_t0 = crate::diag::now_us();
    draw_text_centered(target, &FONT_9X15, "FPS", PAGE_CENTER_X, BAR_LABEL_Y, MUTED)?;
    #[cfg(feature = "diag")]
    let scaled_t0 = crate::diag::now_us();

    let fps_text = format!("{}", d.fps);
    draw_scaled_text_centered(
        target,
        &FONT_10X20,
        &fps_text,
        PAGE_CENTER_X,
        BAR_FPS_Y,
        4,
        4,
        WHITE,
    )?;
    #[cfg(feature = "diag")]
    let frame_t0 = crate::diag::now_us();

    let frame_text = format_frame_ms(d.fps);
    draw_text_centered(
        target,
        &FONT_6X10,
        &frame_text,
        PAGE_CENTER_X,
        BAR_FRAME_Y,
        ON_SURFACE,
    )?;
    #[cfg(feature = "diag")]
    let bar_t0 = crate::diag::now_us();

    fill_rounded_rect(target, PAGE_X, BAR_Y, BAR_W, BAR_H, 7, SURFACE_VARIANT)?;
    let phase = u32::from(scene.ui.anim_milli.min(1000));
    let fill_w = (phase * BAR_W as u32 / 1000) as i32;
    if fill_w > 0 {
        fill_rounded_rect(target, PAGE_X, BAR_Y, fill_w, BAR_H, 7, PRIMARY)?;
    }
    #[cfg(feature = "diag")]
    {
        let bar_end = crate::diag::now_us();
        crate::diag::add_bar_step_us(
            scaled_t0.saturating_sub(label_t0),
            frame_t0.saturating_sub(scaled_t0),
            bar_t0.saturating_sub(frame_t0),
            bar_end.saturating_sub(bar_t0),
        );
    }
    Ok(())
}

fn draw_ring_page<D>(target: &mut D, scene: &Scene) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let d = &scene.data;
    let start_tenths = i32::from(scene.ui.anim_milli.min(1000)) * 36 / 10;
    for (index, (dx, dy)) in RING_DOTS.iter().enumerate() {
        let dot_angle = index as i32 * 75;
        let lit = (dot_angle - start_tenths).rem_euclid(3600) < 900;
        fill_rect(
            target,
            RING_X + i32::from(*dx),
            RING_Y + i32::from(*dy),
            14,
            14,
            if lit { PRIMARY } else { SURFACE_VARIANT },
        )?;
    }

    draw_text_centered(
        target,
        &FONT_9X15,
        "FPS",
        RING_X + RING_SIZE / 2,
        RING_TOP,
        MUTED,
    )?;
    let fps_text = format!("{}", d.fps);
    draw_scaled_text_centered(
        target,
        &FONT_10X20,
        &fps_text,
        RING_X + RING_SIZE / 2,
        RING_FPS_Y,
        4,
        4,
        WHITE,
    )?;
    let frame_text = format_frame_ms(d.fps);
    draw_text_centered(
        target,
        &FONT_6X10,
        &frame_text,
        RING_X + RING_SIZE / 2,
        RING_FRAME_Y,
        ON_SURFACE,
    )?;
    Ok(())
}

fn draw_footer<D>(target: &mut D, ui: &UiState) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    if ui.high_refresh {
        let left_label = if ui.test_complex {
            "BAR TEST"
        } else if ui.test_ring {
            "COMPLEX"
        } else {
            "RING TEST"
        };
        draw_button(
            target,
            PAGE_X,
            BUTTON_Y,
            130,
            BUTTON_H,
            left_label,
            SURFACE_VARIANT,
        )?;
        draw_button(
            target,
            PAGE_X + 130 + BUTTON_SPACING,
            BUTTON_Y,
            PAGE_W - 130 - BUTTON_SPACING,
            BUTTON_H,
            "DASHBOARD",
            PRIMARY,
        )?;
    } else {
        draw_button(
            target,
            PAGE_X,
            BUTTON_Y,
            PAGE_W,
            BUTTON_H,
            "FPS TEST",
            SURFACE_VARIANT,
        )?;
    }
    draw_text_centered(
        target,
        &FONT_6X10,
        "TAP FOR BACKLIGHT",
        PAGE_CENTER_X,
        HINT_Y,
        MUTED,
    )?;
    Ok(())
}

fn draw_button<D>(
    target: &mut D,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    label: &str,
    background: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    fill_rounded_rect(target, x, y, width, height, 6, background)?;
    let text_w = text_width(&FONT_8X13, label);
    let text_h = FONT_8X13.character_size.height as i32;
    draw_text(
        target,
        &FONT_8X13,
        label,
        x + (width - text_w) / 2,
        y + (height - text_h) / 2,
        WHITE,
    )
}

/// 48 dot top-left offsets relative to the 230x230 ring box,
/// generated from `x = round(108 + 100*cos(i*7.5deg - 90deg))`,
/// `y = round(108 + 100*sin(i*7.5deg - 90deg))` (mirrors the Slint
/// `for i in 48` dots).
const RING_DOTS: [(i16, i16); 48] = [
    (108, 8),
    (121, 9),
    (134, 11),
    (146, 16),
    (158, 21),
    (169, 29),
    (179, 37),
    (187, 47),
    (195, 58),
    (200, 70),
    (205, 82),
    (207, 95),
    (208, 108),
    (207, 121),
    (205, 134),
    (200, 146),
    (195, 158),
    (187, 169),
    (179, 179),
    (169, 187),
    (158, 195),
    (146, 200),
    (134, 205),
    (121, 207),
    (108, 208),
    (95, 207),
    (82, 205),
    (70, 200),
    (58, 195),
    (47, 187),
    (37, 179),
    (29, 169),
    (21, 158),
    (16, 146),
    (11, 134),
    (9, 121),
    (8, 108),
    (9, 95),
    (11, 82),
    (16, 70),
    (21, 58),
    (29, 47),
    (37, 37),
    (47, 29),
    (58, 21),
    (70, 16),
    (82, 11),
    (95, 9),
];

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const W: usize = LCD_WIDTH as usize;
    const H: usize = LCD_HEIGHT as usize;

    fn demo_data() -> MonitorData {
        MonitorData {
            core0_pct: 23,
            core1_pct: 0,
            heap_used_kib: 41,
            heap_total_kib: 320,
            psram_used_kib: 506,
            psram_total_kib: 8192,
            flash_used_kib: 2800,
            flash_total_kib: 16384,
            uptime_s: 3661,
            fps: 128,
        }
    }

    fn demo_scene(high_refresh: bool, test_ring: bool, anim_milli: u16) -> Scene {
        Scene {
            data: demo_data(),
            ui: UiState {
                high_refresh,
                test_ring,
                test_complex: false,
                anim_milli,
            },
        }
    }

    #[test]
    fn default_state_boots_to_complex_page() {
        let ui = UiState::default();
        assert!(ui.high_refresh);
        assert!(!ui.test_ring);
        assert!(ui.test_complex);
        assert_eq!(ui.anim_milli, 0);
    }

    #[test]
    fn complex_pct_is_triangle_wave() {
        assert_eq!(complex_pct(0, 0), 0);
        assert_eq!(complex_pct(250, 0), 50);
        assert_eq!(complex_pct(500, 0), 100);
        assert_eq!(complex_pct(750, 0), 50);
        assert_eq!(complex_pct(0, 1), 50);
        assert_eq!(complex_pct(0, 4), 0);
    }

    #[test]
    fn dirty_rects_complex_page_uses_page_rect() {
        let mut base = demo_scene(true, false, 0);
        base.ui.test_complex = true;
        assert!(dirty_rects(Some(&base), &base).is_empty());
        let mut anim = base;
        anim.ui.anim_milli = 500;
        assert_eq!(dirty_rects(Some(&base), &anim).as_slice(), &[PAGE_RECT]);
        assert_eq!(PAGE_RECT, PixelRect::new(52, 37, 256, 230));
        let mut fps = base;
        fps.data.fps = 130;
        assert_eq!(dirty_rects(Some(&base), &fps).as_slice(), &[PAGE_RECT]);
    }

    #[test]
    fn dirty_rects_cover_initial_and_mode_switches() {
        let bar = demo_scene(true, false, 0);
        assert_eq!(dirty_rects(None, &bar).as_slice(), &[FULL_FRAME]);

        let ring = demo_scene(true, true, 0);
        assert_eq!(dirty_rects(Some(&bar), &ring).as_slice(), &[FULL_FRAME]);

        let dash = demo_scene(false, false, 0);
        assert_eq!(dirty_rects(Some(&bar), &dash).as_slice(), &[FULL_FRAME]);
        assert_eq!(dirty_rects(Some(&dash), &bar).as_slice(), &[FULL_FRAME]);
    }

    #[test]
    fn dirty_rects_dashboard_tracks_data_only() {
        let dash = demo_scene(false, false, 0);
        assert!(dirty_rects(Some(&dash), &dash).is_empty());

        let mut next = dash;
        next.ui.anim_milli = 500;
        assert!(dirty_rects(Some(&dash), &next).is_empty());

        next.data.uptime_s += 1;
        assert_eq!(dirty_rects(Some(&dash), &next).as_slice(), &[FULL_FRAME]);
    }

    #[test]
    fn dirty_rects_bar_page_splits_text_and_bar() {
        let base = demo_scene(true, false, 0);
        assert!(dirty_rects(Some(&base), &base).is_empty());

        let mut anim = base;
        anim.ui.anim_milli = 500;
        assert_eq!(dirty_rects(Some(&base), &anim).as_slice(), &[BAR_RECT]);
        assert_eq!(BAR_RECT, PixelRect::new(52, 212, 256, 14));

        let mut fps = base;
        fps.data.fps = 130;
        assert_eq!(dirty_rects(Some(&base), &fps).as_slice(), &[TEST_TEXT_RECT]);
        assert_eq!(TEST_TEXT_RECT, PixelRect::new(52, 75, 256, 129));

        let mut both = base;
        both.ui.anim_milli = 500;
        both.data.fps = 130;
        assert_eq!(
            dirty_rects(Some(&base), &both).as_slice(),
            &[TEST_TEXT_RECT, BAR_RECT]
        );

        let mut non_fps = base;
        non_fps.data.core0_pct = 99;
        assert!(dirty_rects(Some(&base), &non_fps).is_empty());
    }

    #[test]
    fn dirty_rects_ring_page_uses_ring_rect() {
        let base = demo_scene(true, true, 0);
        assert!(dirty_rects(Some(&base), &base).is_empty());

        let mut anim = base;
        anim.ui.anim_milli = 500;
        assert_eq!(dirty_rects(Some(&base), &anim).as_slice(), &[RING_RECT]);
        assert_eq!(RING_RECT, PixelRect::new(65, 37, 230, 230));

        let mut fps = base;
        fps.data.fps = 130;
        assert_eq!(dirty_rects(Some(&base), &fps).as_slice(), &[RING_RECT]);
    }

    #[test]
    fn hit_button_and_apply_toggle_pages() {
        let mut ui = UiState::default();
        assert_eq!(hit_button(&ui, 60, 280), Some(UiButton::ModeToggle));
        assert_eq!(hit_button(&ui, 200, 280), Some(UiButton::PageToggle));
        assert_eq!(hit_button(&ui, 186, 280), None);
        assert_eq!(hit_button(&ui, 60, 270), None);
        assert_eq!(hit_button(&ui, 60, 310), None);

        apply_button(&mut ui, UiButton::ModeToggle);
        // Default boots to complex; first tap cycles to bar.
        assert!(!ui.test_complex);
        assert!(!ui.test_ring);
        assert!(ui.high_refresh);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(ui.test_ring);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(ui.test_complex);

        apply_button(&mut ui, UiButton::PageToggle);
        assert!(!ui.high_refresh);
        assert_eq!(hit_button(&ui, 60, 280), Some(UiButton::PageToggle));
        assert_eq!(hit_button(&ui, 300, 280), Some(UiButton::PageToggle));
        assert_eq!(hit_button(&ui, 40, 280), None);

        apply_button(&mut ui, UiButton::PageToggle);
        assert!(ui.high_refresh);
    }

    #[test]
    fn renders_all_pages_with_theme_background() {
        let mut complex = demo_scene(true, false, 500);
        complex.ui.test_complex = true;
        let pages = [
            demo_scene(false, false, 0),
            demo_scene(true, false, 500),
            demo_scene(true, true, 250),
            complex,
        ];
        for scene in pages {
            let mut fb = vec![0u16; W * H];
            render(&mut fb, &scene);
            assert_eq!(fb[0], raw(BG));
            assert!(fb.iter().any(|&pixel| pixel != raw(BG)));
        }
    }

    #[test]
    fn bar_fill_follows_animation_phase_and_clips_to_bar_rect() {
        let mut fb = vec![0u16; W * H];
        let scene0 = demo_scene(true, false, 0);
        render(&mut fb, &scene0);
        let bar_mid_y = (BAR_Y + BAR_H / 2) as usize;
        let track_px = fb[bar_mid_y * W + (PAGE_X + 200) as usize];
        assert_eq!(track_px, raw(SURFACE_VARIANT));

        let mut scene1 = scene0;
        scene1.ui.anim_milli = 500;
        let corner_before = fb[0];
        let text_row = BAR_LABEL_Y as usize;
        let text_before: alloc::vec::Vec<u16> =
            fb[text_row * W + PAGE_X as usize..text_row * W + PAGE_RIGHT as usize].to_vec();
        render_rect(&mut fb, &scene1, BAR_RECT);
        assert_eq!(fb[0], corner_before);
        assert_eq!(
            &fb[text_row * W + PAGE_X as usize..text_row * W + PAGE_RIGHT as usize],
            text_before.as_slice()
        );
        assert_eq!(fb[bar_mid_y * W + (PAGE_X + 100) as usize], raw(PRIMARY));
        assert_eq!(
            fb[bar_mid_y * W + (PAGE_X + 200) as usize],
            raw(SURFACE_VARIANT)
        );

        scene1.ui.anim_milli = 1000;
        render_rect(&mut fb, &scene1, BAR_RECT);
        assert_eq!(fb[bar_mid_y * W + (PAGE_X + 255) as usize], raw(PRIMARY));
    }

    #[test]
    fn render_rect_ignores_zero_rect() {
        let scene = demo_scene(true, false, 0);
        let mut fb = vec![0u16; W * H];
        render_rect(&mut fb, &scene, PixelRect::new(0, 0, 0, 0));
        assert!(fb.iter().all(|&pixel| pixel == 0));
    }

    #[test]
    fn ring_lit_arc_is_ninety_degrees() {
        let scene = demo_scene(true, true, 0);
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &scene);
        let mut lit = 0;
        let mut track = 0;
        for (dx, dy) in RING_DOTS {
            let px = fb
                [(RING_Y + i32::from(dy) + 7) as usize * W + (RING_X + i32::from(dx) + 7) as usize];
            if px == raw(PRIMARY) {
                lit += 1;
            } else if px == raw(SURFACE_VARIANT) {
                track += 1;
            }
        }
        assert_eq!(lit, 12);
        assert_eq!(track, 36);
    }
}
