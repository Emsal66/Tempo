//! Provider key tester tests for plan 01-06 (D-17). All HTTP goes to local
//! wiremock servers; these tests never touch the real internet.
//!
//! Every provider-shaped sample key is assembled at runtime from split
//! pieces (`key(..)`), so the source never contains a string that looks like
//! a real credential to secret scanners.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::db;
use mornfold_core::platform::{KeyProvider, MasterKey};
use mornfold_core::state::VaultStatus;
use mornfold_core::vault::{
    KnownProvider, MemKeyProvider, ProviderEndpoints, ProviderTester, SecretTestResult, Vault,
    VaultError, detect_provider,
};
use secrecy::SecretString;
use wiremock::matchers::{header, method, path, query_param_is_missing};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

/// Joins split pieces into one sample key at runtime.
fn key(parts: &[&str]) -> String {
    parts.concat()
}

fn anthropic_key() -> String {
    key(&["sk-", "ant-", "api03-", &"x".repeat(40), "a1b2"])
}
fn openrouter_key() -> String {
    key(&["sk-", "or-", "v1-", &"0f".repeat(32)])
}
fn openai_key() -> String {
    key(&["sk-", "proj-", &"Zz9".repeat(16)])
}
fn openai_legacy_key() -> String {
    key(&["sk-", &"Ab1".repeat(16)])
}
fn gemini_key() -> String {
    key(&["AI", "za", &"Q".repeat(35)])
}
fn github_key() -> String {
    key(&["gh", "p_", &"F".repeat(36)])
}
fn github_pat_key() -> String {
    key(&["github_", "pat_", &"F".repeat(40)])
}
fn slack_key() -> String {
    key(&["xo", "xb-", "test-", &"k".repeat(24)])
}
const UNKNOWN: &str = "ornek-anahtar-1234567890a1b2";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();

/// Installs ONE global TRACE subscriber capturing every log line of this
/// test binary. A global (not `set_default`) subscriber is used because
/// tracing's per-callsite interest cache races with thread-scoped
/// dispatchers when tests run in parallel. Called (via [`endpoints`])
/// before any tester runs, so the leak test sees the logs of ALL tests.
fn capture() -> &'static Capture {
    CAPTURE.get_or_init(|| {
        let capture = Capture::default();
        let writer = capture.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("global subscriber");
        capture
    })
}

fn endpoints(base: &str) -> ProviderEndpoints {
    capture();
    ProviderEndpoints {
        anthropic: base.to_string(),
        gemini: base.to_string(),
        openrouter: base.to_string(),
        openai: base.to_string(),
        github: base.to_string(),
        slack: base.to_string(),
    }
}

fn bearer(k: &str) -> String {
    format!("Bearer {k}")
}

/// Starts a fresh server with one mock answering `template`, expected once,
/// runs the tester and verifies the expectation.
async fn run(k: &str, mock: MockBuilder, template: ResponseTemplate) -> SecretTestResult {
    let server = MockServer::start().await;
    mock.respond_with(template).expect(1).mount(&server).await;
    let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();
    let result = tester.test(&SecretString::from(k)).await;
    server.verify().await;
    result
}

async fn run_status(k: &str, mock: impl Fn() -> MockBuilder, status: u16) -> SecretTestResult {
    run(k, mock(), ResponseTemplate::new(status)).await
}

#[test]
fn testers_detect_provider() {
    use KnownProvider::*;
    let cases: Vec<(String, Option<KnownProvider>)> = vec![
        (anthropic_key(), Some(Anthropic)),
        (openrouter_key(), Some(OpenRouter)),
        (openai_key(), Some(OpenAi)),
        (key(&["sk-", "svcacct-", &"a".repeat(30)]), Some(OpenAi)),
        (key(&["sk-", "admin-", &"a".repeat(30)]), Some(OpenAi)),
        (openai_legacy_key(), Some(OpenAi)),
        (gemini_key(), Some(Gemini)),
        (github_key(), Some(GitHub)),
        (github_pat_key(), Some(GitHub)),
        (slack_key(), Some(Slack)),
        (key(&["xo", "xp-", "test-", &"k".repeat(24)]), Some(Slack)),
        (format!("  {}\n", anthropic_key()), Some(Anthropic)),
        ("sk-test-1234567890a1b2".to_string(), None),
        (UNKNOWN.to_string(), None),
        (String::new(), None),
        ("   ".to_string(), None),
        // sk- with 47 or 49 chars, or non-alphanumerics: not legacy OpenAI.
        (key(&["sk-", &"a".repeat(47)]), None),
        (key(&["sk-", &"a".repeat(49)]), None),
        (key(&["sk-", &"a-".repeat(24)]), None),
        // AIza needs exactly 35 trailing chars.
        (key(&["AI", "za", &"Q".repeat(34)]), None),
        // Bare prefixes are not keys.
        ("sk-ant-".to_string(), None),
        // Non-ASCII / whitespace inside: never sent.
        (key(&["sk-", "ant-", "şifre"]), None),
        (key(&["gh", "p_", "abc def"]), None),
    ];
    for (value, expected) in cases {
        assert_eq!(
            detect_provider(&value),
            expected,
            "detect_provider mismatch for a {}-char sample",
            value.len()
        );
    }
}

#[tokio::test]
async fn testers_anthropic() {
    let k = anthropic_key();
    let mock = || {
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("x-api-key", k.as_str()))
            .and(header("anthropic-version", "2023-06-01"))
    };
    let p = KnownProvider::Anthropic;
    assert_eq!(
        run_status(&k, mock, 200).await,
        SecretTestResult::Valid { provider: p }
    );
    assert_eq!(
        run_status(&k, mock, 401).await,
        SecretTestResult::Invalid { provider: p }
    );
    assert_eq!(
        run_status(&k, mock, 403).await,
        SecretTestResult::Invalid { provider: p }
    );
}

#[tokio::test]
async fn testers_openai() {
    for k in [openai_key(), openai_legacy_key()] {
        let auth = bearer(&k);
        let mock = || {
            Mock::given(method("GET"))
                .and(path("/v1/models"))
                .and(header("authorization", auth.as_str()))
        };
        let p = KnownProvider::OpenAi;
        assert_eq!(
            run_status(&k, mock, 200).await,
            SecretTestResult::Valid { provider: p }
        );
        assert_eq!(
            run_status(&k, mock, 401).await,
            SecretTestResult::Invalid { provider: p }
        );
    }
}

#[tokio::test]
async fn testers_gemini() {
    let k = gemini_key();
    let mock = || {
        Mock::given(method("GET"))
            .and(path("/v1beta/models"))
            .and(header("x-goog-api-key", k.as_str()))
            .and(query_param_is_missing("key"))
    };
    let p = KnownProvider::Gemini;
    assert_eq!(
        run_status(&k, mock, 200).await,
        SecretTestResult::Valid { provider: p }
    );
    for status in [400, 401, 403] {
        assert_eq!(
            run_status(&k, mock, status).await,
            SecretTestResult::Invalid { provider: p }
        );
    }

    // The URL carries no query string at all.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();
    tester.test(&SecretString::from(k.clone())).await;
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].url.query().is_none());
    assert!(!reqs[0].url.as_str().contains(&k));
}

#[tokio::test]
async fn testers_openrouter() {
    let k = openrouter_key();
    let auth = bearer(&k);
    let mock = || {
        Mock::given(method("GET"))
            .and(path("/api/v1/key"))
            .and(header("authorization", auth.as_str()))
    };
    let p = KnownProvider::OpenRouter;
    assert_eq!(
        run_status(&k, mock, 200).await,
        SecretTestResult::Valid { provider: p }
    );
    assert_eq!(
        run_status(&k, mock, 401).await,
        SecretTestResult::Invalid { provider: p }
    );
}

#[tokio::test]
async fn testers_github() {
    for k in [github_key(), github_pat_key()] {
        let auth = bearer(&k);
        let mock = || {
            Mock::given(method("GET"))
                .and(path("/user"))
                .and(header("authorization", auth.as_str()))
                .and(header("user-agent", "Mornfold"))
                .and(header("x-github-api-version", "2022-11-28"))
        };
        let p = KnownProvider::GitHub;
        assert_eq!(
            run_status(&k, mock, 200).await,
            SecretTestResult::Valid { provider: p }
        );
        assert_eq!(
            run_status(&k, mock, 401).await,
            SecretTestResult::Invalid { provider: p }
        );
    }
}

#[tokio::test]
async fn testers_slack() {
    let k = slack_key();
    let auth = bearer(&k);
    let mock = || {
        Mock::given(method("POST"))
            .and(path("/api/auth.test"))
            .and(header("authorization", auth.as_str()))
    };
    let p = KnownProvider::Slack;
    let json =
        |body: &str| ResponseTemplate::new(200).set_body_raw(body.to_string(), "application/json");

    assert_eq!(
        run(&k, mock(), json(r#"{"ok":true,"team":"x"}"#)).await,
        SecretTestResult::Valid { provider: p }
    );
    for err in [
        "invalid_auth",
        "not_authed",
        "account_inactive",
        "token_revoked",
        "token_expired",
    ] {
        assert_eq!(
            run(
                &k,
                mock(),
                json(&format!(r#"{{"ok":false,"error":"{err}"}}"#))
            )
            .await,
            SecretTestResult::Invalid { provider: p }
        );
    }
    assert_eq!(
        run(&k, mock(), json(r#"{"ok":false,"error":"ratelimited"}"#)).await,
        SecretTestResult::Unreachable {
            provider: p,
            http_status: Some(200)
        }
    );
    assert_eq!(
        run(&k, mock(), json("not json")).await,
        SecretTestResult::Unreachable {
            provider: p,
            http_status: Some(200)
        }
    );
    assert_eq!(
        run_status(&k, mock, 401).await,
        SecretTestResult::Invalid { provider: p }
    );
}

#[tokio::test]
async fn testers_unreachable() {
    let k = anthropic_key();
    let p = KnownProvider::Anthropic;
    let mock = || Mock::given(method("GET")).and(path("/v1/models"));
    for status in [429u16, 503, 500, 302, 404] {
        assert_eq!(
            run_status(&k, mock, status).await,
            SecretTestResult::Unreachable {
                provider: p,
                http_status: Some(status)
            }
        );
    }

    // Closed port: nothing listens there.
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let tester =
        ProviderTester::with_endpoints(endpoints(&format!("http://127.0.0.1:{port}"))).unwrap();
    assert_eq!(
        tester.test(&SecretString::from(k.clone())).await,
        SecretTestResult::Unreachable {
            provider: p,
            http_status: None
        }
    );

    // Slow server beyond the (test-shortened) timeout.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
        .mount(&server)
        .await;
    let tester = ProviderTester::with_endpoints_and_timeout(
        endpoints(&server.uri()),
        Duration::from_millis(300),
    )
    .unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        tester.test(&SecretString::from(k)).await,
        SecretTestResult::Unreachable {
            provider: p,
            http_status: None
        }
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn testers_unknown_provider_no_request() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();
    for v in [UNKNOWN, "sk-test-1234567890a1b2", "", "  \n"] {
        assert_eq!(
            tester.test(&SecretString::from(v)).await,
            SecretTestResult::NotTestable
        );
    }
    server.verify().await;
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn testers_no_redirect() {
    let target = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&target)
        .await;

    let origin = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/v1/models", target.uri())),
        )
        .expect(1)
        .mount(&origin)
        .await;

    let tester = ProviderTester::with_endpoints(endpoints(&origin.uri())).unwrap();
    let result = tester.test(&SecretString::from(anthropic_key())).await;
    assert_ne!(
        result,
        SecretTestResult::Valid {
            provider: KnownProvider::Anthropic
        }
    );
    assert_eq!(
        result,
        SecretTestResult::Unreachable {
            provider: KnownProvider::Anthropic,
            http_status: Some(302)
        }
    );
    origin.verify().await;
    target.verify().await;
    assert!(target.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn testers_result_never_contains_key() {
    let capture = capture();

    let keys = [
        anthropic_key(),
        gemini_key(),
        openrouter_key(),
        openai_key(),
        github_key(),
        slack_key(),
    ];
    let mut tested = 0;
    for k in &keys {
        for status in [200u16, 401, 503] {
            let server = MockServer::start().await;
            let echo = format!(r#"{{"ok":false,"error":"{k}","echo":"{k}"}}"#);
            Mock::given(wiremock::matchers::any())
                .respond_with(ResponseTemplate::new(status).set_body_raw(echo, "application/json"))
                .mount(&server)
                .await;
            let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();
            let result = tester.test(&SecretString::from(k.as_str())).await;
            assert_ne!(result, SecretTestResult::NotTestable);
            let json = serde_json::to_string(&result).unwrap();
            assert!(!json.contains(k.as_str()), "result JSON contains the key");
            assert!(!format!("{result:?}").contains(k.as_str()));
            tested += 1;
        }
    }
    assert_eq!(tested, 18);

    let logs = capture.0.lock().unwrap().clone();
    let text = String::from_utf8_lossy(&logs);
    assert!(
        text.contains("provider"),
        "tester should log provider/status lines: {text}"
    );
    for k in &keys {
        assert!(
            !text.contains(k.as_str()),
            "a key leaked into tracing output"
        );
    }
}

#[tokio::test]
async fn testers_trims_value() {
    let k = anthropic_key();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("x-api-key", k.as_str()))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();
    let result = tester.test(&SecretString::from(format!("  {k}\n"))).await;
    assert_eq!(
        result,
        SecretTestResult::Valid {
            provider: KnownProvider::Anthropic
        }
    );
    server.verify().await;
}

#[test]
fn testers_with_endpoints_rejects_remote_http() {
    let mut bad = endpoints("http://127.0.0.1:9");
    bad.github = "http://example.com".to_string();
    assert!(ProviderTester::with_endpoints(bad).is_err());

    for base in [
        "http://example.com",
        "ftp://127.0.0.1",
        "not a url",
        "http://10.0.0.1:80",
        "http://127.0.0.2",
    ] {
        assert!(
            ProviderTester::with_endpoints(endpoints(base)).is_err(),
            "{base} must be rejected"
        );
        assert!(
            ProviderTester::with_endpoints_and_timeout(endpoints(base), Duration::from_secs(1))
                .is_err(),
            "{base} must be rejected"
        );
    }

    for base in [
        "http://127.0.0.1:4567",
        "http://localhost:4567",
        "http://[::1]:4567",
        "https://example.com",
    ] {
        assert!(
            ProviderTester::with_endpoints(endpoints(base)).is_ok(),
            "{base} should be allowed"
        );
    }
}

#[test]
fn testers_production_endpoints_https() {
    let p = ProviderEndpoints::production();
    assert_eq!(p.anthropic, "https://api.anthropic.com");
    assert_eq!(p.gemini, "https://generativelanguage.googleapis.com");
    assert_eq!(p.openrouter, "https://openrouter.ai");
    assert_eq!(p.openai, "https://api.openai.com");
    assert_eq!(p.github, "https://api.github.com");
    assert_eq!(p.slack, "https://slack.com");
    for v in [
        &p.anthropic,
        &p.gemini,
        &p.openrouter,
        &p.openai,
        &p.github,
        &p.slack,
    ] {
        assert!(v.starts_with("https://"));
    }
    // The production constructor builds without touching the network.
    assert!(ProviderTester::new().is_ok());
    assert_eq!(mornfold_core::vault::TEST_TIMEOUT, Duration::from_secs(10));
}

#[test]
fn testers_result_serialization_contract() {
    let v = serde_json::to_value(SecretTestResult::Unreachable {
        provider: KnownProvider::OpenRouter,
        http_status: Some(429),
    })
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!({"kind": "Unreachable", "provider": "openRouter", "httpStatus": 429})
    );
    assert_eq!(
        serde_json::to_value(SecretTestResult::NotTestable).unwrap(),
        serde_json::json!({"kind": "NotTestable"})
    );
    assert_eq!(
        serde_json::to_value(KnownProvider::OpenAi).unwrap(),
        "openAi"
    );
    assert_eq!(
        serde_json::to_value(KnownProvider::GitHub).unwrap(),
        "gitHub"
    );
}

#[tokio::test]
async fn vault_test_saved() {
    let pool = db::open_memory().await.unwrap();
    let provider = Arc::new(MemKeyProvider::new());
    let clock: Arc<dyn Clock> = FakeClock::new(1_760_000_000_000, "UTC");
    let vault = Vault::open(pool.clone(), provider.clone(), clock.clone()).await;

    let k = anthropic_key();
    let saved = vault
        .set("anthropic", SecretString::from(k.as_str()))
        .await
        .unwrap();
    let unknown = vault
        .set("diger", SecretString::from(UNKNOWN))
        .await
        .unwrap();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("x-api-key", k.as_str()))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let tester = ProviderTester::with_endpoints(endpoints(&server.uri())).unwrap();

    assert_eq!(
        vault.test_saved(&saved.id, &tester).await.unwrap(),
        SecretTestResult::Valid {
            provider: KnownProvider::Anthropic
        }
    );
    assert!(matches!(
        vault.test_saved("yok-boyle-bir-id", &tester).await,
        Err(VaultError::NotFound)
    ));
    assert_eq!(
        vault.test_saved(&unknown.id, &tester).await.unwrap(),
        SecretTestResult::NotTestable
    );
    server.verify().await;
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    // A vault opened with a different key is locked for test_saved.
    let other: Arc<dyn KeyProvider> = Arc::new(MemKeyProvider::with_key(MasterKey::generate()));
    let mismatched = Vault::open(pool.clone(), other, clock).await;
    assert_eq!(mismatched.status(), VaultStatus::KeyMismatch);
    assert!(matches!(
        mismatched.test_saved(&saved.id, &tester).await,
        Err(VaultError::Locked(VaultStatus::KeyMismatch))
    ));
}

#[tokio::test]
async fn testers_unavailable_never_sends() {
    let tester = ProviderTester::unavailable();
    assert_eq!(
        tester.test(&SecretString::from(UNKNOWN)).await,
        SecretTestResult::NotTestable
    );
    assert_eq!(
        tester
            .test(&SecretString::from(anthropic_key().as_str()))
            .await,
        SecretTestResult::Unreachable {
            provider: KnownProvider::Anthropic,
            http_status: None,
        }
    );
}
