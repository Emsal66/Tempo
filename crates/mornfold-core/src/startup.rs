//! Startup sequence decisions (minimized launch, deep-link args) — plan 01-09.
//!
//! argv reaches Mornfold from untrusted places: the autostart Run key, a
//! second launch forwarded by the single-instance plugin, or a `mornfold://`
//! protocol activation started by any local process. The parser is therefore
//! an allowlist (threat T-01-09-01):
//!
//! - `argv[0]` (the executable path) is skipped;
//! - at most [`MAX_ARGS`] arguments after it are inspected;
//! - `--minimized` must match exactly (no `--minimized=...`, no case folding);
//! - the first argument starting with `mornfold://` and at most
//!   [`MAX_DEEP_LINK_LEN`] bytes long becomes `deep_link`. It is only a
//!   candidate: the notify deep-link parser (plan 01-14) validates it;
//! - everything else is ignored and never passed to a shell.

/// Flag the autostart entry passes so the app starts hidden in the tray (D-07).
pub const MINIMIZED_FLAG: &str = "--minimized";

/// The app's protocol scheme prefix (frozen identifier, ADR 0001).
pub const DEEP_LINK_PREFIX: &str = "mornfold://";

/// Maximum number of arguments after `argv[0]` that are inspected.
pub const MAX_ARGS: usize = 32;

/// Maximum accepted deep-link length in bytes.
pub const MAX_DEEP_LINK_LEN: usize = 512;

/// The startup decisions derived from a process's argv.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartupArgs {
    /// Started by autostart: never show the window (D-07).
    pub minimized: bool,
    /// A candidate `mornfold://` URL (unvalidated beyond prefix and length).
    pub deep_link: Option<String>,
}

impl StartupArgs {
    /// Parses a full argv (including `argv[0]`). See the module docs for the
    /// allowlist rules.
    pub fn parse<I, S>(args: I) -> StartupArgs
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut out = StartupArgs::default();
        for arg in args.into_iter().skip(1).take(MAX_ARGS) {
            let arg = arg.as_ref();
            if arg == MINIMIZED_FLAG {
                out.minimized = true;
            } else if out.deep_link.is_none()
                && arg.starts_with(DEEP_LINK_PREFIX)
                && arg.len() <= MAX_DEEP_LINK_LEN
            {
                out.deep_link = Some(arg.to_owned());
            }
        }
        out
    }
}
