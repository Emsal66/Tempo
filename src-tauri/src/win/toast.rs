//! Showing core-built toast XML through WinRT (SHELL-05, D-08).
//!
//! The XML comes from `mornfold_core::notify::toast_xml` (escaped by
//! quick-xml, protocol activation on the body and buttons). This module
//! only loads it into an `XmlDocument` and shows it under the right
//! AppUserModelID. tauri-winrt-notification and tauri-plugin-notification
//! are deliberately not used: neither can set `launch`, `activationType`
//! and custom `<audio>` together (RESEARCH finding 1).

#![cfg(windows)]

use tauri::AppHandle;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{
    NotificationSetting, ToastNotification, ToastNotificationManager,
};
use windows::core::HSTRING;

use crate::notifier;

/// Windows PowerShell's AUMID. Only debug/dev executables under `target\`
/// use it: they have no Start Menu shortcut carrying our identifier, so
/// Windows would drop their toasts (Pitfall 1).
pub const POWERSHELL_AUMID: &str =
    "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

/// The AUMID toasts are shown under.
///
/// Installed builds use the bundle identifier: Tauri's NSIS installer sets
/// `System.AppUserModel.ID = identifier` on the Start Menu shortcut, which
/// gives the toast the Mornfold name and icon. Executables running from
/// `…\target\debug` or `…\target\release` use [`POWERSHELL_AUMID`].
pub fn aumid(app: &AppHandle) -> String {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_string_lossy().into_owned()))
        .unwrap_or_default();
    notifier::aumid_for(&exe_dir, &app.config().identifier, POWERSHELL_AUMID)
}

/// Loads `xml` and shows it as a toast under `aumid`.
pub fn show(aumid: &str, xml: &str) -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))?.Show(&toast)
}

/// Whether Windows currently allows toasts for `aumid` (the per-app switch
/// and group policy). Unknown states count as disabled.
pub fn toasts_enabled(aumid: &str) -> bool {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))
        .and_then(|notifier| notifier.Setting())
        .is_ok_and(|setting| setting == NotificationSetting::Enabled)
}
