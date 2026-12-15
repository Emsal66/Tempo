//! Rust side of the shared Turkish catalog (plan 01-08, SHELL-08).

use mornfold_core::i18n::{Catalog, SHELL_KEYS};

#[test]
fn i18n_shell_keys_exist() {
    let cat = Catalog::turkish();
    let missing: Vec<&str> = SHELL_KEYS
        .iter()
        .copied()
        .filter(|k| !cat.has(k))
        .collect();
    assert!(missing.is_empty(), "keys missing from tr.json: {missing:?}");
}

#[test]
fn i18n_interpolation() {
    let cat = Catalog::turkish();
    assert_eq!(
        cat.t_args("time.lastCheck.minutes", &[("count", "3")]),
        "son kontrol: 3 dk önce"
    );
    // Every occurrence is replaced, and unknown args are ignored.
    let custom = Catalog::from_json(r#"{"a":{"b":"{{x}}-{{x}}-{{y}}"}}"#).expect("valid json");
    assert_eq!(
        custom.t_args("a.b", &[("x", "1"), ("y", "2"), ("z", "9")]),
        "1-1-2"
    );
}

#[test]
fn i18n_missing_key_returns_key() {
    let cat = Catalog::turkish();
    assert_eq!(cat.t("does.not.exist"), "does.not.exist");
    assert!(!cat.has("does.not.exist"));
    // A branch (object) is not a leaf string.
    assert!(!cat.has("tray"));
}

#[test]
fn i18n_turkish_chars_intact() {
    let cat = Catalog::turkish();
    assert_eq!(cat.t("pause.untilTomorrow"), "Yarına kadar");
    assert_eq!(cat.t("tray.quit"), "Çık");
    assert_eq!(cat.t("pause.indefinite"), "Ben açana kadar");
}

#[test]
fn i18n_from_json_rejects_invalid() {
    assert!(Catalog::from_json("not json").is_err());
    assert!(Catalog::from_json(r#"["array root"]"#).is_err());
    assert!(Catalog::from_json(r#"{"a": 1}"#).is_err());
}
