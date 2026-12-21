//! Simplified copy of esp32s3-eg's build.rs: `linker_be_nice` plus the
//! (empty) rwtext hook esp-hal expects, and `-Tlinkall.x` last. No IRAM
//! placement tiers here (eg's eg-iram features are not ported).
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
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set by Cargo");
    let mut hook = String::new();
    writeln!(hook, "__lvgl_iram_start = .;").unwrap();
    writeln!(hook, "__lvgl_iram_end = .;").unwrap();
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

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
