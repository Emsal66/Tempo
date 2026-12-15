//! Regenerates `ui/src/bindings.ts` from the tauri-specta registry.
//!
//! CI runs this test and then `git diff --exit-code ui/src/bindings.ts`, so a
//! Rust command change without regenerated bindings fails the build.

use std::path::Path;

#[test]
fn export_bindings() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/bindings.ts");
    mornfold_app_lib::ipc::export_bindings(&path).expect("export bindings");

    let generated = std::fs::read_to_string(&path).expect("read bindings");
    for name in [
        "appInfo",
        "uiReady",
        "autostartGet",
        "autostartSet",
        "openLogDir",
        "secretsList",
        "secretsSet",
        "secretsDelete",
        "secretsTest",
        "secretsTestSaved",
        "vaultStatus",
        "vaultReset",
        "statusGet",
        "pauseSet",
        "pauseResume",
        "statusChanged",
        "recentRuns",
        "notifyTest",
        "soundSettingsGet",
        "soundSettingsSet",
        "soundUnmute",
        "notificationsMarkAllRead",
        "navigate",
    ] {
        assert!(generated.contains(name), "bindings.ts is missing {name}");
    }
}
