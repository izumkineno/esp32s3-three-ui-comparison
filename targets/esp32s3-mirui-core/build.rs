//! esp_slint's `linker_be_nice` (minus the Slint compile calls),
//! keeping `-Tlinkall.x` as the last linker script.
fn main() {
    linker_be_nice();
    write_rwtext_hook();
    // Keep linkall.x as the last linker script, matching esp_learn.
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}

/// Generates `rwtext_hook.x` in OUT_DIR for esp-hal's built-in
/// `ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK` include (see `.cargo/config.toml`).
/// The file must always exist: with the env flag on, esp-hal's `rwtext.x`
/// unconditionally INCLUDEs it, and the payload lands inside `.rwtext`, so
/// esp-hal's `.rwdata_dummy` charges shared DRAM automatically. Feature off
/// writes a comment-only hook (zero bytes linked); feature on installs the
/// `MIRUI_IRAM_HOOK` placements bracketing `__mirui_iram_start`/`_end`.
fn write_rwtext_hook() {
    println!("cargo:rerun-if-env-changed=ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK");
    let out_dir =
        std::env::var("OUT_DIR").expect("mirui-iram: OUT_DIR not set by Cargo");
    let iram_enabled = std::env::var_os("CARGO_FEATURE_MIRUI_IRAM").is_some();
    if iram_enabled {
        // Fail loudly instead of silently linking from flash: the env flag
        // only applies when building from this target dir (Cargo config
        // discovery is cwd-based), so `-p` builds from the workspace root
        // land here with the hook absent.
        match std::env::var("ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK") {
            Ok(v) if v == "true" => {}
            other => panic!(
                "mirui-iram: feature enabled but the esp-hal rwtext hook is off \
                 (ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK={other:?}); build from \
                 targets/esp32s3-mirui-core (its .cargo/config.toml sets the \
                 flag) or set ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true"
            ),
        }
        // If esp-hal ever stops including the hook (no __mirui_iram_start
        // defined), fail the link instead of silently running from flash.
        println!("cargo:rustc-link-arg=-Wl,--require-defined=__mirui_iram_start");
    }
    let hook = if iram_enabled {
        MIRUI_IRAM_HOOK
    } else {
        "/* mirui-iram feature off: no code moved to IRAM */\n"
    };
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("mirui-iram: cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

/// Linker fragment for the `mirui-iram` feature: exactly the 18 functions
/// frozen in `docs/mirui-frame-timing.md` (render paint + damage collect,
/// plus their two emitted closures = 20 symbols, ~19 KiB of code, within
/// the 24 KiB budget; no diagnostic padding). Each symbol grabs its
/// `.literal` companion first, then its `.text`. Patterns are full mangled
/// prefixes ending at the trailing `17h` (hash part wildcarded, never
/// matched literally), which keeps out near-misses such as
/// `render_views_3d` and `draw_visible_tree_offset` (for
/// `draw_tree_offset`); closure anchors stop at `28_` instead of spelling
/// out the `$u7b$...` escaping. No `.rodata` grabs: switch tables already
/// land in RWDATA. If every pattern misses (renamed symbols or hook not
/// included), the ASSERT fails the link instead of passing silently.
const MIRUI_IRAM_HOOK: &str = r##"/* mirui-iram: opt-in IRAM placement (feature `mirui-iram`) */
__mirui_iram_start = .;
*(.literal._ZN5mirui2ui13render_system5paint17draw_tree_content17h* .text._ZN5mirui2ui13render_system5paint17draw_tree_content17h*)
*(.literal._ZN5mirui2ui13render_system5paint24draw_visible_tree_offset17h* .text._ZN5mirui2ui13render_system5paint24draw_visible_tree_offset17h*)
*(.literal._ZN5mirui2ui13render_system5paint24draw_visible_tree_offset28_* .text._ZN5mirui2ui13render_system5paint24draw_visible_tree_offset28_*)
*(.literal._ZN5mirui2ui13render_system5paint16draw_tree_offset17h* .text._ZN5mirui2ui13render_system5paint16draw_tree_offset17h*)
*(.literal._ZN5mirui2ui13render_system5paint12render_views17h* .text._ZN5mirui2ui13render_system5paint12render_views17h*)
*(.literal._ZN5mirui2ui13render_system5paint18render_region_with17h* .text._ZN5mirui2ui13render_system5paint18render_region_with17h*)
*(.literal._ZN5mirui2ui13render_system5paint20draw_prepared_region17h* .text._ZN5mirui2ui13render_system5paint20draw_prepared_region17h*)
*(.literal._ZN5mirui2ui13render_system5paint35first_visible_child_opaquely_covers17h* .text._ZN5mirui2ui13render_system5paint35first_visible_child_opaquely_covers17h*)
*(.literal._ZN5mirui2ui13render_system5paint20entity_opaque_covers17h* .text._ZN5mirui2ui13render_system5paint20entity_opaque_covers17h*)
*(.literal._ZN5mirui2ui13render_system5paint12DrawStorages3new17h* .text._ZN5mirui2ui13render_system5paint12DrawStorages3new17h*)
*(.literal._ZN5mirui2ui13render_system5paint22prepare_paint_requests17h* .text._ZN5mirui2ui13render_system5paint22prepare_paint_requests17h*)
*(.literal._ZN5mirui2ui13render_system6damage30try_collect_dirty_regions_into17h* .text._ZN5mirui2ui13render_system6damage30try_collect_dirty_regions_into17h*)
*(.literal._ZN5mirui2ui13render_system6damage25acknowledge_painted_frame17h* .text._ZN5mirui2ui13render_system6damage25acknowledge_painted_frame17h*)
*(.literal._ZN5mirui2ui13render_system6damage22visible_paint_coverage17h* .text._ZN5mirui2ui13render_system6damage22visible_paint_coverage17h*)
*(.literal._ZN5mirui2ui13render_system6damage22visible_paint_coverage28_* .text._ZN5mirui2ui13render_system6damage22visible_paint_coverage28_*)
*(.literal._ZN5mirui2ui13render_system6damage19prepare_dirty_rects17h* .text._ZN5mirui2ui13render_system6damage19prepare_dirty_rects17h*)
*(.literal._ZN5mirui2ui13render_system6damage26needs_geometry_preparation17h* .text._ZN5mirui2ui13render_system6damage26needs_geometry_preparation17h*)
*(.literal._ZN5mirui2ui13render_system6damage13visual_bounds17h* .text._ZN5mirui2ui13render_system6damage13visual_bounds17h*)
*(.literal._ZN5mirui2ui13render_system14prepared_paint13PreparedPaint14matching_views17h* .text._ZN5mirui2ui13render_system14prepared_paint13PreparedPaint14matching_views17h*)
*(.literal._ZN5mirui2ui4view8registry12ViewRegistry22reconcile_observations17h* .text._ZN5mirui2ui4view8registry12ViewRegistry22reconcile_observations17h*)
__mirui_iram_end = .;
ASSERT(__mirui_iram_end > __mirui_iram_start, "mirui-iram: rwtext hook moved no code into IRAM; check ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true and the patterns in build.rs MIRUI_IRAM_HOOK");
ASSERT(__mirui_iram_end - __mirui_iram_start <= 24576, "mirui-iram: IRAM payload exceeds the 24 KiB budget (24576 B); shrink MIRUI_IRAM_HOOK in build.rs");
"##;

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
