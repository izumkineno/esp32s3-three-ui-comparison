//! Dashboard + bar/ring/complex/image FPS test page layout, dirty rects,
//! hit testing and `embedded-graphics` rendering for the round 360x360
//! panel.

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
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6, 6,
    6, 7, 9, 11, 14, 17, 20,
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
const PAGE_RECT: PixelRect =
    PixelRect::new(PAGE_X as u16, PAGE_Y as u16, PAGE_W as u16, PAGE_H as u16);

/// Image FPS test page: 225x225 frame blitted 1:1 into the 256x230
/// page area at absolute `(67, 39)` (15 px left, 16 px right, 2 px top,
/// 3 px bottom inside the page area).
pub const IMAGE_X: u16 = 67;
pub const IMAGE_Y: u16 = 39;
pub const IMAGE_SIZE: u16 = 225;
pub const IMAGE_RECT: PixelRect = PixelRect::new(IMAGE_X, IMAGE_Y, IMAGE_SIZE, IMAGE_SIZE);
/// Frame-number badge (`1/6`..`6/6`) overlaid at the image's top-left
/// corner: 4 px inset, 34x18 px, inside IMAGE_RECT so dirty tracking
/// stays the single image rect.
const FRAME_BADGE_X: i32 = IMAGE_X as i32 + 4;
const FRAME_BADGE_Y: i32 = IMAGE_Y as i32 + 4;
const FRAME_BADGE_W: i32 = 34;
const FRAME_BADGE_H: i32 = 18;
const FRAME_BADGE_RECT: PixelRect = PixelRect::new(
    FRAME_BADGE_X as u16,
    FRAME_BADGE_Y as u16,
    FRAME_BADGE_W as u16,
    FRAME_BADGE_H as u16,
);
const FRAME_BADGE_LABELS: [&str; 6] = ["1/6", "2/6", "3/6", "4/6", "5/6", "6/6"];

/// Preconverted 6-frame RGB565 big-endian loop (6 x 225x225x2 bytes).
const FRAME_COUNT: usize = 6;
const FRAME_PIXELS: usize = IMAGE_SIZE as usize * IMAGE_SIZE as usize;
const FRAME_BYTES: usize = FRAME_PIXELS * 2;
const FRAMES: &[u8] = include_bytes!("../../assets/frames_225_rgb565be.bin");

/// Boot-loaded native-endian copy of the six raw frames. On the
/// target the 607,500 B allocation lands in PSRAM, so per-frame blits
/// become PSRAM row copies instead of slow XIP flash reads plus
/// per-pixel endian conversion. The flashed asset stays the
/// compile-time source of truth; `render_rect` keeps the flash
/// fallback for callers/tests without a cache.
pub struct FrameCache {
    pixels: alloc::vec::Vec<u16>,
}

impl FrameCache {
    /// Copy all six frames from the flashed RGB565BE asset into a
    /// native-endian `u16` buffer (one boot-time conversion).
    pub fn load() -> Self {
        let mut pixels = alloc::vec::Vec::with_capacity(FRAME_COUNT * FRAME_PIXELS);
        pixels.extend(
            FRAMES
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]])),
        );
        Self { pixels }
    }

    /// Heap bytes occupied by the cached frames.
    pub fn byte_len(&self) -> usize {
        self.pixels.len() * core::mem::size_of::<u16>()
    }

    fn frame(&self, frame: u8) -> &[u16] {
        let index = usize::from(frame) % FRAME_COUNT;
        let start = index * FRAME_PIXELS;
        &self.pixels[start..start + FRAME_PIXELS]
    }
}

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
    /// Boot straight into the high-refresh test pages (matches the twins).
    pub high_refresh: bool,
    pub test_ring: bool,
    /// Third test page alongside bar/ring: the complex stress page.
    /// ModeToggle cycles bar -> ring -> complex -> image -> bar.
    pub test_complex: bool,
    /// Fourth test page: frame-loop image test (boot default).
    pub test_image: bool,
    /// 0..=1000 animation phase (1.6 s sawtooth); clamped when drawn.
    pub anim_milli: u16,
    /// Frame index 0..=5 looped on the image test page.
    pub image_frame: u8,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            high_refresh: true,
            test_ring: false,
            test_complex: false,
            test_image: true,
            anim_milli: 0,
            image_frame: 0,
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
/// - Image test page: only the 225x225 image rect, and only when
///   `image_frame` changes (FPS/animation changes are ignored).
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
            || prev.ui.test_image != next.ui.test_image
        {
            return DirtyRects::one(FULL_FRAME);
        }
        if next.ui.test_image {
            if prev.ui.image_frame != next.ui.image_frame {
                return DirtyRects::one(IMAGE_RECT);
            }
            return DirtyRects::EMPTY;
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
            // Cycle bar -> ring -> complex -> image -> bar.
            if ui.test_image {
                ui.test_image = false;
            } else if ui.test_complex {
                ui.test_complex = false;
                ui.test_image = true;
            } else if ui.test_ring {
                ui.test_ring = false;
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

/// Blit frame `frame % 6` directly from the big-endian RGB565 asset
/// into the framebuffer at absolute `(IMAGE_X, IMAGE_Y)`.
fn blit_frame(pixels: &mut [u16], frame: u8) {
    let frame_index = usize::from(frame) % FRAME_COUNT;
    let src = &FRAMES[frame_index * FRAME_BYTES..(frame_index + 1) * FRAME_BYTES];
    let fb_width = usize::from(LCD_WIDTH);
    let size = usize::from(IMAGE_SIZE);
    for row in 0..size {
        let row_src = &src[row * size * 2..(row + 1) * size * 2];
        let dst_start = (usize::from(IMAGE_Y) + row) * fb_width + usize::from(IMAGE_X);
        let dst = &mut pixels[dst_start..dst_start + size];
        for (dst_px, pair) in dst.iter_mut().zip(row_src.chunks_exact(2)) {
            *dst_px = u16::from_be_bytes([pair[0], pair[1]]);
        }
    }
}

/// Blit the frame clipped to the intersection of `clip` and
/// `IMAGE_RECT`, so generic clipped renders never touch pixels outside
/// `clip` and still repaint any image pixels inside it.
fn blit_frame_clipped(pixels: &mut [u16], frame: u8, clip: PixelRect) {
    let image_right = IMAGE_X + IMAGE_SIZE;
    let image_bottom = IMAGE_Y + IMAGE_SIZE;
    let x0 = clip.x.max(IMAGE_X);
    let y0 = clip.y.max(IMAGE_Y);
    let x1 = clip.x.saturating_add(clip.width).min(image_right);
    let y1 = clip.y.saturating_add(clip.height).min(image_bottom);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    if x0 == IMAGE_X && y0 == IMAGE_Y && x1 == image_right && y1 == image_bottom {
        blit_frame(pixels, frame);
        return;
    }
    let frame_index = usize::from(frame) % FRAME_COUNT;
    let src = &FRAMES[frame_index * FRAME_BYTES..(frame_index + 1) * FRAME_BYTES];
    let fb_width = usize::from(LCD_WIDTH);
    let image_stride = usize::from(IMAGE_SIZE) * 2;
    for y in y0..y1 {
        let src_row = &src[usize::from(y - IMAGE_Y) * image_stride..];
        let dst_row = usize::from(y) * fb_width;
        for x in x0..x1 {
            let src_offset = usize::from(x - IMAGE_X) * 2;
            pixels[dst_row + usize::from(x)] =
                u16::from_be_bytes([src_row[src_offset], src_row[src_offset + 1]]);
        }
    }
}

/// Blit a cached native-endian frame directly into the framebuffer
/// with row copies (production fast path on the target).
fn blit_frame_cached(pixels: &mut [u16], cache: &FrameCache, frame: u8) {
    let src = cache.frame(frame);
    let fb_width = usize::from(LCD_WIDTH);
    let size = usize::from(IMAGE_SIZE);
    for row in 0..size {
        let dst_start = (usize::from(IMAGE_Y) + row) * fb_width + usize::from(IMAGE_X);
        pixels[dst_start..dst_start + size].copy_from_slice(&src[row * size..(row + 1) * size]);
    }
}

/// Cached dual of [`blit_frame_clipped`]: copy only the portion of the
/// intersection between `clip` and `IMAGE_RECT`.
fn blit_frame_clipped_cached(pixels: &mut [u16], cache: &FrameCache, frame: u8, clip: PixelRect) {
    let image_right = IMAGE_X + IMAGE_SIZE;
    let image_bottom = IMAGE_Y + IMAGE_SIZE;
    let x0 = clip.x.max(IMAGE_X);
    let y0 = clip.y.max(IMAGE_Y);
    let x1 = clip.x.saturating_add(clip.width).min(image_right);
    let y1 = clip.y.saturating_add(clip.height).min(image_bottom);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    if x0 == IMAGE_X && y0 == IMAGE_Y && x1 == image_right && y1 == image_bottom {
        blit_frame_cached(pixels, cache, frame);
        return;
    }
    let src = cache.frame(frame);
    let fb_width = usize::from(LCD_WIDTH);
    let image_width = usize::from(IMAGE_SIZE);
    let src_x = usize::from(x0 - IMAGE_X);
    let run = usize::from(x1 - x0);
    for y in y0..y1 {
        let src_start = usize::from(y - IMAGE_Y) * image_width + src_x;
        let dst_start = usize::from(y) * fb_width + usize::from(x0);
        pixels[dst_start..dst_start + run].copy_from_slice(&src[src_start..src_start + run]);
    }
}

/// Draw the frame-number badge (`1/6`..`6/6`) on the image page.
fn draw_frame_badge<D>(target: &mut D, frame: u8) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    fill_rounded_rect(
        target,
        FRAME_BADGE_X,
        FRAME_BADGE_Y,
        FRAME_BADGE_W,
        FRAME_BADGE_H,
        3,
        BG,
    )?;
    let label = FRAME_BADGE_LABELS[usize::from(frame) % FRAME_COUNT];
    let text_h = FONT_8X13.character_size.height as i32;
    draw_text_centered(
        target,
        &FONT_8X13,
        label,
        FRAME_BADGE_X + FRAME_BADGE_W / 2,
        FRAME_BADGE_Y + (FRAME_BADGE_H - text_h) / 2,
        WHITE,
    )
}

/// Draw the badge clipped to `clip ∩ FRAME_BADGE_RECT` after the frame
/// blit, so generic partial `render_rect` calls still paint it correctly
/// without touching pixels outside the requested clip.
fn draw_frame_badge_clipped(pixels: &mut [u16], frame: u8, clip: PixelRect) {
    let x0 = clip.x.max(FRAME_BADGE_RECT.x);
    let y0 = clip.y.max(FRAME_BADGE_RECT.y);
    let x1 = clip
        .x
        .saturating_add(clip.width)
        .min(FRAME_BADGE_RECT.x + FRAME_BADGE_RECT.width);
    let y1 = clip
        .y
        .saturating_add(clip.height)
        .min(FRAME_BADGE_RECT.y + FRAME_BADGE_RECT.height);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let clip_rect = Rectangle::new(
        Point::new(i32::from(x0), i32::from(y0)),
        Size::new(u32::from(x1 - x0), u32::from(y1 - y0)),
    );
    let mut target = FrameTarget { pixels };
    let mut clipped = target.clipped(&clip_rect);
    let _ = draw_frame_badge(&mut clipped, frame);
}

/// Draw the scene clipped to `rect` into a full 360x360 RGB565
/// framebuffer (same layout as `render`; pixels outside `rect` are
/// left untouched).
pub fn render_rect(pixels: &mut [u16], scene: &Scene, rect: PixelRect) {
    render_rect_impl(pixels, scene, rect, None);
}

/// Full-frame render using a boot-loaded PSRAM [`FrameCache`].
pub fn render_with_cache(pixels: &mut [u16], scene: &Scene, cache: &FrameCache) {
    render_rect_impl(pixels, scene, FULL_FRAME, Some(cache));
}

/// Clipped render using a boot-loaded PSRAM [`FrameCache`]; behaves
/// exactly like [`render_rect`] but blits image frames from RAM.
pub fn render_rect_with_cache(
    pixels: &mut [u16],
    scene: &Scene,
    rect: PixelRect,
    cache: &FrameCache,
) {
    render_rect_impl(pixels, scene, rect, Some(cache));
}

fn render_rect_impl(
    pixels: &mut [u16],
    scene: &Scene,
    rect: PixelRect,
    cache: Option<&FrameCache>,
) {
    assert!(
        pixels.len() >= usize::from(LCD_WIDTH) * usize::from(LCD_HEIGHT),
        "app-eg: framebuffer must hold 360x360 u16 pixels"
    );
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    #[cfg(feature = "diag")]
    crate::diag::record_render_rect();
    let on_image_page = scene.ui.high_refresh && scene.ui.test_image;
    if on_image_page && rect == IMAGE_RECT {
        match cache {
            Some(cache) => blit_frame_cached(pixels, cache, scene.ui.image_frame),
            None => blit_frame(pixels, scene.ui.image_frame),
        }
        draw_frame_badge_clipped(pixels, scene.ui.image_frame, rect);
        return;
    }
    {
        let mut target = FrameTarget {
            pixels: &mut *pixels,
        };
        let clip = Rectangle::new(
            Point::new(i32::from(rect.x), i32::from(rect.y)),
            Size::new(u32::from(rect.width), u32::from(rect.height)),
        );
        let mut clipped = target.clipped(&clip);
        let _ = draw_scene(&mut clipped, scene);
    }
    if on_image_page {
        match cache {
            Some(cache) => {
                blit_frame_clipped_cached(pixels, cache, scene.ui.image_frame, rect);
            }
            None => blit_frame_clipped(pixels, scene.ui.image_frame, rect),
        }
        draw_frame_badge_clipped(pixels, scene.ui.image_frame, rect);
    }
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
    if !scene.ui.high_refresh {
        draw_dashboard(target, scene)?;
    } else if !scene.ui.test_image {
        if scene.ui.test_complex {
            draw_complex_page(target, scene)?;
        } else if scene.ui.test_ring {
            draw_ring_page(target, scene)?;
        } else {
            draw_bar_page(target, scene)?;
        }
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
        fill_rect(
            target,
            PAGE_X,
            bar_y,
            PAGE_W,
            DASH_METRIC_BAR_H,
            SURFACE_VARIANT,
        )?;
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

/// Left footer button label: names the next test page in the
/// bar -> ring -> complex -> image -> bar cycle.
fn footer_left_label(ui: &UiState) -> &'static str {
    if ui.test_image {
        "BAR TEST"
    } else if ui.test_complex {
        "IMAGE TEST"
    } else if ui.test_ring {
        "COMPLEX"
    } else {
        "RING TEST"
    }
}

fn draw_footer<D>(target: &mut D, ui: &UiState) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    if ui.high_refresh {
        let left_label = footer_left_label(ui);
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
                test_image: false,
                anim_milli,
                image_frame: 0,
            },
        }
    }

    fn image_scene(image_frame: u8) -> Scene {
        let mut scene = demo_scene(true, false, 0);
        scene.ui.test_image = true;
        scene.ui.image_frame = image_frame;
        scene
    }

    fn asset_pixel(frame: usize, x: usize, y: usize) -> u16 {
        let offset = frame * FRAME_BYTES + (y * usize::from(IMAGE_SIZE) + x) * 2;
        u16::from_be_bytes([FRAMES[offset], FRAMES[offset + 1]])
    }

    #[test]
    fn default_state_boots_to_image_page() {
        let ui = UiState::default();
        assert!(ui.high_refresh);
        assert!(!ui.test_ring);
        assert!(!ui.test_complex);
        assert!(ui.test_image);
        assert_eq!(ui.anim_milli, 0);
        assert_eq!(ui.image_frame, 0);
    }

    #[test]
    fn frame_asset_matches_layout_contract() {
        assert_eq!(
            FRAMES.len(),
            FRAME_COUNT * usize::from(IMAGE_SIZE) * usize::from(IMAGE_SIZE) * 2
        );
        assert_eq!(IMAGE_RECT, PixelRect::new(67, 39, 225, 225));
        assert_eq!(IMAGE_RECT.x, IMAGE_X);
        assert_eq!(IMAGE_RECT.y, IMAGE_Y);
        assert_eq!(IMAGE_RECT.width, IMAGE_SIZE);
        assert_eq!(IMAGE_RECT.height, IMAGE_SIZE);
        // Independent known RGB565BE values from frames_225 PNGs:
        // frame_01 top-left #18849c -> 0x1863, center -> 0x62ed;
        // frame_02 top-left -> 0x2083.
        assert_eq!(asset_pixel(0, 0, 0), 0x1863);
        assert_eq!(asset_pixel(0, 112, 112), 0x62ed);
        assert_eq!(asset_pixel(1, 0, 0), 0x2083);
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

        let image = image_scene(0);
        assert_eq!(dirty_rects(Some(&bar), &image).as_slice(), &[FULL_FRAME]);
        assert_eq!(dirty_rects(Some(&image), &bar).as_slice(), &[FULL_FRAME]);
        assert_eq!(dirty_rects(Some(&ring), &image).as_slice(), &[FULL_FRAME]);
        assert_eq!(dirty_rects(Some(&image), &ring).as_slice(), &[FULL_FRAME]);
        assert_eq!(dirty_rects(Some(&dash), &image).as_slice(), &[FULL_FRAME]);

        let mut complex = bar;
        complex.ui.test_complex = true;
        assert_eq!(
            dirty_rects(Some(&complex), &image).as_slice(),
            &[FULL_FRAME]
        );
        assert_eq!(
            dirty_rects(Some(&image), &complex).as_slice(),
            &[FULL_FRAME]
        );
    }

    #[test]
    fn dirty_rects_image_page_tracks_frame_only() {
        let base = image_scene(0);
        assert!(dirty_rects(Some(&base), &base).is_empty());

        let mut fps = base;
        fps.data.fps = 130;
        assert!(dirty_rects(Some(&base), &fps).is_empty());

        let mut anim = base;
        anim.ui.anim_milli = 500;
        assert!(dirty_rects(Some(&base), &anim).is_empty());

        let mut frame = base;
        frame.ui.image_frame = 1;
        assert_eq!(dirty_rects(Some(&base), &frame).as_slice(), &[IMAGE_RECT]);
        assert_eq!(dirty_rects(Some(&frame), &base).as_slice(), &[IMAGE_RECT]);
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
        // Default boots to image; first tap cycles to bar.
        assert!(!ui.test_image);
        assert!(!ui.test_complex);
        assert!(!ui.test_ring);
        assert!(ui.high_refresh);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(ui.test_ring);
        assert!(!ui.test_complex);
        assert!(!ui.test_image);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(ui.test_complex);
        assert!(!ui.test_ring);
        assert!(!ui.test_image);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(ui.test_image);
        assert!(!ui.test_complex);
        assert!(!ui.test_ring);
        apply_button(&mut ui, UiButton::ModeToggle);
        assert!(!ui.test_image);
        assert!(!ui.test_complex);
        assert!(!ui.test_ring);

        apply_button(&mut ui, UiButton::PageToggle);
        assert!(!ui.high_refresh);
        assert_eq!(hit_button(&ui, 60, 280), Some(UiButton::PageToggle));
        assert_eq!(hit_button(&ui, 300, 280), Some(UiButton::PageToggle));
        assert_eq!(hit_button(&ui, 40, 280), None);

        apply_button(&mut ui, UiButton::PageToggle);
        assert!(ui.high_refresh);
    }

    #[test]
    fn footer_left_label_names_next_test_page() {
        let mut ui = UiState::default();
        // Boots to image page; label points at the next page (bar).
        assert_eq!(footer_left_label(&ui), "BAR TEST");
        apply_button(&mut ui, UiButton::ModeToggle);
        assert_eq!(footer_left_label(&ui), "RING TEST");
        apply_button(&mut ui, UiButton::ModeToggle);
        assert_eq!(footer_left_label(&ui), "COMPLEX");
        apply_button(&mut ui, UiButton::ModeToggle);
        assert_eq!(footer_left_label(&ui), "IMAGE TEST");
        apply_button(&mut ui, UiButton::ModeToggle);
        assert_eq!(footer_left_label(&ui), "BAR TEST");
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
            image_scene(0),
        ];
        for scene in pages {
            let mut fb = vec![0u16; W * H];
            render(&mut fb, &scene);
            assert_eq!(fb[0], raw(BG));
            assert!(fb.iter().any(|&pixel| pixel != raw(BG)));
        }
    }

    #[test]
    fn image_full_render_blits_frame_pixels_and_draws_background_footer() {
        let scene = image_scene(0);
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &scene);

        let x0 = usize::from(IMAGE_X);
        let y0 = usize::from(IMAGE_Y);
        for (col, row) in [(0usize, 0usize), (224, 0), (0, 224), (112, 112), (224, 224)] {
            assert_eq!(
                fb[(y0 + row) * W + x0 + col],
                asset_pixel(0, col, row),
                "frame 0 pixel ({col},{row})"
            );
        }
        // Outside the 225x225 image stays the theme background.
        assert_eq!(fb[0], raw(BG));
        assert_eq!(fb[y0 * W + x0 - 1], raw(BG));
        assert_eq!(fb[y0 * W + x0 + usize::from(IMAGE_SIZE)], raw(BG));
        assert_eq!(fb[(y0 - 1) * W + x0], raw(BG));
        assert_eq!(fb[(y0 + usize::from(IMAGE_SIZE)) * W + x0], raw(BG));

        // Full-frame path still draws the footer button strip.
        let button_px = fb[(BUTTON_Y as usize + BUTTON_H as usize / 2) * W + PAGE_X as usize + 10];
        assert_eq!(button_px, raw(SURFACE_VARIANT));
    }

    #[test]
    fn image_rect_update_writes_new_frame_and_leaves_outside_untouched() {
        let scene0 = image_scene(0);
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &scene0);

        let x0 = usize::from(IMAGE_X);
        let y0 = usize::from(IMAGE_Y);
        let anchor = y0 * W + x0;
        assert_eq!(fb[anchor], asset_pixel(0, 0, 0));
        let footer_idx = (BUTTON_Y as usize + BUTTON_H as usize / 2) * W + PAGE_X as usize + 10;
        let outside_above = (y0 - 1) * W + x0;
        let outside_side = y0 * W + x0 - 1;
        let bg_pixel = fb[0];
        let footer_pixel = fb[footer_idx];
        let above_pixel = fb[outside_above];
        let side_pixel = fb[outside_side];

        let scene1 = image_scene(1);
        render_rect(&mut fb, &scene1, IMAGE_RECT);

        assert_eq!(fb[anchor], asset_pixel(1, 0, 0));
        assert_ne!(asset_pixel(1, 0, 0), asset_pixel(0, 0, 0));
        assert_eq!(fb[(y0 + 224) * W + x0 + 224], asset_pixel(1, 224, 224));
        assert_eq!(fb[0], bg_pixel);
        assert_eq!(fb[footer_idx], footer_pixel);
        assert_eq!(fb[outside_above], above_pixel);
        assert_eq!(fb[outside_side], side_pixel);

        assert_eq!(
            dirty_rects(Some(&scene0), &scene1).as_slice(),
            &[IMAGE_RECT]
        );
    }

    #[test]
    fn image_page_clipped_generic_rect_paints_bg_and_clipped_image_only() {
        let scene = image_scene(0);
        let marker = 0x1234u16;
        let mut fb = vec![marker; W * H];
        render_rect(&mut fb, &scene, PAGE_RECT);

        let x0 = usize::from(IMAGE_X);
        let y0 = usize::from(IMAGE_Y);
        assert_eq!(fb[y0 * W + x0], asset_pixel(0, 0, 0));
        assert_eq!(fb[(y0 + 224) * W + x0 + 224], asset_pixel(0, 224, 224));
        assert_eq!(fb[PAGE_Y as usize * W + PAGE_X as usize], raw(BG));
        assert_eq!(fb[0], marker);
        assert_eq!(fb[BUTTON_Y as usize * W + PAGE_X as usize], marker);

        // A rect intersecting only part of the image (away from the
        // top-left badge) repaints that clip and leaves the rest of the
        // framebuffer untouched.
        let mut partial_fb = vec![marker; W * H];
        let partial_col = usize::from(IMAGE_X) + 120;
        let partial_row = usize::from(IMAGE_Y) + 100;
        let partial = PixelRect::new(partial_col as u16, partial_row as u16, 10, 10);
        render_rect(&mut partial_fb, &scene, partial);
        for row in 0..10usize {
            for col in 0..10usize {
                assert_eq!(
                    partial_fb[(partial_row + row) * W + partial_col + col],
                    asset_pixel(0, 120 + col, 100 + row)
                );
            }
        }
        assert_eq!(partial_fb[partial_row * W + partial_col + 10], marker);
        assert_eq!(partial_fb[(partial_row + 10) * W + partial_col], marker);
        assert_eq!(partial_fb[0], marker);
    }

    #[test]
    fn image_page_draws_frame_counter_badge_inside_top_left() {
        let scene = image_scene(0);
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &scene);
        assert_eq!(FRAME_BADGE_RECT, PixelRect::new(71, 43, 34, 18));
        let x0 = usize::from(FRAME_BADGE_RECT.x);
        let y0 = usize::from(FRAME_BADGE_RECT.y);
        let mut has_bg = false;
        let mut has_white = false;
        for row in 0..usize::from(FRAME_BADGE_RECT.height) {
            for col in 0..usize::from(FRAME_BADGE_RECT.width) {
                let p = fb[(y0 + row) * W + x0 + col];
                has_bg |= p == raw(BG);
                has_white |= p == raw(WHITE);
            }
        }
        assert!(has_bg, "badge must have opaque dark background");
        assert!(has_white, "badge must draw white frame label glyphs");
        // Badge sits inside IMAGE_RECT: neighboring image pixel stays visible.
        assert_eq!(fb[y0 * W + x0 - 1], asset_pixel(0, 3, 4));
    }

    #[test]
    fn cached_image_render_matches_flash_path_all_frames_and_clips() {
        let cache = FrameCache::load();
        assert_eq!(cache.byte_len(), FRAMES.len());
        let small = PixelRect::new(IMAGE_X + 120, IMAGE_Y + 100, 10, 7);
        let badge_clip = PixelRect::new(FRAME_BADGE_X as u16 + 2, FRAME_BADGE_Y as u16 + 2, 12, 8);
        for frame in 0..FRAME_COUNT as u8 {
            let scene = image_scene(frame);
            let mut flash_full = vec![0u16; W * H];
            let mut cached_full = vec![0u16; W * H];
            render(&mut flash_full, &scene);
            render_with_cache(&mut cached_full, &scene, &cache);
            assert_eq!(flash_full, cached_full, "full frame {frame}");
            for rect in [IMAGE_RECT, small, badge_clip, PAGE_RECT] {
                let mut flash_part = vec![0x5a5a; W * H];
                let mut cached_part = vec![0x5a5a; W * H];
                render_rect(&mut flash_part, &scene, rect);
                render_rect_with_cache(&mut cached_part, &scene, rect, &cache);
                assert_eq!(
                    flash_part, cached_part,
                    "clipped frame {frame} rect {rect:?}"
                );
            }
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
