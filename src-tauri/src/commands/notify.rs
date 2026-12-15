//! Notification and sound commands (SHELL-05, D-09, D-10, D-12).
//!
//! The Bildirimler settings section (plan 01-15) uses these; the toast
//! itself is built and shown by `notifier`.

use mornfold_core::i18n::Catalog;
use mornfold_core::notify::{KNOWN_SOURCES, Route, SoundSettings, sound};
use tauri::{AppHandle, State};

use crate::error::AppError;
use crate::notifier::{self, ButtonKind, NotificationRequest};
use crate::state::AppState;

/// Sends the test notification ("Aç" + "Sessize al") and returns its id.
#[tauri::command]
#[specta::specta]
pub async fn notify_test(app: AppHandle) -> Result<String, AppError> {
    let cat = Catalog::turkish();
    let id = notifier::send(
        &app,
        NotificationRequest {
            source: "system",
            title: cat.t("toast.test.title"),
            body: cat.t("toast.test.body"),
            route: Route::Settings,
            buttons: vec![ButtonKind::Open, ButtonKind::Mute],
        },
    )
    .await?;
    log::info!("deneme bildirimi gönderildi");
    Ok(id)
}

/// The current sound settings.
#[tauri::command]
#[specta::specta]
pub async fn sound_settings_get(state: State<'_, AppState>) -> Result<SoundSettings, AppError> {
    Ok(sound::load(&state.pool).await?)
}

/// Saves sound settings. Per-source switches are accepted only for
/// [`KNOWN_SOURCES`].
#[tauri::command]
#[specta::specta]
pub async fn sound_settings_set(
    state: State<'_, AppState>,
    settings: SoundSettings,
) -> Result<SoundSettings, AppError> {
    validate(&settings)?;
    sound::save(&state.pool, &settings, state.clock.now_ms()).await?;
    Ok(settings)
}

/// Ends a "Sessize al" mute early.
#[tauri::command]
#[specta::specta]
pub async fn sound_unmute(state: State<'_, AppState>) -> Result<SoundSettings, AppError> {
    let mut settings = sound::load(&state.pool).await?;
    settings.muted_until_ms = None;
    sound::save(&state.pool, &settings, state.clock.now_ms()).await?;
    Ok(settings)
}

/// Marks every notification read (the Bildirimler section, plan 01-15) and
/// returns how many changed.
#[tauri::command]
#[specta::specta]
pub async fn notifications_mark_all_read(app: AppHandle) -> Result<u32, AppError> {
    notifier::mark_all_read_and_publish(app).await
}

fn validate(settings: &SoundSettings) -> Result<(), AppError> {
    match settings
        .per_source
        .keys()
        .find(|key| !KNOWN_SOURCES.contains(&key.as_str()))
    {
        Some(_) => Err(AppError::Invalid("bilinmeyen bildirim kaynağı".into())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_settings_known_sources_only() {
        let mut settings = SoundSettings::default();
        settings.per_source.insert("updates".into(), false);
        settings.per_source.insert("system".into(), true);
        assert!(validate(&settings).is_ok());
        settings.per_source.insert("gmail".into(), true);
        assert!(matches!(validate(&settings), Err(AppError::Invalid(_))));
    }
}
