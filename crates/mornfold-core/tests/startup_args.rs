//! Startup argument parsing (plan 01-09, threat T-01-09-01).
//!
//! argv comes from any local process (autostart Run key, a second launch, a
//! protocol activation), so the parser is an allowlist: `--minimized` and one
//! length-capped `mornfold://` URL. Everything else is ignored.

use mornfold_core::startup::StartupArgs;

#[test]
fn startup_args_minimized() {
    let args = StartupArgs::parse(["Mornfold.exe", "--minimized"]);
    assert!(args.minimized);
    assert_eq!(args.deep_link, None);
}

#[test]
fn startup_args_deep_link() {
    let args = StartupArgs::parse(["Mornfold.exe", "mornfold://open/settings"]);
    assert!(!args.minimized);
    assert_eq!(args.deep_link.as_deref(), Some("mornfold://open/settings"));
}

#[test]
fn startup_args_minimized_and_deep_link_together() {
    let args = StartupArgs::parse(["Mornfold.exe", "mornfold://open/status", "--minimized"]);
    assert!(args.minimized);
    assert_eq!(args.deep_link.as_deref(), Some("mornfold://open/status"));
}

#[test]
fn startup_args_ignores_unknown() {
    let args = StartupArgs::parse(["x", "--evil", "--minimized=false", "C:\\a b"]);
    assert_eq!(args, StartupArgs::default());
    assert!(!args.minimized);
    assert_eq!(args.deep_link, None);
}

#[test]
fn startup_args_skips_argv0() {
    // argv[0] is the executable path, never a flag, even if it looks like one.
    let args = StartupArgs::parse(["--minimized"]);
    assert!(!args.minimized);
    let args = StartupArgs::parse(["mornfold://open/settings"]);
    assert_eq!(args.deep_link, None);
}

#[test]
fn startup_args_only_first_deep_link() {
    let args = StartupArgs::parse(["x", "mornfold://first", "mornfold://second"]);
    assert_eq!(args.deep_link.as_deref(), Some("mornfold://first"));
}

#[test]
fn startup_args_rejects_other_schemes_and_case_variants() {
    let args = StartupArgs::parse([
        "x",
        "https://evil.example/",
        "MORNFOLD://open",
        "--MINIMIZED",
    ]);
    assert_eq!(args, StartupArgs::default());
}

#[test]
fn startup_args_caps() {
    // A deep link longer than 512 bytes is ignored.
    let long = format!("mornfold://{}", "a".repeat(600 - "mornfold://".len()));
    assert_eq!(long.len(), 600);
    let args = StartupArgs::parse(["x", long.as_str()]);
    assert_eq!(args.deep_link, None);

    // Exactly 512 bytes is still accepted.
    let edge = format!("mornfold://{}", "b".repeat(512 - "mornfold://".len()));
    assert_eq!(edge.len(), 512);
    let args = StartupArgs::parse(["x", edge.as_str()]);
    assert_eq!(args.deep_link.as_deref(), Some(edge.as_str()));

    // Only the first 32 arguments after argv[0] are inspected.
    let mut argv: Vec<String> = vec!["x".to_owned()];
    argv.extend((0..32).map(|i| format!("--filler-{i}")));
    argv.push("--minimized".to_owned());
    argv.push("mornfold://late".to_owned());
    let args = StartupArgs::parse(&argv);
    assert!(!args.minimized);
    assert_eq!(args.deep_link, None);

    // ...but the 32nd one still counts.
    let mut argv: Vec<String> = vec!["x".to_owned()];
    argv.extend((0..31).map(|i| format!("--filler-{i}")));
    argv.push("--minimized".to_owned());
    let args = StartupArgs::parse(&argv);
    assert!(args.minimized);
}

#[test]
fn startup_args_empty() {
    let none: [&str; 0] = [];
    assert_eq!(StartupArgs::parse(none), StartupArgs::default());
    assert_eq!(StartupArgs::parse(["Mornfold.exe"]), StartupArgs::default());
}
