//! System tray (SHELL-02, SHELL-06, D-11..D-13): icon, tooltip and menu are
//! rendered from the pure core [`TrayModel`]; this file holds no labels
//! (every string comes from `Catalog::turkish()` through the model).
//!
//! - Left click (mouse-up only, Pitfall 12) toggles the main window.
//! - Right click opens Aç · son kontrol · Tümünü duraklat ▸ · Çık.
//! - Hover refreshes the tooltip with a fresh relative time; `status::publish`
//!   (every tick and every 60 s) refreshes menu, tooltip and icon.
//! - Menu callbacks are sync: they only spawn async work, never block on it.

use std::sync::Mutex;

use mornfold_core::i18n::Catalog;
use mornfold_core::pause;
use mornfold_core::state::{PauseChoice, StatusSnapshot, UpdateState};
use mornfold_core::tray_model::{MenuEntry, MenuId, TrayIconKind, TrayModel};
use tauri::image::Image;
use tauri::menu::{IsMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::state::{AppState, lock};
use crate::{status, window};

/// Id of the single tray icon.
const TRAY_ID: &str = "main";

/// Last rendered menu and icon, so unchanged parts are not re-sent to the OS.
struct Rendered {
    menu: Option<Vec<MenuEntry>>,
    icon: Option<(TrayIconKind, bool)>,
}

static RENDERED: Mutex<Rendered> = Mutex::new(Rendered {
    menu: None,
    icon: None,
});

/// Creates the tray icon with the default (empty) model.
pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let cat = Catalog::turkish();
    let model = TrayModel::default();
    let now = app.state::<AppState>().clock.now_zoned();
    let entries = model.menu(&now, cat);
    let menu = render_menu(app, &entries)?;
    let light = light_theme();
    let kind = model.icon();

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(icon_bytes(kind, light))?)
        .tooltip(cat.t("app.name"))
        .show_menu_on_left_click(false)
        .menu(&menu)
        .on_tray_icon_event(|tray, event| on_tray_event(tray.app_handle(), event))
        .on_menu_event(|app, event| match MenuId::parse(event.id().as_ref()) {
            Some(id) => handle_menu(app, id),
            // T-01-13-03: unknown ids are ignored.
            None => log::debug!("bilinmeyen tepsi menü öğesi yok sayıldı"),
        })
        .build(app)?;

    let mut rendered = lock(&RENDERED);
    rendered.menu = Some(entries);
    rendered.icon = Some((kind, light));
    Ok(())
}

fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
    match event {
        // Click fires for Down and Up; only Up toggles (Pitfall 12).
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => window::toggle(app),
        TrayIconEvent::Enter { .. } => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { refresh_tooltip(&app).await });
        }
        _ => {}
    }
}

/// Re-renders only the tooltip with a fresh "son kontrol: X dk önce".
async fn refresh_tooltip(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match status::build_snapshot(app).await {
        Ok(snap) => {
            let now = app.state::<AppState>().clock.now_zoned();
            let tooltip = model_from(&snap).tooltip(&now, Catalog::turkish());
            if let Err(e) = tray.set_tooltip(Some(tooltip)) {
                log::warn!("tepsi ipucu güncellenemedi: {e}");
            }
        }
        Err(e) => log::warn!("tepsi ipucu için durum alınamadı: {e}"),
    }
}

/// Applies a status snapshot to the tray: menu (if changed), tooltip and
/// icon (only when the variant or the system theme changed).
pub async fn refresh(app: &AppHandle, snapshot: &StatusSnapshot) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let cat = Catalog::turkish();
    let model = model_from(snapshot);
    let now = app.state::<AppState>().clock.now_zoned();

    let entries = model.menu(&now, cat);
    let menu_changed = lock(&RENDERED).menu.as_ref() != Some(&entries);
    if menu_changed {
        match render_menu(app, &entries).and_then(|menu| tray.set_menu(Some(menu))) {
            Ok(()) => lock(&RENDERED).menu = Some(entries),
            Err(e) => log::warn!("tepsi menüsü güncellenemedi: {e}"),
        }
    }

    if let Err(e) = tray.set_tooltip(Some(model.tooltip(&now, cat))) {
        log::warn!("tepsi ipucu güncellenemedi: {e}");
    }

    let icon = (model.icon(), light_theme());
    if lock(&RENDERED).icon != Some(icon) {
        let result = Image::from_bytes(icon_bytes(icon.0, icon.1))
            .and_then(|image| tray.set_icon(Some(image)));
        match result {
            Ok(()) => lock(&RENDERED).icon = Some(icon),
            Err(e) => log::warn!("tepsi simgesi güncellenemedi: {e}"),
        }
    }
}

/// Maps a status snapshot onto the core tray model.
fn model_from(snap: &StatusSnapshot) -> TrayModel {
    TrayModel {
        paused: snap.pause.clone(),
        update_ready: match &snap.update {
            UpdateState::Ready { version } => Some(version.clone()),
            _ => None,
        },
        last_check_ms: snap.last_check_at_ms,
        unread: snap.unread,
        health: snap.health,
    }
}

/// Runs the action behind a tray menu item. Sync (main thread): async work
/// is spawned, never awaited here.
pub fn handle_menu(app: &AppHandle, id: MenuId) {
    match id {
        MenuId::Open => window::show_and_focus(app),
        MenuId::PauseOneHour => spawn_pause(app, Some(PauseChoice::OneHour)),
        MenuId::PauseUntilTomorrow => spawn_pause(app, Some(PauseChoice::UntilTomorrow)),
        MenuId::PauseIndefinite => spawn_pause(app, Some(PauseChoice::Indefinite)),
        MenuId::Resume => spawn_pause(app, None),
        MenuId::Quit => {
            log::info!("tepsiden çıkış istendi");
            if let Some(state) = app.try_state::<AppState>() {
                let _ = state.shutdown_tx.send(true);
            }
            // RunEvent::Exit then runs runtime::shutdown_blocking.
            app.exit(0);
        }
        MenuId::RestartAndUpdate => {
            // T-01-13-04: the item is only rendered when an update is ready;
            // this re-checks the state before doing anything.
            let ready = app
                .try_state::<AppState>()
                .is_some_and(|state| matches!(*lock(&state.update), UpdateState::Ready { .. }));
            if ready {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { install_update(&app).await });
            } else {
                log::info!("güncelleme hazır değil");
            }
        }
        MenuId::StatusLine | MenuId::PauseStatusLine => {}
    }
}

/// Restart-and-update entry point. Plan 01-16 replaces the body with the
/// updater's async install path; until then no update can become `Ready`.
async fn install_update(_app: &AppHandle) {
    log::warn!("güncelleme kurulumu bu sürümde bağlı değil");
}

/// `Some(choice)` pauses, `None` resumes; then kicks and publishes.
fn spawn_pause(app: &AppHandle, choice: Option<PauseChoice>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let result = match choice {
            Some(choice) => pause::set(&state.pool, choice, state.clock.as_ref())
                .await
                .map(|_| ()),
            None => pause::clear(&state.pool).await,
        };
        match result {
            Ok(()) => {
                log::info!("tepsiden duraklatma değişti: {choice:?}");
                let _ = state.kick_tx.send(());
            }
            Err(e) => log::warn!("duraklatma değiştirilemedi: {e}"),
        }
        status::publish(&app).await;
    });
}

/// Renders model entries into a native menu.
fn render_menu(app: &AppHandle, entries: &[MenuEntry]) -> tauri::Result<Menu<Wry>> {
    let items = entries
        .iter()
        .map(|entry| render_entry(app, entry))
        .collect::<tauri::Result<Vec<_>>>()?;
    let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    Menu::with_items(app, &refs)
}

fn render_entry(app: &AppHandle, entry: &MenuEntry) -> tauri::Result<MenuItemKind<Wry>> {
    Ok(match entry {
        MenuEntry::Item { id, label, enabled } => MenuItemKind::MenuItem(MenuItem::with_id(
            app,
            id.as_str(),
            label,
            *enabled,
            None::<&str>,
        )?),
        MenuEntry::Submenu { label, items } => {
            let children = items
                .iter()
                .map(|child| render_entry(app, child))
                .collect::<tauri::Result<Vec<_>>>()?;
            let refs: Vec<&dyn IsMenuItem<Wry>> =
                children.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
            MenuItemKind::Submenu(Submenu::with_items(app, label, true, &refs)?)
        }
        MenuEntry::Separator => MenuItemKind::Predefined(PredefinedMenuItem::separator(app)?),
    })
}

/// Pre-rendered 32×32 variants (plan 01-03). `light` = light taskbar, so
/// the dark glyph set.
fn icon_bytes(kind: TrayIconKind, light: bool) -> &'static [u8] {
    match (light, kind) {
        (false, TrayIconKind::Normal) => include_bytes!("../icons/tray/dark/normal.png"),
        (false, TrayIconKind::Unread) => include_bytes!("../icons/tray/dark/unread.png"),
        (false, TrayIconKind::Paused) => include_bytes!("../icons/tray/dark/paused.png"),
        (false, TrayIconKind::Error) => include_bytes!("../icons/tray/dark/error.png"),
        (true, TrayIconKind::Normal) => include_bytes!("../icons/tray/light/normal.png"),
        (true, TrayIconKind::Unread) => include_bytes!("../icons/tray/light/unread.png"),
        (true, TrayIconKind::Paused) => include_bytes!("../icons/tray/light/paused.png"),
        (true, TrayIconKind::Error) => include_bytes!("../icons/tray/light/error.png"),
    }
}

/// Whether the taskbar uses the light theme (`SystemUsesLightTheme` = 1).
#[cfg(windows)]
fn light_theme() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .map(|value| value == 1)
        .unwrap_or(false)
}

/// Non-Windows dev builds use the dark-taskbar set.
#[cfg(not(windows))]
fn light_theme() -> bool {
    false
}
