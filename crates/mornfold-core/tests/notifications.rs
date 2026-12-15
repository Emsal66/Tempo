//! Notification store, single-use action tokens and sound policy
//! (plan 01-07, D-08/D-09/D-10, threats T-01-07-01/04).

use std::collections::BTreeMap;

use mornfold_core::db;
use mornfold_core::notify::sound::{
    self, KNOWN_SOURCES, SoundPlan, SoundSettings, SoundStrategy, apply_mute, decide, file_uri,
};
use mornfold_core::notify::store::{
    self, Authorized, TOKEN_TTL_MS, TokenError, authorize, consume_token, mark_all_read, mark_read,
    source_of, unread_count,
};
use mornfold_core::notify::{ActAction, DeepLink, MuteDuration, Route, ToastAudio};
use mornfold_core::settings;
use sqlx::SqlitePool;

const T0: i64 = 1_760_000_000_000;
const WAV: &str = "file:///C:/x/mornfold-ping.wav";
/// A syntactically valid ULID that is never created by the store.
const STRANGER: &str = "01JD8X5Q0Z8K3M4N5P6Q7R8S9T";

async fn pool() -> SqlitePool {
    db::open_memory().await.expect("open memory db")
}

async fn new_notification(pool: &SqlitePool, now: i64) -> String {
    store::create(pool, "system", "Başlık", "Gövde", Route::Settings, now)
        .await
        .expect("create notification")
}

fn mute_link(id: &str) -> DeepLink {
    DeepLink::Act {
        action: ActAction::Mute {
            duration: MuteDuration::OneHour,
        },
        notification_id: id.to_owned(),
    }
}

async fn read_at(pool: &SqlitePool, id: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT read_at FROM notifications WHERE id = ?1")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("row exists")
}

async fn consumed_at(pool: &SqlitePool, id: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT consumed_at FROM notifications WHERE id = ?1")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("row exists")
}

#[tokio::test]
async fn notifications_token_single_use() {
    let pool = pool().await;
    let id = new_notification(&pool, T0).await;
    assert_eq!(id.len(), 26, "ULID id");

    let first = authorize(&pool, &mute_link(&id), T0 + 1_000).await.unwrap();
    assert_eq!(first, Authorized::Mute(MuteDuration::OneHour));
    assert_eq!(consumed_at(&pool, &id).await, Some(T0 + 1_000));

    let second = authorize(&pool, &mute_link(&id), T0 + 2_000).await;
    assert!(matches!(second, Err(TokenError::AlreadyUsed)), "{second:?}");

    // The update action uses the same token rules.
    let id2 = new_notification(&pool, T0).await;
    let update = DeepLink::Act {
        action: ActAction::Update,
        notification_id: id2.clone(),
    };
    assert_eq!(
        authorize(&pool, &update, T0 + 1).await.unwrap(),
        Authorized::Update
    );
    assert!(matches!(
        consume_token(&pool, &id2, T0 + 2).await,
        Err(TokenError::AlreadyUsed)
    ));
}

#[tokio::test]
async fn notifications_act_marks_read() {
    let pool = pool().await;
    let id1 = new_notification(&pool, T0).await;
    let id2 = new_notification(&pool, T0).await;
    assert_ne!(id1, id2);
    assert_eq!(unread_count(&pool).await.unwrap(), 2);

    authorize(&pool, &mute_link(&id1), T0 + 5).await.unwrap();
    assert_eq!(unread_count(&pool).await.unwrap(), 1);
    assert_eq!(read_at(&pool, &id1).await, Some(T0 + 5));

    // An expired token changes nothing.
    let late = T0 + TOKEN_TTL_MS + 1;
    assert!(matches!(
        authorize(&pool, &mute_link(&id2), late).await,
        Err(TokenError::Expired)
    ));
    assert_eq!(read_at(&pool, &id2).await, None);

    // An unknown token changes nothing.
    assert!(matches!(
        authorize(&pool, &mute_link(STRANGER), T0 + 6).await,
        Err(TokenError::Unknown)
    ));
    assert_eq!(unread_count(&pool).await.unwrap(), 1);

    // A token that was already read keeps its first read_at when consumed.
    let id3 = new_notification(&pool, T0).await;
    mark_read(&pool, &id3, T0 + 10).await.unwrap();
    consume_token(&pool, &id3, T0 + 20).await.unwrap();
    assert_eq!(read_at(&pool, &id3).await, Some(T0 + 10));
}

#[tokio::test]
async fn notifications_token_unknown() {
    let pool = pool().await;
    let result = authorize(&pool, &mute_link(STRANGER), T0).await;
    assert!(matches!(result, Err(TokenError::Unknown)), "{result:?}");
    let result = consume_token(&pool, &ulid_like_fresh(), T0).await;
    assert!(matches!(result, Err(TokenError::Unknown)), "{result:?}");
}

/// Another valid ULID, built at runtime.
fn ulid_like_fresh() -> String {
    "7ZZZZZZZZZZZZZZZZZZZZZZZZZ".to_owned()
}

#[tokio::test]
async fn notifications_token_expired() {
    let pool = pool().await;
    let id = new_notification(&pool, T0).await;

    let result = authorize(&pool, &mute_link(&id), T0 + TOKEN_TTL_MS + 1).await;
    assert!(matches!(result, Err(TokenError::Expired)), "{result:?}");
    assert_eq!(consumed_at(&pool, &id).await, None, "stays unconsumed");

    // Exactly at the TTL boundary the token is still valid.
    let id2 = new_notification(&pool, T0).await;
    assert_eq!(
        authorize(&pool, &mute_link(&id2), T0 + TOKEN_TTL_MS)
            .await
            .unwrap(),
        Authorized::Mute(MuteDuration::OneHour)
    );
    assert_eq!(TOKEN_TTL_MS, 7 * 24 * 3_600_000);
}

#[tokio::test]
async fn notifications_open_needs_no_token() {
    let pool = pool().await;
    let open = DeepLink::Open {
        route: Route::Settings,
        notification_id: None,
    };
    assert_eq!(
        authorize(&pool, &open, T0).await.unwrap(),
        Authorized::Navigate(Route::Settings)
    );

    let id = new_notification(&pool, T0).await;
    let open_with_id = DeepLink::Open {
        route: Route::Status,
        notification_id: Some(id.clone()),
    };
    assert_eq!(
        authorize(&pool, &open_with_id, T0 + 3).await.unwrap(),
        Authorized::Navigate(Route::Status)
    );
    assert_eq!(read_at(&pool, &id).await, Some(T0 + 3));
    assert_eq!(consumed_at(&pool, &id).await, None, "open never consumes");
    // Opening twice is fine and keeps the first read time.
    authorize(&pool, &open_with_id, T0 + 9).await.unwrap();
    assert_eq!(read_at(&pool, &id).await, Some(T0 + 3));
    // The token is still usable for an action afterwards.
    authorize(&pool, &mute_link(&id), T0 + 10).await.unwrap();

    // Unknown ids on open links are ignored, navigation still happens.
    let stranger = DeepLink::Open {
        route: Route::Home,
        notification_id: Some(STRANGER.to_owned()),
    };
    assert_eq!(
        authorize(&pool, &stranger, T0).await.unwrap(),
        Authorized::Navigate(Route::Home)
    );
}

#[tokio::test]
async fn notifications_unread_count() {
    let pool = pool().await;
    assert_eq!(unread_count(&pool).await.unwrap(), 0);
    let a = new_notification(&pool, T0).await;
    new_notification(&pool, T0 + 1).await;
    new_notification(&pool, T0 + 2).await;
    assert_eq!(unread_count(&pool).await.unwrap(), 3);

    mark_read(&pool, &a, T0 + 10).await.unwrap();
    assert_eq!(unread_count(&pool).await.unwrap(), 2);
    // mark_read is idempotent and ignores unknown ids.
    mark_read(&pool, &a, T0 + 20).await.unwrap();
    assert_eq!(read_at(&pool, &a).await, Some(T0 + 10));
    mark_read(&pool, STRANGER, T0 + 20).await.unwrap();

    assert_eq!(mark_all_read(&pool, T0 + 30).await.unwrap(), 2);
    assert_eq!(unread_count(&pool).await.unwrap(), 0);
    assert_eq!(mark_all_read(&pool, T0 + 40).await.unwrap(), 0);
    assert_eq!(read_at(&pool, &a).await, Some(T0 + 10));
}

#[tokio::test]
async fn notifications_source_of() {
    let pool = pool().await;
    let updates = store::create(&pool, "updates", "Güncelleme", "v2", Route::Settings, T0)
        .await
        .unwrap();
    let system = store::create(&pool, "system", "Sistem", "ok", Route::Status, T0)
        .await
        .unwrap();
    assert_eq!(
        source_of(&pool, &updates).await.unwrap().as_deref(),
        Some("updates")
    );
    assert_eq!(
        source_of(&pool, &system).await.unwrap().as_deref(),
        Some("system")
    );
    assert_eq!(source_of(&pool, STRANGER).await.unwrap(), None);

    let route: String = sqlx::query_scalar("SELECT route FROM notifications WHERE id = ?1")
        .bind(&system)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(route, "/status");
}

fn plan(audio: ToastAudio, app: bool) -> SoundPlan {
    SoundPlan {
        toast_audio: audio,
        app_should_play: app,
    }
}

#[test]
fn sound_decide_matrix() {
    let custom = || ToastAudio::Custom {
        uri: WAV.to_owned(),
    };
    let base = SoundSettings::default();
    assert!(base.enabled);
    assert_eq!(base.strategy, SoundStrategy::ToastAudio);

    // Strategy A.
    assert_eq!(decide(&base, "system", T0, WAV), plan(custom(), false));

    // Strategy B.
    let b = SoundSettings {
        strategy: SoundStrategy::AppPlayback,
        ..SoundSettings::default()
    };
    assert_eq!(
        decide(&b, "system", T0, WAV),
        plan(ToastAudio::Silent, true)
    );

    // Global off, for both strategies.
    for strategy in [SoundStrategy::ToastAudio, SoundStrategy::AppPlayback] {
        let off = SoundSettings {
            enabled: false,
            strategy,
            ..SoundSettings::default()
        };
        assert_eq!(
            decide(&off, "system", T0, WAV),
            plan(ToastAudio::Silent, false)
        );
    }

    // Per-source off only silences that source.
    let per_source = SoundSettings {
        per_source: BTreeMap::from([("updates".to_owned(), false)]),
        ..SoundSettings::default()
    };
    assert_eq!(
        decide(&per_source, "updates", T0, WAV),
        plan(ToastAudio::Silent, false)
    );
    assert_eq!(
        decide(&per_source, "system", T0, WAV),
        plan(custom(), false)
    );
    // An explicit `true` plays.
    let explicit_on = SoundSettings {
        per_source: BTreeMap::from([("updates".to_owned(), true)]),
        ..SoundSettings::default()
    };
    assert_eq!(
        decide(&explicit_on, "updates", T0, WAV),
        plan(custom(), false)
    );

    // Muted until the future → silent (both strategies); in the past → plays.
    for strategy in [SoundStrategy::ToastAudio, SoundStrategy::AppPlayback] {
        let muted = SoundSettings {
            strategy,
            muted_until_ms: Some(T0 + 1),
            ..SoundSettings::default()
        };
        assert_eq!(
            decide(&muted, "system", T0, WAV),
            plan(ToastAudio::Silent, false)
        );
    }
    let expired_mute = SoundSettings {
        muted_until_ms: Some(T0 - 1),
        ..SoundSettings::default()
    };
    assert_eq!(
        decide(&expired_mute, "system", T0, WAV),
        plan(custom(), false)
    );
    let mute_ends_now = SoundSettings {
        muted_until_ms: Some(T0),
        ..SoundSettings::default()
    };
    assert_eq!(
        decide(&mute_ends_now, "system", T0, WAV),
        plan(custom(), false)
    );

    assert_eq!(KNOWN_SOURCES, &["system", "updates"]);
}

#[test]
fn sound_apply_mute() {
    let base = SoundSettings::default();
    let muted = apply_mute(&base, MuteDuration::OneHour, T0);
    assert_eq!(muted.muted_until_ms, Some(T0 + 3_600_000));
    assert_eq!(muted.enabled, base.enabled);
    assert_eq!(muted.strategy, base.strategy);

    // A longer existing mute is never shortened.
    let long = SoundSettings {
        muted_until_ms: Some(T0 + 10 * 3_600_000),
        ..SoundSettings::default()
    };
    assert_eq!(
        apply_mute(&long, MuteDuration::OneHour, T0).muted_until_ms,
        Some(T0 + 10 * 3_600_000)
    );
}

#[tokio::test]
async fn sound_load_default_and_roundtrip() {
    let pool = pool().await;
    let loaded = sound::load(&pool).await.unwrap();
    assert_eq!(loaded, SoundSettings::default());
    assert!(loaded.enabled);
    assert_eq!(loaded.strategy, SoundStrategy::ToastAudio);

    let custom = SoundSettings {
        enabled: false,
        strategy: SoundStrategy::AppPlayback,
        per_source: BTreeMap::from([("updates".to_owned(), false), ("system".to_owned(), true)]),
        muted_until_ms: Some(T0 + 42),
    };
    sound::save(&pool, &custom, T0).await.unwrap();
    assert_eq!(sound::load(&pool).await.unwrap(), custom);

    // Stored as camelCase JSON under settings::KEY_SOUND.
    let raw: serde_json::Value = settings::get(&pool, settings::KEY_SOUND)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(raw["strategy"], "appPlayback");
    assert_eq!(raw["mutedUntilMs"], T0 + 42);
    assert_eq!(raw["perSource"]["updates"], false);
}

#[tokio::test]
async fn sound_load_tolerates_partial_and_corrupt_values() {
    let pool = pool().await;
    // Missing fields fall back to their defaults.
    settings::set(
        &pool,
        settings::KEY_SOUND,
        &serde_json::json!({ "enabled": false }),
        T0,
    )
    .await
    .unwrap();
    let loaded = sound::load(&pool).await.unwrap();
    assert!(!loaded.enabled);
    assert_eq!(loaded.strategy, SoundStrategy::ToastAudio);

    // A value of the wrong shape never blocks notifications.
    settings::set(&pool, settings::KEY_SOUND, &serde_json::json!([1, 2]), T0)
        .await
        .unwrap();
    assert_eq!(sound::load(&pool).await.unwrap(), SoundSettings::default());
}

#[test]
fn sound_file_uri() {
    assert_eq!(
        file_uri("C:\\Users\\Ömer Ş\\AppData\\Local\\Mornfold\\sounds\\mornfold-ping.wav"),
        "file:///C:/Users/%C3%96mer%20%C5%9E/AppData/Local/Mornfold/sounds/mornfold-ping.wav"
    );
    // Reserved characters are encoded; unreserved ones are kept.
    assert_eq!(
        file_uri("D:\\a#b?c&d%e\\x-y_z.~1.wav"),
        "file:///D:/a%23b%3Fc%26d%25e/x-y_z.~1.wav"
    );
    // Extended-length prefix that some path APIs return is dropped.
    assert_eq!(
        file_uri("\\\\?\\C:\\Program Files\\Mornfold\\ping.wav"),
        "file:///C:/Program%20Files/Mornfold/ping.wav"
    );
    // UNC share → file://server/share/…
    assert_eq!(
        file_uri("\\\\nas\\müzik\\ping.wav"),
        "file://nas/m%C3%BCzik/ping.wav"
    );
    assert_eq!(
        file_uri("\\\\?\\UNC\\nas\\share\\ping.wav"),
        "file://nas/share/ping.wav"
    );
}
