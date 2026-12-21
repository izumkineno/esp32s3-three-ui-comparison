//! LVGL four-page test UI (BAR / RING / COMPLEX / IMAGE) over oxivgl 0.9.2.
//!
//! Page frame 256x230 at screen (52,37); screen background is Surface.
//! All four screens are resident; `next_page` load_instant-switches.

extern crate alloc;

use alloc::{boxed::Box, format, string::String, vec::Vec};

use oxivgl::{
    fonts::{Font, MONTSERRAT_14, MONTSERRAT_28, MONTSERRAT_48},
    style::{Selector, Style, color_make},
    widgets::{Arc, Bar, Image, Label, Obj, Part, Screen, TextAlign, lv_color_t, lv_image_dsc_t},
};

// Palette (Material-ish tokens shared with the eg/mirui twins).
const PRIMARY: u32 = 0x58A6FF;
const SURFACE: u32 = 0x14141E;
const ON_SURFACE: u32 = 0xDCDCE6;
const SURFACE_VARIANT: u32 = 0x3C3C50;
const ON_SURFACE_VARIANT: u32 = 0x78788C;
const SUCCESS: u32 = 0x3FB950;
const OUTLINE: u32 = 0x505064;

const PAGE_W: i32 = 256;
const PAGE_H: i32 = 230;
const FRAME_X: i32 = 52;
const FRAME_Y: i32 = 37;

const TILE_COLORS: [u32; 4] = [PRIMARY, SUCCESS, SURFACE_VARIANT, OUTLINE];

/// Sparkline bar heights (px), i = 0..32.
const SPARK_H: [i32; 32] = [
    24, 28, 31, 34, 37, 39, 41, 42, 42, 42, 41, 39, 37, 34, 31, 28, 24, 21, 17, 14, 11, 9, 7, 6, 6,
    6, 7, 9, 11, 14, 17, 21,
];

/// Ring quadrant container origins within the page frame (TL, TR, BL, BR),
/// tiling the 230x230 ring body at (13,0).
const RING_QUAD_POS: [(i32, i32); 4] = [(13, 0), (128, 0), (13, 115), (128, 115)];

/// Ring quadrant start angles in mirui convention (0 deg = top, clockwise):
/// TL=270, TR=0, BL=180, BR=90 (mirrors app-mirui-core RingQuad `quad`).
const RING_QUAD_START: [i32; 4] = [270, 0, 180, 90];

const IMG_W: u32 = 225;
const IMG_H: u32 = 225;
const IMG_FRAMES: usize = 6;
const IMG_STRIDE: u32 = IMG_W * 2;
const IMG_FRAME_BYTES: u32 = IMG_STRIDE * IMG_H;

/// 6 frames x 225x225 RGB565BE = 607500 bytes, repo-root assets/.
static IMG_RAW: &[u8] = include_bytes!("../../../assets/frames_225_rgb565be.bin");

// LV_IMG header constants (LVGL 9.5 values; oxivgl re-exports only the
// lv_image_dsc_t type, not these constants).
const LV_IMAGE_HEADER_MAGIC: u32 = 25; // LV_IMAGE_HEADER_MAGIC
const LV_COLOR_FORMAT_RGB565: u32 = 18; // LV_COLOR_FORMAT_RGB565

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Bar,
    Ring,
    Complex,
    Image,
    Dashboard,
}

impl Page {
    pub fn next(self) -> Page {
        match self {
            Page::Bar => Page::Ring,
            Page::Ring => Page::Complex,
            Page::Complex => Page::Image,
            Page::Image => Page::Dashboard,
            Page::Dashboard => Page::Bar,
        }
    }

    fn idx(self) -> usize {
        match self {
            Page::Bar => 0,
            Page::Ring => 1,
            Page::Complex => 2,
            Page::Image => 3,
            Page::Dashboard => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dash {
    pub fps: u32,
    pub heap_int_pct: u32,
    pub heap_int_used_kib: u32,
    pub heap_int_total_kib: u32,
    pub psram_pct: u32,
    pub psram_used_kib: u32,
    pub psram_total_kib: u32,
    pub lvgl_pct: u32,
    pub busy_pct: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct UiTick {
    pub permille: u32,
    pub pct: u32,
    pub fps: u32,
    pub image_frame: u32,
    pub dash: Dash,
}

pub struct Ui {
    // Widgets first: Rust drops fields in declaration order, so children are
    // deleted before their parent screens (also guarded by lv_obj_is_valid).
    bar_bar: Bar<'static>,
    bar_num: Label<'static>,
    bar_ms: Label<'static>,
    ring_quads: [Arc<'static>; 4],
    ring_num: Label<'static>,
    ring_ms: Label<'static>,
    cx_head_r: Label<'static>,
    cx_spark: [Bar<'static>; 32],
    cx_spark_track: Obj<'static>,
    cx_bars: [Bar<'static>; 4],
    cx_tiles: [Obj<'static>; 16],
    img_widget: Image<'static>,
    img_badge: Label<'static>,
    dash_bars: [Bar<'static>; 4],
    dash_vals: [Label<'static>; 4],
    dash_ms: Label<'static>,
    // Owned descriptors + pixel data: LVGL's image widget stores raw
    // descriptor pointers (see dsc_static), so Ui owns both for the whole
    // session; drop order is widget -> descriptors -> data.
    img_dscs: [Box<lv_image_dsc_t>; IMG_FRAMES],
    _img_data: Vec<u16>,
    last_bar_fps: Option<u32>,
    last_ring_pct: Option<u32>,
    ring_quad_val: [(i32, i32); 4], // (end_offset_tenths, head_offset_tenths) per quadrant
    last_ring_fps: Option<u32>,
    last_cx_pct: Option<u32>,
    last_cx_shift: usize,
    last_cx_step: u32,
    last_cx_head: Option<(u32, u32)>,
    last_img_frame: Option<u32>,
    last_dash: Option<Dash>,
    page: Page,
    // Parents last (dropped after all children above).
    _frames: [Obj<'static>; 5],
    screens: [Obj<'static>; 5],
}

fn col(hex: u32) -> lv_color_t {
    color_make(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
    )
}

fn ms_text(fps: u32) -> String {
    if fps == 0 {
        String::from("-- MS / FRAME")
    } else {
        let t = 10000 / fps;
        format!("{}.{} MS / FRAME", t / 10, t % 10)
    }
}

/// Plain container: explicit pos/size, no scroll, no border/padding.
fn container(
    parent: &Obj<'static>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bg: u32,
    radius: i16,
) -> Obj<'static> {
    let o = Obj::new(parent).unwrap();
    o.pos(x, y).size(w, h).remove_scrollable();
    o.add_style(
        &Style::new(|s| {
            s.bg_color_hex(bg).radius(radius).border_width(0).pad_all(0);
        }),
        Selector::DEFAULT,
    );
    o
}

fn label(
    parent: &Obj<'static>,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    font: Font,
    color: u32,
    align: TextAlign,
) -> Label<'static> {
    let l = Label::new(parent).unwrap();
    l.pos(x, y).width(w);
    l.add_style(
        &Style::new(|s| {
            s.text_font(font).text_color_hex(color).text_align(align);
        }),
        Selector::DEFAULT,
    );
    l.text(text);
    l
}

fn bar(
    parent: &Obj<'static>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    max: i32,
    track: u32,
    fill: u32,
) -> Bar<'static> {
    let b = Bar::new(parent).unwrap();
    b.pos(x, y).size(w, h).remove_scrollable();
    b.set_range_raw(0, max);
    b.set_value_raw(0, false);
    b.add_style(
        &Style::new(|s| {
            s.bg_color_hex(track).radius(0).border_width(0).pad_all(0);
        }),
        Selector::DEFAULT,
    );
    b.add_style(
        &Style::new(|s| {
            s.bg_color_hex(fill).radius(0);
        }),
        Part::Indicator,
    );
    b
}

/// Re-color a tile (deprecated local setter is the direct lv_obj_set_style_*
/// call; shared styles would need remove+add churn on every step change).
#[allow(deprecated)]
fn tile_bg(o: &Obj<'static>, hex: u32) {
    o.style_bg_color(col(hex), Selector::DEFAULT);
}

fn tile_color(i: usize, step: u32) -> u32 {
    TILE_COLORS[(i as u32 + step) as usize % 4]
}

fn make_image_dsc(data: *const u8) -> lv_image_dsc_t {
    let mut dsc = lv_image_dsc_t::default();
    dsc.header.set_magic(LV_IMAGE_HEADER_MAGIC);
    dsc.header.set_cf(LV_COLOR_FORMAT_RGB565);
    dsc.header.set_w(IMG_W);
    dsc.header.set_h(IMG_H);
    dsc.header.set_stride(IMG_STRIDE);
    dsc.data_size = IMG_FRAME_BYTES;
    dsc.data = data;
    dsc
}

/// Bridge `Image::set_src`'s `&'static lv_image_dsc_t` requirement for the
/// descriptors owned by `Ui` (boxes + pixel buffer, built once in `Ui::new`
/// and never reallocated). Sound because the Ui owner outlives every use:
/// the only LVGL holder of these pointers is `img_widget`, also owned by
/// `Ui` and dropped before the descriptors/data (field order).
fn dsc_static(dscs: &[Box<lv_image_dsc_t>], f: usize) -> &'static lv_image_dsc_t {
    // SAFETY: see above; the returned reference is only dereferenced by LVGL
    // while the owning Ui (boxes + pixel buffer) is alive.
    unsafe { &*(dscs[f].as_ref() as *const lv_image_dsc_t) }
}

impl Ui {
    pub fn new(initial: Page) -> Self {
        // One-shot RGB565BE -> native u16 conversion (allocates on the
        // firmware heap, i.e. PSRAM-backed per board allocator config).
        let mut img_data: Vec<u16> =
            Vec::with_capacity(IMG_FRAMES * IMG_W as usize * IMG_H as usize);
        for pair in IMG_RAW.chunks_exact(2) {
            img_data.push(((pair[0] as u16) << 8) | pair[1] as u16);
        }
        debug_assert_eq!(img_data.len(), IMG_FRAMES * IMG_W as usize * IMG_H as usize);
        // Descriptors point into img_data, which never reallocates after
        // this point; Ui owns both (dsc_static bridges set_src's 'static).
        let base = img_data.as_ptr();
        let img_dscs: [Box<lv_image_dsc_t>; IMG_FRAMES] = core::array::from_fn(|f| {
            let data = unsafe { base.add(f * IMG_W as usize * IMG_H as usize) } as *const u8;
            Box::new(make_image_dsc(data))
        });

        // Five resident screens + page frames.
        let screens: [Obj<'static>; 5] = core::array::from_fn(|_| {
            let s = Screen::create();
            s.remove_scrollable();
            s.add_style(
                &Style::new(|s| {
                    s.bg_color_hex(SURFACE).border_width(0).pad_all(0);
                }),
                Selector::DEFAULT,
            );
            s
        });
        let frames: [Obj<'static>; 5] = core::array::from_fn(|i| {
            container(&screens[i], FRAME_X, FRAME_Y, PAGE_W, PAGE_H, SURFACE, 0)
        });

        // ---- BAR -------------------------------------------------------
        let bar_bar;
        let bar_num;
        let bar_ms;
        {
            let f = &frames[0];
            // "FPS" centered in the y0..62 band (48pt line box ~58px tall).
            let fps_label = label(
                f,
                "FPS",
                0,
                2,
                PAGE_W,
                MONTSERRAT_48,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            core::mem::forget(fps_label);
            bar_num = label(
                f,
                "0",
                0,
                68,
                PAGE_W,
                MONTSERRAT_48,
                ON_SURFACE,
                TextAlign::Center,
            );
            bar_bar = bar(f, 0, 168, PAGE_W, 14, 10000, SURFACE_VARIANT, PRIMARY);
            bar_ms = label(
                f,
                "-- MS / FRAME",
                0,
                190,
                PAGE_W,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            let hint = label(
                f,
                "TAP FOR NEXT PAGE",
                0,
                212,
                PAGE_W,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            core::mem::forget(hint);
        }

        // ---- RING ------------------------------------------------------
        let ring_quads;
        let ring_num;
        let ring_ms;
        {
            let f = &frames[1];
            // Four 115x115 quadrant containers tiling the 230x230 ring
            // body at (13,0). Each holds a full-size 230x230 arc pair
            // (track + lit) offset so every arc's centre coincides with
            // the ring centre; the container clips the arc to its own
            // quadrant (children overflow-clip by default). Angles are
            // absolute LVGL angles (0 = 3 o'clock clockwise), derived
            // from the mirui-top=0 starts in RING_QUAD_START. The lit
            // arc needs no rotation: its background angles are fixed to
            // the quadrant and `set_value` (validates only the old/new
            // indicator sector areas) carries the overlap length.
            ring_quads = core::array::from_fn(|q| {
                let (qx, qy) = RING_QUAD_POS[q];
                let c = container(f, qx, qy, 115, 115, SURFACE, 0);
                let lv_start = (RING_QUAD_START[q] - 90).rem_euclid(360);
                let (ax, ay) = (13 - qx, -qy);
                // Static track quadrant: arc width 12, no knob.
                let track = Arc::new(&c).unwrap();
                track.pos(ax, ay).size(230, 230).remove_scrollable();
                track.remove_clickable();
                track.set_bg_angles(lv_start, lv_start + 90);
                track.set_range_raw(0, 900);
                track.set_value_raw(0);
                track.add_style(
                    &Style::new(|s| {
                        s.arc_color(col(SURFACE_VARIANT)).arc_width(12);
                    }),
                    Part::Main,
                );
                track.add_style(
                    &Style::new(|s| {
                        s.arc_width(0);
                    }),
                    Part::Indicator,
                );
                track.remove_style(None, Part::Knob);
                track.add_style(
                    &Style::new(|s| {
                        s.bg_opa(0).shadow_width(0);
                    }),
                    Part::Knob,
                );
                core::mem::forget(track);
                // Lit quadrant arc: value = overlap with the lit span.
                let lit = Arc::new(&c).unwrap();
                lit.pos(ax, ay).size(230, 230).remove_scrollable();
                lit.remove_clickable();
                lit.set_bg_angles(lv_start, lv_start + 90);
                lit.set_range_raw(0, 900);
                lit.set_value_raw(0);
                lit.add_style(
                    &Style::new(|s| {
                        s.arc_width(0);
                    }),
                    Part::Main,
                );
                lit.add_style(
                    &Style::new(|s| {
                        s.arc_color(col(PRIMARY)).arc_width(12);
                    }),
                    Part::Indicator,
                );
                lit.remove_style(None, Part::Knob);
                lit.add_style(
                    &Style::new(|s| {
                        s.bg_opa(0).shadow_width(0);
                    }),
                    Part::Knob,
                );
                core::mem::forget(c);
                lit
            });

            // Center stack at (64,84), transparent. Height 96 (not the
            // 75 spec box): montserrat line boxes (48pt digits + ms row)
            // overflow 75 and LVGL clips children to the parent rect.
            let center = Obj::new(f).unwrap();
            center.pos(64, 84).size(128, 96).remove_scrollable();
            center.add_style(
                &Style::new(|s| {
                    s.bg_opa(0).border_width(0).pad_all(0);
                }),
                Selector::DEFAULT,
            );
            let fps_label = label(
                &center,
                "FPS",
                0,
                0,
                128,
                MONTSERRAT_28,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            core::mem::forget(fps_label);
            ring_num = label(
                &center,
                "0",
                0,
                24,
                128,
                MONTSERRAT_48,
                ON_SURFACE,
                TextAlign::Center,
            );
            ring_ms = label(
                &center,
                "-- MS / FRAME",
                0,
                70,
                128,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            core::mem::forget(center);
        }

        // ---- COMPLEX ---------------------------------------------------
        let cx_head_r;
        let cx_spark: [Bar<'static>; 32];
        let cx_spark_track;
        let cx_bars: [Bar<'static>; 4];
        let cx_tiles: [Obj<'static>; 16];
        {
            let f = &frames[2];
            let head_l = label(
                f,
                "COMPLEX TEST",
                0,
                4,
                128,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Left,
            );
            core::mem::forget(head_l);
            cx_head_r = label(
                f,
                "F0 FPS0",
                0,
                4,
                PAGE_W,
                MONTSERRAT_14,
                ON_SURFACE,
                TextAlign::Right,
            );

            // Sparkline: fixed 6x48 vertical bars in the track; the
            // indicator is bottom-anchored, so value = height in px.
            // Root cause of the old full-screen refresh: every poke
            // invalidates its own area, and LVGL's invalid-area buffer
            // holds only LV_INV_BUF_SIZE=32 areas per refresh -- the 32
            // spark areas plus metric bars/header/tiles overflowed it,
            // which LVGL answers by invalidating the whole 360x360
            // screen (measured 259200 B/frame; ~26 kB with spark masked).
            // Fix: pre-invalidate the one 256x48 track area first, so
            // each bar's own invalidation is contained in it and deduped.
            let track = container(f, 0, 22, PAGE_W, 48, SURFACE_VARIANT, 0);
            cx_spark = core::array::from_fn(|i| {
                let b = bar(&track, 1 + i as i32 * 8, 0, 6, 48, 48, SURFACE_VARIANT, PRIMARY);
                b.set_value_raw(SPARK_H[i], false);
                b
            });
            cx_spark_track = track;

            // Four metric rows: label at y=74+i*26, bar 16px below it.
            let names = ["CPU0", "HEAP", "PSRAM", "FPS"];
            cx_bars = core::array::from_fn(|idx| {
                let y = 74 + idx as i32 * 26;
                let l = label(
                    f,
                    names[idx],
                    0,
                    y,
                    128,
                    MONTSERRAT_14,
                    ON_SURFACE_VARIANT,
                    TextAlign::Left,
                );
                core::mem::forget(l);
                bar(f, 0, y + 16, PAGE_W, 6, 100, SURFACE_VARIANT, PRIMARY)
            });

            // 16 color-cycling tiles, 8 columns x 2 rows.
            cx_tiles = core::array::from_fn(|i| {
                let x = 2 + (i % 8) as i32 * 32;
                let y = if i < 8 { 178 } else { 202 };
                let t = Obj::new(f).unwrap();
                t.pos(x, y).size(28, 20).remove_scrollable();
                t.add_style(
                    &Style::new(|s| {
                        s.radius(0).border_width(0).pad_all(0);
                    }),
                    Selector::DEFAULT,
                );
                tile_bg(&t, tile_color(i, 0));
                t
            });
        }

        // ---- IMAGE -----------------------------------------------------
        let img_widget;
        let img_badge;
        {
            let f = &frames[3];
            img_widget = Image::new(f).unwrap();
            img_widget.pos(15, 2).size(225, 225);
            img_widget.set_src(dsc_static(&img_dscs, 0));
            // Badge: 34x18 radius-3 Surface rect at image-inner (4,4).
            let badge = container(f, 19, 6, 34, 18, SURFACE, 3);
            img_badge = label(
                &badge,
                "1/6",
                0,
                0,
                34,
                MONTSERRAT_14,
                ON_SURFACE,
                TextAlign::Center,
            );
            core::mem::forget(badge);
        }

        // ---- DASHBOARD (utilization) ------------------------------------
        let dash_bars;
        let dash_vals;
        let dash_ms;
        {
            let f = &frames[4];
            let title = label(
                f,
                "SYSTEM LOAD",
                0,
                2,
                PAGE_W,
                MONTSERRAT_28,
                ON_SURFACE,
                TextAlign::Left,
            );
            core::mem::forget(title);
            let names = ["HEAP INT", "PSRAM", "LVGL HEAP", "FRAME BUSY"];
            dash_bars = core::array::from_fn(|idx| {
                let y = 44 + idx as i32 * 40;
                let n = label(
                    f,
                    names[idx],
                    0,
                    y,
                    128,
                    MONTSERRAT_14,
                    ON_SURFACE_VARIANT,
                    TextAlign::Left,
                );
                core::mem::forget(n);
                bar(f, 0, y + 20, PAGE_W, 10, 100, SURFACE_VARIANT, PRIMARY)
            });
            dash_vals = core::array::from_fn(|idx| {
                let y = 44 + idx as i32 * 40;
                label(
                    f,
                    "0%",
                    0,
                    y,
                    PAGE_W,
                    MONTSERRAT_14,
                    ON_SURFACE,
                    TextAlign::Right,
                )
            });
            dash_ms = label(
                f,
                "-- FPS",
                0,
                196,
                PAGE_W,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            let hint = label(
                f,
                "TAP FOR NEXT PAGE",
                0,
                212,
                PAGE_W,
                MONTSERRAT_14,
                ON_SURFACE_VARIANT,
                TextAlign::Center,
            );
            core::mem::forget(hint);
        }

        Screen::load_instant(&screens[initial.idx()]);

        Ui {
            bar_bar,
            bar_num,
            bar_ms,
            ring_quads,
            ring_num,
            ring_ms,
            cx_head_r,
            cx_spark,
            cx_spark_track,
            cx_bars,
            cx_tiles,
            img_widget,
            img_badge,
            dash_bars,
            dash_vals,
            dash_ms,
            _img_data: img_data,
            img_dscs,
            last_bar_fps: None,
            last_ring_pct: None,
            ring_quad_val: [(0, 0); 4], // built at value 0
            last_ring_fps: None,
            last_cx_pct: None,
            last_cx_shift: 0, // built at shift 0
            last_cx_step: 0,  // built at step 0
            last_cx_head: None,
            last_img_frame: None,
            last_dash: None,
            page: initial,
            _frames: frames,
            screens,
        }
    }

    pub fn update(&mut self, t: &UiTick) {
        match self.page {
            Page::Bar => {
                // Bar pokes every tick; texts only when fps changes.
                self.bar_bar.set_value_raw(t.permille as i32, false);
                if self.last_bar_fps != Some(t.fps) {
                    self.last_bar_fps = Some(t.fps);
                    self.bar_num.text(&format!("{}", t.fps.min(999)));
                    self.bar_ms.text(&ms_text(t.fps));
                }
            }
            Page::Ring => {
                // Lit span = [head, head+90 deg) clockwise from top,
                // head = pct*3.6 deg. In tenths of a degree (span 900)
                // poke only quadrants whose overlap changed -- normally
                // the head/tail pair; value 0 clears a vacated quadrant.
                if self.last_ring_pct != Some(t.pct) {
                    self.last_ring_pct = Some(t.pct);
                    let head10 = (t.pct * 36) as i32;
                    for q in 0..4 {
                        let qs = RING_QUAD_START[q] * 10;
                        let (mut end, mut off) = (0, 0);
                        for cand in [head10, head10 - 3600] {
                            let s = cand.max(qs);
                            let e = (cand + 900).min(qs + 900);
                            if e > s {
                                end = e - qs;
                                off = s - qs;
                                break;
                            }
                        }
                        if (end, off) != self.ring_quad_val[q] {
                            self.ring_quad_val[q] = (end, off);
                            let lit = &self.ring_quads[q];
                            // Value maps to the indicator END angle
                            // (bg_start + end/10 deg); set_value also
                            // resets the start to bg_start, shifted below.
                            lit.set_value_raw(end);
                            // Shift indicator start to the lit head when
                            // it lies inside this quadrant. The value must
                            // carry the END offset (e-qs), not the segment
                            // length: with off > len (head in the second
                            // half of a quadrant) end < start and LVGL
                            // wraps the indicator the long way around.
                            if end > off && off > 0 {
                                let lv_start =
                                    (RING_QUAD_START[q] - 90).rem_euclid(360) as f32;
                                // SAFETY: lit handle valid (Arc::new checked
                                // it); angle stays inside the quadrant window.
                                unsafe {
                                    oxivgl_sys::lv_arc_set_start_angle(
                                        lit.handle(),
                                        lv_start + off as f32 / 10.0,
                                    )
                                };
                            }
                        }
                    }
                }
                if self.last_ring_fps != Some(t.fps) {
                    self.last_ring_fps = Some(t.fps);
                    self.ring_num.text(&format!("{}", t.fps.min(999)));
                    self.ring_ms.text(&ms_text(t.fps));
                }
            }
            Page::Complex => {
                if self.last_cx_pct != Some(t.pct) {
                    self.last_cx_pct = Some(t.pct);
                    // Sparkline shift.
                    let shift = ((t.pct / 5) % 32) as usize;
                    if shift != self.last_cx_shift {
                        self.last_cx_shift = shift;
                        // One containing area first (see creation note):
                        // bar pokes below then dedupe against it instead
                        // of overflowing LVGL's 32-entry invalid buffer.
                        self.cx_spark_track.invalidate();
                        for (i, b) in self.cx_spark.iter().enumerate() {
                            let h = SPARK_H[(i + shift) % 32];
                            b.set_value_raw(h, false);
                        }
                    }
                    // Metric bars: triangle wave over pct.
                    for (idx, b) in self.cx_bars.iter().enumerate() {
                        let phase = (t.pct as i32 + idx as i32 * 25) % 100;
                        let v = if phase < 50 {
                            2 * phase
                        } else {
                            2 * (100 - phase)
                        };
                        b.set_value_raw(v, false);
                    }
                    // Tile color step.
                    let step = (t.pct / 10) % 4;
                    if step != self.last_cx_step {
                        self.last_cx_step = step;
                        for (i, tile) in self.cx_tiles.iter().enumerate() {
                            tile_bg(tile, tile_color(i, step));
                        }
                    }
                }
                if self.last_cx_head != Some((t.pct, t.fps)) {
                    self.last_cx_head = Some((t.pct, t.fps));
                    self.cx_head_r
                        .text(&format!("F{} FPS{}", t.pct * 10, t.fps));
                }
            }
            Page::Image => {
                if self.last_img_frame != Some(t.image_frame) {
                    self.last_img_frame = Some(t.image_frame);
                    let f = (t.image_frame % IMG_FRAMES as u32) as usize;
                    self.img_widget.set_src(dsc_static(&self.img_dscs, f));
                    self.img_badge.text(&format!("{}/6", f + 1));
                }
            }
            Page::Dashboard => {
                if self.last_dash != Some(t.dash) {
                    self.last_dash = Some(t.dash);
                    let d = t.dash;
                    let pcts = [d.heap_int_pct, d.psram_pct, d.lvgl_pct, d.busy_pct];
                    for (i, b) in self.dash_bars.iter().enumerate() {
                        b.set_value_raw(pcts[i].min(100) as i32, false);
                    }
                    self.dash_vals[0].text(&format!(
                        "{}%  {} / {} KiB",
                        d.heap_int_pct, d.heap_int_used_kib, d.heap_int_total_kib
                    ));
                    self.dash_vals[1].text(&format!(
                        "{}%  {} / {} KiB",
                        d.psram_pct, d.psram_used_kib, d.psram_total_kib
                    ));
                    self.dash_vals[2].text(&format!("{}%", d.lvgl_pct));
                    self.dash_vals[3].text(&format!("{}%", d.busy_pct));
                    self.dash_ms
                        .text(&format!("{} FPS  {}", d.fps, ms_text(d.fps)));
                }
            }
        }
    }

    pub fn next_page(&mut self) {
        self.page = self.page.next();
        Screen::load_instant(&self.screens[self.page.idx()]);
    }
}
