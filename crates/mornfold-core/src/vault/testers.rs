//! Provider key testers (D-17): check a key against its provider's
//! lightweight auth endpoint before (or after) saving it.
//!
//! Safety rules:
//! - Only keys whose provider [`detect_provider`] recognises are sent, and
//!   only to that provider's fixed HTTPS host ([`ProviderEndpoints::production`]).
//!   Unknown keys return [`SecretTestResult::NotTestable`] without any
//!   network call.
//! - Redirects are never followed, so a key is never forwarded elsewhere.
//! - Key-carrying header values are marked sensitive; Gemini gets the key
//!   in a header, never in the URL.
//! - Response bodies are never logged or returned (only Slack's tiny
//!   `{ok, error}` JSON is parsed). [`SecretTestResult`] carries no free
//!   text, so it can never echo a key. Logs contain provider and status only.

use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, RequestBuilder, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::CoreError;

/// Overall request timeout of a key test.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(10);
/// TCP/TLS connect timeout of a key test.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const ANTHROPIC_VERSION: &str = "2023-06-01";
const GITHUB_API_VERSION: &str = "2022-11-28";
const USER_AGENT: &str = "Mornfold";

/// Slack `auth.test` error codes that mean "this token is not valid".
const SLACK_INVALID: &[&str] = &[
    "invalid_auth",
    "not_authed",
    "account_inactive",
    "token_revoked",
    "token_expired",
];

/// Providers whose keys can be tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KnownProvider {
    Anthropic,
    Gemini,
    OpenRouter,
    OpenAi,
    GitHub,
    Slack,
}

/// Outcome of a key test. Deliberately carries no free text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all_fields = "camelCase")]
pub enum SecretTestResult {
    /// The provider was not recognised; nothing was sent.
    NotTestable,
    /// The provider accepted the key.
    Valid { provider: KnownProvider },
    /// The provider rejected the key.
    Invalid { provider: KnownProvider },
    /// The provider could not give a verdict (network, timeout, rate limit,
    /// server error, unexpected status).
    Unreachable {
        provider: KnownProvider,
        #[serde(rename = "httpStatus")]
        http_status: Option<u16>,
    },
}

/// Recognises the provider of a key from its shape. Surrounding whitespace
/// is ignored. Returns `None` for anything not matching exactly one rule.
pub fn detect_provider(value: &str) -> Option<KnownProvider> {
    let v = value.trim();
    // Only printable ASCII without spaces may ever go into a header.
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let rest_ok = |prefix: &str| v.strip_prefix(prefix).is_some_and(|r| !r.is_empty());

    if rest_ok("sk-ant-") {
        return Some(KnownProvider::Anthropic);
    }
    if rest_ok("sk-or-v1-") {
        return Some(KnownProvider::OpenRouter);
    }
    if rest_ok("sk-proj-") || rest_ok("sk-svcacct-") || rest_ok("sk-admin-") {
        return Some(KnownProvider::OpenAi);
    }
    if let Some(r) = v.strip_prefix("sk-")
        && r.len() == 48
        && r.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Some(KnownProvider::OpenAi);
    }
    if let Some(r) = v.strip_prefix("AIza")
        && r.len() == 35
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Some(KnownProvider::Gemini);
    }
    if rest_ok("ghp_") || rest_ok("github_pat_") {
        return Some(KnownProvider::GitHub);
    }
    if rest_ok("xoxb-") || rest_ok("xoxp-") {
        return Some(KnownProvider::Slack);
    }
    None
}

/// Base URLs of the provider auth endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEndpoints {
    pub anthropic: String,
    pub gemini: String,
    pub openrouter: String,
    pub openai: String,
    pub github: String,
    pub slack: String,
}

impl ProviderEndpoints {
    /// The fixed production HTTPS hosts. No user-supplied URL is ever used.
    pub fn production() -> ProviderEndpoints {
        ProviderEndpoints {
            anthropic: "https://api.anthropic.com".to_string(),
            gemini: "https://generativelanguage.googleapis.com".to_string(),
            openrouter: "https://openrouter.ai".to_string(),
            openai: "https://api.openai.com".to_string(),
            github: "https://api.github.com".to_string(),
            slack: "https://slack.com".to_string(),
        }
    }

    fn all(&self) -> [&str; 6] {
        [
            &self.anthropic,
            &self.gemini,
            &self.openrouter,
            &self.openai,
            &self.github,
            &self.slack,
        ]
    }

    fn base(&self, provider: KnownProvider) -> &str {
        let b = match provider {
            KnownProvider::Anthropic => &self.anthropic,
            KnownProvider::Gemini => &self.gemini,
            KnownProvider::OpenRouter => &self.openrouter,
            KnownProvider::OpenAi => &self.openai,
            KnownProvider::GitHub => &self.github,
            KnownProvider::Slack => &self.slack,
        };
        b.trim_end_matches('/')
    }
}

/// Accepts `https://…`, or plain `http://` only on a loopback host
/// (`127.0.0.1`, `localhost`, `[::1]`).
fn validate_endpoint(raw: &str) -> Result<(), CoreError> {
    let reject = || CoreError::Invalid("izin verilmeyen test uç noktası".to_string());
    let url = url::Url::parse(raw).map_err(|_| reject())?;
    let host = url.host().ok_or_else(reject)?;
    match url.scheme() {
        "https" => Ok(()),
        "http" => {
            let loopback = match host {
                url::Host::Domain(d) => d.eq_ignore_ascii_case("localhost"),
                url::Host::Ipv4(ip) => ip == std::net::Ipv4Addr::LOCALHOST,
                url::Host::Ipv6(ip) => ip == std::net::Ipv6Addr::LOCALHOST,
            };
            if loopback { Ok(()) } else { Err(reject()) }
        }
        _ => Err(reject()),
    }
}

/// Tests keys against provider auth endpoints. Holds one HTTP client.
pub struct ProviderTester {
    /// `None` only for [`ProviderTester::unavailable`]: every recognised key
    /// then reports `Unreachable` without any network call.
    client: Option<Client>,
    endpoints: ProviderEndpoints,
}

#[derive(Deserialize)]
struct SlackAuth {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

impl ProviderTester {
    /// Production tester: fixed HTTPS endpoints, HTTPS only, no redirects.
    pub fn new() -> Result<ProviderTester, CoreError> {
        let client = Self::client_builder(TEST_TIMEOUT)
            .https_only(true)
            .build()
            .map_err(|_| CoreError::Invalid("HTTP istemcisi oluşturulamadı".to_string()))?;
        Ok(ProviderTester {
            client: Some(client),
            endpoints: ProviderEndpoints::production(),
        })
    }

    /// A tester without an HTTP client, used by the shell when
    /// [`Self::new`] fails (TLS backend could not initialise). Unknown keys
    /// still report `NotTestable`; recognised keys report
    /// `Unreachable { http_status: None }`. Nothing is ever sent, and there
    /// is never a fallback to an HTTP path outside core.
    pub fn unavailable() -> ProviderTester {
        ProviderTester {
            client: None,
            endpoints: ProviderEndpoints::production(),
        }
    }

    /// Test-only (wiremock). Every endpoint must be `https://` or a loopback
    /// `http://` URL; anything else is rejected, so even a misuse can never
    /// send a key over plain HTTP to a remote host.
    #[doc(hidden)]
    pub fn with_endpoints(endpoints: ProviderEndpoints) -> Result<ProviderTester, CoreError> {
        Self::with_endpoints_and_timeout(endpoints, TEST_TIMEOUT)
    }

    /// Test-only (wiremock): like [`Self::with_endpoints`] with a custom
    /// request timeout (to exercise the timeout path quickly).
    #[doc(hidden)]
    pub fn with_endpoints_and_timeout(
        endpoints: ProviderEndpoints,
        timeout: Duration,
    ) -> Result<ProviderTester, CoreError> {
        for e in endpoints.all() {
            validate_endpoint(e)?;
        }
        let client = Self::client_builder(timeout)
            // Loopback test servers must never be reached through an
            // environment proxy.
            .no_proxy()
            .build()
            .map_err(|_| CoreError::Invalid("HTTP istemcisi oluşturulamadı".to_string()))?;
        Ok(ProviderTester {
            client: Some(client),
            endpoints,
        })
    }

    fn client_builder(timeout: Duration) -> reqwest::ClientBuilder {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .connect_timeout(CONNECT_TIMEOUT.min(timeout))
            .user_agent(USER_AGENT)
    }

    /// Tests `value` against its provider. Leading/trailing whitespace is
    /// trimmed first, exactly like `Vault::set` stores it.
    pub async fn test(&self, value: &SecretString) -> SecretTestResult {
        let value = SecretString::from(value.expose_secret().trim());
        let Some(provider) = detect_provider(value.expose_secret()) else {
            tracing::debug!("anahtar sağlayıcısı tanınmadı; test atlandı");
            return SecretTestResult::NotTestable;
        };
        let Some(client) = self.client.as_ref() else {
            tracing::debug!(provider = ?provider, "anahtar testi: HTTP istemcisi yok");
            return SecretTestResult::Unreachable {
                provider,
                http_status: None,
            };
        };

        let Some(request) = Self::request(client, &self.endpoints, provider, &value) else {
            // Unreachable in practice: detect_provider only accepts
            // header-safe ASCII.
            return SecretTestResult::Invalid { provider };
        };
        drop(value);

        let response = match request.send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(
                    provider = ?provider,
                    timeout = e.is_timeout(),
                    connect = e.is_connect(),
                    "anahtar testi: sağlayıcıya ulaşılamadı"
                );
                return SecretTestResult::Unreachable {
                    provider,
                    http_status: None,
                };
            }
        };

        let status = response.status();
        tracing::debug!(provider = ?provider, status = status.as_u16(), "anahtar testi yanıtı");

        if status.is_success() {
            if provider == KnownProvider::Slack {
                return Self::classify_slack(response).await;
            }
            return SecretTestResult::Valid { provider };
        }
        if matches!(
            status,
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return SecretTestResult::Invalid { provider };
        }
        SecretTestResult::Unreachable {
            provider,
            http_status: Some(status.as_u16()),
        }
    }

    /// Slack answers 200 for every token; the verdict is in the JSON body.
    async fn classify_slack(response: reqwest::Response) -> SecretTestResult {
        let provider = KnownProvider::Slack;
        match response.json::<SlackAuth>().await {
            Ok(SlackAuth { ok: true, .. }) => SecretTestResult::Valid { provider },
            Ok(SlackAuth {
                ok: false,
                error: Some(code),
            }) if SLACK_INVALID.contains(&code.as_str()) => SecretTestResult::Invalid { provider },
            _ => SecretTestResult::Unreachable {
                provider,
                http_status: Some(200),
            },
        }
    }

    /// Builds the provider request. The key is read only here.
    fn request(
        client: &Client,
        endpoints: &ProviderEndpoints,
        provider: KnownProvider,
        value: &SecretString,
    ) -> Option<RequestBuilder> {
        let key = value.expose_secret();
        let base = endpoints.base(provider);
        let bearer = || {
            let text = Zeroizing::new(format!("Bearer {key}"));
            sensitive(&text)
        };

        let req = match provider {
            KnownProvider::Anthropic => client
                .get(format!("{base}/v1/models"))
                .header(HeaderName::from_static("x-api-key"), sensitive(key)?)
                .header(
                    HeaderName::from_static("anthropic-version"),
                    HeaderValue::from_static(ANTHROPIC_VERSION),
                ),
            KnownProvider::OpenAi => client
                .get(format!("{base}/v1/models"))
                .header(reqwest::header::AUTHORIZATION, bearer()?),
            KnownProvider::Gemini => client
                .get(format!("{base}/v1beta/models"))
                .header(HeaderName::from_static("x-goog-api-key"), sensitive(key)?),
            KnownProvider::OpenRouter => client
                .get(format!("{base}/api/v1/key"))
                .header(reqwest::header::AUTHORIZATION, bearer()?),
            KnownProvider::GitHub => client
                .get(format!("{base}/user"))
                .header(reqwest::header::AUTHORIZATION, bearer()?)
                .header(
                    reqwest::header::ACCEPT,
                    HeaderValue::from_static("application/vnd.github+json"),
                )
                .header(
                    HeaderName::from_static("x-github-api-version"),
                    HeaderValue::from_static(GITHUB_API_VERSION),
                ),
            KnownProvider::Slack => client
                .post(format!("{base}/api/auth.test"))
                .header(reqwest::header::AUTHORIZATION, bearer()?),
        };
        Some(req)
    }
}

/// A header value marked sensitive (redacted from `Debug`, never indexed by
/// HPACK).
fn sensitive(text: &str) -> Option<HeaderValue> {
    let mut v = HeaderValue::from_str(text).ok()?;
    v.set_sensitive(true);
    Some(v)
}
