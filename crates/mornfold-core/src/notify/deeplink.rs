//! The `mornfold://` deep-link grammar (D-08).
//!
//! Any web page or local process can open a `mornfold://` URL, and the
//! single-instance channel forwards argv from any local process. So the
//! parser is an allowlist, not a general URL router:
//!
//! - scheme `mornfold`, no userinfo, port or fragment;
//! - host `open` with path `/home`, `/status` or `/settings` and an optional
//!   `n=<notification id>`;
//! - host `act` with path `/mute` (`n` + `for=1h`) or `/update` (`n`);
//! - unknown or duplicate query keys are rejected;
//! - the length is capped before any parsing happens.
//!
//! Parsing only proves the link is well formed. Whether an `act/*` link may
//! run is decided by [`super::store::authorize`], which requires the
//! notification id to be a fresh, unconsumed token.

use serde::{Deserialize, Serialize};
use ulid::Ulid;
use url::Url;

/// Longest accepted deep link in bytes, checked before parsing.
pub const MAX_URL_LEN: usize = 512;

const SCHEME: &str = "mornfold";
const HOST_OPEN: &str = "open";
const HOST_ACT: &str = "act";
const KEY_TOKEN: &str = "n";
const KEY_FOR: &str = "for";

/// In-app destination opened by a toast or deep link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Route {
    Home,
    Status,
    Settings,
}

impl Route {
    /// URL path of the route, also used as the router path in the UI.
    pub const fn as_path(self) -> &'static str {
        match self {
            Route::Home => "/home",
            Route::Status => "/status",
            Route::Settings => "/settings",
        }
    }

    fn from_path(path: &str) -> Option<Self> {
        match path {
            "/home" => Some(Route::Home),
            "/status" => Some(Route::Status),
            "/settings" => Some(Route::Settings),
            _ => None,
        }
    }
}

/// How long a "mute" action silences notification sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MuteDuration {
    /// Query value `1h`.
    OneHour,
}

impl MuteDuration {
    /// The `for=` query value.
    pub const fn as_query(self) -> &'static str {
        match self {
            MuteDuration::OneHour => "1h",
        }
    }

    /// Duration in milliseconds.
    pub const fn as_ms(self) -> i64 {
        match self {
            MuteDuration::OneHour => 3_600_000,
        }
    }

    fn from_query(value: &str) -> Option<Self> {
        match value {
            "1h" => Some(MuteDuration::OneHour),
            _ => None,
        }
    }
}

/// A local action triggered from a toast button. Never an external action
/// (ACT-05): only a local mute or the user-visible update prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActAction {
    Mute { duration: MuteDuration },
    Update,
}

/// A parsed, allowlisted `mornfold://` link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLink {
    /// Navigate to a route. `notification_id` marks that notification read.
    Open {
        route: Route,
        notification_id: Option<String>,
    },
    /// Run a local action. Requires a fresh, unconsumed notification token.
    Act {
        action: ActAction,
        notification_id: String,
    },
}

impl DeepLink {
    /// Canonical URL, e.g. `mornfold://open/settings?n=…` or
    /// `mornfold://act/mute?n=…&for=1h`. Ids are ULIDs (Crockford base32),
    /// so no percent-encoding is needed.
    pub fn to_url(&self) -> String {
        let mut url = String::with_capacity(64);
        url.push_str(SCHEME);
        url.push_str("://");
        match self {
            DeepLink::Open {
                route,
                notification_id,
            } => {
                url.push_str(HOST_OPEN);
                url.push_str(route.as_path());
                if let Some(id) = notification_id {
                    url.push_str("?n=");
                    url.push_str(id);
                }
            }
            DeepLink::Act {
                action,
                notification_id,
            } => {
                url.push_str(HOST_ACT);
                match action {
                    ActAction::Mute { duration } => {
                        url.push_str("/mute?n=");
                        url.push_str(notification_id);
                        url.push_str("&for=");
                        url.push_str(duration.as_query());
                    }
                    ActAction::Update => {
                        url.push_str("/update?n=");
                        url.push_str(notification_id);
                    }
                }
            }
        }
        url
    }
}

/// Why a deep link was rejected. Callers log the variant and ignore the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DeepLinkError {
    #[error("bağlantı çok uzun")]
    TooLong,
    #[error("bağlantı şeması desteklenmiyor")]
    BadScheme,
    #[error("bağlantı hedefi desteklenmiyor")]
    BadHost,
    #[error("bağlantı yolu desteklenmiyor")]
    BadPath,
    #[error("bilinmeyen bağlantı parametresi")]
    UnknownQueryKey,
    #[error("tekrarlanan bağlantı parametresi")]
    DuplicateQueryKey,
    #[error("bildirim kimliği eksik")]
    MissingToken,
    #[error("bildirim kimliği geçersiz")]
    BadToken,
    #[error("bağlantı parametresi geçersiz")]
    BadValue,
    #[error("bağlantı biçimi bozuk")]
    Malformed,
}

/// Which link the path selects, before query validation.
#[derive(Clone, Copy)]
enum Target {
    Open(Route),
    Mute,
    Update,
}

/// Parses and validates an untrusted `mornfold://` URL.
pub fn parse(input: &str) -> Result<DeepLink, DeepLinkError> {
    // DoS guard first: never hand an oversized string to the URL parser.
    if input.len() > MAX_URL_LEN {
        return Err(DeepLinkError::TooLong);
    }
    let url = Url::parse(input).map_err(|_| DeepLinkError::Malformed)?;

    if url.scheme() != SCHEME {
        return Err(DeepLinkError::BadScheme);
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return Err(DeepLinkError::Malformed);
    }
    let host = url.host_str().ok_or(DeepLinkError::Malformed)?;

    let target = match host {
        HOST_OPEN => Target::Open(Route::from_path(url.path()).ok_or(DeepLinkError::BadPath)?),
        HOST_ACT => match url.path() {
            "/mute" => Target::Mute,
            "/update" => Target::Update,
            _ => return Err(DeepLinkError::BadPath),
        },
        _ => return Err(DeepLinkError::BadHost),
    };

    let allowed: &[&str] = match target {
        Target::Open(_) | Target::Update => &[KEY_TOKEN],
        Target::Mute => &[KEY_TOKEN, KEY_FOR],
    };

    let mut token: Option<String> = None;
    let mut for_value: Option<String> = None;
    for (key, value) in url.query_pairs() {
        if !allowed.contains(&key.as_ref()) {
            return Err(DeepLinkError::UnknownQueryKey);
        }
        let slot = if key == KEY_TOKEN {
            &mut token
        } else {
            &mut for_value
        };
        if slot.is_some() {
            return Err(DeepLinkError::DuplicateQueryKey);
        }
        *slot = Some(value.into_owned());
    }

    let token = token.map(|raw| canonical_token(&raw)).transpose()?;

    match target {
        Target::Open(route) => Ok(DeepLink::Open {
            route,
            notification_id: token,
        }),
        Target::Mute => {
            let notification_id = token.ok_or(DeepLinkError::MissingToken)?;
            let duration = for_value
                .as_deref()
                .and_then(MuteDuration::from_query)
                .ok_or(DeepLinkError::BadValue)?;
            Ok(DeepLink::Act {
                action: ActAction::Mute { duration },
                notification_id,
            })
        }
        Target::Update => Ok(DeepLink::Act {
            action: ActAction::Update,
            notification_id: token.ok_or(DeepLinkError::MissingToken)?,
        }),
    }
}

/// Validates a notification id as a ULID and returns its canonical
/// (uppercase) form, which is how ids are stored.
fn canonical_token(raw: &str) -> Result<String, DeepLinkError> {
    Ulid::from_string(raw)
        .map(|id| id.to_string())
        .map_err(|_| DeepLinkError::BadToken)
}
