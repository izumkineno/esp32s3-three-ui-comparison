//! Simplified copy of esp32s3-eg's build.rs: `linker_be_nice` plus the
//! rwtext hook esp-hal expects, and `-Tlinkall.x` last. IRAM placement
//! tiers (`lvgl-iram` / `-frame` / `-fast`, 24/64/104 KiB cumulative)
//! mirror the eg/slint/mirui twins; unlike them the hot renderer is C
//! (oxivgl-sys compiles LVGL with `-ffunction-sections`, so plain symbol
//! names match `.text.<func>` / `.literal.<func>` sections directly).
use std::fmt::Write;

fn main() {
    linker_be_nice();
    write_rwtext_hook();
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}

/// esp-hal includes this fragment inside `.rwtext` even when it is empty.
/// Keeping the code there charges `.rwdata_dummy` for the shared SRAM.
fn write_rwtext_hook() {
    println!("cargo:rerun-if-env-changed=ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK");
    let out_dir =
        std::env::var("OUT_DIR").expect("lvgl-iram: OUT_DIR not set by Cargo");
    let mut hook = String::new();
    if cfg!(feature = "lvgl-iram") {
        // Fail loudly instead of silently linking from flash: the env flag
        // only applies when building from this target dir (Cargo config
        // discovery is cwd-based), so `-p` builds from the workspace root
        // land here with the hook absent.
        match std::env::var("ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK") {
            Ok(v) if v == "true" => {}
            other => panic!(
                "lvgl-iram: feature enabled but the esp-hal rwtext hook is off \
                 (ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK={other:?}); build from \
                 targets/esp32s3-lvgl (its .cargo/config.toml sets the \
                 flag) or set ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true"
            ),
        }
        // If esp-hal ever stops including the hook (no __lvgl_iram_start
        // defined), fail the link instead of silently running from flash.
        println!("cargo:rustc-link-arg=-Wl,--require-defined=__lvgl_iram_start");

        hook.push_str("__lvgl_iram_start = .;\n");
        place(&mut hook, "base", BASE);
        let mut budget_kib = 24;
        if cfg!(feature = "lvgl-iram-frame") {
            place(&mut hook, "frame", FRAME);
            budget_kib = 64;
        }
        if cfg!(feature = "lvgl-iram-fast") {
            place(&mut hook, "fast", FAST);
            budget_kib = 104;
        }
        hook.push_str("__lvgl_iram_end = .;\n");
        writeln!(
            hook,
            "ASSERT(__lvgl_iram_end - __lvgl_iram_start <= {budget_kib}K, \
             \"lvgl-iram: exceeded {budget_kib} KiB budget\");"
        )
        .unwrap();
        if cfg!(feature = "lvgl-iram-frame") {
            hook.push_str(
                "ASSERT(SIZEOF(.stack) >= 96K, \"lvgl-iram: less than 96 KiB of stack reserved\");\n",
            );
        }
    } else {
        hook.push_str("__lvgl_iram_start = .;\n");
        hook.push_str("__lvgl_iram_end = .;\n");
    }
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("lvgl-iram: cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

/// Keep Xtensa literal pools with their code. Match ordinary `.text.<sym>`
/// inputs only: `.text.unlikely.*` stays in Flash even for a whole module.
/// Works for both Rust (`_ZN…`) and C (plain `lv_*`) section suffixes.
fn place(hook: &mut String, group: &str, patterns: &[&str]) {
    writeln!(hook, "__lvgl_{group}_start = .;").unwrap();
    for pattern in patterns {
        writeln!(hook, "*(.literal.{pattern} .text.{pattern})").unwrap();
    }
    writeln!(hook, "__lvgl_{group}_end = .;").unwrap();
    writeln!(
        hook,
        "ASSERT(__lvgl_{group}_end > __lvgl_{group}_start, \
         \"lvgl-iram: no matches for {group}; check symbol names\");"
    )
    .unwrap();
}

// Software-renderer leaves that run on every presented partial frame:
// the RGB565 sw-blend family + fill, plus the synchronous flush callback
// and display write it drives. Sizes from baseline
// `xtensa-esp32s3-elf-nm -S` on the default release ELF (2026-12-21):
// blends 6,012 B + fill 1,707 B + flush_cb 1,718 B ≈ 9.5 KiB of code.
const BASE: &[&str] = &[
    "lv_draw_sw_blend*",
    "lv_draw_sw_fill",
    "_ZN20wsesp32_esp32s3_lvgl9lvgl_port8flush_cb17h*",
    "_ZN20wsesp32_esp32s3_lvgl7display*",
];

// Frame loop body. LTO inlines the main-loop pokes/handler call into the
// embassy main future (~29.6 KiB), so that closure is the lvgl equivalent
// of the other stacks' app::frame tier. Plus the C refresh chain
// timer_handler -> refr_timer -> refr_area -> obj redraw/draw, the
// blocking SPI master the flush drives and the per-frame uptime read.
const FRAME: &[&str] = &[
    "_ZN20wsesp32_esp32s3_lvgl6__main*",
    "lv_timer_handler",
    "lv_display_refr_timer",
    "refr_area",
    "refr_obj_and_children",
    "lv_obj_redraw",
    "lv_obj_draw",
    "_ZN7esp_hal3spi6master*",
    "_ZN20wsesp32_esp32s3_lvgl5board15board_uptime_ns17h*",
];

// Widget draw dispatch above the sw leaves: rect/border dispatch, obj
// refr/size/pos, label text iteration + font bitmap fetch, the bar/arc/
// image widget event callbacks and their static draw helpers
// (draw_main/draw_indic also catch the slider/arc copies), and the
// remaining Rust crate helpers. Cold init-only code (theme init, flex/
// grid layout, indev read) stays in flash.
const FAST: &[&str] = &[
    "lv_draw_rect",
    "lv_obj_init_draw_rect_dsc",
    "lv_draw_sw_border",
    "lv_draw_sw_line",
    "lv_draw_sw_triangle",
    "lv_obj_refr",
    "lv_obj_refr_size",
    "lv_obj_refr_pos",
    "lv_obj_get_scrollbar_area",
    "lv_obj_event",
    "lv_draw_label_iterate_characters",
    "lv_font_get_bitmap_fmt_txt",
    "lv_text_get_next_line",
    "lv_label_event",
    "lv_bar*",
    "draw_main",
    "draw_indic",
    "lv_arc_event",
    "lv_draw_sw_arc",
    "lv_draw_arc_get_area",
    "lv_draw_image",
    "img_draw_core",
    "lv_image_event",
    "lv_bin_decoder_get_area",
    "_ZN20wsesp32_esp32s3_lvgl*",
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
