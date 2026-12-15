//! Tray menu and icon model — plan 01-08.
//!
//! A pure description of what the system tray shows (D-11, D-12, D-13, D-02,
//! SHELL-02, SHELL-06). The Windows shell (plan 01-13) rebuilds the native
//! menu, tooltip and icon from [`TrayModel`] whenever state changes, so all
//! behaviour here is snapshot-tested on Linux. Every label comes from the
//! shared catalog; this module holds no user-facing literals.

use jiff::Zoned;
use serde::{Serialize, Serializer};

use crate::i18n::Catalog;
use crate::relative_time::{last_check_label, pause_label};
use crate::state::{Health, PauseState};

/// Windows tray tooltips (`NOTIFYICONDATAW::szTip`) hold 127 characters.
pub const MAX_TOOLTIP_CHARS: usize = 127;

/// Separator between tooltip parts.
const TOOLTIP_SEP: &str = " · ";

/// Stable ids of tray menu items. The shell passes `as_str()` to the native
/// menu and maps clicks back with [`MenuId::parse`]; unknown ids are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuId {
    Open,
    StatusLine,
    PauseStatusLine,
    PauseOneHour,
    PauseUntilTomorrow,
    PauseIndefinite,
    Resume,
    RestartAndUpdate,
    Quit,
}

impl MenuId {
    const ALL: [MenuId; 9] = [
        MenuId::Open,
        MenuId::StatusLine,
        MenuId::PauseStatusLine,
        MenuId::PauseOneHour,
        MenuId::PauseUntilTomorrow,
        MenuId::PauseIndefinite,
        MenuId::Resume,
        MenuId::RestartAndUpdate,
        MenuId::Quit,
    ];

    /// Native menu item id.
    pub fn as_str(&self) -> &'static str {
        match self {
            MenuId::Open => "open",
            MenuId::StatusLine => "status",
            MenuId::PauseStatusLine => "pause_status",
            MenuId::PauseOneHour => "pause_1h",
            MenuId::PauseUntilTomorrow => "pause_tomorrow",
            MenuId::PauseIndefinite => "pause_indefinite",
            MenuId::Resume => "resume",
            MenuId::RestartAndUpdate => "restart_update",
            MenuId::Quit => "quit",
        }
    }

    /// Inverse of [`MenuId::as_str`]; `None` for anything else (T-01-08-03).
    pub fn parse(s: &str) -> Option<MenuId> {
        MenuId::ALL.into_iter().find(|id| id.as_str() == s)
    }
}

impl Serialize for MenuId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// One entry of the right-click menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum MenuEntry {
    Item {
        id: MenuId,
        label: String,
        enabled: bool,
    },
    Submenu {
        label: String,
        items: Vec<MenuEntry>,
    },
    Separator,
}

/// Which pre-rendered tray icon variant to show (D-12). A count does not fit
/// legibly on a 16 px icon, so `Unread` is a dot variant and the exact count
/// lives in the tooltip (ADR 0002, assumption A8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Normal,
    Unread,
    Paused,
    Error,
}

/// Everything the tray reflects.
#[derive(Debug, Clone)]
pub struct TrayModel {
    /// Active pause, if any (D-13).
    pub paused: Option<PauseState>,
    /// Version of a downloaded update waiting for a restart (D-02).
    pub update_ready: Option<String>,
    /// Last successful background check, unix ms (SHELL-06).
    pub last_check_ms: Option<i64>,
    /// Unread notification count (D-12).
    pub unread: u32,
    /// Background health; `Error` dims the icon (D-12).
    pub health: Health,
}

impl Default for TrayModel {
    fn default() -> Self {
        TrayModel {
            paused: None,
            update_ready: None,
            last_check_ms: None,
            unread: 0,
            health: Health::Ok,
        }
    }
}

impl TrayModel {
    /// Right-click menu (D-11): Aç, last-check line, pause submenu (or pause
    /// status + resume when paused), restart-and-update when ready, separator,
    /// quit.
    pub fn menu(&self, now: &Zoned, cat: &Catalog) -> Vec<MenuEntry> {
        let now_ms = now.timestamp().as_millisecond();
        let mut menu = vec![
            item(MenuId::Open, cat.t("tray.open"), true),
            item(
                MenuId::StatusLine,
                last_check_label(self.last_check_ms, now_ms, cat),
                false,
            ),
        ];

        match &self.paused {
            Some(state) => {
                menu.push(item(
                    MenuId::PauseStatusLine,
                    pause_label(state, now, cat),
                    false,
                ));
                menu.push(item(MenuId::Resume, cat.t("pause.resume"), true));
            }
            None => menu.push(MenuEntry::Submenu {
                label: cat.t("pause.menu"),
                items: vec![
                    item(MenuId::PauseOneHour, cat.t("pause.oneHour"), true),
                    item(
                        MenuId::PauseUntilTomorrow,
                        cat.t("pause.untilTomorrow"),
                        true,
                    ),
                    item(MenuId::PauseIndefinite, cat.t("pause.indefinite"), true),
                ],
            }),
        }

        if self.update_ready.is_some() {
            menu.push(item(
                MenuId::RestartAndUpdate,
                cat.t("tray.restartUpdate"),
                true,
            ));
        }

        menu.push(MenuEntry::Separator);
        menu.push(item(MenuId::Quit, cat.t("tray.quit"), true));
        menu
    }

    /// Hover tooltip (D-12, SHELL-06): app name, last check, unread count,
    /// pause state and error, joined with " · " and capped at
    /// [`MAX_TOOLTIP_CHARS`] characters.
    pub fn tooltip(&self, now: &Zoned, cat: &Catalog) -> String {
        let now_ms = now.timestamp().as_millisecond();
        let mut parts = vec![
            cat.t("app.name"),
            last_check_label(self.last_check_ms, now_ms, cat),
        ];
        if self.unread > 0 {
            let count = self.unread.to_string();
            parts.push(cat.t_args("tray.unread", &[("count", &count)]));
        }
        if let Some(state) = &self.paused {
            parts.push(pause_label(state, now, cat));
        }
        if self.health == Health::Error {
            parts.push(cat.t("tray.error"));
        }
        truncate_chars(&parts.join(TOOLTIP_SEP), MAX_TOOLTIP_CHARS)
    }

    /// Icon variant, by priority Error > Paused > Unread > Normal (D-12).
    pub fn icon(&self) -> TrayIconKind {
        if self.health == Health::Error {
            TrayIconKind::Error
        } else if self.paused.is_some() {
            TrayIconKind::Paused
        } else if self.unread > 0 {
            TrayIconKind::Unread
        } else {
            TrayIconKind::Normal
        }
    }
}

fn item(id: MenuId, label: String, enabled: bool) -> MenuEntry {
    MenuEntry::Item { id, label, enabled }
}

/// Cuts `text` to at most `max` chars, ending with an ellipsis when cut.
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
