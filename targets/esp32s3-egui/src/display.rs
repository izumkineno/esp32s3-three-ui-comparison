//! ST77916 QSPI display driver (panel pins assigned in `board.rs`).
//!
//! Hardware dependencies: ST77916 controller on SPI2 in QSPI half-duplex
//! mode (command phase single-line, pixel phase quad), manual CS, panel
//! reset released via the TCA9554 expander before [`init`] runs
//! (`board.rs` sequences it). No DMA channel is allocated: transfers are
//! blocking/CPU-driven (plan B1), which also makes PSRAM-framebuffer
//! reads cache-coherent by construction (plan §4.2).
//!
//! Ported from `esp_slint/bsp/src/drivers/display/mod.rs` +
//! `panel_init.rs` with the Slint types, I2C/TCA9554 boot sequencing,
//! touch construction and LEDC backlight removed (those live in
//! `board.rs` / `touch.rs` / `backlight.rs` now): 3 MHz ID probe ->
//! vendor init stream (selected by register 0x04) -> 80 MHz switch
//! (`display/mod.rs:83-93,184-213`).
//!
//! Porting notes (migration): this module is generic over the SPI2 pin
//! traits, so no pin numbers appear here. [`St77916Display::write_rect`]
//! is the embedded-graphics flush path: it byte-swaps each u16 RGB565
//! framebuffer pixel to MSB-first panel order in 32-pixel chunks
//! (esp_slint `display/mod.rs:278-297`).

use esp_hal::{
    delay::Delay,
    gpio::{
        interconnect::{PeripheralInput, PeripheralOutput},
        Level, Output, OutputConfig, OutputPin,
    },
    peripherals::SPI2,
    spi::master::{Address, Command, Config as SpiConfig, DataMode, Spi},
    time::Rate,
    Blocking,
};

pub const LCD_WIDTH: usize = 360;
pub const LCD_HEIGHT: usize = 360;

/// Pixels per `half_duplex_write` call (esp_slint `display/mod.rs:35`).
/// At 2 bytes/pixel this is exactly the esp-hal 64 B blocking SPI FIFO
/// limit (`esp-hal-1.1.1/src/spi/master/mod.rs:111`, `:1305-1306`) —
/// any wider single transfer hard-errors with `FifoSizeExeeded`.
/// Chunking is therefore mandatory, not optional (plan B1).
const PIXELS_PER_SPI_CHUNK: usize = 32;
const SPI_CHUNK_BYTES: usize = PIXELS_PER_SPI_CHUNK * 2;

const LCD_OPCODE_WRITE_COMMAND: u8 = 0x02;
const LCD_OPCODE_READ_COMMAND: u8 = 0x0B;
const LCD_OPCODE_WRITE_COLOR: u8 = 0x32;

/// ST77916 QSPI panel handle. The backlight is NOT part of this struct
/// (esp_slint embedded it, `display/mod.rs:41-45`); see `backlight.rs`.
pub struct St77916Display {
    spi: Spi<'static, Blocking>,
    cs: Output<'static>,
}

/// Builds the SPI2 QSPI bus at the 3 MHz probe rate (pins selected in
/// board.rs), then probes + initializes the panel (80 MHz switch inside).
/// inside). Assumes the LCD reset pulse already completed and the panel
/// is awake enough to answer register reads at 3 MHz (esp_slint order,
/// `display/mod.rs:83-95,133-141`).
///
/// Returns the panel-init `spi::Error` so boot code can fail loudly;
/// `Spi::new`/`apply_config` failures panic, mirroring esp_slint's
/// `unwrap()`s (`display/mod.rs:93,197`).
pub fn init(
    spi2: SPI2<'static>,
    sck: impl PeripheralOutput<'static>,
    sio0: impl PeripheralInput<'static> + PeripheralOutput<'static>,
    sio1: impl PeripheralInput<'static> + PeripheralOutput<'static>,
    sio2: impl PeripheralInput<'static> + PeripheralOutput<'static>,
    sio3: impl PeripheralInput<'static> + PeripheralOutput<'static>,
    cs: impl OutputPin + 'static,
) -> Result<St77916Display, esp_hal::spi::Error> {
    let delay = Delay::new();
    esp_println::println!(
        "[INFO][{}] DISPLAY: initializing ST77916 panel",
        module_path!()
    );

    let spi = Spi::new(
        spi2,
        // Use the low clock while probing the panel ID, then switch to 80 MHz.
        SpiConfig::default().with_frequency(Rate::from_khz(3_000)),
    )
    .unwrap()
    .with_sck(sck)
    .with_sio0(sio0)
    .with_sio1(sio1)
    .with_sio2(sio2)
    .with_sio3(sio3);

    let cs = Output::new(cs, Level::High, OutputConfig::default());

    let mut display = St77916Display { spi, cs };
    display.initialize_panel(&delay)?;
    esp_println::println!(
        "[INFO][{}] DISPLAY: ST77916 panel initialized",
        module_path!()
    );
    Ok(display)
}

impl St77916Display {
    fn qspi_address(opcode: u8, command: u8, mode: DataMode) -> Address {
        Address::_32Bit(((opcode as u32) << 24) | ((command as u32) << 8), mode)
    }

    fn send_command(&mut self, command: u8, data: &[u8]) -> Result<(), esp_hal::spi::Error> {
        self.cs.set_low();
        let result = self.spi.half_duplex_write(
            // ST77916 command and parameter phases use one data line.
            DataMode::SingleTwoDataLines,
            Command::None,
            Self::qspi_address(
                LCD_OPCODE_WRITE_COMMAND,
                command,
                DataMode::SingleTwoDataLines,
            ),
            0,
            data,
        );
        self.cs.set_high();
        result
    }

    fn read_register(&mut self, register: u8, data: &mut [u8]) -> Result<(), esp_hal::spi::Error> {
        self.cs.set_low();
        let result = self.spi.half_duplex_read(
            DataMode::SingleTwoDataLines,
            Command::None,
            Self::qspi_address(
                LCD_OPCODE_READ_COMMAND,
                register,
                DataMode::SingleTwoDataLines,
            ),
            0,
            data,
        );
        self.cs.set_high();
        result
    }

    fn initialize_panel(&mut self, delay: &Delay) -> Result<(), esp_hal::spi::Error> {
        let mut register_data = [0u8; 4];
        let probe = self.read_register(0x04, &mut register_data);
        let command_stream = if probe.is_ok() && register_data == [0x00, 0x02, 0x7F, 0x7F] {
            esp_println::println!(
                "[INFO][{}] DISPLAY: panel-init stream NEW selected (ID register 0x04 matched)",
                module_path!()
            );
            panel_init::NEW
        } else if probe.is_err() {
            esp_println::println!(
                "[WARN][{}] DISPLAY: panel-init stream DEFAULT selected (ID probe failed: {:?})",
                module_path!(),
                probe.err()
            );
            panel_init::DEFAULT
        } else {
            esp_println::println!("[WARN][{}] DISPLAY: panel-init stream DEFAULT selected (ID register 0x04 mismatch: {:?})", module_path!(), register_data);
            panel_init::DEFAULT
        };

        self.send_command(0x01, &[])?;
        delay.delay_millis(120);
        self.spi
            .apply_config(&SpiConfig::default().with_frequency(Rate::from_khz(80_000)))
            .unwrap();

        // MADCTL 0x00 (identity orientation), COLMOD 0x55 (RGB565).
        self.send_command(0x36, &[0x00])?;
        self.send_command(0x3A, &[0x55])?;

        for init_command in panel_init::iter(command_stream) {
            self.send_command(init_command.command, init_command.data)?;
            if init_command.delay_ms != 0 {
                delay.delay_millis(init_command.delay_ms as u32);
            }
        }

        self.send_command(0x29, &[])?;
        esp_println::println!(
            "[INFO][{}] DISPLAY: panel command stream completed",
            module_path!()
        );
        Ok(())
    }

    fn set_window(
        &mut self,
        x_start: u16,
        y_start: u16,
        x_end: u16,
        y_end: u16,
    ) -> Result<(), esp_hal::spi::Error> {
        self.send_command(
            0x2A,
            &[
                (x_start >> 8) as u8,
                x_start as u8,
                (x_end >> 8) as u8,
                x_end as u8,
            ],
        )?;
        self.send_command(
            0x2B,
            &[
                (y_start >> 8) as u8,
                y_start as u8,
                (y_end >> 8) as u8,
                y_end as u8,
            ],
        )
    }

    /// Streams one physical rect of the RGB565 framebuffer
    /// (`framebuffer`, row stride [`LCD_WIDTH`] u16 pixels) to the panel.
    ///
    /// Chunked blocking transfer (plan B1): CS goes low before the 0x2C
    /// memory-write command and stays low across EVERY chunk of the
    /// rect; it goes high after the last chunk — and, on any chunk or
    /// command error, BEFORE the error propagates (mirroring esp_slint
    /// `display/mod.rs:278-299`; never leave CS low mid-rect, which
    /// would corrupt the next command). Every `half_duplex_write` is
    /// <= 64 B (FIFO limit; see [`SPI_CHUNK_BYTES`]).
    ///
    /// The window must lie inside the panel; empty windows are a no-op
    /// (the `x + w - 1` window math would underflow). Debug builds assert
    /// the bounds below; `framebuffer` must hold at least
    /// [`LCD_WIDTH`] * [`LCD_HEIGHT`] u16 pixels, row-major. Each row's
    /// slice is byte-swapped to MSB-first panel order in 32-pixel chunks.
    #[allow(dead_code)] // legacy framebuffer path; egui uses the DrawTarget impl below
    pub fn write_rect(
        &mut self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        framebuffer: &[u16],
    ) -> Result<(), esp_hal::spi::Error> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        debug_assert!(
            x + w <= LCD_WIDTH && y + h <= LCD_HEIGHT,
            "DISPLAY: write_rect area outside panel bounds"
        );
        debug_assert!(
            framebuffer.len() >= LCD_WIDTH * LCD_HEIGHT,
            "DISPLAY: write_rect framebuffer shorter than full panel"
        );

        if let Err(error) =
            self.set_window(x as u16, y as u16, (x + w - 1) as u16, (y + h - 1) as u16)
        {
            esp_println::println!(
                "[WARN][{}] DISPLAY: window command failed: {:?}",
                module_path!(),
                error
            );
            self.cs.set_high();
            return Err(error);
        }

        self.cs.set_low();
        let command_result = self.spi.half_duplex_write(
            DataMode::SingleTwoDataLines,
            Command::None,
            Self::qspi_address(LCD_OPCODE_WRITE_COLOR, 0x2C, DataMode::SingleTwoDataLines),
            0,
            &[],
        );
        if let Err(error) = command_result {
            esp_println::println!(
                "[WARN][{}] DISPLAY: color command failed: {:?}",
                module_path!(),
                error
            );
            self.cs.set_high();
            return Err(error);
        }

        for row in 0..h {
            let row_start = (y + row) * LCD_WIDTH + x;
            let row_pixels = &framebuffer[row_start..row_start + w];
            for chunk in row_pixels.chunks(PIXELS_PER_SPI_CHUNK) {
                let mut bytes = [0u8; SPI_CHUNK_BYTES];
                for (index, pixel) in chunk.iter().enumerate() {
                    let raw = pixel.to_be_bytes();
                    bytes[index * 2] = raw[0];
                    bytes[index * 2 + 1] = raw[1];
                }
                if let Err(error) = self.spi.half_duplex_write(
                    DataMode::Quad,
                    Command::None,
                    Address::None,
                    0,
                    &bytes[..chunk.len() * 2],
                ) {
                    esp_println::println!(
                        "[WARN][{}] DISPLAY: pixel write failed: {:?}",
                        module_path!(),
                        error
                    );
                    self.cs.set_high();
                    return Err(error);
                }
            }
        }

        self.cs.set_high();
        Ok(())
    }
}

/// Packed ST77916 vendor initialization sequences, copied verbatim from
/// `esp_slint/bsp/src/drivers/display/panel_init.rs` (records encoded as
/// `command, data_len | 0x80_if_delay, data..., delay_ms_le_if_present`).
/// Inlined here (rather than a sibling `panel_init.rs` file) to keep the
/// firmware driver set flat: board/display/touch/backlight/surface.
mod panel_init {
    #[derive(Clone, Copy)]
    pub(crate) struct InitCommand<'a> {
        pub(crate) command: u8,
        pub(crate) data: &'a [u8],
        pub(crate) delay_ms: u16,
    }

    pub(crate) struct InitCommandIter<'a> {
        bytes: &'a [u8],
        offset: usize,
    }

    pub(crate) fn iter(bytes: &'static [u8]) -> InitCommandIter<'static> {
        InitCommandIter { bytes, offset: 0 }
    }

    impl<'a> Iterator for InitCommandIter<'a> {
        type Item = InitCommand<'a>;

        fn next(&mut self) -> Option<Self::Item> {
            let command = *self.bytes.get(self.offset)?;
            let flags = *self.bytes.get(self.offset + 1)?;
            self.offset += 2;

            let data_len = (flags & 0x7F) as usize;
            let data_start = self.offset;
            let data_end = data_start.checked_add(data_len)?;
            let data = self.bytes.get(data_start..data_end)?;
            self.offset = data_end;

            let delay_ms = if flags & 0x80 != 0 {
                let delay_end = self.offset.checked_add(2)?;
                let delay = self.bytes.get(self.offset..delay_end)?;
                self.offset = delay_end;
                u16::from_le_bytes([delay[0], delay[1]])
            } else {
                0
            };

            Some(InitCommand {
                command,
                data,
                delay_ms,
            })
        }
    }

    pub(crate) static DEFAULT: &[u8] = &[
        0xF0, 0x01, 0x28, 0xF2, 0x01, 0x28, 0x7C, 0x01, 0xD1, 0x83, 0x01, 0xE0, 0x84, 0x01, 0x61,
        0xF2, 0x01, 0x82, 0xF0, 0x01, 0x00, 0xF0, 0x01, 0x01, 0xF1, 0x01, 0x01, 0xB0, 0x01, 0x49,
        0xB1, 0x01, 0x4A, 0xB2, 0x01, 0x1F, 0xB4, 0x01, 0x46, 0xB5, 0x01, 0x34, 0xB6, 0x01, 0xD5,
        0xB7, 0x01, 0x30, 0xB8, 0x01, 0x04, 0xBA, 0x01, 0x00, 0xBB, 0x01, 0x08, 0xBC, 0x01, 0x08,
        0xBD, 0x01, 0x00, 0xC0, 0x01, 0x80, 0xC1, 0x01, 0x10, 0xC2, 0x01, 0x37, 0xC3, 0x01, 0x80,
        0xC4, 0x01, 0x10, 0xC5, 0x01, 0x37, 0xC6, 0x01, 0xA9, 0xC7, 0x01, 0x41, 0xC8, 0x01, 0x01,
        0xC9, 0x01, 0xA9, 0xCA, 0x01, 0x41, 0xCB, 0x01, 0x01, 0xD0, 0x01, 0x91, 0xD1, 0x01, 0x68,
        0xD2, 0x01, 0x68, 0xF5, 0x02, 0x00, 0xA5, 0xF1, 0x01, 0x10, 0xF0, 0x01, 0x00, 0xF0, 0x01,
        0x02, 0xE0, 0x0E, 0x70, 0x09, 0x12, 0x0C, 0x0B, 0x27, 0x38, 0x54, 0x4E, 0x19, 0x15, 0x15,
        0x2C, 0x2F, 0xE1, 0x0E, 0x70, 0x08, 0x11, 0x0C, 0x0B, 0x27, 0x38, 0x43, 0x4C, 0x18, 0x14,
        0x14, 0x2B, 0x2D, 0xF0, 0x01, 0x10, 0xF3, 0x01, 0x10, 0xE0, 0x01, 0x08, 0xE1, 0x01, 0x00,
        0xE2, 0x01, 0x0B, 0xE3, 0x01, 0x00, 0xE4, 0x01, 0xE0, 0xE5, 0x01, 0x06, 0xE6, 0x01, 0x21,
        0xE7, 0x01, 0x00, 0xE8, 0x01, 0x05, 0xE9, 0x01, 0x82, 0xEA, 0x01, 0xDF, 0xEB, 0x01, 0x89,
        0xEC, 0x01, 0x20, 0xED, 0x01, 0x14, 0xEE, 0x01, 0xFF, 0xEF, 0x01, 0x00, 0xF8, 0x01, 0xFF,
        0xF9, 0x01, 0x00, 0xFA, 0x01, 0x00, 0xFB, 0x01, 0x30, 0xFC, 0x01, 0x00, 0xFD, 0x01, 0x00,
        0xFE, 0x01, 0x00, 0xFF, 0x01, 0x00, 0x60, 0x01, 0x42, 0x61, 0x01, 0xE0, 0x62, 0x01, 0x40,
        0x63, 0x01, 0x40, 0x64, 0x01, 0x02, 0x65, 0x01, 0x00, 0x66, 0x01, 0x40, 0x67, 0x01, 0x03,
        0x68, 0x01, 0x00, 0x69, 0x01, 0x00, 0x6A, 0x01, 0x00, 0x6B, 0x01, 0x00, 0x70, 0x01, 0x42,
        0x71, 0x01, 0xE0, 0x72, 0x01, 0x40, 0x73, 0x01, 0x40, 0x74, 0x01, 0x02, 0x75, 0x01, 0x00,
        0x76, 0x01, 0x40, 0x77, 0x01, 0x03, 0x78, 0x01, 0x00, 0x79, 0x01, 0x00, 0x7A, 0x01, 0x00,
        0x7B, 0x01, 0x00, 0x80, 0x01, 0x38, 0x81, 0x01, 0x00, 0x82, 0x01, 0x04, 0x83, 0x01, 0x02,
        0x84, 0x01, 0xDC, 0x85, 0x01, 0x00, 0x86, 0x01, 0x00, 0x87, 0x01, 0x00, 0x88, 0x01, 0x38,
        0x89, 0x01, 0x00, 0x8A, 0x01, 0x06, 0x8B, 0x01, 0x02, 0x8C, 0x01, 0xDE, 0x8D, 0x01, 0x00,
        0x8E, 0x01, 0x00, 0x8F, 0x01, 0x00, 0x90, 0x01, 0x38, 0x91, 0x01, 0x00, 0x92, 0x01, 0x08,
        0x93, 0x01, 0x02, 0x94, 0x01, 0xE0, 0x95, 0x01, 0x00, 0x96, 0x01, 0x00, 0x97, 0x01, 0x00,
        0x98, 0x01, 0x38, 0x99, 0x01, 0x00, 0x9A, 0x01, 0x0A, 0x9B, 0x01, 0x02, 0x9C, 0x01, 0xE2,
        0x9D, 0x01, 0x00, 0x9E, 0x01, 0x00, 0x9F, 0x01, 0x00, 0xA0, 0x01, 0x38, 0xA1, 0x01, 0x00,
        0xA2, 0x01, 0x03, 0xA3, 0x01, 0x02, 0xA4, 0x01, 0xDB, 0xA5, 0x01, 0x00, 0xA6, 0x01, 0x00,
        0xA7, 0x01, 0x00, 0xA8, 0x01, 0x38, 0xA9, 0x01, 0x00, 0xAA, 0x01, 0x05, 0xAB, 0x01, 0x02,
        0xAC, 0x01, 0xDD, 0xAD, 0x01, 0x00, 0xAE, 0x01, 0x00, 0xAF, 0x01, 0x00, 0xB0, 0x01, 0x38,
        0xB1, 0x01, 0x00, 0xB2, 0x01, 0x07, 0xB3, 0x01, 0x02, 0xB4, 0x01, 0xDF, 0xB5, 0x01, 0x00,
        0xB6, 0x01, 0x00, 0xB7, 0x01, 0x00, 0xB8, 0x01, 0x38, 0xB9, 0x01, 0x00, 0xBA, 0x01, 0x09,
        0xBB, 0x01, 0x02, 0xBC, 0x01, 0xE1, 0xBD, 0x01, 0x00, 0xBE, 0x01, 0x00, 0xBF, 0x01, 0x00,
        0xC0, 0x01, 0x22, 0xC1, 0x01, 0xAA, 0xC2, 0x01, 0x65, 0xC3, 0x01, 0x74, 0xC4, 0x01, 0x47,
        0xC5, 0x01, 0x56, 0xC6, 0x01, 0x00, 0xC7, 0x01, 0x88, 0xC8, 0x01, 0x99, 0xC9, 0x01, 0x33,
        0xD0, 0x01, 0x11, 0xD1, 0x01, 0xAA, 0xD2, 0x01, 0x65, 0xD3, 0x01, 0x74, 0xD4, 0x01, 0x47,
        0xD5, 0x01, 0x56, 0xD6, 0x01, 0x00, 0xD7, 0x01, 0x88, 0xD8, 0x01, 0x99, 0xD9, 0x01, 0x33,
        0xF3, 0x01, 0x01, 0xF0, 0x01, 0x00, 0x21, 0x00, 0x11, 0x80, 0x78, 0x00, 0x29, 0x00,
    ];

    pub(crate) static NEW: &[u8] = &[
        0xF0, 0x01, 0x28, 0xF2, 0x01, 0x28, 0x73, 0x01, 0xF0, 0x7C, 0x01, 0xD1, 0x83, 0x01, 0xE0,
        0x84, 0x01, 0x61, 0xF2, 0x01, 0x82, 0xF0, 0x01, 0x00, 0xF0, 0x01, 0x01, 0xF1, 0x01, 0x01,
        0xB0, 0x01, 0x56, 0xB1, 0x01, 0x4D, 0xB2, 0x01, 0x24, 0xB4, 0x01, 0x87, 0xB5, 0x01, 0x44,
        0xB6, 0x01, 0x8B, 0xB7, 0x01, 0x40, 0xB8, 0x01, 0x86, 0xBA, 0x01, 0x00, 0xBB, 0x01, 0x08,
        0xBC, 0x01, 0x08, 0xBD, 0x01, 0x00, 0xC0, 0x01, 0x80, 0xC1, 0x01, 0x10, 0xC2, 0x01, 0x37,
        0xC3, 0x01, 0x80, 0xC4, 0x01, 0x10, 0xC5, 0x01, 0x37, 0xC6, 0x01, 0xA9, 0xC7, 0x01, 0x41,
        0xC8, 0x01, 0x01, 0xC9, 0x01, 0xA9, 0xCA, 0x01, 0x41, 0xCB, 0x01, 0x01, 0xD0, 0x01, 0x91,
        0xD1, 0x01, 0x68, 0xD2, 0x01, 0x68, 0xF5, 0x02, 0x00, 0xA5, 0xDD, 0x01, 0x4F, 0xDE, 0x01,
        0x4F, 0xF1, 0x01, 0x10, 0xF0, 0x01, 0x00, 0xF0, 0x01, 0x02, 0xE0, 0x0E, 0xF0, 0x0A, 0x10,
        0x09, 0x09, 0x36, 0x35, 0x33, 0x4A, 0x29, 0x15, 0x15, 0x2E, 0x34, 0xE1, 0x0E, 0xF0, 0x0A,
        0x0F, 0x08, 0x08, 0x05, 0x34, 0x33, 0x4A, 0x39, 0x15, 0x15, 0x2D, 0x33, 0xF0, 0x01, 0x10,
        0xF3, 0x01, 0x10, 0xE0, 0x01, 0x07, 0xE1, 0x01, 0x00, 0xE2, 0x01, 0x00, 0xE3, 0x01, 0x00,
        0xE4, 0x01, 0xE0, 0xE5, 0x01, 0x06, 0xE6, 0x01, 0x21, 0xE7, 0x01, 0x01, 0xE8, 0x01, 0x05,
        0xE9, 0x01, 0x02, 0xEA, 0x01, 0xDA, 0xEB, 0x01, 0x00, 0xEC, 0x01, 0x00, 0xED, 0x01, 0x0F,
        0xEE, 0x01, 0x00, 0xEF, 0x01, 0x00, 0xF8, 0x01, 0x00, 0xF9, 0x01, 0x00, 0xFA, 0x01, 0x00,
        0xFB, 0x01, 0x00, 0xFC, 0x01, 0x00, 0xFD, 0x01, 0x00, 0xFE, 0x01, 0x00, 0xFF, 0x01, 0x00,
        0x60, 0x01, 0x40, 0x61, 0x01, 0x04, 0x62, 0x01, 0x00, 0x63, 0x01, 0x42, 0x64, 0x01, 0xD9,
        0x65, 0x01, 0x00, 0x66, 0x01, 0x00, 0x67, 0x01, 0x00, 0x68, 0x01, 0x00, 0x69, 0x01, 0x00,
        0x6A, 0x01, 0x00, 0x6B, 0x01, 0x00, 0x70, 0x01, 0x40, 0x71, 0x01, 0x03, 0x72, 0x01, 0x00,
        0x73, 0x01, 0x42, 0x74, 0x01, 0xD8, 0x75, 0x01, 0x00, 0x76, 0x01, 0x00, 0x77, 0x01, 0x00,
        0x78, 0x01, 0x00, 0x79, 0x01, 0x00, 0x7A, 0x01, 0x00, 0x7B, 0x01, 0x00, 0x80, 0x01, 0x48,
        0x81, 0x01, 0x00, 0x82, 0x01, 0x06, 0x83, 0x01, 0x02, 0x84, 0x01, 0xD6, 0x85, 0x01, 0x04,
        0x86, 0x01, 0x00, 0x87, 0x01, 0x00, 0x88, 0x01, 0x48, 0x89, 0x01, 0x00, 0x8A, 0x01, 0x08,
        0x8B, 0x01, 0x02, 0x8C, 0x01, 0xD8, 0x8D, 0x01, 0x04, 0x8E, 0x01, 0x00, 0x8F, 0x01, 0x00,
        0x90, 0x01, 0x48, 0x91, 0x01, 0x00, 0x92, 0x01, 0x0A, 0x93, 0x01, 0x02, 0x94, 0x01, 0xDA,
        0x95, 0x01, 0x04, 0x96, 0x01, 0x00, 0x97, 0x01, 0x00, 0x98, 0x01, 0x48, 0x99, 0x01, 0x00,
        0x9A, 0x01, 0x0C, 0x9B, 0x01, 0x02, 0x9C, 0x01, 0xDC, 0x9D, 0x01, 0x04, 0x9E, 0x01, 0x00,
        0x9F, 0x01, 0x00, 0xA0, 0x01, 0x48, 0xA1, 0x01, 0x00, 0xA2, 0x01, 0x05, 0xA3, 0x01, 0x02,
        0xA4, 0x01, 0xD5, 0xA5, 0x01, 0x04, 0xA6, 0x01, 0x00, 0xA7, 0x01, 0x00, 0xA8, 0x01, 0x48,
        0xA9, 0x01, 0x00, 0xAA, 0x01, 0x07, 0xAB, 0x01, 0x02, 0xAC, 0x01, 0xD7, 0xAD, 0x01, 0x04,
        0xAE, 0x01, 0x00, 0xAF, 0x01, 0x00, 0xB0, 0x01, 0x48, 0xB1, 0x01, 0x00, 0xB2, 0x01, 0x09,
        0xB3, 0x01, 0x02, 0xB4, 0x01, 0xD9, 0xB5, 0x01, 0x04, 0xB6, 0x01, 0x00, 0xB7, 0x01, 0x00,
        0xB8, 0x01, 0x48, 0xB9, 0x01, 0x00, 0xBA, 0x01, 0x0B, 0xBB, 0x01, 0x02, 0xBC, 0x01, 0xDB,
        0xBD, 0x01, 0x04, 0xBE, 0x01, 0x00, 0xBF, 0x01, 0x00, 0xC0, 0x01, 0x10, 0xC1, 0x01, 0x47,
        0xC2, 0x01, 0x56, 0xC3, 0x01, 0x65, 0xC4, 0x01, 0x74, 0xC5, 0x01, 0x88, 0xC6, 0x01, 0x99,
        0xC7, 0x01, 0x01, 0xC8, 0x01, 0xBB, 0xC9, 0x01, 0xAA, 0xD0, 0x01, 0x10, 0xD1, 0x01, 0x47,
        0xD2, 0x01, 0x56, 0xD3, 0x01, 0x65, 0xD4, 0x01, 0x74, 0xD5, 0x01, 0x88, 0xD6, 0x01, 0x99,
        0xD7, 0x01, 0x01, 0xD8, 0x01, 0xBB, 0xD9, 0x01, 0xAA, 0xF3, 0x01, 0x01, 0xF0, 0x01, 0x00,
        0x21, 0x01, 0x00, 0x11, 0x81, 0x00, 0x78, 0x00, 0x29, 0x01, 0x00,
    ];
}

/// Direct `DrawTarget` path for `embedded-gui`'s buffered dirty
/// renderer: contiguous row runs are batched and pushed through the
/// same 0x2C window stream as [`St77916Display::write_rect`] (32 px
/// FIFO chunks, MSB-first). `write_rect` stays for the legacy
/// framebuffer path; the default `draw_iter` groups pixels into
/// `fill_contiguous` row runs, which is all this target needs.
impl St77916Display {
    fn write_run(&mut self, x: usize, y: usize, pixels: &[u16]) -> Result<(), esp_hal::spi::Error> {
        if pixels.is_empty() {
            return Ok(());
        }
        if let Err(error) = self.set_window(
            x as u16,
            y as u16,
            (x + pixels.len() - 1) as u16,
            y as u16,
        ) {
            self.cs.set_high();
            return Err(error);
        }
        self.cs.set_low();
        let command_result = self.spi.half_duplex_write(
            DataMode::SingleTwoDataLines,
            Command::None,
            Self::qspi_address(LCD_OPCODE_WRITE_COLOR, 0x2C, DataMode::SingleTwoDataLines),
            0,
            &[],
        );
        if let Err(error) = command_result {
            self.cs.set_high();
            return Err(error);
        }
        for chunk in pixels.chunks(PIXELS_PER_SPI_CHUNK) {
            let mut bytes = [0u8; SPI_CHUNK_BYTES];
            for (index, pixel) in chunk.iter().enumerate() {
                let raw = pixel.to_be_bytes();
                bytes[index * 2] = raw[0];
                bytes[index * 2 + 1] = raw[1];
            }
            if let Err(error) = self.spi.half_duplex_write(
                DataMode::Quad,
                Command::None,
                Address::None,
                0,
                &bytes[..chunk.len() * 2],
            ) {
                self.cs.set_high();
                return Err(error);
            }
        }
        self.cs.set_high();
        Ok(())
    }
}

impl embedded_graphics_core::geometry::Dimensions for St77916Display {
    fn bounding_box(
        &self,
    ) -> embedded_graphics_core::primitives::Rectangle {
        embedded_graphics_core::primitives::Rectangle::new(
            embedded_graphics_core::geometry::Point::new(0, 0),
            embedded_graphics_core::geometry::Size::new(
                LCD_WIDTH as u32,
                LCD_HEIGHT as u32,
            ),
        )
    }
}

impl embedded_graphics_core::draw_target::DrawTarget for St77916Display {
    type Color = embedded_graphics_core::pixelcolor::Rgb565;
    type Error = esp_hal::spi::Error;

    fn fill_contiguous<I>(
        &mut self,
        target: &embedded_graphics_core::primitives::Rectangle,
        colors: I,
    ) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Self::Color>,
    {
        use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};

        let left = target.top_left.x;
        let top = target.top_left.y;
        let right = left + target.size.width as i32 - 1;
        let mut run = [0u16; LCD_WIDTH];
        let mut run_len = 0usize;
        let mut run_x = left;
        let mut run_y = top;
        let mut expect_x = left;
        let mut expect_y = top;
        for color in colors {
            if expect_x > right {
                expect_x = left;
                expect_y += 1;
            }
            if run_len > 0 && (expect_x != run_x + run_len as i32 || expect_y != run_y) {
                self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
                run_len = 0;
            }
            if run_len == 0 {
                run_x = expect_x;
                run_y = expect_y;
            }
            run[run_len] = RawU16::from(color).into_inner();
            run_len += 1;
            if run_len == LCD_WIDTH {
                self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
                run_len = 0;
            }
            expect_x += 1;
        }
        if run_len > 0 {
            self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
        }
        Ok(())
    }
    fn draw_iter<I>(
        &mut self,
        pixels: I,
    ) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = embedded_graphics_core::Pixel<Self::Color>>,
    {
        use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};

        let mut run = [0u16; LCD_WIDTH];
        let mut run_len = 0usize;
        let mut run_x = 0i32;
        let mut run_y = 0i32;
        for px in pixels {
            if run_len > 0 && (px.0.y != run_y || px.0.x != run_x + run_len as i32) {
                self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
                run_len = 0;
            }
            if run_len == 0 {
                run_x = px.0.x;
                run_y = px.0.y;
            }
            run[run_len] = RawU16::from(px.1).into_inner();
            run_len += 1;
            if run_len == LCD_WIDTH {
                self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
                run_len = 0;
            }
        }
        if run_len > 0 {
            self.write_run(run_x as usize, run_y as usize, &run[..run_len])?;
        }
        Ok(())
    }
}
