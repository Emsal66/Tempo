//! Notifications: toast XML, deep links, history and sound — plan 01-07.
//!
//! Everything security-sensitive lives here and is tested on Linux:
//! - [`toast_xml`]: escaped toast XML (quick-xml writer, never string
//!   formatting), protocol activation on the body and up to two buttons;
//! - [`deeplink`]: the allowlisted `mornfold://` grammar;
//! - [`store`]: notification history and single-use action tokens;
//! - [`sound`]: sound settings and the pure sound decision.
//!
//! The Windows shell implements [`Notifier`] by loading the XML into WinRT.

pub mod deeplink;
pub mod sound;
pub mod spec;
pub mod store;
pub mod toast_xml;

pub use deeplink::{
    ActAction, DeepLink, DeepLinkError, MAX_URL_LEN, MuteDuration, Route, parse as parse_deeplink,
};
pub use sound::{KNOWN_SOURCES, SoundPlan, SoundSettings, SoundStrategy};
pub use spec::{ToastAudio, ToastButton, ToastSpec};
pub use store::{Authorized, TOKEN_TTL_MS, TokenError};
pub use toast_xml::{MAX_BODY_CHARS, MAX_BUTTONS, MAX_TITLE_CHARS, toast_xml};

use crate::error::CoreError;

/// Errors from building or showing a toast.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("bir bildirimde en fazla {} düğme olabilir", MAX_BUTTONS)]
    TooManyButtons,
    #[error("bildirim XML'i oluşturulamadı: {0}")]
    Xml(String),
    #[error("bildirim gösterilemedi: {0}")]
    Platform(String),
    #[error(transparent)]
    Core(#[from] CoreError),
}

/// Shows a rendered toast. Implemented by the shell (WinRT on Windows, a
/// recording fake in tests).
pub trait Notifier: Send + Sync {
    fn show(&self, spec: &ToastSpec) -> Result<(), NotifyError>;
}
