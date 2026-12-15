//! Redacting log line formatter (Pitfall 9, T-01-12-02).
//!
//! Every record that reaches `tauri-plugin-log` (including `tracing` events
//! forwarded through the `log` feature) is formatted here, so known key
//! formats, `Bearer` tokens and `Authorization` / `x-api-key` /
//! `x-goog-api-key` header values never reach a log file. This is defence in
//! depth: code must still never log a secret value in the first place.

use mornfold_core::masking::redact_text;

/// Formats one log line as `[LEVEL][target] <redacted message>`.
///
/// The target is redacted too: it is normally a module path, but nothing
/// that ends up in a log file is exempt.
pub fn format_line(level: log::Level, target: &str, message: &str) -> String {
    format!(
        "[{level}][{}] {}",
        redact_text(target),
        redact_text(message)
    )
}

/// Timestamp prefix in the plugin's default shape: `[2026-12-15][08:00:00]`.
pub fn timestamp() -> String {
    jiff::Zoned::now()
        .strftime("[%Y-%m-%d][%H:%M:%S]")
        .to_string()
}
