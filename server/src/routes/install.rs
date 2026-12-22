use axum::{
    extract::{Path, Query, State, Json},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use uuid::Uuid;
use serde::Deserialize;
use crate::routes::AppState;
use crate::auth;
use crate::db;
use crate::queue::{Job, QueueError};

#[derive(Deserialize)]
pub struct InstallParams {
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    pub token: Option<String>,
}

#[derive(Deserialize)]
pub struct ForgeInstallParams {
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub binary: Option<String>,
    pub package: Option<String>,
}

/// Wrap a value in single quotes for a POSIX shell, escaping embedded quotes.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Percent-encode everything except RFC 3986 unreserved characters.
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn validate_install_project(project: &str) -> Result<(), &'static str> {
    if project.is_empty() || project.len() > 2048 {
        return Err("Invalid project: length");
    }
    if !project
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | ':' | '/' | '@' | '+' | '-'))
    {
        return Err("Invalid project: character not allowed");
    }
    Ok(())
}

pub fn validate_install_token(token: &str) -> Result<(), &'static str> {
    if token.len() > 512 {
        return Err("Invalid token: too long");
    }
    if !token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | '-'))
    {
        return Err("Invalid token: character not allowed");
    }
    Ok(())
}

/// Validate a `host[:port]` string (also bracketed IPv6 literals).
pub fn validate_host(host: &str) -> Result<(), &'static str> {
    if host.is_empty() || host.len() > 255 {
        return Err("Invalid host: length");
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
    {
        return Err("Invalid host: character not allowed");
    }
    Ok(())
}

/// Determine the base URL used inside the script. A configured public URL
/// (KOVAL_PUBLIC_URL, `http(s)://host[:port]`) takes precedence over the Host header.
pub fn resolve_server_url(host_header: Option<&str>, public_url: Option<&str>) -> Result<String, &'static str> {
    if let Some(u) = public_url.map(str::trim).filter(|u| !u.is_empty()) {
        let u = u.trim_end_matches('/');
        let rest = u
            .strip_prefix("https://")
            .or_else(|| u.strip_prefix("http://"))
            .ok_or("Invalid configured public URL")?;
        validate_host(rest).map_err(|_| "Invalid configured public URL")?;
        return Ok(u.to_string());
    }
    let host = host_header.unwrap_or("localhost:8090");
    validate_host(host)?;
    let scheme = if host.starts_with("localhost") || host.starts_with("127.0.0.1") || host.starts_with("0.0.0.0") {
        "http"
    } else {
        "https"
    };
    Ok(format!("{}://{}", scheme, host))
}

/// Validate all inputs and render the installer template. Every substituted value
/// is emitted as a single-quoted shell literal (`{{X}}` placeholders include quotes);
/// `{{PROJECT_Q}}`/`{{REF_Q}}` are percent-encoded values for use in a query string.
pub fn render_install_script(
    template: &str,
    server_url: &str,
    project: &str,
    git_ref: &str,
    token: &str,
) -> Result<String, String> {
    validate_install_project(project).map_err(String::from)?;
    crate::worker::validate_git_ref(git_ref)?;
    validate_install_token(token).map_err(String::from)?;
    // server_url is built from validated parts, but re-check the charset defensively.
    let host_part = server_url
        .strip_prefix("https://")
        .or_else(|| server_url.strip_prefix("http://"))
        .ok_or_else(|| "Invalid server url".to_string())?;
    validate_host(host_part).map_err(String::from)?;

    Ok(template
        .replace("{{SERVER_URL}}", &shell_quote(server_url))
        .replace("{{PROJECT_Q}}", &percent_encode(project))
        .replace("{{REF_Q}}", &percent_encode(git_ref))
        .replace("{{PROJECT}}", &shell_quote(project))
        .replace("{{REF}}", &shell_quote(git_ref))
        .replace("{{TOKEN}}", &shell_quote(token)))
}

pub async fn install_script_handler(
    Path(project): Path<String>,
    Query(params): Query<InstallParams>,
    headers: HeaderMap,
) -> axum::response::Response {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok());
    let public_url = std::env::var("KOVAL_PUBLIC_URL").ok();
    let server_url = match resolve_server_url(host, public_url.as_deref()) {
        Ok(u) => u,
        Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
    };
    let template = include_str!("../assets/install.sh");

    let git_ref = params.git_ref.unwrap_or_else(|| "main".to_string());
    let token = params.token.unwrap_or_default();

    let rendered = match render_install_script(template, &server_url, &project, &git_ref, &token) {
        Ok(r) => r,
        Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
    };

    (
        [
            (axum::http::header::CONTENT_TYPE, "text/x-shellscript"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"install.sh\""),
        ],
        rendered,
    )
        .into_response()
}

// WARNING: The static probe binaries embedded here (probe_i686 and probe_armv6) must be pre-compiled
// and placed in server/src/assets/ before compiling the server crate, as include_bytes! is evaluated at compile time.
pub async fn static_probe_handler(
    Path(arch): Path<String>,
) -> impl IntoResponse {
    let bytes: &'static [u8] = match arch.as_str() {
        "x86_64" => include_bytes!("../assets/probe_x86_64"),
        "aarch64" => include_bytes!("../assets/probe_aarch64"),
        "i686" => include_bytes!("../assets/probe_i686"),
        "armv6" => include_bytes!("../assets/probe_armv6"),
        _ => return crate::apierr::err(StatusCode::BAD_REQUEST, "Unsupported architecture"),
    };

    (
        [
            (axum::http::header::CONTENT_TYPE, "application/octet-stream"),
            (axum::http::header::CONTENT_DISPOSITION, &format!("attachment; filename=\"koval-probe-static-{}\"", arch)),
        ],
        bytes,
    ).into_response()
}

pub async fn forge_install_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ForgeInstallParams>,
    Json(hardware): Json<schema::HardwareProfile>,
) -> impl IntoResponse {
    // 1. Authenticate and enforce rate-limiting
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let token_str = match auth_header {
        Some(t) => t,
        None => return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"),
    };

    let now = crate::clock::now();
    
    // Scoped lock for DB operations
    let token = {
        let conn = state.conn.lock().unwrap();
        match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Build) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        }
    };

    // 1.5. Validate binary and package names if provided
    if let Some(ref b) = params.binary {
        if !crate::routes::build::is_valid_cargo_name(b) {
            return crate::apierr::err(StatusCode::BAD_REQUEST, "Invalid binary name");
        }
    }
    if let Some(ref p) = params.package {
        if !crate::routes::build::is_valid_cargo_name(p) {
            return crate::apierr::err(StatusCode::BAD_REQUEST, "Invalid package name");
        }
    }

    // 2. The build cache is consulted by the worker after the ref has been
    //    resolved, so a cached result shows up as a job that finishes at once.

    // 3. Create job entity (for cache miss)
    let job_id = Uuid::new_v4().to_string();
    let job = Job {
        id: job_id.clone(),
        token_id: token.id,
        project: params.project.clone(),
        git_ref: params.git_ref.clone(),
        hardware,
        binary: params.binary.clone(),
        package: params.package.clone(),
        target: None,
        job_type: "standard".to_string(),
        pgo_source_job_id: None,
        cmake_args: None,
        options: Default::default(),
    };

    // 4. Save job state in database
    {
        let conn = state.conn.lock().unwrap();
        if let Err(e) = db::insert_job(
            &conn,
            &job.id,
            job.token_id,
            &job.project,
            &job.git_ref,
            &job.hardware,
            &crate::clock::stored(now),
            &job.job_type,
            job.pgo_source_job_id.as_deref(),
        ) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
        }
    }

    // 5. Enqueue job
    match state.queue.enqueue(job) {
        Ok(id) => {
            let response_body = serde_json::json!({
                "status": "building",
                "job_id": id
            });
            (StatusCode::OK, Json(response_body)).into_response()
        }
        Err(QueueError::QueueFull) => {
            {
                let conn = state.conn.lock().unwrap();
                let finished_now = crate::clock::now_stored();
                db::update_job_status(
                    &conn,
                    &job_id,
                    "failed",
                    None,
                    Some(&finished_now),
                    Some("Build queue is full. Service temporarily unavailable."),
                ).ok();
            }
            crate::apierr::err(StatusCode::SERVICE_UNAVAILABLE, "Build queue is full. Try again later.")
        }
        Err(QueueError::SendError(e)) => {
            crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Job dispatch failed: {}", e))
        }
    }
}

#[cfg(test)]
mod tests {
    /// The contract between the two halves of the installer: the probe this
    /// server hands out writes a profile this server accepts. Runs the embedded
    /// probe itself, so a stale binary cannot go unnoticed again.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn served_probe_writes_a_profile_the_server_accepts() {
        use std::os::unix::fs::PermissionsExt;
        let probes: [(&str, &[u8]); 2] =
            [("x86_64", include_bytes!("../assets/probe_x86_64")), ("i686", include_bytes!("../assets/probe_i686"))];
        for (arch, bytes) in probes {
            let dir = std::env::temp_dir().join(format!("koval_served_probe_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("probe");
            std::fs::write(&file, bytes).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
            // Through a shell: another test's fork may still hold the file open for writing (ETXTBSY).
            let out = std::process::Command::new("sh")
                .args(["-c", "for i in 1 2 3 4 5; do \"$0\" && exit 0; [ $? = 126 ] || exit 1; sleep 0.2; done; exit 1"])
                .arg(&file)
                .output()
                .unwrap();
            std::fs::remove_dir_all(&dir).ok();
            assert!(out.status.success(), "{arch}: {}", String::from_utf8_lossy(&out.stderr));
            let p: schema::HardwareProfile = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{arch}: {e}"));
            assert!(!p.cpu.flags.is_empty() && p.memory.total_bytes > 0, "{arch}");
        }
    }

    use super::*;
    use axum::{
        body::Body,
        http::{header, Request, StatusCode},
        routing::{get, post},
        Router,
    };
    use tower::util::ServiceExt;
    use std::sync::{Arc, Mutex};
    use std::path::PathBuf;
    use crate::db;
    use crate::auth;
    use crate::queue::JobQueue;
    use crate::routes::AppState;

    fn build_test_router() -> (Router, tokio::sync::mpsc::Receiver<crate::queue::Job>) {
        let conn = db::init_db(":memory:").unwrap();
        
        // Setup a test token
        let token_hash = auth::hash_token("test_bearer").unwrap();
        db::insert_token(&conn, &token_hash, "Test Client", &crate::clock::now_stored()).unwrap();

        let shared_conn = Arc::new(Mutex::new(conn));
        let (queue, rx) = JobQueue::new(5);
        let shared_queue = Arc::new(queue);
        let state = AppState {
            conn: shared_conn.clone(),
            queue: shared_queue.clone(),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 10,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };

        let router = Router::new()
            .route("/build", post(crate::routes::build::build_handler))
            .route("/probe/static/:arch", get(super::static_probe_handler))
            .route("/install/:project", get(super::install_script_handler))
            .with_state(state);

        (router, rx)
    }

    #[tokio::test]
    async fn test_get_static_probe_i686() {
        let (app, _rx) = build_test_router();
        let req = Request::builder()
            .method("GET")
            .uri("/probe/static/i686")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let headers = res.headers();
        assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), "application/octet-stream");
    }

    #[tokio::test]
    async fn test_get_static_probe_armv6() {
        let (app, _rx) = build_test_router();
        let req = Request::builder()
            .method("GET")
            .uri("/probe/static/armv6")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let headers = res.headers();
        assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), "application/octet-stream");
    }

    #[tokio::test]
    async fn test_get_static_probe_mips_fails() {
        let (app, _rx) = build_test_router();
        let req = Request::builder()
            .method("GET")
            .uri("/probe/static/mips")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_build_target_i686() {
        let (app, _rx) = build_test_router();
        let payload = r#"{
            "project": "https://github.com/example/target_i686",
            "git_ref": "v1.0",
            "target": "i686-unknown-linux-musl",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_build_target_armv6() {
        let (app, _rx) = build_test_router();
        let payload = r#"{
            "project": "https://github.com/example/target_armv6",
            "git_ref": "v1.0",
            "target": "arm-unknown-linux-gnueabihf",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
    }

    async fn get_install(uri: &str, host: &str) -> (StatusCode, String) {
        let (app, _rx) = build_test_router();
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    #[tokio::test]
    async fn install_script_rejects_hostile_project() {
        for p in [
            "a%22%3Btouch%20pwn%3B%22",
            "%24%28id%29",
            "%60id%60",
            "a%27b",
            "a%0Aid",
            "a%26ref%3Dx",
        ] {
            let (st, body) = get_install(&format!("/install/{}", p), "localhost:8090").await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "project {} body {}", p, body);
        }
    }

    #[tokio::test]
    async fn install_script_rejects_hostile_ref() {
        for r in ["%24%28id%29", "%60id%60", "a%3Bid", "a%27b", "a%0Aid", "a%22b"] {
            let (st, _) = get_install(&format!("/install/proj?ref={}", r), "localhost:8090").await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "ref {}", r);
        }
    }

    #[tokio::test]
    async fn install_script_rejects_hostile_token() {
        for t in ["%24%28id%29", "%60id%60", "a%3Bid", "a%27b", "a%0Aid", "a%22b", "a%20b"] {
            let (st, _) = get_install(&format!("/install/proj?token={}", t), "localhost:8090").await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "token {}", t);
        }
    }

    #[tokio::test]
    async fn install_script_rejects_hostile_host_header() {
        for h in ["evil.com\";id;\"", "a$(id)", "a`id`", "a'b", "a b", "a;b"] {
            let (st, _) = get_install("/install/proj", h).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "host {}", h);
        }
    }

    #[tokio::test]
    async fn install_script_renders_valid_values_single_quoted() {
        let (st, body) = get_install(
            "/install/https%3A%2F%2Fgithub.com%2Fex%2Fp?ref=v1.0&token=abc_123",
            "localhost:8090",
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(body.contains("PROJECT='https://github.com/ex/p'"), "{}", body);
        assert!(body.contains("REF='v1.0'"));
        assert!(body.contains("KOVAL_TOKEN"));
        assert!(!body.contains("{{"));
    }

    const TPL: &str = include_str!("../assets/install.sh");

    fn sh_syntax_ok(script: &str) -> bool {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("sh")
            .arg("-n")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        child.wait().unwrap().success()
    }

    #[test]
    fn render_rejects_shell_metacharacters() {
        for bad in ["a\"b", "a$(id)", "a`id`", "a;b", "a'b", "a\nb", "a b", "a\\b"] {
            assert!(render_install_script(TPL, "https://h", bad, "main", "").is_err(), "project {:?}", bad);
            assert!(render_install_script(TPL, "https://h", "p", bad, "").is_err(), "ref {:?}", bad);
            assert!(render_install_script(TPL, "https://h", "p", "main", bad).is_err(), "token {:?}", bad);
        }
        assert!(render_install_script(TPL, "https://h\";id", "p", "main", "").is_err());
    }

    #[test]
    fn render_valid_passes_sh_syntax_check() {
        let s = render_install_script(
            TPL,
            "https://koval.example.com:8443",
            "https://github.com/ex/p+q.git",
            "release/v1.0",
            "tok_AbC-1.2~3+/=",
        )
        .unwrap();
        assert!(s.contains("PROJECT='https://github.com/ex/p+q.git'"));
        assert!(s.contains("project=https%3A%2F%2Fgithub.com%2Fex%2Fp%2Bq.git"));
        assert!(!s.contains("{{"));
        assert!(sh_syntax_ok(&s));
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn resolve_server_url_prefers_public_url_and_validates_host() {
        assert_eq!(resolve_server_url(Some("evil.com"), Some("https://koval.example.com/")).unwrap(), "https://koval.example.com");
        assert!(resolve_server_url(Some("a"), Some("ftp://x")).is_err());
        assert!(resolve_server_url(Some("a;id"), None).is_err());
        assert_eq!(resolve_server_url(Some("localhost:8090"), None).unwrap(), "http://localhost:8090");
        assert_eq!(resolve_server_url(Some("k.example.com"), None).unwrap(), "https://k.example.com");
    }
}
