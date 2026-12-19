//! Compile the dashboard with resources embedded for the software
//! renderer (the only renderer on the ESP32-S3 target), mirroring
//! esp_slint's build configuration. Linker-script handling
//! (`linkall.x`) belongs to the firmware target's build.rs, not here.
fn main() {
    println!("cargo:rerun-if-changed=ui");
    // Repo-root frames directory (relative to this package root),
    // embedded via `@image-url` in `ui/dashboard.slint`.
    println!("cargo:rerun-if-changed=../frames_225");
    slint_build::compile_with_config(
        "ui/dashboard.slint",
        slint_build::CompilerConfiguration::new()
            .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer),
    )
    .unwrap();
    slint_build::print_rustc_flags().unwrap();
}
