//! LEDC PWM backlight driver (GPIO assigned in `board.rs`).
//!
//! Hardware dependencies: one LEDC LowSpeed timer (Timer0) + channel
//! (Channel0) driving the panel backlight pin, 5 kHz / 13-bit duty
//! (mirrors esp_slint `display/mod.rs:97-122`, the Waveshare demo's
//! `Backlight_Init()`).
//!
//! Porting notes (migration): pin selection lives in `board.rs`; this
//! module is pin-generic (`impl PeripheralOutput`) and owns only the
//! LEDC timer/channel sequencing and the 100/50/20 tier cycle. The
//! surface calls [`Backlight::cycle`] on the touch-release edge.
//!
//! Initial duty is 100 % (esp_slint's hardware-init default is 70 %,
//! `display/mod.rs:118` — deliberately overridden here per plan so the
//! first tap predictably goes 100 % -> 50 %).
//!
//! Lifetime note: esp-hal's `ledc::Channel` stores
//! `timer: Option<&'a dyn TimerIFace<S>>`, so the timer must outlive the
//! channel. esp_slint solves this with two `static_cell::StaticCell`s
//! (`display/mod.rs:29-30,120-122`); this firmware's dependency set (plan
//! Step 1) has no `static_cell`, so [`Backlight::init`] instead
//! `Box::leak`s the (small) timer struct after heap registration — which
//! is why `board::init` registers heaps before constructing the
//! backlight. The leaked timer lives for the process lifetime, exactly
//! like the StaticCell statics.

use esp_hal::{
    gpio::{interconnect::PeripheralOutput, DriveMode},
    ledc::{
        channel::{self, ChannelIFace},
        timer::{self, TimerIFace},
        LSGlobalClkSource, Ledc, LowSpeed,
    },
    peripherals::LEDC,
    time::Rate,
};

/// Brightness tiers cycled by [`Backlight::cycle`]: 100 % -> 50 % -> 20 %.
pub const TIERS: [u8; 3] = [100, 50, 20];

/// Backlight PWM owner. Construct once via [`Backlight::init`] (the pin
/// is selected in `board.rs`); owned by the surface thereafter.
pub struct Backlight<'d> {
    channel: channel::Channel<'d, LowSpeed>,
    /// Index into [`TIERS`]; 0 == 100 %.
    tier: u8,
}

impl<'d> Backlight<'d> {
    /// Enables the LEDC slow clock, configures Timer0 (5 kHz, 13-bit,
    /// APB clock) + Channel0 on `pin` at 100 % duty, tier 0.
    ///
    /// Mirrors esp_slint `display/mod.rs:98-122` (minus the 70 % default,
    /// see module docs). Must be called after heap registration (the LEDC
    /// timer is heap-leaked; see module docs). Configure failures panic,
    /// mirroring esp_slint's `unwrap()`s at boot time.
    pub fn init(ledc: LEDC<'static>, pin: impl PeripheralOutput<'static>) -> Backlight<'static> {
        // Enable the LEDC peripheral clock, then forget the Ledc handle:
        // Timer/Channel operate on the static register block directly
        // (esp_slint display/mod.rs:99-106).
        let mut ledc = Ledc::new(ledc);
        ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
        core::mem::forget(ledc);

        let mut timer = timer::Timer::new(LEDC::regs(), timer::Number::Timer0);
        timer
            .configure(timer::config::Config {
                duty: timer::config::Duty::Duty13Bit,
                clock_source: timer::LSClockSource::APBClk,
                frequency: Rate::from_khz(5),
            })
            .expect("BACKLIGHT: LEDC timer configure failed");
        // Leak so `&'static dyn TimerIFace` can live inside the channel
        // for the process lifetime (see module docs).
        let timer_ref: &'static mut timer::Timer<'static, LowSpeed> =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(timer));

        let mut channel = channel::Channel::new(channel::Number::Channel0, pin);
        channel
            .configure(channel::config::Config {
                timer: timer_ref,
                duty_pct: TIERS[0],
                drive_mode: DriveMode::PushPull,
            })
            .expect("BACKLIGHT: LEDC channel configure failed");

        esp_println::println!(
            "[INFO][{}] BACKLIGHT: duty {}% (init, LEDC 5kHz/13bit)",
            module_path!(),
            TIERS[0]
        );

        Backlight { channel, tier: 0 }
    }

    /// Applies `pct` (clamped to 100) as the PWM duty and logs exactly one
    /// duty line. Mirrors esp_slint `set_brightness`
    /// (`display/mod.rs:304-309`) in logging the requested duty, but a
    /// failed `set_duty` is logged distinctly as WARN rather than as a
    /// successful duty line — a failed duty write at runtime is not
    /// fatal to the UI loop (no panic/retry), but the log must not claim
    /// a duty that was not applied.
    pub fn set_duty(&mut self, pct: u8) {
        let pct = pct.min(100);
        match self.channel.set_duty(pct) {
            Ok(()) => esp_println::println!(
                "[INFO][{}] BACKLIGHT: duty {}% (LEDC 5kHz/13bit)",
                module_path!(),
                pct
            ),
            Err(e) => esp_println::println!(
                "[WARN][{}] BACKLIGHT: set_duty {}% FAILED: {:?} (requested duty not applied)",
                module_path!(),
                pct,
                e
            ),
        }
    }

    /// Advances to the next tier (100 % -> 50 % -> 20 % -> 100 %), applies
    /// it via [`Backlight::set_duty`] (one duty log line per cycle), and
    /// returns the new percentage. Called by the surface on the
    /// touch-release (PointerUp) edge.
    pub fn cycle(&mut self) -> u8 {
        self.tier = (self.tier + 1) % TIERS.len() as u8;
        let pct = TIERS[self.tier as usize];
        self.set_duty(pct);
        pct
    }
}
