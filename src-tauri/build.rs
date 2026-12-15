//! Build script for the Tauri shell.
//!
//! On Windows (MSVC) the Common-Controls v6 app manifest must be embedded in
//! *every* linked binary, not only the app executable: integration-test and
//! unit-test executables that link tauri otherwise fail at startup with
//! STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139). tauri-build only embeds the
//! manifest into the main binary, so we disable its manifest and embed the
//! same XML ourselves via linker args that apply to all targets.
//! Pattern from tauri-build's `WindowsAttributes::new_without_app_manifest` docs.

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "msvc" {
        let manifest = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());

        let attrs = tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        tauri_build::try_build(attrs).expect("failed to run tauri-build");
    } else {
        tauri_build::build();
    }
}
