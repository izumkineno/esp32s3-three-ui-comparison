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
        std::env::var("OUT_DIR").expect("mirui-iram: OUT_DIR not set by Cargo");
    let mut hook = String::new();
    if cfg!(feature = "mirui-iram") {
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

        hook.push_str("__mirui_iram_start = .;\n");
        place(&mut hook, "base", BASE);
        let mut budget_kib = 24;
        if cfg!(feature = "mirui-iram-frame") {
            place(&mut hook, "frame", FRAME);
            budget_kib = 64;
        }
        if cfg!(feature = "mirui-iram-fast") {
            place(&mut hook, "fast", FAST);
            budget_kib = 104;
        }
        hook.push_str("__mirui_iram_end = .;\n");
        writeln!(
            hook,
            "ASSERT(__mirui_iram_end - __mirui_iram_start <= {budget_kib}K, \
             \"mirui-iram: exceeded {budget_kib} KiB budget\");"
        )
        .unwrap();
        if cfg!(feature = "mirui-iram-frame") {
            hook.push_str(
                "ASSERT(SIZEOF(.stack) >= 96K, \"mirui-iram: less than 96 KiB of stack reserved\");\n",
            );
        }
    }
    let hook_path = std::path::Path::new(&out_dir).join("rwtext_hook.x");
    std::fs::write(&hook_path, hook).unwrap_or_else(|e| {
        panic!("mirui-iram: cannot write {}: {e}", hook_path.display())
    });
    println!("cargo:rustc-link-search={out_dir}");
}

/// Keep Xtensa literal pools with their code. Match ordinary `.text._ZN…`
/// inputs only: `.text.unlikely.*` stays in Flash even for a whole module.
fn place(hook: &mut String, group: &str, patterns: &[&str]) {
    writeln!(hook, "__mirui_{group}_start = .;").unwrap();
    for pattern in patterns {
        writeln!(hook, "*(.literal.{pattern} .text.{pattern})").unwrap();
    }
    writeln!(hook, "__mirui_{group}_end = .;").unwrap();
    writeln!(
        hook,
        "ASSERT(__mirui_{group}_end > __mirui_{group}_start, \
         \"mirui-iram: no matches for {group}; check symbol names\");"
    )
    .unwrap();
}

// Original paint + damage group. Stop at the hash or closure prefix to
// exclude similarly named paths such as `render_views_3d`.
const BASE: &[&str] = &[
    "_ZN5mirui2ui13render_system5paint17draw_tree_content17h*",
    "_ZN5mirui2ui13render_system5paint24draw_visible_tree_offset17h*",
    "_ZN5mirui2ui13render_system5paint24draw_visible_tree_offset28_*",
    "_ZN5mirui2ui13render_system5paint16draw_tree_offset17h*",
    "_ZN5mirui2ui13render_system5paint12render_views17h*",
    "_ZN5mirui2ui13render_system5paint18render_region_with17h*",
    "_ZN5mirui2ui13render_system5paint20draw_prepared_region17h*",
    "_ZN5mirui2ui13render_system5paint35first_visible_child_opaquely_covers17h*",
    "_ZN5mirui2ui13render_system5paint20entity_opaque_covers17h*",
    "_ZN5mirui2ui13render_system5paint12DrawStorages3new17h*",
    "_ZN5mirui2ui13render_system5paint22prepare_paint_requests17h*",
    "_ZN5mirui2ui13render_system6damage30try_collect_dirty_regions_into17h*",
    "_ZN5mirui2ui13render_system6damage25acknowledge_painted_frame17h*",
    "_ZN5mirui2ui13render_system6damage22visible_paint_coverage17h*",
    "_ZN5mirui2ui13render_system6damage22visible_paint_coverage28_*",
    "_ZN5mirui2ui13render_system6damage19prepare_dirty_rects17h*",
    "_ZN5mirui2ui13render_system6damage26needs_geometry_preparation17h*",
    "_ZN5mirui2ui13render_system6damage13visual_bounds17h*",
    "_ZN5mirui2ui13render_system14prepared_paint13PreparedPaint14matching_views17h*",
    "_ZN5mirui2ui4view8registry12ViewRegistry22reconcile_observations17h*",
];

// Frame scheduling, ECS reads and fills. Avoid pulling in the entire
// render_system (layout, text and offscreen planning) on a small target.
const FRAME: &[&str] = &[
    "_ZN5mirui3app5frame*",
    "_ZN5mirui3app6runner*",
    "_ZN5mirui3ecs5world5World3get17h*",
    "_ZN5mirui3ecs5world5World8resource17h*",
    "_ZN5mirui3ecs5world5World12resource_mut17h*",
    "_ZN5mirui3ecs5world5World7storage17h*",
    "_ZN5mirui3ecs5world*component_storage17h*",
    "_ZN5mirui3ecs5world*resource_value17h*",
    "_ZN5mirui6render8backends2sw9rect_fill*",
    "_ZN5mirui2ui13render_system14prepared_paint*",
];

// Additional BAR PC samples: change tracking, view dispatch, board flush
// and the type checks shared by ECS lookups. See docs/mirui-frame-timing.md.
const FAST: &[&str] = &[
    "_ZN5mirui3ecs5world17resource_slot_mut17h*",
    "_ZN5mirui3ecs5world5World19get_mut_with_change17h*",
    "_ZN5mirui3ecs5world23record_component_change17h*",
    "_ZN5mirui2ui5dirty*",
    "_ZN5mirui2ui6branch*",
    "_ZN5mirui2ui4view8registry*",
    "_ZN5mirui2ui8bindings*",
    "_ZN5mirui2ui7outputs9relations15OutputRelations9reconcile17h*",
    "_ZN5mirui2ui9lifecycle*prepare*",
    "_ZN5mirui2ui5state*",
    "_ZN5mirui4core4time*",
    "_ZN5mirui4anim18sync_delta_time_ms17h*",
    "_ZN*mirui..render..backends..sw..SwRenderer*17poll_draw_request17h*",
    "_ZN*wsesp32_esp32s3_mirui_core..surface..BoardSurface*Surface$GT$*",
    "_ZN*wsesp32_esp32s3_mirui_core7surface12BoardSurface*flush_scan*",
    "_ZN*wsesp32_esp32s3_mirui_core7surface12BoardSurface*flush_direct*",
    "_ZN*wsesp32_esp32s3_mirui_core7surface12BoardSurface*write_pushed*",
    "_ZN*wsesp32_esp32s3_mirui_core7surface12BoardSurface*copy_to_shadow*",
    "_ZN*wsesp32_esp32s3_mirui_core7surface12BoardSurface*invalidate_rect*",
    "_ZN7esp_hal3spi6master*",
    "_ZN*core..any..Any$GT$7type_id17h*",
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
