//! Board-level bring-up for the ESP32-S3-Touch-LCD-1.85C.
//!
//! Hardware dependencies (this module is the ONLY place in the firmware
//! that selects pins by number; every other module receives already-picked
//! peripheral/pin tokens):
//! - ST77916 LCD QSPI: CS=GPIO21, SCK=GPIO40, SDA0..3=GPIO46/45/42/41
//!   (TE=GPIO18 intentionally unused — esp_slint's display driver has no
//!   TE at all; a 1 Hz dashboard needs no tearing-effect sync).
//! - CST816S touch: I2C0 on GPIO10 (SCL) / GPIO11 (SDA) at 0x15,
//!   TP_INT=GPIO4, TP_RST=TCA9554 EXIO_PIN1.
//! - TCA9554PWR expander at 0x20: EXIO_PIN2 = LCD reset, EXIO_PIN1 = touch
//!   reset (shared I2C0 bus, used only during boot sequencing here).
//! - Backlight PWM: LEDC LowSpeed ch0 on GPIO5.
//! - PSRAM: octal PSRAM behind `peripherals.PSRAM`.
//!
//! Porting notes (migration): pin numbers, the TCA9554 reset sequencing
//! and heap registration order live here and nowhere else. To move to
//! another board (same controllers), change the field selections in
//! [`init`] and the inline `tca9554` module; `display`/`touch`/`backlight`
//! are generic over pin traits and need no edits. Swapping a panel or
//! touch *controller* additionally touches `surface.rs`: the concrete
//! driver fields on `BoardSurface` (`display`/`touch`/`backlight`), the
//! `BoardSurface::new` constructor, and the `flush`/`poll_event` call
//! sites that invoke those drivers — there is deliberately no trait
//! seam between surface and drivers (concrete-per-target).
//!
//! Size/flash change checklist (a different-size panel or flash part):
//! `display::LCD_WIDTH`/`LCD_HEIGHT` is the single geometry source —
//! `surface` PHYS_*/FB_LEN and `touch::TOUCH_WIDTH`/`TOUCH_HEIGHT`
//! derive from it, so change it there and grep for leftover literals
//! (incl. the desktop smoke target's mirrored `SdlSurface` size, which
//! carries a mirror-comment). For flash, update [`FLASH_TOTAL_BYTES`]
//! here and the `--flash-size` runner string in
//! `targets/esp32s3/.cargo/config.toml`.
//!
//! Heap order is deliberately INTERNAL-FIRST, then PSRAM (plan §4.6a):
//! esp_slint registers PSRAM first to reserve internal DRAM for WiFi/BLE
//! DMA (`esp_slint/bsp/src/board/mod.rs:31-34`); this build has no radio,
//! so internal-first makes the HEAP metric measure real app allocations
//! and lands early atomic-bearing allocations in DRAM. The 259,200 B
//! framebuffer still lands in PSRAM by size (first-fit) with a boot
//! assert in `surface`.
//!
//! Logging: esp_slint's bsp crate provides `esp_info!`/`esp_warn!` via
//! `#[macro_export]` (`esp_slint/bsp/src/logging.rs:33-45`); this binary
//! crate has no such macros, so these modules call
//! `esp_println::println!` directly — the same emit path the esp_slint
//! macros wrap (`logging.rs:10`), with the same `[LEVEL][module]` shape.

use esp_hal::{
    delay::Delay,
    i2c::master::{Config as I2cConfig, I2c},
    peripherals::Peripherals,
    ram,
    time::Rate,
};

use crate::{backlight::Backlight, display, surface::BoardSurface, touch::Cst816Touch};
use mirui::prelude::plugin::Plugin;
use mirui::prelude::*;

/// Flash total: the board's W25Q128 holds 16 MiB (plan §4.5). Single
/// home for this board fact — `monitor` imports it for `flash_usage`
/// and firmware `main` seeds the initial snapshot from it.
pub const FLASH_TOTAL_BYTES: u32 = 16 * 1024 * 1024;

/// Everything [`init`] built, handed to firmware `main` (wave 2 wiring).
pub struct BoardPeripherals {
    /// Fully constructed Tier-2 mirui surface (display + touch +
    /// backlight + double PSRAM framebuffers). Pass to `App::builder`.
    pub surface: BoardSurface,
    /// Internal-heap free bytes captured immediately after BOTH heap
    /// registrations and BEFORE any framebuffer allocation (plan Step 3
    /// capture point) — the sampler's `heap_internal_total` source.
    pub heap_internal_total: u32,
    /// PSRAM-heap free bytes captured at the same instant (pre-framebuffer,
    /// so the framebuffers count as PSRAM-used thereafter) — the sampler's
    /// `psram_total` source.
    pub psram_total: u32,
}

/// Monotonic uptime in nanoseconds for mirui's clock hook
/// (`mirui::core::time::set_clock`); see plan Step 3 `clock.rs`:
/// `Instant::now().duration_since_epoch().as_micros() * 1000`
/// (esp-hal `time.rs:288`, `:488` — there is no `as_nanos` form).
pub fn board_uptime_ns() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros()
        * 1000
}

/// mirui clock wiring (plan Step 3 `clock.rs`): registers the board
/// uptime source with mirui's global clock hook and publishes a
/// `MonoClock` resource backed by it. `MonoClock::from_time_source()`
/// reads the registered source at construction.
///
/// **Inserts**
/// - resource: `MonoClock`
pub struct BoardClockPlugin;

impl<B, F> Plugin<B, F> for BoardClockPlugin
where
    B: Surface,
    F: mirui::app::RendererFactory<B>,
{
    fn build(&mut self, app: &mut App<B, F>) {
        mirui::core::time::set_clock(board_uptime_ns);
        app.add_resource(MonoClock::from_time_source());
    }
}

/// Diagnostic: aggregates FrameTimings phase averages every 30
/// operations and prints them (optimization research; remove after use).
#[derive(Default)]
pub struct PhaseLogPlugin {
    ops: u32,
    input_ns: u64,
    systems_ns: u64,
    layout_ns: u64,
    render_ns: u64,
    flush_ns: u64,
    seed_ns: u64,
    wall_ns: u64,
}

impl<B, F> Plugin<B, F> for PhaseLogPlugin
where
    B: Surface,
    F: mirui::app::RendererFactory<B>,
{
    fn build(&mut self, _app: &mut App<B, F>) {}
    fn on_timing(
        &mut self,
        _world: &mut mirui::ecs::World,
        sample: &mirui::ecs::TimingSample<'_>,
    ) {
        let phases = sample.phases;
        self.ops += 1;
        self.input_ns += phases.input_ns().unwrap_or(0);
        self.systems_ns += phases.systems_ns().unwrap_or(0);
        self.layout_ns += phases.layout_ns().unwrap_or(0);
        self.render_ns += phases.render_ns().unwrap_or(0);
        self.flush_ns += phases.flush_ns().unwrap_or(0);
        self.seed_ns += phases.seed_prev_ns().unwrap_or(0);
        self.wall_ns += sample.wall_ns.unwrap_or(0);
        if self.ops >= 30 {
            let n = u64::from(self.ops);
            esp_println::println!(
                "[PHASE] ops={} input={}us systems={}us layout={}us render={}us flush={}us seed={}us wall={}us",
                self.ops,
                self.input_ns / n / 1000,
                self.systems_ns / n / 1000,
                self.layout_ns / n / 1000,
                self.render_ns / n / 1000,
                self.flush_ns / n / 1000,
                self.seed_ns / n / 1000,
                self.wall_ns / n / 1000,
            );
            *self = Self::default();
        }
    }
}

/// One-time board bring-up, in dependency order:
/// internal heaps -> PSRAM heap -> capture totals -> `esp_rtos::start` ->
/// I2C0/TCA9554 + LCD reset -> backlight -> ST77916 panel -> touch reset
/// pulse -> CST816S -> surface (framebuffer allocation + asserts inside).
///
/// Call exactly once from firmware `main`, after `esp_hal::init` and after
/// the esp-println logger is installed, before building the mirui `App`.
/// `esp_rtos::start` is unconditional (plan §Step 3): it sets up the
/// scheduler + time driver; esp_slint's radio-feature gate
/// (`board/mod.rs:58-61`) is deliberately not copied — with no radio
/// features it would never call `start` and Embassy timers never fire.
pub fn init(peripherals: Peripherals) -> BoardPeripherals {
    esp_println::println!(
        "[INFO][{}] BOARD: initializing ESP32-S3 peripherals",
        module_path!()
    );

    // (1) Internal heaps FIRST (plan §4.6a deviation from esp_slint's
    // PSRAM-first order; see module docs).
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 36 * 1024);

    // (2) PSRAM heap (octal mode), mirroring esp_slint board/mod.rs:35-42.
    esp_alloc::psram_allocator!(
        peripherals.PSRAM,
        esp_hal::psram,
        esp_hal::psram::PsramConfig {
            mode: esp_hal::psram::PsramMode::OctalSpi,
            ram_frequency: esp_hal::psram::SpiRamFreq::Freq80m,
            ..Default::default()
        }
    );

    // (3) Capture totals NOW (pre-framebuffer) via free_caps — captured
    // values, never duplicated constants (plan Step 3, step 3).
    let heap_internal_total =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::Internal.into()) as u32;
    let psram_total =
        esp_alloc::HEAP.free_caps(esp_alloc::MemoryCapability::External.into()) as u32;
    esp_println::println!(
        "[INFO][{}] BOARD: heaps registered (internal-first), free_internal={} free_external={} bytes",
        module_path!(),
        heap_internal_total,
        psram_total
    );

    // (5) RTOS/time driver before any display/touch init (plan order).
    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    let sw_int =
        esp_hal::interrupt::software::SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_int.software_interrupt0);
    esp_println::println!("[INFO][{}] BOARD: Embassy RTOS started", module_path!());

    let delay = Delay::new();

    // I2C0 bus for TCA9554 (boot only) then CST816S (owned by touch after
    // the reset pulse). SCL=GPIO10, SDA=GPIO11 at 400 kHz — mirror
    // esp_slint display/mod.rs:67-73.
    let mut i2c = I2c::new(
        peripherals.I2C0,
        I2cConfig::default().with_frequency(Rate::from_khz(400)),
    )
    .unwrap()
    .with_sda(peripherals.GPIO11)
    .with_scl(peripherals.GPIO10);

    tca9554::configure(&mut i2c);

    // LCD reset via TCA9554 EXIO_PIN2 — mirror esp_slint display/mod.rs:78-81.
    delay.delay_millis(10);
    tca9554::write_output(&mut i2c, tca9554::LCD_RESET_BIT);
    delay.delay_millis(50);

    // Backlight PWM (pin selected here; LEDC sequencing in `backlight`).
    // Must run after heap registration: backlight leaks its LEDC timer
    // through the heap (see backlight.rs module docs).
    let backlight = Backlight::init(peripherals.LEDC, peripherals.GPIO5);

    // ST77916 QSPI panel (pins selected here; protocol in `display`).
    let display = display::init(
        peripherals.SPI2,
        peripherals.DMA_CH1,
        peripherals.GPIO40,
        peripherals.GPIO46,
        peripherals.GPIO45,
        peripherals.GPIO42,
        peripherals.GPIO41,
        peripherals.GPIO21,
    )
    .expect("DISPLAY: ST77916 panel initialization failed");
    esp_println::println!(
        "[INFO][{}] BOARD: ST77916 panel initialized",
        module_path!()
    );

    // Touch reset pulse on EXIO_PIN1 while keeping LCD reset released,
    // then hand the I2C bus to the touch driver — mirror esp_slint
    // display/mod.rs:133-141.
    tca9554::write_output(&mut i2c, tca9554::LCD_RESET_BIT);
    delay.delay_millis(10);
    tca9554::write_output(&mut i2c, tca9554::LCD_RESET_BIT | tca9554::TOUCH_RESET_BIT);
    delay.delay_millis(50);

    let touch = Cst816Touch::new(i2c, peripherals.GPIO4)
        .expect("TOUCH: CST816S identification/init failed");
    esp_println::println!(
        "[INFO][{}] BOARD: CST816S touch initialized",
        module_path!()
    );

    // Surface construction allocates + asserts the PSRAM framebuffer
    // (plan Option A1, §4.6f) — after the totals capture above.
    let surface = BoardSurface::new(display, touch, backlight);

    BoardPeripherals {
        surface,
        heap_internal_total,
        psram_total,
    }
}

/// TCA9554PWR I2C GPIO expander used for board reset lines.
/// Ported verbatim from `esp_slint/bsp/src/drivers/tca9554.rs` (sole
/// deviation: `esp_println::println!` instead of the bsp `esp_info!`).
mod tca9554 {
    use esp_hal::{i2c::master::I2c, Blocking};

    pub const ADDRESS: u8 = 0x20;
    pub const LCD_RESET_BIT: u8 = 1 << 1;
    pub const TOUCH_RESET_BIT: u8 = 1 << 0;

    const OUTPUT_REG: u8 = 0x01;
    const CONFIG_REG: u8 = 0x03;

    pub fn configure(i2c: &mut I2c<'_, Blocking>) {
        i2c.write(ADDRESS, &[CONFIG_REG, 0x00]).unwrap();
        i2c.write(ADDRESS, &[OUTPUT_REG, 0x00]).unwrap();
        esp_println::println!(
            "[INFO][{}] GPIO: TCA9554 configured at address 0x{:02X}",
            module_path!(),
            ADDRESS
        );
    }

    pub fn write_output(i2c: &mut I2c<'_, Blocking>, value: u8) {
        i2c.write(ADDRESS, &[OUTPUT_REG, value]).unwrap();
        esp_println::println!(
            "[DEBUG][{}] GPIO: TCA9554 output set to 0x{:02X}",
            module_path!(),
            value
        );
    }
}
