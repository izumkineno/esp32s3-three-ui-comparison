//! Host-rendered Slint image-page test: boots into the frame loop,
//! selects the static RGB frame without layout scaling, and cycles the
//! four test pages through the bottom buttons.

use std::ops::Range;
use std::rc::Rc;

use slint::platform::{
    software_renderer::{
        LineBufferProvider, MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel,
    },
    Platform, PointerEventButton, WindowAdapter, WindowEvent,
};
use slint::{LogicalPosition, PhysicalSize, PlatformError};
use wsesp32_app_slint::Dashboard;

const W: usize = 360;
const H: usize = 360;

struct HostPlatform {
    window: Rc<MinimalSoftwareWindow>,
    start: std::time::Instant,
}

impl Platform for HostPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> core::time::Duration {
        self.start.elapsed()
    }
}

struct Capture<'a> {
    fb: &'a mut [Rgb565Pixel],
}

impl LineBufferProvider for Capture<'_> {
    type TargetPixel = Rgb565Pixel;

    fn process_line(
        &mut self,
        line: usize,
        range: Range<usize>,
        render_fn: impl FnOnce(&mut [Self::TargetPixel]),
    ) {
        let pixels = &mut self.fb[line * W + range.start..line * W + range.end];
        render_fn(pixels);
    }
}

fn click(window: &Rc<MinimalSoftwareWindow>, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

#[test]
fn image_page_renders_frames_and_cycles_pages() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    window.set_size(PhysicalSize::new(W as u32, H as u32));
    slint::platform::set_platform(Box::new(HostPlatform {
        window: window.clone(),
        start: std::time::Instant::now(),
    }))
    .unwrap();

    let ui = Dashboard::new().unwrap();
    assert!(ui.get_high_refresh());
    assert!(ui.get_test_image());
    assert!(!ui.get_test_ring());
    assert!(!ui.get_test_complex());
    assert_eq!(ui.get_image_frame(), 0);

    let mut fb = vec![Rgb565Pixel(0); W * H];
    let draw = |window: &Rc<MinimalSoftwareWindow>, fb: &mut [Rgb565Pixel]| {
        window.draw_if_needed(|renderer| {
            renderer.render_by_line(Capture { fb });
        })
    };
    let px = |fb: &[Rgb565Pixel], x: usize, y: usize| fb[y * W + x].0;
    let badge_region = |fb: &[Rgb565Pixel]| -> Vec<u16> {
        let mut out = Vec::with_capacity(34 * 18);
        for y in 43..61 {
            for x in 71..105 {
                out.push(px(fb, x, y));
            }
        }
        out
    };

    window.request_redraw();
    assert!(draw(&window, &mut fb), "boot image page must render");
    assert_eq!(px(&fb, 67, 39), 0x1863, "frame_01 top-left pixel");
    assert_eq!(px(&fb, 67 + 112, 39 + 112), 0x62ed, "frame_01 center");
    assert_eq!(px(&fb, 73, 52), 0x10a3, "frame badge surface pixel");
    let badge_frame0 = badge_region(&fb);

    ui.set_image_frame(1);
    assert!(draw(&window, &mut fb), "frame change must render");
    assert_eq!(px(&fb, 67, 39), 0x2083, "frame_02 top-left pixel");
    assert_eq!(px(&fb, 67 + 112, 39 + 112), 0xa494, "frame_02 center");
    assert_eq!(px(&fb, 73, 52), 0x10a3, "frame badge surface persists");
    assert_ne!(
        badge_frame0,
        badge_region(&fb),
        "badge label updates from 1/6 to 2/6"
    );

    // Left button (117, 290): image -> bar -> ring -> complex -> image.
    for expected in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        click(&window, 117.0, 290.0);
        assert!(draw(&window, &mut fb), "page tap must render");
        assert!(ui.get_high_refresh());
        assert_eq!(
            (
                ui.get_test_ring(),
                ui.get_test_complex(),
                ui.get_test_image(),
            ),
            expected
        );
    }
    assert_eq!(px(&fb, 67, 39), 0x2083, "image page restores current frame");

    // Right button (249, 290): dashboard hides the image; tapping again
    // returns to the image page.
    click(&window, 249.0, 290.0);
    assert!(draw(&window, &mut fb));
    assert!(!ui.get_high_refresh());
    assert_ne!(px(&fb, 67, 39), 0x2083, "dashboard must replace the image");
    click(&window, 249.0, 290.0);
    assert!(draw(&window, &mut fb));
    assert!(ui.get_high_refresh());
    assert_eq!(px(&fb, 67, 39), 0x2083);
}
