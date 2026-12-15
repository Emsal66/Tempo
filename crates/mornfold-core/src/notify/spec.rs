//! Platform-independent description of a toast.
//!
//! The core builds a [`ToastSpec`], renders it with
//! [`super::toast_xml::toast_xml`], and the Windows shell only loads the
//! resulting XML into WinRT.

use super::deeplink::DeepLink;

/// A toast button. Activation is always protocol activation of `link`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastButton {
    pub label: String,
    pub link: DeepLink,
}

/// Toast sound (D-09/D-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastAudio {
    /// Strategy A: `<audio src="file:///…wav"/>`.
    Custom { uri: String },
    /// `<audio silent="true"/>`: sound off, muted, or strategy B (the app
    /// plays the WAV itself).
    Silent,
    /// No `<audio>` element: the Windows default notification sound.
    Default,
}

/// Everything needed to render one toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    /// Id of the `notifications` row; also the single-use action token.
    pub notification_id: String,
    pub title: String,
    pub body: String,
    /// Link opened when the toast body is clicked.
    pub launch: DeepLink,
    /// At most [`super::toast_xml::MAX_BUTTONS`] buttons.
    pub buttons: Vec<ToastButton>,
    pub audio: ToastAudio,
}
