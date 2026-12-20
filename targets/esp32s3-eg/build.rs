//! esp_slint's `linker_be_nice` (minus the Slint compile calls),
//! keeping `-Tlinkall.x` as the last linker script.
use std::fmt::Write;

fn main() {
    linker_be_nice();
    write_rwtext_hook();
    // Keep linkall.x as the last linker script, matching esp_learn.
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}

/// esp-hal includes this fragment inside `.rwtext` even when it is empty.
/// Keeping the code there charges `.rwdata_dummy` for the shared SRAM.
fn write_rwtext_hook() {
    println!("cargo:rerun-if-env-changed=ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK");
    let out_dir =
        std::env::var("OUT_DIR").expect("eg-iram: OUT_DIR not set by Cargo");
    let mut hook = String::new();
    if cfg!(feature = "eg-iram") {
        // Fail loudly instead of silently linking from flash: the env flag
        // only applies when building from this target dir (Cargo config
        // discovery is cwd-based), so `-p` builds from the workspace root
        // land here with the hook absent.
        match std::env::var("ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK") {
            Ok(v) if v == "true" => {}
            other => panic!(
                "eg-iram: feature enabled but the esp-hal rwtext hook is off \
                 (ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK={other:?}); build from \
                 targets/esp32s3-eg (its .cargo/config.toml sets the \
                 flag) or set ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true"
            ),
        }
        // If esp-hal ever stops including the hook (no __eg_iram_start
        // defined), fail the link instead of silently running from flash.
        println!("cargo:rustc-link-arg=-Wl,--require-defined=__eg_iram_start");

        hook.push_str("__eg_iram_start = .;\n");
        place(&mut hook, "base", BASE);
        let mut budget_kib = 24;
        if cfg!(feature = "eg-iram-frame") {
            place(&mut hook, "frame", FRAME);
            budget_kib = 64;
        }
        if cfg!(feature = "eg-iram-fast") {
            place(&mut hook, "fast", FAST);
            budget_kib = 104;
        }
        hook.push_str("__eg_iram_end = .;\n");
        writeln!(
            hook,
            "ASSERT(__eg_iram_end - __eg_iram_start <= {budget_kib}K, \
             \"eg-iram: exceeded {budget_kib} KiB budget\");"
        )
        .unwrap();
        if cfg!(feature = "eg-iram-frame") {
            hook.push_str(
                "ASSERT(SIZEOF(.stack) >= 96K, \"eg-iram: less than 96 KiB of stack reserved\");\n",
            );
        }
    }
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("eg-iram: cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

/// Keep Xtensa literal pools with their code. Match ordinary `.text._ZN…`
/// inputs only: `.text.unlikely.*` stays in Flash even for a whole module.
fn place(hook: &mut String, group: &str, patterns: &[&str]) {
    writeln!(hook, "__eg_{group}_start = .;").unwrap();
    for pattern in patterns {
        writeln!(hook, "*(.literal.{pattern} .text.{pattern})").unwrap();
    }
    writeln!(hook, "__eg_{group}_end = .;").unwrap();
    writeln!(
        hook,
        "ASSERT(__eg_{group}_end > __eg_{group}_start, \
         \"eg-iram: no matches for {group}; check symbol names\");"
    )
    .unwrap();
}

// Leaf render primitives that survive LTO as separate symbols on the BAR
// frame path: Text::draw (footer/labels), the non-generic app-eg helpers,
// FrameTarget fill, mono-font glyph mapping, rounded-rectangle scanline
// machinery and Rectangle clip math. Sizes from baseline
// `xtensa-esp32s3-elf-nm -S` (2026-12-20): ~8.7 KiB of code + pools.
const BASE: &[&str] = &[
    "_ZN107_$LT$embedded_graphics..text..text..Text$LT$S$GT$$u20$as$u20$embedded_graphics_core..drawable..Drawable$GT$4draw17h*",
    "_ZN14wsesp32_app_eg2ui*",
    "_ZN14wsesp32_app_eg5model*",
    "_ZN99_$LT$wsesp32_app_eg..ui..FrameTarget*",
    "_ZN126_$LT$embedded_graphics..mono_font..mapping..StrGlyphMapping*",
    "_ZN137_$LT$embedded_graphics..mono_font..mono_text_style..MonoTextStyle$LT$C$GT$$u20$as$u20$embedded_graphics..text..renderer..TextRenderer$GT$*",
    "_ZN17embedded_graphics9mono_font*",
    "_ZN17embedded_graphics10primitives*",
    "_ZN131_$LT$embedded_graphics..primitives..rounded_rectangle..RoundedRectangle$u20$as$u20$embedded_graphics..primitives..OffsetOutline$GT$6offset17h*",
    "_ZN126_$LT$embedded_graphics..primitives..rounded_rectangle..points..Scanlines*",
    "_ZN22embedded_graphics_core10primitives*",
    "_ZN119_$LT$embedded_graphics..image..image_raw..ImageRaw*",
    "_ZN126_$LT$embedded_graphics..image..image_raw..ContiguousPixels*",
];

// Frame loop body. Unlike mirui (separate paint/damage/frame modules),
// LTO inlines eg's render_rect_impl/draw_scene/dirty_rects/write_rect
// into the embassy main-task poll (~27.9 KiB; sampler poll rides along),
// so the poll is the eg equivalent of mirui's app::frame tier. Plus the
// blocking SPI master the flush drives and the per-frame uptime read.
const FRAME: &[&str] = &[
    "_ZN16embassy_executor3raw20TaskStorage$LT$F$GT$4poll17h*",
    "_ZN7esp_hal3spi6master*",
    "_ZN18wsesp32_esp32s3_eg7display*",
    "_ZN18wsesp32_esp32s3_eg5board15board_uptime_ns17h*",
];

// Remaining per-frame leaves: board/touch/monitor helpers not already
// claimed above, the every-16th-iteration timer yield, and any
// embedded-graphics/-core instantiations outside the base prefixes.
const FAST: &[&str] = &[
    "_ZN18wsesp32_esp32s3_eg*",
    "_ZN12embassy_time*",
    "_ZN17embedded_graphics*",
    "_ZN22embedded_graphics_core*",
];

fn linker_be_nice() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        let kind = &args[1];
        let what = &args[2];

        match kind.as_str() {
            "undefined-symbol" => match what.as_str() {
                "_defmt_timestamp" => {
                    eprintln!();
                    eprintln!("`defmt` not found - make sure `defmt.x` is added as a linker script and you have included `use defmt_rtt as _;`");
                    eprintln!();
                }
                "_stack_start" => {
                    eprintln!();
                    eprintln!("Is the linker script `linkall.x` missing?");
                    eprintln!();
                }
                "esp_wifi_preempt_enable"
                | "esp_wifi_preempt_yield_task"
                | "esp_wifi_preempt_task_create" => {
                    eprintln!();
                    eprintln!("`esp-wifi` has no scheduler enabled. Make sure the `builtin-scheduler` feature is enabled, or provide an external scheduler.");
                    eprintln!();
                }
                "embedded_test_linker_file_not_added_to_rustflags" => {
                    eprintln!();
                    eprintln!("`embedded-test` not found - make sure `embedded-test.x` is added as a linker script for tests");
                    eprintln!();
                }
                _ => (),
            },
            _ => {
                std::process::exit(1);
            }
        }

        std::process::exit(0);
    }

    println!(
        "cargo:rustc-link-arg=-Wl,--error-handling-script={}",
        std::env::current_exe().unwrap().display()
    );
}
