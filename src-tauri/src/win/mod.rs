//! Windows-only integrations. Everything here is `#[cfg(windows)]` and is
//! compile-checked from Linux with `cargo xwin check`.

#[cfg(windows)]
pub mod power;
#[cfg(windows)]
pub mod sound;
#[cfg(windows)]
pub mod toast;
