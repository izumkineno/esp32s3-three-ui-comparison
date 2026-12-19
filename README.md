# wsesp32-rs

ESP32-S3 (Waveshare ESP32-S3-Touch-LCD-1.85C) system-resource-monitor
demo built on [mirui](https://mirui.rs): one shared, HAL-free UI crate
(`app/`) driven by a firmware target (`targets/esp32s3/`) and a desktop
SDL smoke target (`targets/desktop/`). The screen shows CPU0/CPU1,
HEAP, PSRAM, FLASH and UPTIME, refreshed once per second from the same
snapshot that is logged to serial as one `MON ...` line.

The `mirui` checkout is a sibling of this repo (`../mirui`, i.e.
`E:/Code/ESP32/mirui` on this machine); the single
`[workspace.dependencies]` entry in the root `Cargo.toml` is the only
place that path is named.

Three decoupled UI backends share the same board bring-up, sampler and
screen content: the original `mirui` UI (`app/` + `targets/esp32s3/`),
the Slint twin (`app-slint/` + `targets/esp32s3-slint/`), and an
`embedded-graphics` UI (`app-eg/` + `targets/esp32s3-eg/`). All three
boot straight into the looping image test page (six 225×225 frames at
absolute `(67, 39)` with a `1/6`..`6/6` frame-number badge at `(71, 43)`);
the left bottom button cycles bar → ring →
complex → image → bar test pages and the right button switches to the
dashboard (or back to the test pages). Measured image-page results:
[docs/three-ui-image-benchmark.md](docs/three-ui-image-benchmark.md);
cross-framework comparison and selection report:
[docs/three-ui-framework-comparison-report.md](docs/three-ui-framework-comparison-report.md).

## Build commands (verbatim)

Host check (app + desktop; desktop is check-only here — linking needs
SDL2):

```
cargo check -p wsesp32-app -p wsesp32-desktop
```

App unit tests:

```
cargo test -p wsesp32-app
cargo test -p wsesp32-app-slint
cargo test -p wsesp32-app-eg
```

Firmware build — **must** run inside the target directory, because
`targets/esp32s3/.cargo/config.toml` selects the Xtensa target and the
`espflash` runner. A root-level `cargo build` targets the host and
fails cryptically for the esp32s3 workspace member:

```
cd targets/esp32s3 && cargo build
cd targets/esp32s3-slint && cargo build
cd targets/esp32s3-eg && cargo build
```

Switch between the three firmwares on COM3 with
`scripts/flash-switch.ps1 mirui|slint|eg`.

Formatting gate:

```
cargo fmt --all -- --check
```

## Module map

| Path | What |
| --- | --- |
| `app/src/lib.rs`, `model.rs`, `ui.rs` | Shared UI: `#![no_std]`, depends only on mirui, no HAL/Embassy types. `MonitorSnapshot` (plain `Copy`) is the single truth for screen and serial; `install` composes the dashboard, registers the paint-only image-frame view (`FrameArt`, 1:1 `DrawCommand::Blit` plus the `1/6..6/6` badge drawn as 5×7 bitmap `Fill` runs so label updates never trigger text layout), and boot-loads the six raw frames into a PSRAM `FrameCache` resource for PSRAM-to-PSRAM RGB565Swapped blits. |
| `assets/frames_225_rgb565be.bin` | Six preconverted 225×225 RGB565 big-endian frames (`frames_225/frame_01..06.png`, 607,500 B) looped on the image test page. mirui and embedded-graphics embed this raw file and boot-load it into PSRAM (607,500 B; `FrameCache`); Slint embeds the six PNGs at build time as static RGB8 `@image-url` textures in flash. |
| `app-slint/src/lib.rs`, `app-slint/ui/dashboard.slint` | Decoupled Slint twin UI: own `MonitorData`, `apply`, dashboard + bar/ring/complex/image test pages, one persistent `Image` whose source selects one of six compile-time static frames in flash (zero heap) plus a persistent `Rectangle`+`Text` `1/6..6/6` badge overlay; host-rendered integration test at `app-slint/tests/frame_page.rs`; firmware target `targets/esp32s3-slint/`. |
| `app-eg/src/lib.rs` | Decoupled `embedded-graphics` UI: owns `MonitorData`/`Scene`/dirty rects, renders dashboard and bar/ring/complex FPS pages into an RGB565 framebuffer, and blits the image page directly into the framebuffer (row copies from a boot-loaded PSRAM `FrameCache`, with the flashed RGB565BE asset as fallback) plus the `1/6..6/6` `FONT_8X13` badge on `IMAGE_RECT` dirty updates; exposes button hit-testing. |
| `targets/esp32s3-eg/src/main.rs` | ESP32-S3 firmware for the `embedded-graphics` UI: same board/sampler/MON log, one PSRAM RGB565 framebuffer flushed as dirty rectangles over the ST77916 QSPI panel. |
| `targets/esp32s3-slint/src/main.rs` | ESP32-S3 Slint firmware: same board/sampler/MON log, row-buffer software renderer directly into `display::write_line` (no framebuffer). |
| `targets/esp32s3/src/main.rs` | Firmware boot + `try_step` loop; panic handler; sampler spawn (same executor). |
| `targets/esp32s3/src/board.rs` | Board bring-up: **only** place that selects pins by number; internal-first heaps then PSRAM, totals captured pre-framebuffer, `esp_rtos::start`, `BoardClockPlugin`, `board::FLASH_TOTAL_BYTES`, TCA9554 reset sequencing. Carries the size/flash change checklist. |
| `targets/esp32s3/src/display.rs` | ST77916 QSPI driver; `LCD_WIDTH`/`LCD_HEIGHT` are the single geometry source. ≤64 B `half_duplex_write` chunks, CS raised before any error propagates. |
| `targets/esp32s3/src/touch.rs` | CST816S I2C touch; wire protocol + `map_touch_sample` mirui edge. `TOUCH_WIDTH`/`TOUCH_HEIGHT` derive from `display::LCD_*`. |
| `targets/esp32s3/src/backlight.rs` | LEDC PWM backlight, 100/50/20 % tier cycle. |
| `targets/esp32s3/src/surface.rs` | Tier-2 mirui surface: double PSRAM framebuffers, `poll_event` reset-on-`None` read-once-per-drain machine, `FLUSH_MS`/`FLUSH_ERR` instrumentation. Owns the concrete drivers (see migration B). PointerUp→backlight-cycle and round-panel safe-area insets are firmware-target policy here, not `app/` behaviour. |
| `targets/esp32s3/src/monitor.rs` | 1 s sampler + CPU% bookkeeping; `DEBUG_FORCE_BUSY` load knob lives here. |
| `targets/desktop/src/main.rs` | Desktop SDL smoke target: same `install`, fake sampler thread; window size mirrors firmware geometry (commented). |

## Metric definitions

- **CPU% (`core0_pct`)**: executor busy-fraction over the trailing 1 s
  window — busy µs from non-`Idle` `try_step` execution (main loop)
  plus sampler-body execution (excluding its deadline await), divided
  by wall µs. Definitional consequence: `Idle`-step poll cost is
  excluded, so the baseline reads low; the verification gate is
  relative (≥ +20 points under the named inducing load
  `monitor::DEBUG_FORCE_BUSY`, which busy-spins 400 ms per sampler
  tick and ships `false`).
- **CPU1 (`core1_pct`)**: 0 by structural definition, not a
  placeholder — `esp_rtos::start` pins the main task to core0 and
  nothing here schedules work on core1.
- **HEAP / PSRAM**: totals are captured in `board::init` immediately
  after heap registration and *before* any framebuffer allocation
  (internal heap registered first, then PSRAM); used = total −
  `free_caps`. The two 259,200 B framebuffers therefore count as
  PSRAM-used, with a boot-time drop-band assert in `surface`.
- **FLASH**: total is 16 MiB (`board::FLASH_TOTAL_BYTES` in
  `board.rs`, the board's W25Q128). Used reports **0** — the plan §4.5
  honest branch: the spike-gated used-bytes sources (linker extent
  symbol proven against the built `.bin`, or app-partition capacity)
  are not yet proven, and partition capacity must never be silently
  labelled as bytes used. The screen therefore shows `0/16384 KiB`
  until a spike lands; this is documented behaviour, not a bug.
- **UPTIME**: `h:mm:ss` from `board::board_uptime_ns`.
- **Same-source guarantee**: each tick builds one `MonitorSnapshot`,
  publishes it via `handle.update(&snapshot)`, then logs the same
  fields as the serial `MON ...` line.

## Migration scenarios

- **A. Same ESP32-S3 chip, same controllers, different board/pins** —
  touch `targets/esp32s3/src/board.rs` only (pins, heap sizes, PSRAM
  mode, reset sequencing). If panel size or flash part also differ,
  follow the size/flash checklist in the `board.rs` header
  (`display::LCD_*` is the geometry source; update
  `board::FLASH_TOTAL_BYTES` and the `--flash-size` runner string in
  `targets/esp32s3/.cargo/config.toml`; mirror the desktop window
  size). `app/` untouched.
- **B. Same chip, different panel/touch controller** — `board.rs`
  (construction/reset), the driver file (`display.rs`/`touch.rs`),
  and `surface.rs`: the concrete driver fields on `BoardSurface`,
  the `BoardSurface::new` constructor, and the `flush`/`poll_event`
  call sites. (`backlight.rs` only if the backlight is not LEDC.)
  There is deliberately no trait seam between surface and drivers —
  concrete-per-target. `app/`, `monitor.rs` and the main loop are
  untouched.
- **C. Other MCU/chip** — new target crate cloned from the
  `targets/esp32s3/` structure (board/display/surface/backlight-
  equivalent/monitor/main + Cargo/`.cargo`/`build.rs`), rewritten
  per-driver; an other-MCU port rewrites
  `monitor::build_snapshot` wholesale (its providers are chip-level).
  Reusable as-is: all of `app/` plus the `map_touch_sample`
  semantics. Desktop target unchanged.

## Hardware gates still owed

Compile gates (host check/test, Xtensa build, fmt) pass; nothing has
been flashed for this stage, so the hardware gates remain open and
must pass on real silicon before final acceptance:

- **V2** colour-bar / byte-order check (MADCTL BGR vs
  `RGB565Swapped`<->`RGB565` fallbacks documented in `display.rs`).
- **V3** MON cadence + same-source check: ≥60 s of `espflash --monitor`
  output matching the screen within one tick, incl. the
  `DEBUG_FORCE_BUSY` baseline-vs-load CPU procedure (core0 ≥ +20
  points, core1 stays 0).
- **V4/V5** tap interaction: PointerUp cycles backlight
  100 %→50 %→20 % with one duty log line per tap (first tap included).
- **V6** soak/tearing: ≥10 min run without stall or visible tearing
  (1 Hz dashboard; TE pin intentionally unused).

Flashing uses the runner configured in
`targets/esp32s3/.cargo/config.toml` (`espflash flash --monitor
--flash-size 16mb`); do not change the flash size there without also
updating `board::FLASH_TOTAL_BYTES` (see checklist above).
