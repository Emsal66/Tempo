//! i18n catalog shared with the UI (tr.json) — plan 01-08.
//!
//! `ui/src/i18n/tr.json` is the single source of user-facing strings
//! (SHELL-08). The UI loads it through i18next; Rust embeds the very same file
//! at compile time and flattens its nested objects into dotted keys
//! (`"tray.open"`), so tray, tooltip and toast text never drifts from the UI.
//!
//! Interpolation follows the i18next syntax: `{{name}}` is replaced by the
//! value passed for `name`.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::CoreError;

/// The embedded Turkish catalog (build-time asset, validated by tests in both
/// Rust and Vitest).
const TR_JSON: &str = include_str!("../../../ui/src/i18n/tr.json");

/// Every key the Rust side uses in Phase 1 (tray, tooltip, toasts, job
/// names). `i18n_shell_keys_exist` asserts each one exists in `tr.json`.
pub const SHELL_KEYS: &[&str] = &[
    "app.name",
    "tray.open",
    "tray.quit",
    "tray.restartUpdate",
    "tray.unread",
    "tray.error",
    "pause.menu",
    "pause.oneHour",
    "pause.untilTomorrow",
    "pause.indefinite",
    "pause.resume",
    "pause.status.until",
    "pause.status.indefinite",
    "pause.when.today",
    "pause.when.tomorrow",
    "pause.when.date",
    "time.lastCheck.never",
    "time.lastCheck.justNow",
    "time.lastCheck.minutes",
    "time.lastCheck.hours",
    "time.lastCheck.days",
    "toast.test.title",
    "toast.test.body",
    "toast.action.open",
    "toast.action.mute",
    "toast.action.restart",
    "toast.update.title",
    "toast.update.body",
    "job.heartbeat",
    "job.demo_check",
    "job.update_check",
];

/// Flattened string catalog: `"a.b.c"` → text.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    entries: HashMap<String, String>,
}

impl Catalog {
    /// The embedded Turkish catalog, parsed once.
    ///
    /// # Panics
    /// Panics only if the embedded `tr.json` is invalid. It is a compile-time
    /// asset checked by the test suites, so this can never reach a user's
    /// runtime unnoticed.
    pub fn turkish() -> &'static Catalog {
        static TURKISH: OnceLock<Catalog> = OnceLock::new();
        TURKISH.get_or_init(|| {
            Catalog::from_json(TR_JSON)
                .unwrap_or_else(|e| panic!("embedded ui/src/i18n/tr.json is invalid: {e}"))
        })
    }

    /// Parses a nested i18next-style JSON object. Leaves must be strings.
    pub fn from_json(json: &str) -> Result<Catalog, CoreError> {
        let root: Value = serde_json::from_str(json)?;
        let Value::Object(map) = root else {
            return Err(CoreError::Invalid(
                "i18n: kök öğe bir JSON nesnesi olmalı".to_owned(),
            ));
        };
        let mut entries = HashMap::new();
        flatten("", &map, &mut entries)?;
        Ok(Catalog { entries })
    }

    /// Whether `key` names a string leaf.
    pub fn has(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Text for `key`; a missing key returns the key itself (and logs a
    /// warning) so a gap is visible but never crashes the tray.
    pub fn t(&self, key: &str) -> String {
        match self.entries.get(key) {
            Some(text) => text.clone(),
            None => {
                tracing::warn!(key, "i18n key missing from catalog");
                key.to_owned()
            }
        }
    }

    /// Text for `key` with every `{{name}}` replaced by its value.
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.t(key);
        for (name, value) in args {
            let placeholder = format!("{{{{{name}}}}}");
            if text.contains(&placeholder) {
                text = text.replace(&placeholder, value);
            }
        }
        text
    }
}

fn flatten(
    prefix: &str,
    map: &serde_json::Map<String, Value>,
    out: &mut HashMap<String, String>,
) -> Result<(), CoreError> {
    for (k, v) in map {
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Value::String(s) => {
                out.insert(key, s.clone());
            }
            Value::Object(child) => flatten(&key, child, out)?,
            _ => {
                return Err(CoreError::Invalid(format!(
                    "i18n: {key} anahtarının değeri metin olmalı"
                )));
            }
        }
    }
    Ok(())
}
