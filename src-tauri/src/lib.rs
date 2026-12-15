//! Mornfold desktop shell.
//!
//! A thin layer over `mornfold-core`: plugin wiring, window lifecycle and
//! typed IPC. Business logic lives in core so it builds and tests on Linux.
//! Later shell plans extend `run`/`setup` (toasts 01-14, updater 01-16).

pub mod commands;
pub mod deeplink;
pub mod error;
pub mod events;
pub mod ipc;
pub mod logging;
pub mod notifier;
pub mod runtime;
pub mod state;
pub mod status;
pub mod tray;
pub mod vault_rt;
pub mod win;
pub mod window;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use mornfold_core::clock::{Clock, SystemClock};
use mornfold_core::startup::StartupArgs;
use tauri::{App, Manager, RunEvent, Window, WindowEvent};
use tauri_plugin_deep_link::DeepLinkExt as _;
use tauri_plugin_log::{RotationStrategy, Target, TargetKind};
use tauri_plugin_window_state::StateFlags;

use crate::state::AppState;

/// If the UI has not called `ui_ready` this long after start, show the window
/// anyway so a broken frontend never leaves an invisible app (T-01-09-06).
const UI_READY_FALLBACK: Duration = Duration::from_secs(3);

/// Entry point used by `main.rs`.
pub fn run() {
    let specta = ipc::builder();

    let app = tauri::Builder::default()
        // Plugins initialise in registration order. single-instance MUST be
        // first so a second process exits before any other plugin runs
        // (SHELL-04). With its `deep-link` feature it forwards mornfold://
        // URLs to the deep-link plugin; plain second launches focus us.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let args = StartupArgs::parse(&argv);
            if args.deep_link.is_none() {
                window::show_and_focus(app);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--minimized")
                .app_name("Mornfold")
                .build(),
        )
        // VISIBLE is excluded, otherwise restoring state would show the
        // window during a --minimized autostart (Pitfall 4, D-07).
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::all() - StateFlags::VISIBLE)
                .build(),
        )
        .plugin(log_plugin())
        .plugin(tauri_plugin_opener::init())
        .plugin(prevent_default_plugin())
        .invoke_handler(specta.invoke_handler())
        .setup(move |app| {
            specta.mount_events(app);
            setup(app)
        })
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .expect("Mornfold başlatılamadı");

    app.run(|app, event| match event {
        // Keep the tray app alive if a window is ever destroyed. An explicit
        // `app.exit(0)` ("Çık") carries `Some(0)` and still exits.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        // Stop the scheduler and checkpoint the DB (bounded, never blocking
        // on a runtime thread: T-01-13-06).
        RunEvent::Exit => runtime::shutdown_blocking(app),
        _ => {}
    });
}

/// Rotating local log files only. Logs are never forwarded to the webview,
/// so they cannot show up in DevTools (T-01-09-04). Every record goes
/// through the redacting `logging::format_line` (Pitfall 9), and HTTP
/// internals are capped at Warn so request details are never logged.
fn log_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let mut targets = vec![Target::new(TargetKind::LogDir {
        file_name: Some("mornfold".into()),
    })];
    if cfg!(debug_assertions) {
        targets.push(Target::new(TargetKind::Stdout));
    }
    tauri_plugin_log::Builder::new()
        .targets(targets)
        .rotation_strategy(RotationStrategy::KeepSome(5))
        .max_file_size(2_000_000)
        .level(log::LevelFilter::Info)
        .level_for("tauri", log::LevelFilter::Warn)
        .level_for("sqlx", log::LevelFilter::Warn)
        .level_for("reqwest", log::LevelFilter::Warn)
        .level_for("hyper", log::LevelFilter::Warn)
        .level_for("hyper_util", log::LevelFilter::Warn)
        .level_for("rustls", log::LevelFilter::Warn)
        .format(|out, message, record| {
            out.finish(format_args!(
                "{}{}",
                logging::timestamp(),
                logging::format_line(record.level(), record.target(), &message.to_string())
            ))
        })
        .build()
}

/// Release builds block browser shortcuts (F5, Ctrl+P, context menu...).
/// Debug builds keep reload, DevTools and the context menu.
fn prevent_default_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    #[cfg(debug_assertions)]
    {
        tauri_plugin_prevent_default::debug()
    }
    #[cfg(not(debug_assertions))]
    {
        tauri_plugin_prevent_default::init()
    }
}

fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let args = StartupArgs::parse(std::env::args());

    // %LOCALAPPDATA%\com.mornfold.desktop: non-roaming (T-01-09-05).
    let dir = app.path().app_local_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let pool = tauri::async_runtime::block_on(mornfold_core::db::open(&dir.join("mornfold.db")))?;

    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    // D-18: master key in Credential Manager (Windows); never fails, a
    // problem shows up as a vault status banner in the UI.
    let (vault, tester) =
        tauri::async_runtime::block_on(vault_rt::init(app.handle(), pool.clone(), clock.clone()));

    // SHELL-06: the scheduler lives in this process. `awake_since_ms` starts
    // at process start (AppState::new), so startup never reports a stale
    // heartbeat as an error.
    let scheduler = Arc::new(runtime::build_scheduler(pool.clone(), clock.clone()));
    let (runtime_parts, runtime_inputs) = runtime::channels(scheduler.clone());
    app.manage(AppState::new(
        pool,
        clock,
        args.clone(),
        vault,
        tester,
        runtime_parts,
    ));
    // The tray exists before the first publish. A tray failure is logged,
    // not fatal: the window and the background runtime still work.
    if let Err(e) = tray::init(app.handle()) {
        log::error!("tepsi simgesi oluşturulamadı: {e}");
    }
    let handles = runtime::start(app.handle(), scheduler, runtime_inputs);
    app.manage(handles);
    init_deep_links(app, &args);

    log::info!(
        "Mornfold {} başlatıldı (minimized={})",
        app.package_info().version,
        args.minimized
    );

    if !args.minimized {
        // Normally `ui_ready` reveals the window after the first frame (no
        // white flash). This is only the safety net.
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(UI_READY_FALLBACK).await;
            let Some(state) = handle.try_state::<AppState>() else {
                return;
            };
            if !state.ui_ready.load(Ordering::SeqCst)
                && state.show_on_ready.swap(false, Ordering::SeqCst)
            {
                log::warn!("arayüz hazır sinyali gelmedi; pencere yine de gösteriliyor");
                window::show_and_focus(&handle);
            }
        });
    }
    // When minimized (autostart), never show anything (D-07).

    Ok(())
}

/// Routes `mornfold://` activations (toast clicks) through `deeplink`.
///
/// Warm: the plugin's open-url event, which also receives URLs forwarded by
/// a second instance (single-instance `deep-link` feature). Cold: the URL
/// this process was launched with. A toast launch is not `--minimized`, so
/// the window shows once the UI is ready (`pending_nav`).
fn init_deep_links(app: &App, args: &StartupArgs) {
    // Dev builds are not installed, so nothing registered the scheme; point
    // it at this executable. Installed builds are registered by NSIS.
    #[cfg(all(windows, debug_assertions))]
    if let Err(e) = app.deep_link().register_all() {
        log::warn!("mornfold şeması kaydedilemedi: {e}");
    }

    let handle = app.handle().clone();
    app.deep_link().on_open_url(move |event| {
        for url in event.urls() {
            deeplink::spawn_handle(&handle, url.to_string());
        }
    });

    let cold = match app.deep_link().get_current() {
        Ok(urls) => urls.and_then(|urls| urls.into_iter().next().map(|u| u.to_string())),
        Err(e) => {
            log::warn!("başlangıç bağlantısı okunamadı: {e}");
            None
        }
    }
    .or_else(|| args.deep_link.clone());
    if let Some(url) = cold {
        deeplink::spawn_handle(app.handle(), url);
    }
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    match event {
        // D-14: X hides the window silently; the process keeps running.
        WindowEvent::CloseRequested { api, .. } if window.label() == window::MAIN => {
            api.prevent_close();
            if let Err(e) = window.hide() {
                log::warn!("pencere gizlenemedi: {e}");
            }
        }
        WindowEvent::Focused(false) if window.label() == window::MAIN => {
            if let Some(state) = window.try_state::<AppState>() {
                state
                    .last_blur_ms
                    .store(state.clock.now_ms(), Ordering::SeqCst);
            }
        }
        _ => {}
    }
}
