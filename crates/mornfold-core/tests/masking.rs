//! Masking and log redaction tests for plan 01-06 (D-15, Pitfall 9).
//!
//! Provider-shaped sample values are assembled at runtime from split
//! literals so the source never contains a string that looks like a real
//! credential to secret scanners.

use std::borrow::Cow;

use mornfold_core::masking::{mask, redact_text};

const ANT: &str = concat!("sk-", "ant-");
const AIZA: &str = concat!("AI", "za");

fn anthropic_sample() -> String {
    format!("{ANT}api03-abcdefghijklmnopqrstuvwxyza1b2")
}

fn gemini_sample() -> String {
    format!("{AIZA}SyA1234567890abcdefgh")
}

#[test]
fn masking_known_prefix_anthropic() {
    assert_eq!(mask(&anthropic_sample()), "sk-ant-••••a1b2");
}

#[test]
fn masking_longest_prefix_only_sk() {
    // `sk-test-` is not a known prefix; the longest matching one is `sk-`.
    assert_eq!(mask("sk-test-1234567890a1b2"), "sk-••••a1b2");
}

#[test]
fn masking_gemini_prefix() {
    assert_eq!(mask(&gemini_sample()), "AIza••••efgh");
}

#[test]
fn masking_short_value_shows_two() {
    assert_eq!(mask("short-a1"), "••••a1");
}

#[test]
fn masking_no_fallback_to_shorter_prefix() {
    // `sk-or-v1-` would leave fewer than 8 hidden chars; `sk-or-` / `sk-`
    // are NOT tried as a fallback.
    assert_eq!(mask("sk-or-v1-abcd1234"), "••••1234");
}

#[test]
fn masking_unknown_prefix() {
    assert_eq!(mask("ornek-anahtar-1234567890a1b2"), "••••a1b2");
}

#[test]
fn masking_never_reveals_more_than_four_trailing_chars() {
    let samples = [
        anthropic_sample(),
        gemini_sample(),
        "sk-test-1234567890a1b2".to_string(),
        "ornek-anahtar-1234567890a1b2".to_string(),
        "x".repeat(200),
        "abcdefghijklmnop".to_string(),
    ];
    for s in &samples {
        let m = mask(s);
        let visible_tail: String = m.rsplit("••••").next().unwrap_or("").to_string();
        assert!(
            visible_tail.chars().count() <= 4,
            "more than 4 trailing chars visible for a {}-char value",
            s.chars().count()
        );
        assert!(m.contains("••••"));
    }
}

#[test]
fn masking_multibyte_chars_do_not_panic() {
    let m = mask("şifre-ğüçöı-1234567");
    assert_eq!(m, "••••4567");
    let short = mask("ğüşiöç");
    assert_eq!(short, "••••öç");
    assert_eq!(mask("ı"), "••••");
    assert_eq!(mask(""), "••••");
}

#[test]
fn masking_very_short_values_reveal_nothing() {
    // A value shorter than 6 chars would be mostly revealed by "last 2".
    assert_eq!(mask("abc"), "••••");
    assert_eq!(mask("abcde"), "••••");
}

#[test]
fn masking_redact_authorization_header() {
    let out = redact_text("Authorization: Bearer abc.def.ghi");
    assert!(out.contains("Authorization: ****"), "{out}");
    assert!(!out.contains("abc.def.ghi"));
}

#[test]
fn masking_redact_prefixed_token() {
    let input = format!("key={ANT}api03-SECRETSECRET123");
    let out = redact_text(&input);
    assert!(out.contains("sk-ant-****"), "{out}");
    assert!(!out.contains("SECRETSECRET123"));
}

#[test]
fn masking_redact_api_key_headers() {
    let a = format!("x-api-key: {ANT}api03-SECRETSECRET123");
    let out = redact_text(&a);
    assert!(!out.contains("SECRETSECRET123"), "{out}");
    assert!(out.contains("x-api-key: ****"), "{out}");

    let g = format!("X-Goog-Api-Key: {}", gemini_sample());
    let out = redact_text(&g);
    assert!(!out.contains("SyA1234567890abcdefgh"), "{out}");
    assert!(out.contains("X-Goog-Api-Key: ****"), "{out}");
}

#[test]
fn masking_redact_header_stops_at_quote_and_newline() {
    let input = "headers {\"authorization: Bearer topsecretvalue\", next} \nx-api-key: abc\nok";
    let out = redact_text(input);
    assert!(!out.contains("topsecretvalue"), "{out}");
    assert!(out.contains("\", next}"), "{out}");
    assert!(out.ends_with("\nok"), "{out}");
}

#[test]
fn masking_redact_bearer_anywhere() {
    let out = redact_text("sending bearer abcdefgh.ijkl-mnop to host");
    assert!(!out.contains("abcdefgh.ijkl-mnop"), "{out}");
    assert!(out.contains("bearer ****"), "{out}");
    assert!(out.ends_with(" to host"), "{out}");
}

#[test]
fn masking_redact_leaves_short_runs_and_words() {
    // Fewer than 8 token chars after a prefix: untouched. Prefix inside a
    // word (`task-`, `disk-`) is not a token start.
    let input = "sk-abc and task-abcdefghijkl and disk-usage-statistics";
    assert!(matches!(redact_text(input), Cow::Borrowed(_)));
}

#[test]
fn masking_redact_no_secret_is_borrowed() {
    let input = "zamanlayıcı çalıştı: job=heartbeat status=ok";
    match redact_text(input) {
        Cow::Borrowed(s) => assert_eq!(s, input),
        Cow::Owned(_) => panic!("expected Cow::Borrowed for text without secrets"),
    }
}

#[test]
fn masking_redact_multibyte_context() {
    let input = format!("şifre ğ {ANT}api03-SECRETSECRET123 ü");
    let out = redact_text(&input);
    assert_eq!(out, "şifre ğ sk-ant-**** ü");
}
