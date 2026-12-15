//! Log redaction tests (plan 01-12, Pitfall 9, T-01-12-02).
//!
//! Sample keys are assembled at runtime from split pieces so the source
//! never contains a credential-shaped literal.

use mornfold_app_lib::logging::format_line;

fn anthropic_sample() -> String {
    ["sk-", "ant-", "api03-", "SECRETSECRET123"].concat()
}

#[test]
fn logging_redacts_known_keys() {
    let line = format_line(
        log::Level::Info,
        "x",
        &format!("saved {}", anthropic_sample()),
    );
    assert!(!line.contains("SECRETSECRET123"), "leaked: {line}");
    assert!(line.contains("sk-ant-****"), "unexpected: {line}");
    assert!(line.starts_with("[INFO][x] "), "unexpected: {line}");
}

#[test]
fn logging_redacts_authorization() {
    let line = format_line(
        log::Level::Warn,
        "http",
        "Authorization: Bearer abc.def.ghi",
    );
    assert!(!line.contains("abc.def.ghi"), "leaked: {line}");

    let line = format_line(
        log::Level::Warn,
        "http",
        &format!("x-api-key: {}", anthropic_sample()),
    );
    assert!(!line.contains("SECRETSECRET123"), "leaked: {line}");
}

#[test]
fn logging_passthrough() {
    let msg = "kasa açıldı: Unlocked (3 kayıt)";
    assert_eq!(
        format_line(log::Level::Info, "x", msg),
        format!("[INFO][x] {msg}")
    );
}
