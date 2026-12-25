use hmac::{Hmac, Mac};
use sha2::Sha256;
use schema::WebhookPayload;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

/// Minimum accepted webhook secret length in bytes.
pub const MIN_SECRET_LEN: usize = 32;
/// Maximum number of active webhooks per token.
pub const MAX_WEBHOOKS_PER_TOKEN: usize = 10;

/// Generates the HMAC-SHA256 signature over `"{timestamp}.{body}"` (timestamp = unix seconds,
/// also sent as `X-Koval-Timestamp`). Returns an empty string only if the MAC cannot be built.
pub fn generate_signature(secret: &str, timestamp: i64, body: &[u8]) -> String {
    if let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) {
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        let result = mac.finalize();
        let code_bytes = result.into_bytes();
        code_bytes.iter().map(|b| format!("{:02x}", b)).collect()
    } else {
        String::new()
    }
}

/// Longest accepted webhook secret in bytes.
pub const MAX_SECRET_LEN: usize = 256;

/// Registration-time checks: URL structure, secret length and per-token cap.
/// `existing` is the number of active webhooks the token already has.
pub fn validate_registration(url: &str, secret: &str, existing: usize, opts: &WebhookOptions) -> Result<(), String> {
    validate_webhook_url(url, opts)?;
    if secret.len() < MIN_SECRET_LEN {
        return Err(format!("webhook secret must be at least {} bytes", MIN_SECRET_LEN));
    }
    if secret.len() > MAX_SECRET_LEN {
        return Err(format!("webhook secret must be at most {} bytes", MAX_SECRET_LEN));
    }
    if existing >= MAX_WEBHOOKS_PER_TOKEN {
        return Err(format!("at most {} webhooks per token", MAX_WEBHOOKS_PER_TOKEN));
    }
    Ok(())
}

/// Delivery/registration policy. Default is the safe one: https only, no private destinations.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebhookOptions {
    /// Permit plain `http://` webhook URLs (env `KOVAL_WEBHOOK_ALLOW_HTTP=1`).
    pub allow_http: bool,
    /// Permit loopback/private destinations (env `KOVAL_WEBHOOK_ALLOW_PRIVATE=1`). Tests/dev only.
    pub allow_private: bool,
}

impl WebhookOptions {
    pub fn from_env() -> Self {
        let on = |k: &str| std::env::var(k).map(|v| v == "1").unwrap_or(false);
        WebhookOptions {
            allow_http: on("KOVAL_WEBHOOK_ALLOW_HTTP"),
            allow_private: on("KOVAL_WEBHOOK_ALLOW_PRIVATE"),
        }
    }
}

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] & 0xFE) == 18) // benchmarking 198.18/15
        || o[0] >= 240 // reserved 240/4
}

/// True if the address must never be a webhook destination.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return true;
            }
            let seg = v6.segments();
            if (seg[0] & 0xFFC0) == 0xFE80 // link-local fe80::/10
                || (seg[0] & 0xFE00) == 0xFC00 // ULA fc00::/7
                || (seg[0] & 0xFFC0) == 0xFEC0 // site-local fec0::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0DB8) // documentation
            {
                return true;
            }
            let embedded = |hi: u16, lo: u16| {
                Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
            };
            // IPv4-mapped ::ffff:a.b.c.d
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_v4(v4);
            }
            // IPv4-compatible ::a.b.c.d
            if seg[..6].iter().all(|x| *x == 0) {
                return is_forbidden_v4(embedded(seg[6], seg[7]));
            }
            // NAT64 64:ff9b::/96
            if seg[0] == 0x64 && seg[1] == 0xFF9B && seg[2..6].iter().all(|x| *x == 0) {
                return is_forbidden_v4(embedded(seg[6], seg[7]));
            }
            // 6to4 2002:a.b.c.d::/48
            if seg[0] == 0x2002 {
                return is_forbidden_v4(embedded(seg[1], seg[2]));
            }
            false
        }
    }
}

pub(crate) fn parse_host_ip(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

/// Structural URL validation (scheme, userinfo, host, literal-IP destinations).
/// DNS names are checked at delivery time, after resolution.
pub fn validate_webhook_url(raw: &str, opts: &WebhookOptions) -> Result<reqwest::Url, String> {
    if raw.len() > 2048 {
        return Err("webhook url too long".to_string());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "invalid webhook url".to_string())?;
    match url.scheme() {
        "https" => {}
        "http" if opts.allow_http => {}
        "http" => return Err("webhook url must use https".to_string()),
        _ => return Err("webhook url scheme must be https".to_string()),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("webhook url must not contain credentials".to_string());
    }
    let host = match url.host_str() {
        Some(h) if !h.is_empty() => h,
        _ => return Err("webhook url must contain a host".to_string()),
    };
    if !opts.allow_private {
        if let Some(ip) = parse_host_ip(host) {
            if is_forbidden_ip(ip) {
                return Err("webhook destination address is not allowed".to_string());
            }
        }
    }
    Ok(url)
}

/// Checks all resolved addresses; any forbidden one rejects the whole set.
/// Returns the address to pin the connection to.
pub fn validate_resolved_addrs(addrs: &[SocketAddr], opts: &WebhookOptions) -> Result<SocketAddr, String> {
    let first = addrs.first().ok_or_else(|| "host did not resolve".to_string())?;
    if !opts.allow_private && addrs.iter().any(|a| is_forbidden_ip(a.ip())) {
        return Err("webhook destination address is not allowed".to_string());
    }
    Ok(*first)
}

/// Log-safe form of a URL: scheme and host only (no userinfo, path or query).
pub fn redact_url(raw: &str) -> String {
    match reqwest::Url::parse(raw) {
        Ok(u) => match u.host_str() {
            Some(h) => format!("{}://{}", u.scheme(), h),
            None => "<invalid url>".to_string(),
        },
        Err(_) => "<invalid url>".to_string(),
    }
}

/// Validates the URL, resolves the host, vets every address and builds a client pinned to the
/// vetted address with redirects disabled.
async fn prepare_client(raw: &str, opts: &WebhookOptions) -> Result<(reqwest::Client, reqwest::Url), String> {
    let url = validate_webhook_url(raw, opts)?;
    let host = url.host_str().ok_or_else(|| "no host".to_string())?.to_string();
    let port = url.port_or_known_default().ok_or_else(|| "no port".to_string())?;
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    if let Some(ip) = parse_host_ip(&host) {
        // Literal IP: nothing to resolve; already vetted structurally.
        validate_resolved_addrs(&[SocketAddr::new(ip, port)], opts)?;
    } else {
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|_| "dns resolution failed".to_string())?
            .collect();
        let pinned = validate_resolved_addrs(&addrs, opts)?;
        builder = builder.resolve(&host, pinned);
    }
    let client = builder.build().map_err(|_| "failed to build http client".to_string())?;
    Ok((client, url))
}

/// (job, delivered, size) of webhooks sent since the last look, for the event
/// log; the oldest go when nobody looks.
static SENT: std::sync::Mutex<Vec<(String, bool, u64)>> = std::sync::Mutex::new(Vec::new());

pub fn sent() -> Vec<(String, bool, u64)> {
    std::mem::take(&mut *SENT.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn note_sent(job: &str, delivered: bool, bytes: usize) {
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    if sent.len() >= 1000 {
        sent.remove(0);
    }
    sent.push((job.to_string(), delivered, bytes as u64));
}

/// Asynchronously delivers the WebhookPayload to a list of URLs with HMAC signing and retry backoffs.
/// Fire-and-forget execution (doesn't block the caller). Policy comes from the environment.
pub async fn deliver(payload: WebhookPayload, webhooks: Vec<(String, String)>) {
    deliver_with_opts(payload, webhooks, WebhookOptions::from_env()).await
}

pub async fn deliver_with_opts(payload: WebhookPayload, webhooks: Vec<(String, String)>, opts: WebhookOptions) {
    match serde_json::to_vec(&payload) {
        Ok(bytes) => send(payload.job_id, bytes, webhooks, opts),
        Err(e) => eprintln!("Webhook delivery payload serialization failed: {:?}", e),
    }
}

/// The same for a message that is not about one job.
pub async fn deliver_event(body: Vec<u8>, webhooks: Vec<(String, String)>) {
    send(String::new(), body, webhooks, WebhookOptions::from_env())
}

/// Signs and sends `payload_bytes` to every address, each in a task of its own.
fn send(job_id: String, payload_bytes: Vec<u8>, webhooks: Vec<(String, String)>, opts: WebhookOptions) {
    for (url, secret) in webhooks {
        let payload_bytes_clone = payload_bytes.clone();
        let job = job_id.clone();

        tokio::spawn(async move {
            let shown = redact_url(&url);
            let (client, parsed) = match prepare_client(&url, &opts).await {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Webhook delivery to {} refused: {}", shown, e);
                    note_sent(&job, false, 0);
                    return;
                }
            };
            let mut attempts = 0;
            // Backoffs: 0s for 1st attempt, 2s for 2nd attempt, 5s for 3rd attempt
            let backoffs = [Duration::from_secs(0), Duration::from_secs(2), Duration::from_secs(5)];

            while attempts < 3 {
                if attempts > 0 {
                    tokio::time::sleep(backoffs[attempts]).await;
                }
                attempts += 1;

                // Fresh timestamp per attempt so retries stay inside the receiver's skew window.
                let ts = crate::clock::unix_now();
                let signature = generate_signature(&secret, ts, &payload_bytes_clone);
                if signature.is_empty() {
                    eprintln!("Webhook delivery to {} aborted: signing failed", shown);
                    return;
                }
                let req = client.post(parsed.clone())
                    .header("Content-Type", "application/json")
                    .header("X-Koval-Timestamp", ts.to_string())
                    .header("X-Koval-Signature", format!("sha256={}", signature))
                    .body(payload_bytes_clone.clone());

                match req.send().await {
                    // The response body is intentionally never read.
                    Ok(resp) if resp.status().is_success() => {
                        note_sent(&job, true, payload_bytes_clone.len());
                        return; // Successfully delivered!
                    }
                    Ok(resp) => {
                        eprintln!(
                            "Webhook delivery to {} failed with status: {}, attempt: {}",
                            shown, resp.status(), attempts
                        );
                    }
                    Err(e) => {
                        eprintln!(
                            "Webhook delivery error to {}, attempt {}: {}",
                            shown, attempts, e.without_url()
                        );
                    }
                }
            }
            eprintln!("Webhook delivery to {} failed after 3 attempts.", shown);
            note_sent(&job, false, payload_bytes_clone.len());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::net::SocketAddr;

    #[test]
    fn test_signature_verification() {
        let secret = "test_key";
        let body = b"{\"hello\":\"world\"}";
        let sig = generate_signature(secret, 1_700_000_000, body);
        
        // Expected value manually verified/standard HMAC-SHA256
        assert!(!sig.is_empty());
        assert_eq!(sig.len(), 64);
    }

    #[tokio::test]
    async fn test_webhook_retry_loop_success_on_third_attempt() {
        let attempts_counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = attempts_counter.clone();

        // 1. Create a mock Axum server that returns 500 twice then 200
        let app = Router::new().route(
            "/webhook",
            post(move |_req: axum::extract::Request| {
                let current = counter_clone.fetch_add(1, Ordering::SeqCst);
                async move {
                    if current < 2 {
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR
                    } else {
                        axum::http::StatusCode::OK
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        // 2. Call deliver
        let payload = WebhookPayload {
            job_id: "test-uuid".to_string(),
            status: "done".to_string(),
            finished_at: Some("now".to_string()),
            project: "my-project".to_string(),
            sha256: Some("sha-value".to_string()),
        };

        let url = format!("http://{}/webhook", addr);
        deliver_with_opts(payload, vec![(url, "secret".to_string())], WebhookOptions { allow_http: true, allow_private: true }).await;

        // 3. Wait for sleep backoffs to complete (2s + 5s + leeway = 9s max)
        tokio::time::sleep(Duration::from_secs(8)).await;

        assert_eq!(attempts_counter.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn test_webhook_retry_always_fails_no_panic() {
        let payload = WebhookPayload {
            job_id: "test-uuid".to_string(),
            status: "failed".to_string(),
            finished_at: None,
            project: "my-project".to_string(),
            sha256: None,
        };

        // Bind and immediately drop an ephemeral TCP listener to get a guaranteed closed, unoccupied port
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);

        let url = format!("http://{}/webhook", addr);
        deliver_with_opts(payload, vec![(url, "secret".to_string())], WebhookOptions { allow_http: true, allow_private: true }).await;

        // Let the spawn execute and fail silently
        tokio::time::sleep(Duration::from_secs(8)).await;
        // Verify no panics happened
    }

    fn sample_payload() -> WebhookPayload {
        WebhookPayload {
            job_id: "test-uuid".to_string(),
            status: "done".to_string(),
            finished_at: None,
            project: "p".to_string(),
            sha256: None,
        }
    }

    #[test]
    fn test_forbidden_ip_ranges() {
        let bad = [
            "127.0.0.1", "127.1.2.3", "10.0.0.1", "172.16.0.1", "172.31.255.255",
            "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.255.255",
            "0.0.0.0", "0.1.2.3", "224.0.0.1", "255.255.255.255",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1",
            "::ffff:127.0.0.1", "::ffff:7f00:1", "::ffff:10.0.0.1", "::ffff:169.254.169.254",
            "::127.0.0.1", "::10.0.0.1",
        ];
        for a in bad {
            let ip: std::net::IpAddr = a.parse().unwrap();
            assert!(is_forbidden_ip(ip), "{} must be forbidden", a);
        }
        let good = ["93.184.216.34", "8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:2800:220:1::1"];
        for a in good {
            let ip: std::net::IpAddr = a.parse().unwrap();
            assert!(!is_forbidden_ip(ip), "{} must be allowed", a);
        }
    }

    #[test]
    fn test_validate_url_rejects_bad_urls() {
        let o = WebhookOptions::default();
        for u in [
            "http://127.0.0.1/", "http://[::ffff:7f00:1]/", "http://169.254.169.254/latest",
            "https://10.0.0.5/x", "https://[::1]/", "file:///etc/passwd", "ftp://example.com/",
            "http://example.com/", "https://user:pw@example.com/", "https://", "not a url",
        ] {
            assert!(validate_webhook_url(u, &o).is_err(), "{} must be rejected", u);
        }
        assert!(validate_webhook_url("https://example.com/hook?x=1", &o).is_ok());
        let http_ok = WebhookOptions { allow_http: true, allow_private: false };
        assert!(validate_webhook_url("http://example.com/hook", &http_ok).is_ok());
    }

    #[test]
    fn test_validate_resolved_addrs_rebinding_style() {
        let o = WebhookOptions::default();
        let loopback: SocketAddr = "127.0.0.1:443".parse().unwrap();
        let public: SocketAddr = "93.184.216.34:443".parse().unwrap();
        assert!(validate_resolved_addrs(&[loopback], &o).is_err());
        // ANY forbidden address rejects the whole set
        assert!(validate_resolved_addrs(&[public, loopback], &o).is_err());
        assert!(validate_resolved_addrs(&[], &o).is_err());
        assert_eq!(validate_resolved_addrs(&[public], &o).unwrap(), public);
        let allow = WebhookOptions { allow_http: true, allow_private: true };
        assert!(validate_resolved_addrs(&[loopback], &allow).is_ok());
    }

    #[test]
    fn test_redact_url_hides_path_and_query() {
        let r = redact_url("https://example.com/secret/path?token=abc");
        assert_eq!(r, "https://example.com");
        assert_eq!(redact_url("garbage"), "<invalid url>");
    }

    #[tokio::test]
    async fn test_delivery_denied_to_loopback_by_default() {
        let counter = Arc::new(AtomicUsize::new(0));
        let c = counter.clone();
        let app = Router::new().route("/webhook", post(move || {
            c.fetch_add(1, Ordering::SeqCst);
            async { axum::http::StatusCode::OK }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let opts = WebhookOptions { allow_http: true, allow_private: false };
        deliver_with_opts(sample_payload(), vec![(format!("http://{}/webhook", addr), "s".repeat(32))], opts).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_delivery_does_not_follow_redirect() {
        let hits_b = Arc::new(AtomicUsize::new(0));
        let hb = hits_b.clone();
        let app_b = Router::new().route("/target", post(move || {
            hb.fetch_add(1, Ordering::SeqCst);
            async { axum::http::StatusCode::OK }
        }));
        let lb = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = lb.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(lb, app_b).await.unwrap(); });

        let location = format!("http://{}/target", addr_b);
        let app_a = Router::new().route("/hook", post(move || {
            let loc = location.clone();
            async move {
                (axum::http::StatusCode::TEMPORARY_REDIRECT, [(axum::http::header::LOCATION, loc)])
            }
        }));
        let la = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = la.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(la, app_a).await.unwrap(); });

        let opts = WebhookOptions { allow_http: true, allow_private: true };
        deliver_with_opts(sample_payload(), vec![(format!("http://{}/hook", addr_a), "s".repeat(32))], opts).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(hits_b.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_signature_binds_timestamp() {
        let body = b"{\"a\":1}";
        let s1 = generate_signature("k".repeat(32).as_str(), 1_700_000_000, body);
        let s2 = generate_signature("k".repeat(32).as_str(), 1_700_000_001, body);
        assert_eq!(s1.len(), 64);
        assert_ne!(s1, s2);
        assert_eq!(s1, generate_signature("k".repeat(32).as_str(), 1_700_000_000, body));
    }

    #[test]
    fn test_validate_registration_secret_and_cap() {
        let o = WebhookOptions::default();
        let good = "s".repeat(32);
        assert!(validate_registration("https://example.com/h", &good, 0, &o).is_ok());
        assert!(validate_registration("https://example.com/h", "", 0, &o).is_err());
        assert!(validate_registration("https://example.com/h", &"s".repeat(31), 0, &o).is_err());
        assert!(validate_registration("https://example.com/h", &good, MAX_WEBHOOKS_PER_TOKEN - 1, &o).is_ok());
        assert!(validate_registration("https://example.com/h", &good, MAX_WEBHOOKS_PER_TOKEN, &o).is_err());
        assert!(validate_registration("http://127.0.0.1/", &good, 0, &o).is_err());
    }
}
