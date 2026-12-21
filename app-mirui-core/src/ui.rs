//! Single paint-only component rendering all five demo pages as
//! immediate-mode fills. Page selection is one scalar property;
//! all text is stamped from a 5x7 bitmap font (the FrameArt badge
//! technique generalized), so no Text widgets, no text-layout cache,
//! no per-page bindings exist at all.

use mirui::prelude::backend::{ColorFormat, Texture};
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::Paint;
use mirui::ui::theme::{ColorToken, ThemedColor};

use crate::model::{
    CoreModel, PAGE_BAR, PAGE_BIND, PAGE_COMPLEX, PAGE_DASHBOARD, PAGE_DRAG, PAGE_FULL,
    PAGE_IMAGE, PAGE_LAYOUT, PAGE_LIST, PAGE_RING, PAGE_TEXT, PAGE_TRANSFORM,
};

/// 225x225 RGB565 big-endian animation frames (6 frames, MSB-first).
const FRAMES: &[u8] = include_bytes!("../../assets/frames_225_rgb565be.bin");
const FRAME_SIDE: u16 = 225;
const FRAME_BYTES: usize = FRAME_SIDE as usize * FRAME_SIDE as usize * 2;
const FRAME_COUNT: usize = 6;

/// Boot-loaded copy of the six raw frames (lands in PSRAM: larger
/// than the internal heaps). Same arrangement as the demo FrameCache.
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

/// Pre-rendered scale-10 digit textures (50x70 RGB565BE each) for
/// the bar page's big FPS number: one Blit per digit instead of
/// ~14 Fill commands per glyph stamp. The backing store is passed
/// in by the firmware shell, which allocates it from the PSRAM
/// (External) heap: a rodata copy blits through slow XIP flash
/// reads (render phase measured 24 ms), and a plain heap Vec
/// lands in internal DRAM under internal-first registration
/// (measured +68 KiB internal). Baked with the dark default theme
/// colors (Surface rgb(20,20,30) bg, OnSurface rgb(220,220,230)
/// fg, the App default theme); press-state tint is not reproduced.
pub struct DigitCache {
    tex: &'static [u8],
}

const DIGIT_W: usize = 50;
const DIGIT_H: usize = 70;
const DIGIT_BYTES: usize = DIGIT_W * DIGIT_H * 2;

fn rgb565be(r: u8, g: u8, b: u8) -> [u8; 2] {
    let v = (((r >> 3) as u16) << 11) | (((g >> 2) as u16) << 5) | ((b >> 3) as u16);
    v.to_be_bytes()
}

impl DigitCache {
    /// Bake digits 0..=9 into `buf` (needs 10 * DIGIT_BYTES bytes).
    pub fn bake_into(buf: &'static mut [u8]) -> Self {
        debug_assert!(buf.len() >= 10 * DIGIT_BYTES);
        let bg = rgb565be(20, 20, 30);
        let fg = rgb565be(220, 220, 230);
        for d in 0..10usize {
            let rows = glyph(b'0' + d as u8);
            let base = d * DIGIT_BYTES;
            for y in 0..DIGIT_H {
                let bits = rows[y / 10];
                for x in 0..DIGIT_W {
                    let on = bits & (1u8 << (4 - (x / 10) as u8)) != 0;
                    let px = if on { fg } else { bg };
                    let i = base + (y * DIGIT_W + x) * 2;
                    buf[i] = px[0];
                    buf[i + 1] = px[1];
                }
            }
        }
        Self { tex: buf }
    }

    fn tex(&self, d: usize) -> &[u8] {
        &self.tex[d * DIGIT_BYTES..(d + 1) * DIGIT_BYTES]
    }
}

/// Sparkline bar heights (px): `24 + 18*sin(i * 2pi/32)` rounded
/// (mirrors the demo's SPARK_H table).
const SPARK_H: [i32; 32] = [
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 20, 17, 14, 11, 9, 7, 6, 6,
    6, 7, 9, 11, 14, 17, 20,
];

fn spark_height(idx: usize, pct: u8) -> i32 {
    let shift = (usize::from(pct) / 5) % 32;
    SPARK_H[(idx + shift) % 32]
}

/// Triangle-wave percentage (0..=100) for complex-page metric row
/// `idx`, driven by the animation percent (0..=99).
fn complex_pct(pct: u8, idx: u8) -> i32 {
    let phase = (i32::from(pct) + i32::from(idx) * 25) % 100;
    if phase < 50 {
        phase * 2
    } else {
        (100 - phase) * 2
    }
}

/// Tile colour for complex-page tile `idx`: cycles four theme tokens
/// every 10 animation pct (mirrors the demo's palette cycle).
fn tile_color(idx: usize, pct: u8) -> ColorToken {
    let step = (usize::from(pct) / 10) % 4;
    match (idx + step) % 4 {
        0 => ColorToken::Primary,
        1 => ColorToken::Success,
        2 => ColorToken::SurfaceVariant,
        _ => ColorToken::Outline,
    }
}

/// Lit-segment overlap with one quadrant, as `(from, to)` fractions
/// of the quadrant's 90-degree range (port of the demo helper).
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

/// 5x7 bitmap glyphs, rows MSB-first (bit 4 = leftmost pixel), same
/// convention as the demo's badge digits. Unknown bytes stamp blank.
fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        b'1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        b'2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        b'3' => [0x0e, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0e],
        b'4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        b'5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        b'6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        b'7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        b'9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        b'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        b'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        b'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        b'D' => [0x1c, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1c],
        b'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        b'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        b'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        b'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        b'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        b'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        b'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        b'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        b'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        b'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        b'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        b'X' => [0x11, 0x0a, 0x04, 0x04, 0x04, 0x0a, 0x11],
        b'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        b'%' => [0x19, 0x1a, 0x02, 0x04, 0x08, 0x0b, 0x13],
        b':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        b'/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x0c],
        b'-' => [0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00],
        b'+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
        _ => [0; 7],
    }
}

/// Tiny stack-buffer number formatter (no alloc in paint).
struct NumBuf {
    buf: [u8; 40],
    len: usize,
}

impl NumBuf {
    fn new() -> Self {
        Self {
            buf: [b' '; 40],
            len: 0,
        }
    }
    fn push_byte(&mut self, b: u8) {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        }
    }
    fn push_str(&mut self, s: &str) {
        for b in s.bytes() {
            self.push_byte(b);
        }
    }
    fn push_u32(&mut self, mut v: u32) {
        let mut tmp = [0u8; 10];
        let mut n = 0;
        if v == 0 {
            self.push_byte(b'0');
            return;
        }
        while v > 0 && n < tmp.len() {
            tmp[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
        while n > 0 {
            n -= 1;
            self.push_byte(tmp[n]);
        }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// The single core-only component: all five pages selected by
/// `page`, animated by `anim`, image frame by `frame`, metrics as
/// scalar props. Tap anywhere cycles the page (compose binding).
#[component]
#[derive(Default)]
struct CoreDemo {
    #[property]
    pub page: Fixed,
    #[property]
    pub anim: Fixed,
    #[property]
    pub frame_index: Fixed,
    #[property]
    pub core0: Fixed,
    #[property]
    pub core1: Fixed,
    #[property]
    pub heap_used: Fixed,
    #[property]
    pub heap_total: Fixed,
    #[property]
    pub psram_used: Fixed,
    #[property]
    pub psram_total: Fixed,
    #[property]
    pub flash_used: Fixed,
    #[property]
    pub flash_total: Fixed,
    #[property]
    pub uptime_s: Fixed,
    #[property]
    pub fps: Fixed,
}

#[view(component = CoreDemo, name = "CoreDemo", priority = 60)]
pub(crate) fn core_demo_render(
    demo: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let text_c = ThemedColor::Token(ColorToken::OnSurface).resolve_in(&theme, state);
    let subtext = ThemedColor::Token(ColorToken::OnSurfaceVariant).resolve_in(&theme, state);
    let outline = ThemedColor::Token(ColorToken::Outline).resolve_in(&theme, state);

    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() {
            0
        } else {
            bytes.len() as i32 * 6 * scale - scale
        }
    };

    let page = demo.page.to_int() as u8;
    let pct = demo.anim.to_int().clamp(0, 99);
    let fps_v = demo.fps.to_int().max(0);

    // Background (matches the demo root clear). On IMAGE only the
    // margins around the opaque 225x225 blit are filled: region
    // repaint replays this paint for the blit-sized dirty region,
    // so the full fill was pure overhead (~50k px/frame), while
    // the margins still need covering on the page-entry frame.
    if page == PAGE_IMAGE {
        fill_rect!(0, 0, 15, 230, bg, 0);
        fill_rect!(240, 0, 16, 230, bg, 0);
        fill_rect!(15, 0, 225, 2, bg, 0);
        fill_rect!(15, 227, 225, 3, bg, 0);
    } else {
        fill_rect!(0, 0, 256, 230, bg, 0);
    }

    match page {
        PAGE_DASHBOARD => {
            // Title + big uptime clock + divider (demo geometry).
            stamp!(
                (256 - text_w(b"ESP32-S3 MONITOR", 2)) / 2,
                8,
                b"ESP32-S3 MONITOR",
                2,
                subtext,
            );
            let mut up = NumBuf::new();
            let secs = demo.uptime_s.to_int().max(0) as u32;
            up.push_u32(secs / 3600);
            up.push_byte(b':');
            let m = (secs / 60) % 60;
            up.push_byte(b'0' + (m / 10) as u8);
            up.push_byte(b'0' + (m % 10) as u8);
            up.push_byte(b':');
            let s = secs % 60;
            up.push_byte(b'0' + (s / 10) as u8);
            up.push_byte(b'0' + (s % 10) as u8);
            let upb = up.as_bytes();
            stamp!((256 - text_w(upb, 4)) / 2, 30, upb, 4, text_c);
            fill_rect!((256 - 190) / 2, 64, 190, 2, outline, 0);
            // Six metric rows: label left, value right, 6px bar.
            let rows: [(i32, i32, i32, i32); 6] = [
                (
                    demo.core0.to_int(),
                    demo.core0.to_int(),
                    100,
                    0,
                ),
                (
                    demo.core1.to_int(),
                    demo.core1.to_int(),
                    100,
                    0,
                ),
                (
                    demo.heap_used.to_int(),
                    demo.heap_used.to_int(),
                    demo.heap_total.to_int().max(1),
                    1,
                ),
                (
                    demo.psram_used.to_int(),
                    demo.psram_used.to_int(),
                    demo.psram_total.to_int().max(1),
                    1,
                ),
                (
                    demo.flash_used.to_int(),
                    demo.flash_used.to_int(),
                    demo.flash_total.to_int().max(1),
                    1,
                ),
                (fps_v, fps_v.min(60), 60, 2),
            ];
            let labels: [&[u8]; 6] = [b"CPU0", b"CPU1", b"HEAP", b"PSRAM", b"FLASH", b"FPS"];
            let mut y = 72;
            for (i, (raw_num, bar_num, den, kind)) in rows.iter().enumerate() {
                stamp!(0, y, labels[i], 2, text_c);
                let mut v = NumBuf::new();
                v.push_u32((*raw_num).max(0) as u32);
                match kind {
                    1 => {
                        v.push_byte(b'/');
                        v.push_u32((*den).max(0) as u32);
                        v.push_str(" KiB");
                    }
                    2 => {}
                    _ => v.push_byte(b'%'),
                }
                let vb = v.as_bytes();
                stamp!(256 - text_w(vb, 2), y, vb, 2, text_c);
                fill_rect!(0, y + 16, 256, 6, track, 0);
                let fw = (bar_num * 256) / (*den).max(1);
                fill_rect!(0, y + 16, fw, 6, fill, 0);
                y += 26;
            }
            stamp!(
                (256 - text_w(b"TAP FOR NEXT PAGE", 1)) / 2,
                222,
                b"TAP FOR NEXT PAGE",
                1,
                subtext,
            );
        }
        PAGE_BAR => {
            // Bar page is drawn by the non-overlapping band siblings
            // BarTop/BarDyn/BarBottom (see build_core); CoreDemo
            // emits nothing here so its paint never replays beneath
            // the dynamic band's rect.
        }
        PAGE_LAYOUT => {
            // Drawn by the layout subtree in build_core (LayoutCell
            // siblings under Column/Row); CoreDemo emits nothing.
        }
        PAGE_RING => {
            // Ring page is drawn by the quadrant siblings
            // RingQuad/RingCenter (see build_core); CoreDemo
            // emits nothing here so its paint never replays
            // beneath the dynamic quadrants.
        }
        PAGE_COMPLEX => {
            stamp!(0, 4, b"COMPLEX TEST", 2, subtext);
            let mut hv = NumBuf::new();
            hv.push_byte(b'F');
            hv.push_u32((pct * 10) as u32);
            hv.push_str(" FPS");
            hv.push_u32(fps_v as u32);
            let hb = hv.as_bytes();
            stamp!(256 - text_w(hb, 2), 4, hb, 2, text_c);
            // Sparkline (demo SparkArt geometry, inline).
            fill_rect!(0, 22, 256, 48, track, 0);
            for i in 0..32usize {
                let h = spark_height(i, pct as u8);
                fill_rect!(1 + i as i32 * 8, 22 + 48 - h, 6, h, fill, 0);
            }
            // Four triangle-wave metric rows.
            let labels: [&[u8]; 4] = [b"CPU0", b"HEAP", b"PSRAM", b"FPS"];
            let mut y = 74;
            for (idx, label) in labels.iter().enumerate() {
                let p = complex_pct(pct as u8, idx as u8);
                stamp!(0, y, label, 2, text_c);
                let mut v = NumBuf::new();
                v.push_u32(p.max(0) as u32);
                v.push_byte(b'%');
                let vb = v.as_bytes();
                stamp!(256 - text_w(vb, 2), y, vb, 2, text_c);
                fill_rect!(0, y + 16, 256, 6, track, 0);
                fill_rect!(0, y + 16, p * 256 / 100, 6, fill, 0);
                y += 26;
            }
            // Tile grid (demo TileArt geometry, inline).
            for idx in 0..16usize {
                let color =
                    ThemedColor::Token(tile_color(idx, pct as u8)).resolve_in(&theme, state);
                fill_rect!(2 + (idx % 8) as i32 * 32, 178 + (idx / 8) as i32 * 24, 28, 20, color, 0);
            }
        }
        PAGE_IMAGE => {
            // Image page is drawn by the ImageBlit sibling
            // (see build_pages_extra); CoreDemo emits
            // nothing here so only the blit rect
            // repaints per frame.
        }
        PAGE_LIST => {
            // 500 items auto-scrolled (pct maps to the full list):
            // every row repaints each frame with a sub-row pixel
            // offset, exercising scroll damage on a large tree.
            stamp!(0, 2, b"LIST TEST 500", 2, subtext);
            let total: i32 = 500;
            let row_h: i32 = 26;
            let scroll_px = pct * total * row_h / 100;
            let first = scroll_px / row_h;
            let sub = scroll_px % row_h;
            for r in 0..9i32 {
                let idx = (first + r) % total;
                let y = 20 + r * row_h - sub;
                let even = idx % 2 == 0;
                fill_rect!(0, y, 256, row_h - 2, if even { fill } else { track }, 0);
                let mut iv = NumBuf::new();
                iv.push_u32(idx as u32);
                let ib = iv.as_bytes();
                stamp!(4, y + 5, ib, 2, if even { bg } else { text_c });
                let hv = (idx * 37 + 11) % 100;
                fill_rect!(52, y + 11, hv * 150 / 100, 5, if even { bg } else { fill }, 0);
                let mut vv = NumBuf::new();
                vv.push_u32(hv as u32);
                vv.push_byte(b'%');
                let vb = vv.as_bytes();
                stamp!(214, y + 5, vb, 2, if even { bg } else { text_c });
            }
        }
        PAGE_TEXT => {
            // Dynamic stamped paragraph: content churns every
            // frame (rotating lines + live counter), so the whole
            // text block repaints continuously.
            const LINES: [&[u8]; 8] = [
                b"THE QUICK BROWN FOX JUMPS OVER LAZY DOG",
                b"PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS",
                b"HOW VEXINGLY QUICK DAFT ZEBRAS JUMP!",
                b"SPHINX OF BLACK QUARTZ JUDGE MY VOW",
                b"THE FIVE BOXING WIZARDS JUMP QUICKLY",
                b"JACKDAWS LOVE MY BIG SPHINX OF QUARTZ",
                b"MR JOCK TV QUIZ PHD BAGS FEW LYNX",
                b"WALTZ BAD NYMPH FOR QUICK JIGS VEX",
            ];
            stamp!(0, 2, b"TEXT TEST", 2, subtext);
            let mut c = NumBuf::new();
            c.push_str("TICK ");
            c.push_u32((pct * 7919).max(0) as u32);
            let cb = c.as_bytes();
            stamp!(256 - text_w(cb, 2), 2, cb, 2, text_c);
            let shift = (pct / 8) as usize;
            for r in 0..15usize {
                stamp!(0, 24 + r as i32 * 12, LINES[(r + shift) % 8], 1, text_c);
            }
            const WORDS: [&[u8]; 4] = [b"ALPHA", b"BRAVO", b"CHARLIE", b"DIGITS-0123"];
            stamp!(0, 206, WORDS[(pct / 25) as usize % 4], 2, fill);
        }
        PAGE_BIND => {
            // Grid drawn by the retained binding subtree in
            // build_bind (BindCell single-prop bindings re-evaluate
            // every anim tick); caption here.
            stamp!((256 - text_w(b"BIND TEST 4", 2)) / 2, 4, b"BIND TEST 4", 2, subtext);
        }
        PAGE_DRAG => {
            // Synthetic drag (auto-driven knob on a track with a
            // ghost trail): continuous small-dirty moves across
            // the full width, no real pointer events.
            stamp!(0, 2, b"DRAG TEST", 2, subtext);
            let tri = |p: i32| if p < 50 { p * 2 } else { (100 - p) * 2 };
            let pos = tri(pct);
            let knob_x = 12 + pos * 212 / 100;
            fill_rect!(8, 104, 240, 16, track, 8);
            fill_rect!(8, 104, (knob_x - 8 + 14).min(240), 16, fill, 8);
            for k in 1..6i32 {
                let gp = tri((pct + 100 - k * 3) % 100);
                fill_rect!(12 + gp * 212 / 100 + 10, 110, 8, 8, outline, 4);
            }
            fill_rect!(knob_x, 98, 28, 28, fill, 14);
            fill_rect!(knob_x + 10, 108, 8, 8, bg, 4);
            let mut v = NumBuf::new();
            v.push_str("POS ");
            v.push_u32(pos.max(0) as u32);
            v.push_byte(b'%');
            let vb = v.as_bytes();
            stamp!(0, 140, vb, 2, text_c);
            stamp!(0, 214, b"SYNTHETIC DRAG (AUTO)", 1, subtext);
        }
        PAGE_TRANSFORM => {
            // Rotating card rasterized scanline-by-scanline from
            // integer rotation (36 x 10-degree steps): the whole
            // card area repaints every frame.
            const SIN36: [i32; 36] = [
                0, 174, 342, 500, 643, 766, 866, 940, 985, 1000, 985, 940, 866, 766, 643, 500, 342,
                174, 0, -174, -342, -500, -643, -766, -866, -940, -985, -1000, -985, -940, -866,
                -766, -643, -500, -342, -174,
            ];
            const COS36: [i32; 36] = [
                1000, 985, 940, 866, 766, 643, 500, 342, 174, 0, -174, -342, -500, -643, -766,
                -866, -940, -985, -1000, -985, -940, -866, -766, -643, -500, -342, -174, 0, 174,
                342, 500, 643, 766, 866, 940, 985,
            ];
            stamp!(0, 2, b"TRANSFORM TEST", 2, subtext);
            fill_rect!(8, 30, 240, 180, track, 0);
            let k = (pct * 36 / 100).min(35) as usize;
            let (s, c) = (SIN36[k], COS36[k]);
            let rot = |lx: i32, ly: i32| ((lx * c - ly * s) / 1000, (lx * s + ly * c) / 1000);
            let mut ly = -48;
            while ly <= 48 {
                let (ax, ay) = rot(-78, ly);
                let (bx, by) = rot(78, ly);
                let x1 = 128 + ax.min(bx);
                let x2 = 128 + ax.max(bx);
                let yy = 124 + (ay + by) / 2;
                let col = if ly % 16 == 0 { outline } else { fill };
                fill_rect!(x1, yy - 2, x2 - x1, 4, col, 0);
                ly += 4;
            }
            stamp!(0, 214, b"ROTATING CARD", 1, subtext);
        }
        PAGE_FULL => {
            // Full-screen dirty: 16x12 cell grid recolored every
            // tick, so damage + flush cover the whole panel.
            let tick = pct / 4;
            for cy in 0..12i32 {
                for cx in 0..16i32 {
                    let h = (cx * 31 + cy * 57 + tick * 13) % 4;
                    let tok = match h {
                        0 => ColorToken::Primary,
                        1 => ColorToken::SurfaceVariant,
                        2 => ColorToken::Outline,
                        _ => ColorToken::Success,
                    };
                    let col = ThemedColor::Token(tok).resolve_in(&theme, state);
                    fill_rect!(cx * 16, cy * 19, 16, 19, col, 0);
                }
            }
        }
        _ => {}
    }
}

/// Bar page dynamic digits band (scheme A3): big FPS number as
/// pre-rendered digit-texture Blits in its own 256x70 rect. Only
/// the centered digit row is cleared (textures are opaque with
/// the bg baked in); digit-count transitions clear via that row.
#[component]
#[derive(Default)]
struct BarDigits {
    #[property]
    pub fps: Fixed,
}

#[view(component = BarDigits, name = "BarDigits", priority = 60)]
pub(crate) fn bar_digits_render(view: component!(), digits: res!(DigitCache), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    let fps_v = view.fps.to_int().clamp(0, 999) as usize;
    let ndigits = if fps_v >= 100 { 3 } else if fps_v >= 10 { 2 } else { 1 };
    let total_w = ndigits as i32 * 60 - 10;
    let start_x = (256 - total_w) / 2;
    fill_rect!(start_x, 0, total_w, 70, bg, 0);
    let mut dx = x0 + start_x;
    for i in 0..ndigits {
        let d = (fps_v / 10usize.pow((ndigits - 1 - i) as u32)) % 10;
        if let Ok(texture) = Texture::from_ref(digits.tex(d), DIGIT_W as u16, DIGIT_H as u16, ColorFormat::RGB565Swapped) {
            paint.draw(&DrawCommand::Blit {
                pos: Point { x: Fixed::from_int(dx), y: Fixed::from_int(y0) },
                size: Point { x: Fixed::from_int(DIGIT_W as i32), y: Fixed::from_int(DIGIT_H as i32) },
                transform: paint.transform(),
                quad: paint.quad(),
                texture: &texture,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            });
        }
        dx += 60;
    }
}

/// Bar page progress band (scheme A3): track + fill only, own
/// 256x14 rect (the demo ProgressBar's dirty size, 112 chunks).
/// Square corners: rounded fills take the AA path (~3.4 ms each
/// measured) for no visible benefit at this size.
#[component]
#[derive(Default)]
pub struct BarProg {
    #[property]
    pub anim: Fixed,
}

#[view(component = BarProg, name = "BarProg", priority = 60)]
pub(crate) fn bar_prog_render(prog: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    let permille = prog.anim.to_int().clamp(0, 9_999);
    fill_rect!(0, 0, 256, 14, track, 0);
    fill_rect!(0, 0, 256 * permille / 10_000, 14, fill, 0);
}

/// Direct anim poke for the shell loop: writes the prop and issues
/// the same visual invalidation the binding commit would, without
/// the per-step reactive effect chain (~0.8 ms/step measured on
/// ESP32-S3). Returns true when the value changed.
pub fn set_bar_anim(
    world: &mut mirui::ecs::World,
    entity: mirui::ecs::Entity,
    anim: Fixed,
) -> bool {
    match world.get_mut::<BarProg>(entity) {
        Some(prog) if prog.anim != anim => {
            prog.anim = anim;
            world.invalidate_visual(entity);
            true
        }
        _ => false,
    }
}

/// The (single) BarProg entity, resolved once after install.
pub fn bar_prog_entity(world: &mirui::ecs::World) -> Option<mirui::ecs::Entity> {
    world.query::<BarProg>().iter().next().map(|(entity, _)| entity)
}

/// Bar page static top band (scheme A2): FPS label only, painted
/// into its own 256x62 rect with no overlap with BarDyn, so the
/// dynamic band's repaint never replays CoreDemo beneath it.
#[component]
#[derive(Default)]
struct BarTop {
}

#[view(component = BarTop, name = "BarTop", priority = 60)]
pub(crate) fn bar_top_render(top: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let _ = top;
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let subtext = ThemedColor::Token(ColorToken::OnSurfaceVariant).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() {
            0
        } else {
            bytes.len() as i32 * 6 * scale - scale
        }
    };
    fill_rect!(0, 0, 256, 62, bg, 0);
    stamp!((256 - text_w(b"FPS", 3)) / 2, 34, b"FPS", 3, subtext);
}

/// Bar page static bottom band (scheme A2): ms/frame line (from
/// the fps prop, 1/s) + tap hint, own 256x48 rect below BarDyn.
#[component]
#[derive(Default)]
struct BarBottom {
    #[property]
    pub fps: Fixed,
}

#[view(component = BarBottom, name = "BarBottom", priority = 60)]
pub(crate) fn bar_bottom_render(bottom: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let subtext = ThemedColor::Token(ColorToken::OnSurfaceVariant).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() {
            0
        } else {
            bytes.len() as i32 * 6 * scale - scale
        }
    };
    fill_rect!(0, 0, 256, 48, bg, 0);
    let fps_v = bottom.fps.to_int().max(0);
    let mut ms = NumBuf::new();
    if fps_v > 0 {
        let t = 10000 / fps_v;
        ms.push_u32((t / 10) as u32);
        ms.push_byte(b'.');
        ms.push_u32((t % 10) as u32);
        ms.push_str(" MS / FRAME");
    } else {
        ms.push_str("-- MS / FRAME");
    }
    let mb = ms.as_bytes();
    stamp!((256 - text_w(mb, 2)) / 2, 8, mb, 2, subtext);
    stamp!((256 - text_w(b"TAP FOR NEXT PAGE", 1)) / 2, 40, b"TAP FOR NEXT PAGE", 1, subtext);
}

/// Ring page quadrant: one 115x115 corner of the 230x230 ring in
/// its own rect, so a tick only repaints the quadrants the lit
/// 90-degree segment actually overlaps (head/tail). `quad`
/// indexes the corners (0 = top-left 270deg, 1 = top-right
/// 0deg, 2 = bottom-left 180deg, 3 = bottom-right 90deg);
/// `anim` is poke-driven (binding pinned ZERO, like BarProg)
/// so static quadrants never invalidate per tick.
#[component]
#[derive(Default)]
pub struct RingQuad {
    #[property]
    pub quad: Fixed,
    #[property]
    pub anim: Fixed,
}

#[view(component = RingQuad, name = "RingQuad", priority = 60)]
pub(crate) fn ring_quad_render(quad_view: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let start_deg = match quad_view.quad.to_int() {
        1 => 0,
        2 => 180,
        3 => 90,
        _ => 270,
    };
    let rrect = Rect {
        x: Fixed::from_int(x0),
        y: Fixed::from_int(y0),
        w: Fixed::from_int(115),
        h: Fixed::from_int(115),
    };
    let outer = Fixed::from_int(106);
    let inner = Fixed::from_int(94);
    let (cx, cy) = if start_deg < 1 {
        (rrect.x, rrect.y + rrect.h)
    } else if start_deg < 91 {
        (rrect.x, rrect.y)
    } else if start_deg < 181 {
        (rrect.x + rrect.w, rrect.y)
    } else {
        (rrect.x + rrect.w, rrect.y + rrect.h)
    };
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
    let pct = quad_view.anim.to_int().clamp(0, 99) as u8;
    let sd = Fixed::from_int(start_deg);
    let track_path = sector(sd, sd + Fixed::from_int(90));
    paint.draw(&DrawCommand::FillPath {
        path: &track_path,
        transform: paint.transform(),
        paint: &Paint::Color(track.into()),
        opa: 255,
        fill_rule: FillRule::EvenOdd,
    });
    let (from, to) = quadrant_overlap(pct, start_deg);
    if to > from {
        let a0 = sd + from * Fixed::from_int(90);
        let a1 = sd + to * Fixed::from_int(90);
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

/// Direct ring anim poke for the shell loop (clone of
/// `set_bar_anim`): writes the prop and issues the same visual
/// invalidation the binding commit would. Returns true when
/// the value changed.
pub fn set_ring_anim(
    world: &mut mirui::ecs::World,
    entity: mirui::ecs::Entity,
    anim: Fixed,
) -> bool {
    match world.get_mut::<RingQuad>(entity) {
        Some(quad) if quad.anim != anim => {
            quad.anim = anim;
            world.invalidate_visual(entity);
            true
        }
        _ => false,
    }
}

/// The four RingQuad entities indexed by their `quad` prop
/// (0..3), resolved once after install.
pub fn ring_quad_entities(world: &mirui::ecs::World) -> [Option<mirui::ecs::Entity>; 4] {
    let mut entities = [None; 4];
    for (entity, quad) in world.query::<RingQuad>().iter() {
        let idx = quad.quad.to_int();
        if (0..4).contains(&idx) {
            entities[idx as usize] = Some(entity);
        }
    }
    entities
}

/// Quadrants overlapped by the lit 90-degree segment at `pct`
/// (same overlap logic as the paint path): index order matches
/// the RingQuad `quad` props / `ring_quad_entities`.
pub fn ring_active_quadrants(pct: u8) -> [bool; 4] {
    [270, 0, 180, 90].map(|start_deg| {
        let (from, to) = quadrant_overlap(pct, start_deg);
        to > from
    })
}

/// Ring page centre stamps (FPS label, big number, ms/frame):
/// fps prop only, so it repaints at the 1 Hz snapshot rate.
/// The 128x75 rect sits inside the ring's inner radius (94 px
/// from the centre (128,115); rect corners are ~78 px away),
/// so its bg clear never erases the quadrant arcs.
#[component]
#[derive(Default)]
struct RingCenter {
    #[property]
    pub fps: Fixed,
}

#[view(component = RingCenter, name = "RingCenter", priority = 60)]
pub(crate) fn ring_center_render(center: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let subtext = ThemedColor::Token(ColorToken::OnSurfaceVariant).resolve_in(&theme, state);
    let text_c = ThemedColor::Token(ColorToken::OnSurface).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() {
            0
        } else {
            bytes.len() as i32 * 6 * scale - scale
        }
    };
    fill_rect!(0, 0, 128, 75, bg, 0);
    stamp!((128 - text_w(b"FPS", 2)) / 2, 0, b"FPS", 2, subtext);
    let fps_v = center.fps.to_int().max(0);
    let mut v = NumBuf::new();
    v.push_u32(fps_v as u32);
    let vb = v.as_bytes();
    stamp!((128 - text_w(vb, 6)) / 2, 18, vb, 6, text_c);
    let mut ms = NumBuf::new();
    if fps_v > 0 {
        let t = 10000 / fps_v;
        ms.push_u32((t / 10) as u32);
        ms.push_byte(b'.');
        ms.push_u32((t % 10) as u32);
        ms.push_str(" MS / FRAME");
    } else {
        ms.push_str("-- MS / FRAME");
    }
    let mb = ms.as_bytes();
    stamp!((128 - text_w(mb, 1)) / 2, 68, mb, 1, subtext);
}

/// Image page blit: own 225x225 rect exactly covering the blit
/// placement, so a frame advance repaints only the image; the
/// frame badge is painted in the same pass on top.
#[component]
#[derive(Default)]
struct ImageBlit {
    #[property]
    pub frame_index: Fixed,
}

#[view(component = ImageBlit, name = "ImageBlit", priority = 60)]
pub(crate) fn image_blit_render(view: component!(), frames: res!(FrameCache), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let frame = view.frame_index.to_int().clamp(0, (FRAME_COUNT - 1) as i32) as usize;
    let start = frame * FRAME_BYTES;
    let bytes = &frames.bytes[start..start + FRAME_BYTES];
    if let Ok(texture) =
        Texture::from_ref(bytes, FRAME_SIDE, FRAME_SIDE, ColorFormat::RGB565Swapped)
    {
        paint.draw(&DrawCommand::Blit {
            pos: Point {
                x: Fixed::from_int(x0),
                y: Fixed::from_int(y0),
            },
            size: Point {
                x: Fixed::from_int(225),
                y: Fixed::from_int(225),
            },
            transform: paint.transform(),
            quad: paint.quad(),
            texture: &texture,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
    }
    // Frame badge ("1/6") inset 4px, painted in the same pass
    // (mirrors app FrameArt): merging the former ImageBadge
    // sibling removes one entity from the per-frame region walk.
    let state = paint.state();
    let badge_bg = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let text_c = ThemedColor::Token(ColorToken::OnSurface).resolve_in(&theme, state);
    let bx0 = x0 + 4;
    let by0 = y0 + 4;
    macro_rules! bfill {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(bx0 + $x),
                        y: Fixed::from_int(by0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! bst {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        bfill!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() {
            0
        } else {
            bytes.len() as i32 * 6 * scale - scale
        }
    };
    bfill!(0, 0, 34, 18, badge_bg, 3);
    let mut bd = NumBuf::new();
    bd.push_u32((frame + 1) as u32);
    bd.push_byte(b'/');
    bd.push_u32(FRAME_COUNT as u32);
    let bb = bd.as_bytes();
    bst!((34 - text_w(bb, 2)) / 2, 2, bb, 2, text_c);
}


/// Layout-demo leaf (ui1 layout page): paint-only cell sized and
/// positioned by the Column/Row containers in build_core, not by
/// absolute coordinates. kind 0 = flex cell (letter + own laid-out
/// width in px), 1 = header (title + layout mode), 2 = metric bar
/// (frac fill + letter + value). tone picks the fill token.
#[component]
#[derive(Default)]
struct LayoutCell {
    #[property]
    pub kind: Fixed,
    #[property]
    pub tone: Fixed,
    #[property]
    pub tag: Fixed,
    #[property]
    pub val: Fixed,
    #[property]
    pub frac: Fixed,
}

#[view(component = LayoutCell, name = "LayoutCell", priority = 60)]
pub(crate) fn layout_cell_render(cell: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let w = rect.w.to_int().max(0);
    let h = rect.h.to_int().max(0);
    let surface = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let on_surface = ThemedColor::Token(ColorToken::OnSurface).resolve_in(&theme, state);
    let on_variant = ThemedColor::Token(ColorToken::OnSurfaceVariant).resolve_in(&theme, state);
    let outline = ThemedColor::Token(ColorToken::Outline).resolve_in(&theme, state);
    let primary = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() { 0 } else { bytes.len() as i32 * 6 * scale - scale }
    };
    let tone_fill = match cell.tone.to_int() {
        0 => primary,
        2 => on_variant,
        3 => outline,
        _ => track,
    };
    let tone_text = if cell.tone.to_int() == 1 { on_surface } else { surface };
    let tag = cell.tag.to_int().clamp(0, 25);
    let letter = [b'A' + tag as u8];
    match cell.kind.to_int() {
        1 => {
            fill_rect!(0, 0, w, h, tone_fill, 0);
            stamp!(6, (h - 14) / 2, b"LAYOUT TEST", 2, tone_text);
            let mut v = NumBuf::new();
            v.push_byte(b'M');
            v.push_u32(cell.val.to_int().max(0) as u32);
            let vb = v.as_bytes();
            stamp!(w - 6 - text_w(vb, 2), (h - 14) / 2, vb, 2, tone_text);
        }
        2 => {
            let frac = cell.frac.to_int().clamp(0, 100);
            fill_rect!(0, 0, w, h, track, 0);
            fill_rect!(0, 0, w * frac / 100, h, primary, 0);
            stamp!(6, (h - 14) / 2, &letter, 2, surface);
            let mut v = NumBuf::new();
            v.push_u32(cell.val.to_int().max(0) as u32);
            v.push_byte(b'%');
            let vb = v.as_bytes();
            stamp!(w - 6 - text_w(vb, 2), (h - 14) / 2, vb, 2, surface);
        }
        _ => {
            fill_rect!(0, 0, w, h, tone_fill, 0);
            stamp!(6, 6, &letter, 2, tone_text);
            // Own laid-out width in px: changes with the mode's
            // width table = proof the layout engine placed us.
            let mut v = NumBuf::new();
            v.push_u32(w as u32);
            let vb = v.as_bytes();
            stamp!(w - 6 - text_w(vb, 2), h - 20, vb, 2, tone_text);
        }
    }
}

#[compose]
pub(crate) fn build_core(model: model!(CoreModel)) {
    ui! {
        Column (grow: 1.0, padding: Padding::hv_px(52, 24), justify: JustifyContent::Center, align: AlignItems::Center) {
            Stack (width: 256, height: 230) {
                CoreDemo (width: 256, height: 230,
                    page: ${ Fixed::from_int(i32::from(model.page())) },
                    anim: ${ if model.page() == PAGE_BAR || model.page() == PAGE_RING || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(i32::from(model.anim_pct())) } },
                    frame_index: ${ if model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(i32::from(model.image_frame())) } },
                    core0: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(i32::from(model.core0_pct())) } },
                    core1: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(i32::from(model.core1_pct())) } },
                    heap_used: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.heap_used_kib() as i32) } },
                    heap_total: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.heap_total_kib() as i32) } },
                    psram_used: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.psram_used_kib() as i32) } },
                    psram_total: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.psram_total_kib() as i32) } },
                    flash_used: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.flash_used_kib() as i32) } },
                    flash_total: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.flash_total_kib() as i32) } },
                    uptime_s: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(model.uptime_s() as i32) } },
                    fps: ${ if model.page() == PAGE_BAR || model.page() == PAGE_IMAGE { Fixed::ZERO } else { Fixed::from_int(i32::from(model.fps())) } }
                ) on Tap { model.next_page(); }
                BarTop (visible: ${ model.page() == PAGE_BAR }, left: 0, top: 0, width: 256, height: 62) on Tap { model.next_page(); }
                BarDigits (visible: ${ model.page() == PAGE_BAR }, left: 0, top: 62, width: 256, height: 70, fps: ${ Fixed::from_int(i32::from(model.fps())) }) on Tap { model.next_page(); }
                BarProg (visible: ${ model.page() == PAGE_BAR }, left: 0, top: 168, width: 256, height: 14, anim: ${ Fixed::ZERO }) on Tap { model.next_page(); }
                BarBottom (visible: ${ model.page() == PAGE_BAR }, left: 0, top: 182, width: 256, height: 48, fps: ${ Fixed::from_int(i32::from(model.fps())) }) on Tap { model.next_page(); }
                Column (visible: ${ model.page() == PAGE_LAYOUT }, width: 256, height: 230, gap: 6) {
                    LayoutCell (kind: ${ Fixed::from_int(1) }, tone: ${ Fixed::from_int(3) }, tag: ${ Fixed::from_int(0) }, val: ${ Fixed::from_int(i32::from(model.layout_mode())) }, frac: ${ Fixed::from_int(-1) }, width: 256, height: 28) on Tap { model.next_page(); }
                    Row (width: 256, height: 54, gap: 6) {
                        LayoutCell (kind: ${ Fixed::from_int(0) }, tone: ${ Fixed::from_int(0) }, tag: ${ Fixed::from_int(0) }, val: ${ Fixed::from_int(0) }, frac: ${ Fixed::from_int(-1) }, width: ${ Dimension::px(match model.layout_mode() { 0 => 81, 1 => 122, _ => 61 }) }, height: 54) on Tap { model.next_page(); }
                        LayoutCell (kind: ${ Fixed::from_int(0) }, tone: ${ Fixed::from_int(1) }, tag: ${ Fixed::from_int(1) }, val: ${ Fixed::from_int(0) }, frac: ${ Fixed::from_int(-1) }, width: ${ Dimension::px(match model.layout_mode() { 0 => 81, 1 => 61, _ => 61 }) }, height: 54) on Tap { model.next_page(); }
                        LayoutCell (kind: ${ Fixed::from_int(0) }, tone: ${ Fixed::from_int(2) }, tag: ${ Fixed::from_int(2) }, val: ${ Fixed::from_int(0) }, frac: ${ Fixed::from_int(-1) }, width: ${ Dimension::px(match model.layout_mode() { 0 => 82, 1 => 61, _ => 122 }) }, height: 54) on Tap { model.next_page(); }
                    }
                    Row (width: 256, height: 54, gap: 6) {
                        LayoutCell (kind: ${ Fixed::from_int(0) }, tone: ${ Fixed::from_int(2) }, tag: ${ Fixed::from_int(3) }, val: ${ Fixed::from_int(0) }, frac: ${ Fixed::from_int(-1) }, width: ${ Dimension::px(match model.layout_mode() { 0 => 83, 1 => 167, _ => 125 }) }, height: 54) on Tap { model.next_page(); }
                        LayoutCell (kind: ${ Fixed::from_int(0) }, tone: ${ Fixed::from_int(0) }, tag: ${ Fixed::from_int(4) }, val: ${ Fixed::from_int(0) }, frac: ${ Fixed::from_int(-1) }, width: ${ Dimension::px(match model.layout_mode() { 0 => 167, 1 => 83, _ => 125 }) }, height: 54) on Tap { model.next_page(); }
                    }
                    Column (width: 256, gap: 4) {
                        LayoutCell (kind: ${ Fixed::from_int(2) }, tone: ${ Fixed::from_int(0) }, tag: ${ Fixed::from_int(3) }, val: ${ Fixed::from_int(i32::from(model.core0_pct())) }, frac: ${ Fixed::from_int(i32::from(model.core0_pct())) }, width: 256, height: 20) on Tap { model.next_page(); }
                        LayoutCell (kind: ${ Fixed::from_int(2) }, tone: ${ Fixed::from_int(0) }, tag: ${ Fixed::from_int(4) }, val: ${ Fixed::from_int(i32::from(model.core1_pct())) }, frac: ${ Fixed::from_int(i32::from(model.core1_pct())) }, width: 256, height: 20) on Tap { model.next_page(); }
                        LayoutCell (kind: ${ Fixed::from_int(2) }, tone: ${ Fixed::from_int(0) }, tag: ${ Fixed::from_int(7) }, val: ${ Fixed::from_int(((model.heap_used_kib() * 100) / model.heap_total_kib().max(1)) as i32) }, frac: ${ Fixed::from_int(((model.heap_used_kib() * 100) / model.heap_total_kib().max(1)) as i32) }, width: 256, height: 20) on Tap { model.next_page(); }
                    }
                }
            }
        }
    };
}

/// Single-prop bind cell: one `${}` binding per cell drives both
/// the bar fraction and the stamped value.
#[component]
#[derive(Default)]
struct BindCell {
    #[property]
    pub v: Fixed,
}

#[view(component = BindCell, name = "BindCell", priority = 60)]
pub(crate) fn bind_cell_render(cell: component!(), theme: res!(mirui::ui::Theme), paint: paint!()) {
    let rect = paint.rect();
    let state = paint.state();
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let w = rect.w.to_int().max(0);
    let h = rect.h.to_int().max(0);
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let primary = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let surface = ThemedColor::Token(ColorToken::Surface).resolve_in(&theme, state);
    macro_rules! fill_rect {
        ($x:expr, $y:expr, $w:expr, $h:expr, $color:expr, $radius:expr) => {{
            let (fw, fh) = ($w, $h);
            if fw > 0 && fh > 0 {
                paint.draw(&DrawCommand::Fill {
                    area: Rect {
                        x: Fixed::from_int(x0 + $x),
                        y: Fixed::from_int(y0 + $y),
                        w: Fixed::from_int(fw),
                        h: Fixed::from_int(fh),
                    },
                    transform: paint.transform(),
                    quad: None,
                    color: $color,
                    radius: Fixed::from_int($radius),
                    opa: 255,
                });
            }
        }};
    }
    macro_rules! stamp {
        ($x:expr, $y:expr, $bytes:expr, $scale:expr, $color:expr $(,)?) => {{
            let mut sx = $x;
            for &raw in $bytes.iter() {
                let c = raw.to_ascii_uppercase();
                let rows = glyph(c);
                for (row, bits) in rows.iter().enumerate() {
                    let mut col = 0i32;
                    while col < 5 {
                        if bits & (1u8 << (4 - col)) == 0 {
                            col += 1;
                            continue;
                        }
                        let run_start = col;
                        while col < 5 && (bits & (1u8 << (4 - col))) != 0 {
                            col += 1;
                        }
                        let run = col - run_start;
                        fill_rect!(sx + run_start * $scale, $y + row as i32 * $scale, run * $scale, $scale, $color, 0);
                    }
                }
                sx += 6 * $scale;
            }
        }};
    }
    let text_w = |bytes: &[u8], scale: i32| -> i32 {
        if bytes.is_empty() { 0 } else { bytes.len() as i32 * 6 * scale - scale }
    };
    let frac = cell.v.to_int().clamp(0, 100);
    fill_rect!(0, 0, w, h, track, 0);
    fill_rect!(0, 0, w * frac / 100, h, primary, 0);
    let mut v = NumBuf::new();
    v.push_u32(cell.v.to_int().max(0) as u32);
    v.push_byte(b'%');
    let vb = v.as_bytes();
    stamp!((w - text_w(vb, 2)) / 2, (h - 14) / 2, vb, 2, surface);
}

/// Binding-churn grid as its own compose root. Kept to four
/// single-prop cells: this crate's fat-LTO codegen panics with
/// "Undefined temporary symbol" once build_core's existing
/// bindings gain more than ~4 additional `${}` bindings
/// (verified by bisection: +4 builds, +6 panics, any shape).
#[compose]
pub(crate) fn build_bind(model: model!(CoreModel)) {
    ui! {
        Column (visible: ${ model.page() == PAGE_BIND }, left: 0, top: 26, width: 256, height: 200, gap: 4) {
            Row (width: 256, height: 88, gap: 4) {
                BindCell (v: ${ Fixed::from_int(i32::from(model.bind_anim())) }, width: 126, height: 88) on Tap { model.next_page(); }
                BindCell (v: ${ Fixed::from_int(i32::from(model.bind_anim()) + 37) }, width: 126, height: 88) on Tap { model.next_page(); }
            }
            Row (width: 256, height: 88, gap: 4) {
                BindCell (v: ${ Fixed::from_int(i32::from(model.bind_anim()) + 73) }, width: 126, height: 88) on Tap { model.next_page(); }
                BindCell (v: ${ Fixed::from_int(i32::from(model.bind_anim()) + 149) }, width: 126, height: 88) on Tap { model.next_page(); }
            }
        }
    };
}

/// Ring/image page siblings as their own compose root (same
/// split as `build_bind`): build_core is at the fat-LTO
/// interpolation ceiling, so these six siblings live here
/// instead (the frame badge is painted inside ImageBlit).
/// The outer Column replicates build_core's wrapper
/// verbatim, so the Stack lands at identical coordinates;
/// geometry/props are unchanged from the build_core versions.
#[compose]
pub(crate) fn build_pages_extra(model: model!(CoreModel)) {
    ui! {
        Column (grow: 1.0, padding: Padding::hv_px(52, 24), justify: JustifyContent::Center, align: AlignItems::Center) {
            Stack (width: 256, height: 230) {
                RingQuad (visible: ${ model.page() == PAGE_RING }, left: 13, top: 0, width: 115, height: 115, quad: ${ Fixed::from_int(0) }, anim: ${ Fixed::ZERO }) on Tap { model.next_page(); }
                RingQuad (visible: ${ model.page() == PAGE_RING }, left: 128, top: 0, width: 115, height: 115, quad: ${ Fixed::from_int(1) }, anim: ${ Fixed::ZERO }) on Tap { model.next_page(); }
                RingQuad (visible: ${ model.page() == PAGE_RING }, left: 13, top: 115, width: 115, height: 115, quad: ${ Fixed::from_int(2) }, anim: ${ Fixed::ZERO }) on Tap { model.next_page(); }
                RingQuad (visible: ${ model.page() == PAGE_RING }, left: 128, top: 115, width: 115, height: 115, quad: ${ Fixed::from_int(3) }, anim: ${ Fixed::ZERO }) on Tap { model.next_page(); }
                RingCenter (visible: ${ model.page() == PAGE_RING }, left: 64, top: 84, width: 128, height: 75, fps: ${ Fixed::from_int(i32::from(model.fps())) }) on Tap { model.next_page(); }
                ImageBlit (visible: ${ model.page() == PAGE_IMAGE }, left: 15, top: 2, width: 225, height: 225, frame_index: ${ Fixed::from_int(i32::from(model.image_frame())) }) on Tap { model.next_page(); }
            }
        }
    };
}
