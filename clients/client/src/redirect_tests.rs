//! Requests go only to the configured address: an answer that redirects is
//! not followed, and it is reported with what to change.

use crate::error::KovalError;
use crate::lang::Lang;
use crate::oidc::{self, DeviceAuthorization, OidcSettings, StoredSession};
use crate::{ApiClient, StaticToken};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

const STATUSES: [u16; 5] = [301, 302, 303, 307, 308];

/// Answers each request with (status, `Location`, body) and records the request lines.
struct Server {
    base: String,
    seen: Arc<Mutex<Vec<String>>>,
}

type Answer = (u16, Option<String>, String);

impl Server {
    fn start(answer: impl Fn(&str, &str) -> Answer + Send + 'static) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (log, own) = (seen.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut c = stream.unwrap();
                let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
                let complete = |buf: &[u8]| {
                    let text = String::from_utf8_lossy(buf);
                    let Some(end) = text.find("\r\n\r\n") else { return false };
                    let length = text[..end].to_ascii_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                    buf.len() >= end + 4 + length
                };
                while !complete(&buf) {
                    match c.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let mut words = request.split_whitespace();
                let (method, path) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
                log.lock().unwrap().push(format!("{method} {path}"));
                let (status, location, body) = answer(&own, &path);
                let location = location.map(|l| format!("Location: {l}\r\n")).unwrap_or_default();
                let _ = write!(c, "HTTP/1.1 {status} X\r\n{location}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Server { base, seen }
    }

    /// Records what arrives; answers 200.
    fn other() -> Self {
        Self::start(|_, _| (200, None, "{}".into()))
    }

    /// Every request is redirected to `to` followed by its own path.
    fn redirecting(status: u16, to: &str) -> Self {
        let to = to.to_string();
        Self::start(move |_, path| (status, Some(format!("{to}{path}")), String::new()))
    }

    /// An identity provider whose discovery answers and whose endpoints redirect.
    fn provider(status: u16, to: &str) -> Self {
        let to = to.to_string();
        Self::start(move |base, path| match path {
            "/.well-known/openid-configuration" => (
                200,
                None,
                format!(r#"{{"issuer":"{base}","token_endpoint":"{base}/token","device_authorization_endpoint":"{base}/device","revocation_endpoint":"{base}/revoke"}}"#),
            ),
            _ => (status, Some(format!("{to}{path}")), String::new()),
        })
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn client(base: &str) -> ApiClient {
    ApiClient::new(Some(base.to_string()), &StaticToken(Some("tok".into()))).unwrap()
}

fn settings(issuer: &str) -> OidcSettings {
    OidcSettings { issuer: issuer.into(), client_secret: Some("cs".into()), ..OidcSettings::for_issuer(issuer) }
}

fn session(issuer: &str) -> StoredSession {
    StoredSession { issuer: issuer.into(), client_id: oidc::CLI_CLIENT_ID.into(), refresh_token: "rt".into(), access_token: None, access_expires_at: 0 }
}

type Calls = Vec<(&'static str, Result<(), KovalError>)>;

fn api_calls(base: &str) -> Calls {
    let api = client(base);
    vec![
        ("create webhook", api.create_webhook("https://hook.example/x", "whsecret").map(drop)),
        ("restore token", api.restore_token(1)),
        ("cancel", api.cancel_job("j").map(drop)),
        ("delete webhook", api.delete_webhook(1)),
        ("upload", api.upload_pgo_profiles("j", vec![("a.profraw".into(), b"data".to_vec())]).map(drop)),
        ("jobs", api.list_jobs(false).map(drop)),
        ("log", api.job_log("j").map(drop)),
        ("log stream", api.log_stream("j", None).map(drop)),
        ("download", api.artifact("j").map(drop)),
        ("provenance", api.provenance_bundle("j").map(drop)),
    ]
}

fn provider_calls(status: u16, to: &str) -> Calls {
    let p = Server::provider(status, to);
    let (s, http) = (settings(&p.base), oidc::http_client().unwrap());
    let device = DeviceAuthorization { device_code: "dc".into(), user_code: "U".into(), verification_uri: "v".into(), verification_uri_complete: None, expires_in: 60, interval: 1, code_verifier: "pkce".into() };
    let token = format!("{}/token", p.base);
    vec![
        ("device authorization", oidc::start_device_authorization(&http, &s).map(drop)),
        ("device poll", oidc::poll_device_once(&http, &s, &token, &device).map(drop)),
        ("refresh", oidc::refresh_session(&http, &s, &session(&p.base)).map(drop)),
        ("revoke", oidc::revoke_session(&http, &s, &session(&p.base))),
        ("client credentials", oidc::client_credentials(&http, &p.base, "svc", "cs").map(drop)),
    ]
}

/// Calls that need no token: the answers decide whom to trust.
fn public_calls(base: &str) -> Calls {
    vec![
        ("key list", crate::verify::fetch_key_list(base).map(drop)),
        ("auth config", crate::issuer::fetch_auth_config(base).map(drop)),
        ("discovery", oidc::discover(&oidc::http_client().unwrap(), base).map(drop)),
    ]
}

/// Every call fails with the redirect's status, is not worth repeating, and
/// nothing arrives at the address of the redirect.
fn check_not_followed(calls: impl Fn(u16, &Server) -> Calls) {
    let mut wrong = Vec::new();
    for status in STATUSES {
        let other = Server::other();
        for (name, result) in calls(status, &other) {
            match result {
                Err(e) if e.http_status == Some(status) && !e.is_temporary() => {}
                Err(e) => wrong.push(format!("{status} {name}: {e} (temporary: {})", e.is_temporary())),
                Ok(()) => wrong.push(format!("{status} {name}: succeeded")),
            }
        }
        if !other.seen().is_empty() {
            wrong.push(format!("{status}: arrived elsewhere: {:?}", other.seen()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn api_requests_stay_at_the_configured_address() {
    check_not_followed(|status, other| api_calls(&Server::redirecting(status, &other.base).base));
}

#[test]
fn identity_provider_requests_stay_at_their_address() {
    check_not_followed(|status, other| provider_calls(status, &other.base));
}

#[test]
fn public_documents_come_from_the_configured_address() {
    check_not_followed(|status, other| public_calls(&Server::redirecting(status, &other.base).base));
}

/// What a person reads: the message and the hint.
fn english(e: &KovalError) -> String {
    format!("{} {}", e.message, e.hint.as_deref().unwrap_or_default())
}

fn polish(e: &KovalError) -> String {
    let pl = Lang::find("pl").unwrap();
    format!("{} {}", e.message_text().show(pl), e.effective_hint_text().show(pl))
}

/// A proxy that redirects http to https: the text says what to change.
#[test]
fn an_https_redirect_says_what_to_change() {
    let server = Server::start(|base, _| (301, Some(format!("{}/x?q=private", base.replacen("http", "https", 1))), String::new()));
    let https = server.base.replacen("http", "https", 1);
    let cases = [
        (client(&server.base).list_jobs(false).unwrap_err(), "KOVAL_SERVER"),
        (oidc::discover(&oidc::http_client().unwrap(), &server.base).unwrap_err(), "KOVAL_OIDC_ISSUER"),
    ];
    for (e, setting) in cases {
        for text in [&english(&e), &polish(&e)] {
            assert!(text.contains(&https) && text.contains(setting) && text.contains("301") && !text.contains("private"), "{text}");
        }
        assert!(e.message.contains("from http to https"), "{}", e.message);
        assert!(e.hint.as_deref().is_some_and(|h| h.contains("Change http to https") && h.contains(setting)), "{:?}", e.hint);
        assert!(polish(&e).contains("z http na https"), "{}", polish(&e));
    }
}

/// Another address is named by its origin only, and no setting is offered.
#[test]
fn a_redirect_elsewhere_names_the_origin_only() {
    for (to, origin) in [("http://user:pw@other.example:81/private", "http://other.example:81"), ("/private", "http://127.0.0.1")] {
        let server = Server::redirecting(302, to);
        let e = client(&server.base).list_jobs(false).unwrap_err();
        for text in [&english(&e), &polish(&e)] {
            assert!(text.contains(origin) && text.contains("302"), "{text}");
            assert!(!text.contains("private") && !text.contains("pw") && !text.contains("KOVAL_SERVER"), "{text}");
        }
        assert!(e.hint.as_deref().is_some_and(|h| h.contains("answers itself")), "{:?}", e.hint);
    }
}

/// The body of a redirect is not read as the provider's answer.
#[test]
fn the_body_of_a_redirect_is_not_an_answer() {
    let p = Server::start(|_, _| (307, Some("/x".into()), r#"{"error":"authorization_pending","code":"KV-A0011"}"#.into()));
    let device = DeviceAuthorization { device_code: "dc".into(), user_code: "U".into(), verification_uri: "v".into(), verification_uri_complete: None, expires_in: 60, interval: 1, code_verifier: "pkce".into() };
    let e = oidc::poll_device_once(&oidc::http_client().unwrap(), &settings(&p.base), &format!("{}/token", p.base), &device).unwrap_err();
    assert_eq!((e.code, e.http_status), (crate::ErrorCode::BadResponse, Some(307)));
    let e = client(&p.base).list_jobs(false).unwrap_err();
    assert_eq!((e.code, e.http_status), (crate::ErrorCode::BadResponse, Some(307)));
}

/// Whatever a server answers, an error does not repeat the webhook's secret.
#[test]
fn an_error_does_not_repeat_the_webhook_secret() {
    for body in [r#"{"code":"KV-U0004","message":"secret whsecret-0123 is too short"}"#, "bad secret whsecret-0123"] {
        let server = Server::start(move |_, _| (400, None, body.to_string()));
        let e = client(&server.base).create_webhook("https://hook.example/x", "whsecret-0123").unwrap_err();
        for text in [english(&e), polish(&e), format!("{e:?}")] {
            assert!(!text.contains("whsecret-0123"), "{text}");
        }
    }
}
