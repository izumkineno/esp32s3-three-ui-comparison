//! embedded-gui demo UI: page builders and custom widgets.
//!
//! Same five pages as the mirui/Slint/embedded-graphics twins
//! (dashboard / bar / ring / complex / image) rendered through the
//! `embedded-gui` widget tree: built-in progress bars + buttons, and
//! `CustomWidget`s for the hand-drawn pages (scaled FPS digits, ring
//! dots, complex art, image frames) and for text in the twins' mono
//! fonts. Dynamic values live in fixed [`TextBuf`]s inside
//! [`DemoState`] and in `Cell`s read by the widgets at render time;
//! the firmware marks widgets dirty when the values change, and the
//! retained tree is rebuilt only on page switches.

use core::{
    cell::Cell,
    fmt::Write as _,
};

use alloc::{format, vec::Vec};

use embedded_graphics::{
    geometry::{Dimensions, Point},
    image::GetPixel,
    mono_font::{
        ascii::{FONT_10X20, FONT_6X10, FONT_8X13, FONT_9X15},
        MonoFont,
    },
    pixelcolor::{BinaryColor, Rgb565},
};
use embedded_gui::{
    font::FontId,
    input::UiEvent,
    prelude::*,
    style::Style,
};

use crate::model::{
    complex_pct, format_frame_ms, BOOT_PAGE, PAGE_BAR, PAGE_COMPLEX, PAGE_IMAGE,
    PAGE_RING,
};
use crate::MonitorData;

// ---------------------------------------------------------------------
// Palette (identical to the other twins: rounded 8-bit -> RGB565).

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

// ---------------------------------------------------------------------
// Layout (360x360 round panel, parity with app-eg).

pub const LCD_W: i32 = 360;
pub const LCD_H: i32 = 360;
const PAGE_X: i32 = 52;
const PAGE_W: i32 = 256;
const PAGE_Y: i32 = 37;
const PAGE_H: i32 = 230;
const BUTTON_Y: i32 = 273;
const BUTTON_H: i32 = 34;

// Dashboard rows.
const DASH_TITLE_Y: i32 = PAGE_Y;
const DASH_UPTIME_Y: i32 = DASH_TITLE_Y + 13 + 6;
const DASH_DIVIDER_Y: i32 = DASH_UPTIME_Y + 40 + 6;
const DASH_METRICS_Y: i32 = DASH_DIVIDER_Y + 2 + 6;
const DASH_ROW_STEP: i32 = 21 + 6;

// Bar page.
const TEST_CONTENT_H: i32 = 15 + 10 + 80 + 10 + 10 + 10 + 14;
const TEST_TOP: i32 = PAGE_Y + (PAGE_H - TEST_CONTENT_H) / 2;
const BAR_Y: i32 = TEST_TOP + 15 + 10 + 80 + 10 + 10 + 10;
const BAR_H: i32 = 14;

// Ring page.
const RING_X: i32 = PAGE_X + (PAGE_W - 230) / 2;
const RING_SIZE: i32 = 230;
const RING_INNER_TOP: i32 = (RING_SIZE - (15 + 4 + 80 + 4 + 10)) / 2;

// Complex page (relative to the widget rect at PAGE_Y+6).
const COMPLEX_SPARK_H: i32 = 48;
const SPARK_H: [i32; 32] = [
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6, 6,
    6, 7, 9, 11, 14, 17, 20,
];

// Image page.
const IMG_X: i32 = (360 - 225) / 2;
const IMG_Y: i32 = 42;

const RING_DOTS: [(i16, i16); 48] = [
    (108, 8), (121, 9), (134, 11), (146, 16), (158, 21), (169, 29), (179, 37), (187, 47),
    (195, 58), (200, 70), (205, 82), (207, 95), (208, 108), (207, 121), (205, 134), (200, 146),
    (195, 158), (187, 169), (179, 179), (169, 187), (158, 195), (146, 200), (134, 205), (121, 207),
    (108, 208), (95, 207), (82, 205), (70, 200), (58, 195), (47, 187), (37, 179), (29, 169),
    (21, 158), (16, 146), (11, 134), (9, 121), (8, 108), (9, 95), (11, 82), (16, 70), (21, 58),
    (29, 47), (37, 37), (47, 29), (58, 21), (70, 16), (82, 11), (95, 9),
];

// ---------------------------------------------------------------------
// Fixed text buffers (no allocation, no lifetime juggling).

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextSlot {
    Uptime,
    FrameMs,
    Badge,
    DashValue(usize),
}

pub struct TextBuf {
    buf: Cell<[u8; 20]>,
    len: Cell<usize>,
}

impl TextBuf {
    pub const fn new() -> Self {
        Self {
            buf: Cell::new([0; 20]),
            len: Cell::new(0),
        }
    }

    pub fn set_str(&self, s: &str) {
        let bytes = s.as_bytes();
        let n = bytes.len().min(20);
        let mut arr = [0u8; 20];
        arr[..n].copy_from_slice(&bytes[..n]);
        self.buf.set(arr);
        self.len.set(n);
    }

    pub fn with_str<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let arr = self.buf.get();
        let n = self.len.get().min(20);
        f(core::str::from_utf8(&arr[..n]).unwrap_or(""))
    }
}

/// Stack formatter for short render-time strings (no allocation).
struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> core::fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let room = N.saturating_sub(self.len);
        let n = bytes.len().min(room);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        Ok(())
    }
}

// ---------------------------------------------------------------------
// Image frames (same asset as the other twins, decoded at boot).

pub const FRAME_W: usize = 225;
pub const FRAME_H: usize = 225;
pub const FRAME_COUNT: usize = 6;
const FRAME_BYTES: usize = FRAME_W * FRAME_H * 2;

pub struct FrameCache {
    data: Vec<u8>,
}

impl FrameCache {
    pub fn load() -> Self {
        Self {
            data: Vec::from(include_bytes!("../../assets/frames_225_rgb565be.bin").as_slice()),
        }
    }

    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    fn pixel(&self, frame: u8, x: usize, y: usize) -> Rgb565 {
        let idx = (frame as usize % FRAME_COUNT) * FRAME_BYTES + (y * FRAME_W + x) * 2;
        let raw = u16::from_be_bytes([self.data[idx], self.data[idx + 1]]);
        Rgb565::new(
            ((raw >> 11) & 0x1f) as u8,
            ((raw >> 5) & 0x3f) as u8,
            (raw & 0x1f) as u8,
        )
    }
}

// ---------------------------------------------------------------------
// Shared demo state (leaked once at boot by the firmware).

pub struct DemoState {
    pub page: Cell<u8>,
    pub anim_milli: Cell<u16>,
    pub fps: Cell<u16>,
    pub image_frame: Cell<u8>,
    pub uptime_text: TextBuf,
    pub frame_ms_text: TextBuf,
    pub badge_text: TextBuf,
    pub dash_values: [TextBuf; 6],
    pub frames: FrameCache,
}

impl DemoState {
    pub fn new() -> Self {
        Self {
            page: Cell::new(BOOT_PAGE),
            anim_milli: Cell::new(0),
            fps: Cell::new(0),
            image_frame: Cell::new(0),
            uptime_text: TextBuf::new(),
            frame_ms_text: TextBuf::new(),
            badge_text: TextBuf::new(),
            dash_values: [
                TextBuf::new(),
                TextBuf::new(),
                TextBuf::new(),
                TextBuf::new(),
                TextBuf::new(),
                TextBuf::new(),
            ],
            frames: FrameCache::load(),
        }
    }

    pub fn text_buf(&self, slot: TextSlot) -> &TextBuf {
        match slot {
            TextSlot::Uptime => &self.uptime_text,
            TextSlot::FrameMs => &self.frame_ms_text,
            TextSlot::Badge => &self.badge_text,
            TextSlot::DashValue(i) => &self.dash_values[i.min(5)],
        }
    }

    /// Refresh the FPS-derived texts (call when the sampled fps changes).
    pub fn set_fps(&self, fps: u16) {
        self.fps.set(fps);
        self.frame_ms_text.set_str(&format_frame_ms(fps));
    }

    pub fn set_image_frame(&self, frame: u8) {
        self.image_frame.set(frame);
        self.badge_text.set_str(&format!("{}/{}", (frame % 6) + 1, FRAME_COUNT));
    }
}

// ---------------------------------------------------------------------
// Drawing helpers on the custom-widget canvas.

fn text_w(font: &MonoFont<'static>, text: &str) -> i32 {
    font.character_size.width as i32 * text.chars().count() as i32
}

fn draw_text_at(
    canvas: &mut dyn CustomCanvas,
    font: &'static MonoFont<'static>,
    text: &str,
    x: i32,
    y: i32,
    color: Rgb565,
) -> Result<(), GuiError> {
    canvas.draw_text(text, x, y, color, FontId::MonoFont(font))
}

fn draw_text_centered(
    canvas: &mut dyn CustomCanvas,
    font: &'static MonoFont<'static>,
    text: &str,
    cx: i32,
    y: i32,
    color: Rgb565,
) -> Result<(), GuiError> {
    draw_text_at(canvas, font, text, cx - text_w(font, text) / 2, y, color)
}

fn draw_scaled(
    canvas: &mut dyn CustomCanvas,
    font: &MonoFont<'static>,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    gap: i32,
    color: Rgb565,
) -> Result<(), GuiError> {
    let char_w = font.character_size.width as i32;
    let char_h = font.character_size.height as i32;
    let glyphs_per_row =
        (font.image.bounding_box().size.width / font.character_size.width) as u32;
    let advance = char_w * scale + gap;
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
                if font.image.pixel(Point::new(origin_x + gx, origin_y + gy))
                    == Some(BinaryColor::On)
                {
                    let run_start = gx;
                    while gx < char_w
                        && font.image.pixel(Point::new(origin_x + gx, origin_y + gy))
                            == Some(BinaryColor::On)
                    {
                        gx += 1;
                    }
                    canvas.fill_rect(
                        Rect::new(
                            cursor_x + run_start * scale,
                            y + gy * scale,
                            ((gx - run_start) * scale) as u32,
                            scale as u32,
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
    Ok(())
}

fn draw_scaled_centered(
    canvas: &mut dyn CustomCanvas,
    font: &'static MonoFont<'static>,
    text: &str,
    cx: i32,
    y: i32,
    scale: i32,
    gap: i32,
    color: Rgb565,
) -> Result<(), GuiError> {
    let char_w = font.character_size.width as i32;
    let n = text.chars().count() as i32;
    let total = if n == 0 { 0 } else { n * (char_w * scale + gap) - gap };
    draw_scaled(canvas, font, text, cx - total / 2, y, scale, gap, color)
}

// ---------------------------------------------------------------------
// Custom widgets.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

fn aligned_x(rect: Rect, text_w_px: i32, align: Align) -> i32 {
    match align {
        Align::Left => rect.x,
        Align::Center => rect.x + (rect.w as i32 - text_w_px) / 2,
        Align::Right => rect.x + rect.w as i32 - text_w_px,
    }
}

pub struct FillWidget {
    color: Rgb565,
}

impl CustomWidget for FillWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        canvas.fill_rect(rect, self.color)
    }
}

pub struct StaticTextWidget {
    text: &'static str,
    font: &'static MonoFont<'static>,
    color: Rgb565,
    align: Align,
}

impl CustomWidget for StaticTextWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        let x = aligned_x(rect, text_w(self.font, self.text), self.align);
        draw_text_at(canvas, self.font, self.text, x, rect.y, self.color)
    }
}

pub struct TextWidget {
    state: &'static DemoState,
    slot: TextSlot,
    font: &'static MonoFont<'static>,
    color: Rgb565,
    align: Align,
}

impl CustomWidget for TextWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        self.state.text_buf(self.slot).with_str(|text| {
            let x = aligned_x(rect, text_w(self.font, text), self.align);
            draw_text_at(canvas, self.font, text, x, rect.y, self.color)
        })
    }
}

pub struct ScaledTextWidget {
    state: &'static DemoState,
    slot: TextSlot,
    font: &'static MonoFont<'static>,
    scale: i32,
    gap: i32,
    color: Rgb565,
}

impl CustomWidget for ScaledTextWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        self.state.text_buf(self.slot).with_str(|text| {
            draw_scaled_centered(
                canvas,
                self.font,
                text,
                rect.x + rect.w as i32 / 2,
                rect.y,
                self.scale,
                self.gap,
                self.color,
            )
        })
    }
}

/// Bar-page FPS block: "FPS" label, big scaled digits, frame-time line.
pub struct BigFpsWidget {
    state: &'static DemoState,
}

impl CustomWidget for BigFpsWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        let cx = rect.x + rect.w as i32 / 2;
        draw_text_centered(canvas, &FONT_9X15, "FPS", cx, rect.y, MUTED)?;
        let mut digits = StackBuf::<8>::new();
        let _ = write!(digits, "{}", self.state.fps.get());
        draw_scaled_centered(canvas, &FONT_10X20, digits.as_str(), cx, rect.y + 25, 4, 4, WHITE)?;
        self.state.frame_ms_text.with_str(|text| {
            draw_text_centered(canvas, &FONT_6X10, text, cx, rect.y + 115, ON_SURFACE)
        })
    }
}

/// Ring test page: 48 rotating dots + centered FPS readout.
pub struct RingWidget {
    state: &'static DemoState,
}

impl CustomWidget for RingWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        let anim = self.state.anim_milli.get().min(1000);
        let start_tenths = i32::from(anim) * 36 / 10;
        for (index, (dx, dy)) in RING_DOTS.iter().enumerate() {
            let dot_angle = index as i32 * 75;
            let lit = (dot_angle - start_tenths).rem_euclid(3600) < 900;
            canvas.fill_rect(
                Rect::new(rect.x + i32::from(*dx), rect.y + i32::from(*dy), 14, 14),
                if lit { PRIMARY } else { SURFACE_VARIANT },
            )?;
        }
        let cx = rect.x + rect.w as i32 / 2;
        draw_text_centered(canvas, &FONT_9X15, "FPS", cx, rect.y + RING_INNER_TOP, MUTED)?;
        let mut digits = StackBuf::<8>::new();
        let _ = write!(digits, "{}", self.state.fps.get());
        draw_scaled_centered(
            canvas,
            &FONT_10X20,
            digits.as_str(),
            cx,
            rect.y + RING_INNER_TOP + 19,
            4,
            4,
            WHITE,
        )?;
        self.state.frame_ms_text.with_str(|text| {
            draw_text_centered(
                canvas,
                &FONT_6X10,
                text,
                cx,
                rect.y + RING_INNER_TOP + 19 + 84,
                ON_SURFACE,
            )
        })
    }
}

/// Complex test page: header, spark bars, metric rows, color tiles.
pub struct ComplexWidget {
    state: &'static DemoState,
}

impl CustomWidget for ComplexWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        let x = rect.x;
        let anim = self.state.anim_milli.get().min(1000);
        draw_text_at(canvas, &FONT_8X13, "COMPLEX TEST", x, rect.y, MUTED)?;
        let mut header = StackBuf::<24>::new();
        let _ = write!(header, "F{} FPS{}", anim, self.state.fps.get());
        draw_text_at(
            canvas,
            &FONT_8X13,
            header.as_str(),
            x + PAGE_W - text_w(&FONT_8X13, header.as_str()),
            rect.y,
            ON_SURFACE,
        )?;

        let spark_y = rect.y + 17;
        canvas.fill_rect(
            Rect::new(x, spark_y, PAGE_W as u32, COMPLEX_SPARK_H as u32),
            SURFACE_VARIANT,
        )?;
        let shift = ((anim / 50) % 32) as usize;
        for i in 0..32usize {
            let h = SPARK_H[(i + shift) % 32];
            canvas.fill_rect(
                Rect::new(x + 1 + i as i32 * 8, spark_y + COMPLEX_SPARK_H - h, 6, h as u32),
                PRIMARY,
            )?;
        }

        const LABELS: [&str; 4] = ["CPU0", "HEAP", "PSRAM", "FPS"];
        let metrics_y = spark_y + COMPLEX_SPARK_H + 6;
        for (index, label) in LABELS.iter().enumerate() {
            let y = metrics_y + index as i32 * 25;
            let pct = complex_pct(anim, index as u16);
            draw_text_at(canvas, &FONT_8X13, label, x, y, ON_SURFACE)?;
            let mut value = StackBuf::<8>::new();
            let _ = write!(value, "{}%", pct);
            draw_text_at(
                canvas,
                &FONT_8X13,
                value.as_str(),
                x + PAGE_W - text_w(&FONT_8X13, value.as_str()),
                y,
                ON_SURFACE,
            )?;
            let bar_y = y + 15;
            canvas.fill_rect(Rect::new(x, bar_y, PAGE_W as u32, 6), SURFACE_VARIANT)?;
            let fill = (u32::from(pct) * 256 / 100) as u32;
            if fill > 0 {
                canvas.fill_rect(Rect::new(x, bar_y, fill, 6), PRIMARY)?;
            }
        }

        let tiles_y = metrics_y + 4 * 21 + 3 * 4 + 6;
        let step = ((anim / 100) % 4) as u16;
        for idx in 0..16u16 {
            let color = match (idx + step) % 4 {
                0 => PRIMARY,
                1 => ACCENT,
                2 => SURFACE_VARIANT,
                _ => OUTLINE,
            };
            canvas.fill_rounded_rect(
                Rect::new(
                    x + 2 + i32::from(idx % 8) * 32,
                    tiles_y + i32::from(idx / 8) * 24,
                    28,
                    20,
                ),
                4,
                color,
            )?;
        }
        Ok(())
    }
}

/// Image test page: 225x225 frame (row run-length fills) + frame badge.
pub struct ImageWidget {
    state: &'static DemoState,
}

impl CustomWidget for ImageWidget {
    fn render(
        &self,
        canvas: &mut dyn CustomCanvas,
        rect: Rect,
        _style: &WidgetStyle,
        _state: VisualState,
    ) -> Result<(), GuiError> {
        let frame = self.state.image_frame.get();
        for row in 0..FRAME_H {
            let mut x = 0usize;
            while x < FRAME_W {
                let color = self.state.frames.pixel(frame, x, row);
                let mut x1 = x + 1;
                while x1 < FRAME_W && self.state.frames.pixel(frame, x1, row) == color {
                    x1 += 1;
                }
                canvas.fill_rect(
                    Rect::new(
                        rect.x + x as i32,
                        rect.y + row as i32,
                        (x1 - x) as u32,
                        1,
                    ),
                    color,
                )?;
                x = x1;
            }
        }
        // Frame-index badge, bottom-right inside the image.
        let badge = Rect::new(rect.x + rect.w as i32 - 52, rect.y + rect.h as i32 - 22, 46, 16);
        canvas.fill_rounded_rect(badge, 4, SURFACE_VARIANT)?;
        self.state.badge_text.with_str(|text| {
            draw_text_centered(
                canvas,
                &FONT_6X10,
                text,
                badge.x + badge.w as i32 / 2,
                badge.y + 3,
                ON_SURFACE,
            )
        })
    }
}

// ---------------------------------------------------------------------
// Widget singletons (created once by the firmware, leaked 'static).

pub struct Widgets {
    pub bg: FillWidget,
    pub title: StaticTextWidget,
    pub uptime: ScaledTextWidget,
    pub divider: FillWidget,
    pub dash_labels: [StaticTextWidget; 6],
    pub dash_values: [TextWidget; 6],
    pub big_fps: BigFpsWidget,
    pub ring: RingWidget,
    pub complex: ComplexWidget,
    pub image: ImageWidget,
}

impl Widgets {
    pub fn new(state: &'static DemoState) -> Self {
        const LABELS: [&str; 6] = ["CPU0", "CPU1", "HEAP", "PSRAM", "FLASH", "FPS"];
        let mut dash_labels = [
            StaticTextWidget { text: LABELS[0], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
            StaticTextWidget { text: LABELS[1], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
            StaticTextWidget { text: LABELS[2], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
            StaticTextWidget { text: LABELS[3], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
            StaticTextWidget { text: LABELS[4], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
            StaticTextWidget { text: LABELS[5], font: &FONT_8X13, color: ON_SURFACE, align: Align::Left },
        ];
        let mut dash_values = [
            TextWidget { state, slot: TextSlot::DashValue(0), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
            TextWidget { state, slot: TextSlot::DashValue(1), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
            TextWidget { state, slot: TextSlot::DashValue(2), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
            TextWidget { state, slot: TextSlot::DashValue(3), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
            TextWidget { state, slot: TextSlot::DashValue(4), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
            TextWidget { state, slot: TextSlot::DashValue(5), font: &FONT_8X13, color: ON_SURFACE, align: Align::Right },
        ];
        // Silence "does not need to be mutable" for the const-built arrays.
        let _ = &mut dash_labels;
        let _ = &mut dash_values;
        Self {
            bg: FillWidget { color: BG },
            title: StaticTextWidget {
                text: "ESP32-S3 MONITOR",
                font: &FONT_8X13,
                color: MUTED,
                align: Align::Center,
            },
            uptime: ScaledTextWidget {
                state,
                slot: TextSlot::Uptime,
                font: &FONT_10X20,
                scale: 2,
                gap: 2,
                color: WHITE,
            },
            divider: FillWidget { color: OUTLINE },
            dash_labels,
            dash_values,
            big_fps: BigFpsWidget { state },
            ring: RingWidget { state },
            complex: ComplexWidget { state },
            image: ImageWidget { state },
        }
    }
}

// ---------------------------------------------------------------------
// Page construction + dashboard updates.

#[derive(Default)]
pub struct WidgetIds {
    pub mode_btn: Option<WidgetId>,
    pub dash_btn: Option<WidgetId>,
    /// Per-frame animated custom widget (ring/complex/big-fps).
    pub animated: Option<WidgetId>,
    /// Bar-page built-in progress bar.
    pub anim_progress: Option<WidgetId>,
    pub image: Option<WidgetId>,
    pub uptime: Option<WidgetId>,
    pub dash_values: [Option<WidgetId>; 6],
    pub dash_bars: [Option<WidgetId>; 6],
}

impl WidgetIds {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn progress_style(corner_radius: u8) -> Style {
    Style {
        background: Some(SURFACE_VARIANT),
        foreground: PRIMARY,
        accent: PRIMARY,
        corner_radius,
        ..Style::new()
    }
}

fn button_style(bg: Rgb565, fg: Rgb565) -> Style {
    Style {
        background: Some(bg),
        foreground: fg,
        text: fg,
        font: FontId::MonoFont(&FONT_8X13),
        corner_radius: 8,
        ..Style::new()
    }
}

pub type DemoGui = GuiContext<'static, 64, 32, 16>;

pub fn build_page(
    gui: &mut DemoGui,
    state: &'static DemoState,
    widgets: &'static Widgets,
    ids: &mut WidgetIds,
) -> Result<(), GuiError> {
    ids.reset();
    gui.clear_widgets()?;
    gui.add_custom_widget(
        Rect::new(0, 0, LCD_W as u32, LCD_H as u32),
        &widgets.bg,
        Style::new(),
    )?;

    match state.page.get() {
        PAGE_BAR => {
            ids.animated = Some(gui.add_custom_widget(
                Rect::new(PAGE_X, TEST_TOP, PAGE_W as u32, (TEST_CONTENT_H - BAR_H - 10) as u32),
                &widgets.big_fps,
                Style::new(),
            )?);
            ids.anim_progress = Some(gui.add_progress_bar(
                Rect::new(PAGE_X, BAR_Y, PAGE_W as u32, BAR_H as u32),
                0.0,
                progress_style(7),
            )?);
        }
        PAGE_RING => {
            ids.animated = Some(gui.add_custom_widget(
                Rect::new(RING_X, PAGE_Y, RING_SIZE as u32, RING_SIZE as u32),
                &widgets.ring,
                Style::new(),
            )?);
        }
        PAGE_COMPLEX => {
            ids.animated = Some(gui.add_custom_widget(
                Rect::new(PAGE_X, PAGE_Y + 6, PAGE_W as u32, 217),
                &widgets.complex,
                Style::new(),
            )?);
        }
        PAGE_IMAGE => {
            ids.image = Some(gui.add_custom_widget(
                Rect::new(IMG_X, IMG_Y, FRAME_W as u32, FRAME_H as u32),
                &widgets.image,
                Style::new(),
            )?);
        }
        _ => {
            gui.add_custom_widget(
                Rect::new(PAGE_X, DASH_TITLE_Y, PAGE_W as u32, 13),
                &widgets.title,
                Style::new(),
            )?;
            ids.uptime = Some(gui.add_custom_widget(
                Rect::new(PAGE_X, DASH_UPTIME_Y, PAGE_W as u32, 40),
                &widgets.uptime,
                Style::new(),
            )?);
            gui.add_custom_widget(
                Rect::new(PAGE_X + (PAGE_W - 190) / 2, DASH_DIVIDER_Y, 190, 2),
                &widgets.divider,
                Style::new(),
            )?;
            for i in 0..6 {
                let y = DASH_METRICS_Y + i as i32 * DASH_ROW_STEP;
                gui.add_custom_widget(
                    Rect::new(PAGE_X, y, 80, 13),
                    &widgets.dash_labels[i],
                    Style::new(),
                )?;
                ids.dash_values[i] = Some(gui.add_custom_widget(
                    Rect::new(PAGE_X + 100, y, PAGE_W as u32 - 100, 13),
                    &widgets.dash_values[i],
                    Style::new(),
                )?);
                ids.dash_bars[i] = Some(gui.add_progress_bar(
                    Rect::new(PAGE_X, y + 15, PAGE_W as u32, 6),
                    0.0,
                    progress_style(3),
                )?);
            }
        }
    }

    ids.mode_btn = Some(gui.add_button(
        Rect::new(PAGE_X, BUTTON_Y, 130, BUTTON_H as u32),
        crate::model::mode_button_label(state.page.get()),
        button_style(SURFACE_VARIANT, ON_SURFACE),
    )?);
    ids.dash_btn = Some(gui.add_button(
        Rect::new(PAGE_X + 138, BUTTON_Y, 118, BUTTON_H as u32),
        "DASHBOARD",
        button_style(PRIMARY, WHITE),
    )?);
    Ok(())
}

/// Refresh dashboard texts from a fresh snapshot; returns the six
/// progress-bar fractions (0..=1) in row order.
pub fn update_dashboard_values(state: &DemoState, d: &MonitorData) -> [f32; 6] {
    state.uptime_text.set_str(&crate::model::format_uptime(d.uptime_s));
    state.dash_values[0].set_str(&format!("{}%", d.core0_pct));
    state.dash_values[1].set_str(&format!("{}%", d.core1_pct));
    state.dash_values[2].set_str(&format!("{}/{} KiB", d.heap_used_kib, d.heap_total_kib));
    state.dash_values[3].set_str(&format!("{}/{} KiB", d.psram_used_kib, d.psram_total_kib));
    state.dash_values[4].set_str(&format!("{}/{} KiB", d.flash_used_kib, d.flash_total_kib));
    state.dash_values[5].set_str(&format!("{}", d.fps));

    let ratio = |used: u32, total: u32| -> f32 {
        if total == 0 {
            0.0
        } else {
            used as f32 / total as f32
        }
    };
    [
        f32::from(d.core0_pct.min(100)) / 100.0,
        f32::from(d.core1_pct.min(100)) / 100.0,
        ratio(d.heap_used_kib, d.heap_total_kib),
        ratio(d.psram_used_kib, d.psram_total_kib),
        ratio(d.flash_used_kib, d.flash_total_kib),
        f32::from(d.fps.min(60)) / 60.0,
    ]
}

/// Semantic events the firmware acts on (button clicks).
pub fn clicked_id(event: &UiEvent) -> Option<WidgetId> {
    match event {
        UiEvent::Clicked(id) => Some(*id),
        _ => None,
    }
}
