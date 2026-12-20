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
        std::env::var("OUT_DIR").expect("slint-iram: OUT_DIR not set by Cargo");
    let mut hook = String::new();
    if cfg!(feature = "slint-iram") {
        // Fail loudly instead of silently linking from flash: the env flag
        // only applies when building from this target dir (Cargo config
        // discovery is cwd-based), so `-p` builds from the workspace root
        // land here with the hook absent.
        match std::env::var("ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK") {
            Ok(v) if v == "true" => {}
            other => panic!(
                "slint-iram: feature enabled but the esp-hal rwtext hook is off \
                 (ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK={other:?}); build from \
                 targets/esp32s3-slint (its .cargo/config.toml sets the \
                 flag) or set ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true"
            ),
        }
        // If esp-hal ever stops including the hook (no __slint_iram_start
        // defined), fail the link instead of silently running from flash.
        println!("cargo:rustc-link-arg=-Wl,--require-defined=__slint_iram_start");

        hook.push_str("__slint_iram_start = .;\n");
        place(&mut hook, "base", BASE);
        let mut budget_kib = 24;
        if cfg!(feature = "slint-iram-frame") {
            place(&mut hook, "frame", FRAME);
            budget_kib = 64;
        }
        if cfg!(feature = "slint-iram-fast") {
            place(&mut hook, "fast", FAST);
            budget_kib = 104;
        }
        hook.push_str("__slint_iram_end = .;\n");
        writeln!(
            hook,
            "ASSERT(__slint_iram_end - __slint_iram_start <= {budget_kib}K, \
             \"slint-iram: exceeded {budget_kib} KiB budget\");"
        )
        .unwrap();
        if cfg!(feature = "slint-iram-frame") {
            hook.push_str(
                "ASSERT(SIZEOF(.stack) >= 96K, \"slint-iram: less than 96 KiB of stack reserved\");\n",
            );
        }
    }
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("slint-iram: cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

/// Keep Xtensa literal pools with their code. Match ordinary `.text._ZN…`
/// inputs only: `.text.unlikely.*` stays in Flash even for a whole module.
fn place(hook: &mut String, group: &str, patterns: &[&str]) {
    writeln!(hook, "__slint_{group}_start = .;").unwrap();
    for pattern in patterns {
        writeln!(hook, "*(.literal.{pattern} .text.{pattern})").unwrap();
    }
    writeln!(hook, "__slint_{group}_end = .;").unwrap();
    writeln!(
        hook,
        "ASSERT(__slint_{group}_end > __slint_{group}_start, \
         \"slint-iram: no matches for {group}; check symbol names\");"
    )
    .unwrap();
}

// Software-renderer leaf paint that runs every rendered line/frame:
// rectangle fill and the RenderToBuffer scene walk. Sizes from baseline
// `xtensa-esp32s3-elf-nm -S` (2026-12-20): ~5.4 KiB + ~7 KiB of code.
const BASE: &[&str] = &[
    "_ZN25i_slint_renderer_software22process_rectangle_impl17h*",
    "_ZN25i_slint_renderer_software23RenderToBuffer*",
    "_ZN21wsesp32_esp32s3_slint7display*",
];

// Frame loop body. Like eg, LTO inlines the platform line render and
// display write into the embassy main future (~42.3 KiB in
// `__embassy_main_task_inner_function`), so that closure is the slint
// equivalent of mirui's app::frame tier. Plus the blocking SPI master
// the line write drives and the per-frame uptime read.
const FRAME: &[&str] = &[
    "_ZN21wsesp32_esp32s3_slint6__main*",
    "_ZN7esp_hal3spi6master*",
    "_ZN21wsesp32_esp32s3_slint5board15board_uptime_ns17h*",
];

// Item-tree visit / text layout: the per-frame walk above the renderer
// leaves (dirty items are re-laid-out and re-visited every presented
// frame on the BAR page). i_slint_core::window (input dispatch) is NOT
// included: it only runs on pointer events, and with it the 104 KiB
// budget assert fails at link time.
const FAST: &[&str] = &[
    "_ZN12i_slint_core9item_tree*",
    "_ZN12i_slint_core10textlayout*",
    "_ZN21wsesp32_esp32s3_slint*",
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
