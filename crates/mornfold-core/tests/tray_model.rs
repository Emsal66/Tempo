//! Tray menu, tooltip and icon state (plan 01-08; D-02, D-11, D-12, D-13,
//! SHELL-02, SHELL-06).

use mornfold_core::i18n::Catalog;
use mornfold_core::state::{Health, PauseChoice, PauseState};
use mornfold_core::tray_model::{MAX_TOOLTIP_CHARS, MenuEntry, MenuId, TrayIconKind, TrayModel};

const MIN: i64 = 60_000;

/// Fixed "now": 2026-10-18T14:20 Europe/Istanbul.
fn now() -> jiff::Zoned {
    "2026-10-18T14:20:00+03:00[Europe/Istanbul]"
        .parse()
        .expect("valid zoned")
}

fn now_ms() -> i64 {
    now().timestamp().as_millisecond()
}

fn until_tomorrow() -> PauseState {
    let midnight: jiff::Zoned = "2026-10-19T00:00:00+03:00[Europe/Istanbul]"
        .parse()
        .expect("valid zoned");
    PauseState {
        kind: PauseChoice::UntilTomorrow,
        since_ms: now_ms(),
        until_ms: Some(midnight.timestamp().as_millisecond()),
    }
}

/// Last check three minutes before `now`.
fn base() -> TrayModel {
    TrayModel {
        last_check_ms: Some(now_ms() - 3 * MIN),
        ..TrayModel::default()
    }
}

fn ids(entries: &[MenuEntry]) -> Vec<Option<MenuId>> {
    entries
        .iter()
        .map(|e| match e {
            MenuEntry::Item { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn tray_model_menu_normal() {
    let menu = base().menu(&now(), Catalog::turkish());
    insta::assert_json_snapshot!("menu_normal", menu);

    assert_eq!(
        ids(&menu),
        vec![
            Some(MenuId::Open),
            Some(MenuId::StatusLine),
            None,
            None,
            Some(MenuId::Quit)
        ]
    );
    assert!(matches!(&menu[1], MenuEntry::Item { enabled: false, .. }));
    match &menu[2] {
        MenuEntry::Submenu { label, items } => {
            assert_eq!(label, "Tümünü duraklat");
            assert_eq!(
                ids(items),
                vec![
                    Some(MenuId::PauseOneHour),
                    Some(MenuId::PauseUntilTomorrow),
                    Some(MenuId::PauseIndefinite)
                ]
            );
        }
        other => panic!("expected pause submenu, got {other:?}"),
    }
    assert_eq!(menu[3], MenuEntry::Separator);
}

#[test]
fn tray_model_menu_paused_until_tomorrow() {
    let model = TrayModel {
        paused: Some(until_tomorrow()),
        ..base()
    };
    let menu = model.menu(&now(), Catalog::turkish());
    insta::assert_json_snapshot!("menu_paused_until_tomorrow", menu);

    assert_eq!(
        ids(&menu),
        vec![
            Some(MenuId::Open),
            Some(MenuId::StatusLine),
            Some(MenuId::PauseStatusLine),
            Some(MenuId::Resume),
            None,
            Some(MenuId::Quit)
        ]
    );
    assert_eq!(
        menu[2],
        MenuEntry::Item {
            id: MenuId::PauseStatusLine,
            label: "Duraklatıldı · devam: yarın 00:00".to_owned(),
            enabled: false,
        }
    );
    assert!(!menu.iter().any(|e| matches!(e, MenuEntry::Submenu { .. })));
}

#[test]
fn tray_model_menu_update_ready() {
    let model = TrayModel {
        update_ready: Some("0.2.0".to_owned()),
        ..base()
    };
    let menu = model.menu(&now(), Catalog::turkish());
    insta::assert_json_snapshot!("menu_update_ready", menu);

    let sep = menu
        .iter()
        .position(|e| *e == MenuEntry::Separator)
        .expect("separator");
    assert_eq!(
        menu[sep - 1],
        MenuEntry::Item {
            id: MenuId::RestartAndUpdate,
            label: "Yeniden başlat ve güncelle".to_owned(),
            enabled: true,
        }
    );

    // Absent when no update is ready.
    let plain = base().menu(&now(), Catalog::turkish());
    assert!(!ids(&plain).contains(&Some(MenuId::RestartAndUpdate)));
}

#[test]
fn tray_model_icon_priority() {
    let everything = TrayModel {
        health: Health::Error,
        paused: Some(until_tomorrow()),
        unread: 4,
        ..base()
    };
    assert_eq!(everything.icon(), TrayIconKind::Error);

    let paused_unread = TrayModel {
        paused: Some(until_tomorrow()),
        unread: 4,
        ..base()
    };
    assert_eq!(paused_unread.icon(), TrayIconKind::Paused);

    let unread = TrayModel {
        unread: 1,
        ..base()
    };
    assert_eq!(unread.icon(), TrayIconKind::Unread);

    assert_eq!(base().icon(), TrayIconKind::Normal);
    assert_eq!(TrayModel::default().health, Health::Ok);
}

#[test]
fn tray_model_tooltip() {
    let cat = Catalog::turkish();

    let plain = base().tooltip(&now(), cat);
    assert_eq!(plain, "Mornfold · son kontrol: 3 dk önce");

    let full = TrayModel {
        unread: 2,
        paused: Some(until_tomorrow()),
        health: Health::Error,
        ..base()
    }
    .tooltip(&now(), cat);
    assert!(full.contains("Mornfold"), "{full}");
    assert!(full.contains("son kontrol: 3 dk önce"), "{full}");
    assert!(full.contains("2 okunmamış"), "{full}");
    assert!(full.contains("Duraklatıldı · devam: yarın 00:00"), "{full}");
    assert!(full.contains("Arka plan hatası"), "{full}");
    assert!(full.chars().count() <= MAX_TOOLTIP_CHARS);

    // Unread is omitted when zero.
    assert!(!plain.contains("okunmamış"));
}

#[test]
fn tray_model_tooltip_truncates_long_text() {
    let mut json: serde_json::Value =
        serde_json::from_str(include_str!("../../../ui/src/i18n/tr.json")).expect("tr.json");
    json["pause"]["status"]["until"] = serde_json::Value::String(format!(
        "{} {{{{when}}}}",
        "çok uzun duraklatma ".repeat(10)
    ));
    let cat = Catalog::from_json(&json.to_string()).expect("catalog");

    let tip = TrayModel {
        unread: 12,
        paused: Some(until_tomorrow()),
        health: Health::Error,
        ..base()
    }
    .tooltip(&now(), &cat);
    assert_eq!(tip.chars().count(), MAX_TOOLTIP_CHARS, "{tip}");
    assert!(tip.ends_with('…'), "{tip}");
    assert!(tip.starts_with("Mornfold · son kontrol: 3 dk önce · 12 okunmamış"));
}

#[test]
fn tray_model_menu_id_roundtrip() {
    let all = [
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
    for id in all {
        assert_eq!(MenuId::parse(id.as_str()), Some(id), "{id:?}");
    }
    assert_eq!(MenuId::Open.as_str(), "open");
    assert_eq!(MenuId::PauseOneHour.as_str(), "pause_1h");
    assert_eq!(MenuId::RestartAndUpdate.as_str(), "restart_update");
    assert_eq!(MenuId::parse("unknown"), None);
    assert_eq!(MenuId::parse(""), None);
    assert_eq!(MenuId::parse("OPEN"), None);
}
