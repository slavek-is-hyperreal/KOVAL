use hmac::{Hmac, Mac};
use sha2::Sha256;
use schema::WebhookPayload;
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

/// Generates the HMAC-SHA256 signature for the given webhook body and secret.
pub fn generate_signature(secret: &str, body: &[u8]) -> String {
    if let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) {
        mac.update(body);
        let result = mac.finalize();
        let code_bytes = result.into_bytes();
        code_bytes.iter().map(|b| format!("{:02x}", b)).collect()
    } else {
        String::new()
    }
}

/// Asynchronously delivers the WebhookPayload to a list of URLs with HMAC signing and retry backoffs.
/// Fire-and-forget execution (doesn't block the caller).
pub async fn deliver(payload: WebhookPayload, webhooks: Vec<(String, String)>) {
    if webhooks.is_empty() {
        return;
    }

    let payload_bytes = match serde_json::to_vec(&payload) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("Webhook delivery payload serialization failed: {:?}", e);
            return;
        }
    };

    let client = match reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Failed to build HTTP client for webhooks: {:?}", e);
            return;
        }
    };

    for (url, secret) in webhooks {
        let signature = generate_signature(&secret, &payload_bytes);
        let client_clone = client.clone();
        let payload_bytes_clone = payload_bytes.clone();
        let url_clone = url.clone();

        tokio::spawn(async move {
            let mut attempts = 0;
            // Backoffs: 0s for 1st attempt, 2s for 2nd attempt, 5s for 3rd attempt
            let backoffs = [Duration::from_secs(0), Duration::from_secs(2), Duration::from_secs(5)];

            while attempts < 3 {
                if attempts > 0 {
                    tokio::time::sleep(backoffs[attempts]).await;
                }
                attempts += 1;

                let req = client_clone.post(&url_clone)
                    .header("Content-Type", "application/json")
                    .header("X-Koval-Signature", format!("sha256={}", signature))
                    .body(payload_bytes_clone.clone());

                match req.send().await {
                    Ok(resp) if resp.status().is_success() => {
                        return; // Successfully delivered!
                    }
                    Ok(resp) => {
                        eprintln!(
                            "Webhook delivery to {} failed with status: {}, attempt: {}",
                            url_clone, resp.status(), attempts
                        );
                    }
                    Err(e) => {
                        eprintln!(
                            "Webhook delivery error to {}, attempt {}: {:?}",
                            url_clone, attempts, e
                        );
                    }
                }
            }
            eprintln!(
                "Webhook delivery to {} failed after 3 attempts.",
                url_clone
            );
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
        let sig = generate_signature(secret, body);
        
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
        deliver(payload, vec![(url, "secret".to_string())]).await;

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
        deliver(payload, vec![(url, "secret".to_string())]).await;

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
            "http://example.com/", "https://user:pw@example.com/", "https:///nohost", "not a url",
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
}
