# ESP32-S3 Five-Firmware UI Comparison

One board — Waveshare ESP32-S3-Touch-LCD-1.85C (ESP32-S3R8, ST77916
360×360 QSPI panel, CST816S touch) — running a system-resource-monitor
demo (CPU0/CPU1, HEAP, PSRAM, FLASH, UPTIME, 1 Hz from one
`MonitorSnapshot`, also logged to serial as one `MON ...` line),
implemented in **four UI frameworks and five firmware forms**:

| Firmware form | Stack | UI crate(s) | Target |
| --- | --- | --- | --- |
| mirui-retained | mirui (retained tree app) | `app/` | `targets/esp32s3/` |
| mirui-core | mirui (core-only, single paint view) | `app-mirui-core/` | `targets/esp32s3-mirui-core/` |
| Slint | Slint software renderer | `app-slint/` | `targets/esp32s3-slint/` |
| eg | embedded-graphics | `app-eg/` | `targets/esp32s3-eg/` |
| LVGL | LVGL 9.5 via oxivgl 0.9.2 | — (in-target `src/ui.rs`) | `targets/esp32s3-lvgl/` |

Extra targets: `targets/esp32s3-egui/` (embedded-gui twin, not
in the five-firmware chart), `targets/esp32s3-mini/` (minimal mirui
shell), `targets/desktop/` (host SDL smoke, check-only without SDL2).

All firmware forms share the same board bring-up and sampler where
applicable, and the same four test pages — BAR (progress bar + big
digits), RING (rotating lit segment; arc form on mirui/LVGL, 48-dot
form on Slint/eg), COMPLEX (header + spark bars + metric rows + 16
tiles), IMAGE (six 225×225 frames looping with a `1/6`..`6/6` badge) —
inside a 256×230 frame at (52, 37), driven by the same ~1.6 s
sawtooth animation. Page cycling and boot page differ per target
(touch release edge cycles pages; `boot-bar|ring|complex|image[|dashboard]`
features select the boot page). The comparison is between
implementations and flush strategies, not the same page re-skinned.

This repository is a public snapshot of the `wsesp32-rs` development
tree at the five-firmware final-data point. Measurement write-ups
live in [`docs/`](docs/index.md) (start at `docs/index.md`); the blog
series (Chinese) covers the same ground:

- [ESP32-S3 四种 UI 框架、五种固件形态帧性能系统总结](https://izumkineno.github.io/my-blog/posts/esp32s3-five-firmware-frame-performance/) — five-firmware summary, timing calibres, attribution
- [ESP32-S3 三套 Rust UI 固件上板测试记录](https://izumkineno.github.io/my-blog/posts/esp32s3-three-ui-benchmark/) — three-stack baseline
- [ESP32-S3 四套 Rust UI 固件 bar 页帧率优化复盘](https://izumkineno.github.io/my-blog/posts/esp32s3-ui-bar-fps-optimization/) — pacing recipe
- [ESP32-S3 帧优化一日复盘](https://izumkineno.github.io/my-blog/posts/esp32s3-iram-optimization-2026-12-20/) — IRAM tiers
- [给 AI 足够上下文，能把 Slint 搬到 ESP32 上吗？](https://izumkineno.github.io/my-blog/posts/ai-context-esp32-slint/) — Slint bring-up

The `mirui` checkout is a sibling of this repo (`../mirui`, i.e.
`E:/Code/ESP32/mirui` on the author's machine); the single
`[workspace.dependencies]` entry in the root `Cargo.toml` is the only
place that path is named. Clone mirui next to this repo before
building the mirui targets.

## Measured four-page results (final values, ms)

Calibres differ per column: mirui-core = host-timestamped presented
interval (incl. 1 Hz refresh), mirui-retained = diag wall clock,
Slint/eg/LVGL = device frame period. Cross-stack ratios are
order-of-magnitude only; same-calibre before/after ratios are the
valid comparisons. Slint/eg COMPLEX/IMAGE carry `*`: historical
three-stack values, not current fast tiers. Full attribution:
[`docs/five-firmware-four-page.svg`](docs/five-firmware-four-page.svg)
and the blog summary above.

| Page | mirui-core | mirui-retained (fast) | Slint (fast) | eg (fast) | LVGL |
| --- | ---: | ---: | ---: | ---: | ---: |
| BAR | 1.30 | 4.174 | 1.83 | 3.41 | 1.88 |
| RING | 16.71 | 24.721 | 31.14 | 22.36 | 15.7 |
| COMPLEX | 25.27 | 56.036 | 53.6* | 45.1* | 18.7 |
| IMAGE | 16.46 | 22.489 | 49.36* | 33.66* | 27.4 |

Per-stack IRAM placement tiers (24/64/104 KiB cumulative budgets via
the esp-hal rwtext hook; feature names differ): mirui-core and
mirui-retained `mirui-iram[-frame|-fast]`, Slint
`slint-iram[-frame|-fast]`, eg `eg-iram[-frame|-fast]`
(`docs/{mirui-app,slint,eg}-iram-tiers.md`,
`docs/mirui-frame-timing.md`). LVGL `lvgl-iram` tiers were measured
in the development tree after this snapshot (BAR 1.892 → 1.645 ms);
the LVGL column above is the pre-tier four-page firmware.

## Build commands (verbatim)

Prerequisites: esp rustup toolchain (`xtensa-esp32s3-none-elf`),
`espflash`, sibling `../mirui` checkout (mirui targets), network on
first LVGL build (oxivgl-sys downloads and SHA-256-checks the LVGL
9.5.0 tarball; its build step also needs `python -m pip install pypng`).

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
each target's `.cargo/config.toml` selects the Xtensa target and the
`espflash` runner. A root-level `cargo build` targets the host and
fails cryptically for the esp32s3 workspace members:

```
cd targets/esp32s3           && cargo build --release
cd targets/esp32s3-mirui-core && cargo build --release
cd targets/esp32s3-slint     && cargo build --release
cd targets/esp32s3-eg        && cargo build --release
cd targets/esp32s3-egui      && cargo build --release
cd targets/esp32s3-lvgl      && cargo build --release
```

Boot page and IRAM tiers are cargo features, e.g.
`cargo build --release --features boot-bar,mirui-iram-fast`
(feature names per target: see the matrix above and each
`Cargo.toml`). Still featureless = default boot page (BAR for
mirui-core/LVGL, IMAGE for retained/Slint/eg).

Flashing (DIO80; the board's QIO flash loops in the watchdog):

```
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz <target>/../../target/xtensa-esp32s3-none-elf/release/<elf>
```

Switch between the original three firmwares on COM3 with
`scripts/flash-switch.ps1 mirui|slint|eg` (mirui-core, egui and LVGL
are flashed directly with the command above).

Formatting gate:

```
cargo fmt --all -- --check
```

## Module map

| Path | What |
| --- | --- |
| `app/src/lib.rs`, `model.rs`, `ui.rs` | Shared mirui-retained UI: `#![no_std]`, depends only on mirui, no HAL/Embassy types. `MonitorSnapshot` (plain `Copy`) is the single truth for screen and serial; `install` composes the dashboard, registers the paint-only image-frame view (`FrameArt`, 1:1 `DrawCommand::Blit` plus the `1/6..6/6` badge drawn as 5×7 bitmap `Fill` runs so label updates never trigger text layout), and boot-loads the six raw frames into a PSRAM `FrameCache` resource for PSRAM-to-PSRAM RGB565Swapped blits. |
| `app-mirui-core/` | Core-only mirui demo: one paint-only component hand-draws dashboard + bar/ring/complex/image pages (5×7 bitmap glyphs, no retained showcase tree). |
| `assets/frames_225_rgb565be.bin` | Six preconverted 225×225 RGB565 big-endian frames (`frames_225/frame_01..06.png`, 607,500 B) looped on the image test page. mirui and embedded-graphics embed this raw file and boot-load it into PSRAM (607,500 B; `FrameCache`); Slint embeds the six PNGs at build time as static RGB8 `@image-url` textures in flash. |
| `app-slint/src/lib.rs`, `app-slint/ui/dashboard.slint` | Decoupled Slint twin UI: own `MonitorData`, `apply`, dashboard + bar/ring/complex/image test pages, one persistent `Image` whose source selects one of six compile-time static frames in flash (zero heap) plus a persistent `Rectangle`+`Text` `1/6..6/6` badge overlay; host-rendered integration test at `app-slint/tests/frame_page.rs`; firmware target `targets/esp32s3-slint/`. |
| `app-eg/src/lib.rs` | Decoupled `embedded-graphics` UI: owns `MonitorData`/`Scene`/dirty rects, renders dashboard and bar/ring/complex FPS pages into an RGB565 framebuffer, and blits the image page directly into the framebuffer (row copies from a boot-loaded PSRAM `FrameCache`, with the flashed RGB565BE asset as fallback) plus the `1/6..6/6` `FONT_8X13` badge on `IMAGE_RECT` dirty updates; exposes button hit-testing. |
| `targets/esp32s3-lvgl/src/{main,ui,lvgl_port,display}.rs` | LVGL (oxivgl) four-page + DASHBOARD firmware: PARTIAL double-buffer flush through the same ST77916 driver shape, `lv_conf.h` in `conf/` (RGB565, BUILTIN TLSF heap over a 512 KiB PSRAM pool). |
| `targets/esp32s3-eg/src/main.rs` | ESP32-S3 firmware for the `embedded-graphics` UI: same board/sampler/MON log, one PSRAM RGB565 framebuffer flushed as dirty rectangles over the ST77916 QSPI panel. |
| `targets/esp32s3-slint/src/main.rs` | ESP32-S3 Slint firmware: same board/sampler/MON log, row-buffer software renderer directly into `display::write_line` (no framebuffer). |
| `targets/esp32s3-mirui-core/src/main.rs` | Core-only mirui firmware: boot + loop with `[UI1]` phase logging, `walk-probe` diagnostics, flush shadow/direct compile-time split. |
| `targets/esp32s3/src/main.rs` | Retained firmware boot + `try_step` loop; panic handler; sampler spawn (same executor). |
| `targets/esp32s3/src/board.rs` | Board bring-up: **only** place that selects pins by number; internal-first heaps then PSRAM, totals captured pre-framebuffer, `esp_rtos::start`, `BoardClockPlugin`, `board::FLASH_TOTAL_BYTES`, TCA9554 reset sequencing. Carries the size/flash change checklist. (Each target carries its own board copy.) |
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
  touch `board.rs` only (pins, heap sizes, PSRAM
  mode, reset sequencing). If panel size or flash part also differ,
  follow the size/flash checklist in the `board.rs` header
  (`display::LCD_*` is the geometry source; update
  `board::FLASH_TOTAL_BYTES` and the `--flash-size` runner string in
  `.cargo/config.toml`; mirror the desktop window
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

## Verification status

Every firmware in this snapshot was built, flashed and measured on
the real board (COM3, DIO80, PSRAM 80 MHz); per-stack results,
calibres and caveats are in `docs/*-benchmark.md` /
`docs/*-iram-tiers.md` (index: [`docs/index.md`](docs/index.md)).
Known unverified items (e.g. LVGL RGB565 byte order by code
inspection, mirui-core ring-centre geometry) are called out in the
five-firmware blog summary §5/§9 rather than silently assumed.

Flashing uses the runner configured in each target's
`.cargo/config.toml` (`espflash flash --monitor
--flash-size 16mb`); do not change the flash size there without also
updating `board::FLASH_TOTAL_BYTES` (see checklist above).
