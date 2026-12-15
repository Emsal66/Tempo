//! Deep-link grammar tests (plan 01-07, D-08, threat T-01-07-01/03).
//!
//! Any web page or local process can hand Mornfold a `mornfold://` URL, so the
//! parser must accept only the allowlisted grammar and reject everything else.

use mornfold_core::notify::{
    ActAction, DeepLink, DeepLinkError, MAX_URL_LEN, MuteDuration, Route, parse_deeplink,
};

/// A syntactically valid ULID (Crockford base32, 26 chars). Not a secret.
const ID: &str = "01JD8X5Q0Z8K3M4N5P6Q7R8S9T";

fn err(input: &str) -> DeepLinkError {
    match parse_deeplink(input) {
        Ok(link) => panic!("expected rejection for {input:?}, got {link:?}"),
        Err(e) => e,
    }
}

#[test]
fn deeplink_accepts_open() {
    assert_eq!(
        parse_deeplink("mornfold://open/settings").unwrap(),
        DeepLink::Open {
            route: Route::Settings,
            notification_id: None
        }
    );
    assert_eq!(
        parse_deeplink("mornfold://open/home").unwrap(),
        DeepLink::Open {
            route: Route::Home,
            notification_id: None
        }
    );
    assert_eq!(
        parse_deeplink(&format!("mornfold://open/status?n={ID}")).unwrap(),
        DeepLink::Open {
            route: Route::Status,
            notification_id: Some(ID.to_owned())
        }
    );
}

#[test]
fn deeplink_accepts_act() {
    assert_eq!(
        parse_deeplink(&format!("mornfold://act/mute?n={ID}&for=1h")).unwrap(),
        DeepLink::Act {
            action: ActAction::Mute {
                duration: MuteDuration::OneHour
            },
            notification_id: ID.to_owned()
        }
    );
    // Query key order does not matter.
    assert_eq!(
        parse_deeplink(&format!("mornfold://act/mute?for=1h&n={ID}")).unwrap(),
        parse_deeplink(&format!("mornfold://act/mute?n={ID}&for=1h")).unwrap()
    );
    assert_eq!(
        parse_deeplink(&format!("mornfold://act/update?n={ID}")).unwrap(),
        DeepLink::Act {
            action: ActAction::Update,
            notification_id: ID.to_owned()
        }
    );
}

#[test]
fn deeplink_normalizes_token_case() {
    // Crockford base32 is case-insensitive; the canonical id is uppercase so
    // it matches the stored notification id.
    let lower = ID.to_lowercase();
    assert_eq!(
        parse_deeplink(&format!("mornfold://act/update?n={lower}")).unwrap(),
        DeepLink::Act {
            action: ActAction::Update,
            notification_id: ID.to_owned()
        }
    );
}

#[test]
fn deeplink_rejects() {
    assert_eq!(err("https://open/settings"), DeepLinkError::BadScheme);
    assert_eq!(err("mornfold://evil/x"), DeepLinkError::BadHost);
    assert_eq!(err("mornfold://open/admin"), DeepLinkError::BadPath);
    assert_eq!(err("mornfold://open/settings/"), DeepLinkError::BadPath);
    assert_eq!(err("mornfold://open/%73ettings"), DeepLinkError::BadPath);
    assert_eq!(err("mornfold://act/delete?n=x"), DeepLinkError::BadPath);
    assert_eq!(
        err(&format!("mornfold://act/update?n={ID}&x=1")),
        DeepLinkError::UnknownQueryKey
    );
    assert_eq!(
        err("mornfold://open/settings?for=1h"),
        DeepLinkError::UnknownQueryKey
    );
    assert_eq!(
        err(&format!("mornfold://act/update?n={ID}&for=1h")),
        DeepLinkError::UnknownQueryKey
    );
    assert_eq!(
        err(&format!("mornfold://act/update?n={ID}&n={ID}")),
        DeepLinkError::DuplicateQueryKey
    );
    assert_eq!(err("mornfold://act/update"), DeepLinkError::MissingToken);
    assert_eq!(
        err("mornfold://act/mute?for=1h"),
        DeepLinkError::MissingToken
    );
    assert_eq!(
        err("mornfold://act/update?n=not-a-ulid"),
        DeepLinkError::BadToken
    );
    assert_eq!(err("mornfold://open/home?n="), DeepLinkError::BadToken);
    assert_eq!(
        err(&format!("mornfold://act/mute?n={ID}&for=2h")),
        DeepLinkError::BadValue
    );
    assert_eq!(
        err(&format!("mornfold://act/mute?n={ID}")),
        DeepLinkError::BadValue
    );

    // Userinfo, port and fragment are never part of a Mornfold link.
    assert_eq!(
        err("mornfold://u:p@open/settings"),
        DeepLinkError::Malformed
    );
    assert_eq!(err("mornfold://u@open/settings"), DeepLinkError::Malformed);
    assert_eq!(err("mornfold://open:80/settings"), DeepLinkError::Malformed);
    assert_eq!(err("mornfold://open/settings#x"), DeepLinkError::Malformed);
    assert_eq!(err("mornfold:open/settings"), DeepLinkError::Malformed);
    assert_eq!(err("not a url"), DeepLinkError::Malformed);
    assert_eq!(err(""), DeepLinkError::Malformed);

    // Length is checked before parsing.
    let long = format!("mornfold://open/settings?n={}", "A".repeat(MAX_URL_LEN));
    assert!(long.len() > MAX_URL_LEN);
    assert_eq!(err(&long), DeepLinkError::TooLong);
    let exactly_too_long = "x".repeat(MAX_URL_LEN + 1);
    assert_eq!(err(&exactly_too_long), DeepLinkError::TooLong);
}

#[test]
fn deeplink_roundtrip() {
    let all = [
        DeepLink::Open {
            route: Route::Home,
            notification_id: None,
        },
        DeepLink::Open {
            route: Route::Status,
            notification_id: None,
        },
        DeepLink::Open {
            route: Route::Settings,
            notification_id: Some(ID.to_owned()),
        },
        DeepLink::Act {
            action: ActAction::Mute {
                duration: MuteDuration::OneHour,
            },
            notification_id: ID.to_owned(),
        },
        DeepLink::Act {
            action: ActAction::Update,
            notification_id: ID.to_owned(),
        },
    ];
    for link in all {
        let url = link.to_url();
        assert!(url.len() <= MAX_URL_LEN, "{url}");
        assert_eq!(parse_deeplink(&url).unwrap(), link, "roundtrip of {url}");
    }
}

#[test]
fn deeplink_canonical_urls() {
    assert_eq!(
        DeepLink::Open {
            route: Route::Settings,
            notification_id: None
        }
        .to_url(),
        "mornfold://open/settings"
    );
    assert_eq!(
        DeepLink::Act {
            action: ActAction::Mute {
                duration: MuteDuration::OneHour
            },
            notification_id: ID.to_owned()
        }
        .to_url(),
        format!("mornfold://act/mute?n={ID}&for=1h")
    );
    assert_eq!(Route::Home.as_path(), "/home");
    assert_eq!(Route::Status.as_path(), "/status");
    assert_eq!(Route::Settings.as_path(), "/settings");
}
