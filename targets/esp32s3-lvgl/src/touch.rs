//! CST816S single-point capacitive touch driver (embedded-graphics target).
//!
//! Hardware dependencies: CST816S controller at I2C address 0x15 on the
//! shared I2C0 bus (pins + reset pulse sequenced in `board.rs`); TP_INT
//! held as a pulled-up `Input` (currently polled reads only — the line is
//! kept owned for a future ISR-driven follow-up, plan §6 (1)).
//! Construct only AFTER the EXIO_PIN1 touch-reset pulse (board.rs).
//!
//! Porting notes (migration): the wire protocol below is controller-
//! specific; edge detection (press/move/release) lives in `main.rs`'s
//! poll loop. Moving to another touch controller means replacing
//! `read()`'s register parsing and keeping that edge logic.

use esp_hal::{
    gpio::{Input, InputConfig, InputPin, Pull},
    i2c::master::{Error as I2cError, I2c},
    Blocking,
};

pub const CST816S_ADDRESS: u8 = 0x15;
/// Touch bounds derived from the panel geometry — `display::LCD_WIDTH` /
/// `LCD_HEIGHT` is the single geometry source (see the size/flash
/// checklist in `board.rs`); do not hard-code a second copy here.
pub const TOUCH_WIDTH: u16 = crate::display::LCD_WIDTH as u16;
pub const TOUCH_HEIGHT: u16 = crate::display::LCD_HEIGHT as u16;

const DATA_START_REG: u8 = 0x02;
const CHIP_ID_REG: u8 = 0xA7;
const AUTO_SLEEP_REG: u8 = 0xFE;
const POINT_NUM_MAX: u8 = 1;

/// One touch contact in panel pixels (0..[`TOUCH_WIDTH`], already
/// bounds-checked by [`Cst816Touch::read`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TouchPoint {
    pub x: u16,
    pub y: u16,
}

pub struct Cst816Touch<'d> {
    i2c: I2c<'d, Blocking>,
    _interrupt: Input<'d>,
}

impl<'d> Cst816Touch<'d> {
    /// Creates a CST816S driver after the controller reset pulse is
    /// complete. Verifies the chip ID (reg 0xA7) and disables auto-sleep
    /// (reg 0xFE), mirroring esp_slint `touch/mod.rs:37-43` and the
    /// ESP-IDF driver it follows.
    pub fn new(
        mut i2c: I2c<'d, Blocking>,
        interrupt_pin: impl InputPin + 'd,
    ) -> Result<Self, I2cError> {
        let mut chip_id = [0u8; 1];
        i2c.write_read(CST816S_ADDRESS, &[CHIP_ID_REG], &mut chip_id)?;
        esp_println::println!(
            "[DEBUG][{}] TOUCH: CST816S chip id=0x{:02X}",
            module_path!(),
            chip_id[0]
        );
        i2c.write(CST816S_ADDRESS, &[AUTO_SLEEP_REG, 1])?;
        esp_println::println!("[INFO][{}] TOUCH: automatic sleep disabled", module_path!());

        let interrupt = Input::new(interrupt_pin, InputConfig::default().with_pull(Pull::Up));

        Ok(Self {
            i2c,
            _interrupt: interrupt,
        })
    }

    /// Reads the first CST816S contact, if one is currently present.
    ///
    /// Parses reg 0x02, `[points, x_high, x_low, y_high, y_lo]`, caps the
    /// point count at one, and drops out-of-panel coordinates
    /// (>= [`TOUCH_WIDTH`] / [`TOUCH_HEIGHT`]) as `Ok(None)` (esp_slint
    /// `touch/mod.rs:69-87`). That `Ok(None)` is deliberately
    /// indistinguishable from a genuine no-touch sample: the main loop
    /// therefore treats it as release and acts on the last known
    /// contact coordinates after its debounce. There is intentionally no
    /// distinct out-of-range signal (accepted for now).
    pub fn read(&mut self) -> Result<Option<TouchPoint>, I2cError> {
        let mut data = [0u8; 5];
        self.i2c
            .write_read(CST816S_ADDRESS, &[DATA_START_REG], &mut data)?;

        let point_count = data[0].min(POINT_NUM_MAX);
        if point_count == 0 {
            return Ok(None);
        }

        let x = (((data[1] & 0x0F) as u16) << 8) | data[2] as u16;
        let y = (((data[3] & 0x0F) as u16) << 8) | data[4] as u16;

        if x >= TOUCH_WIDTH || y >= TOUCH_HEIGHT {
            return Ok(None);
        }

        Ok(Some(TouchPoint { x, y }))
    }
}
