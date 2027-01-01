use axum::{
    extract::{Extension, Path, Query, State, Json},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use uuid::Uuid;
use serde::Deserialize;
use crate::routes::AppState;
use crate::rights::Caller;
use crate::db;
use crate::queue::{Job, QueueError};

#[derive(Deserialize)]
pub struct InstallParams {
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    /// Gone: a secret does not belong in an address. Refused, not ignored.
    pub token: Option<String>,
    /// How long the installer lets the probe measure: `quick`, `standard` or `full`.
    pub probe: Option<String>,
}

/// What the installer script says about measuring.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProbeChoice<'a> {
    /// Fixed by the author of the installer (`?probe=`).
    pub level: Option<&'a str>,
    /// Ask on the terminal when the level is not fixed. Off while no build uses what the longer levels
    /// measure (`KOVAL_ASK_PROBE_LEVEL=1` turns it on).
    pub ask: bool,
}

#[derive(Deserialize)]
pub struct ForgeInstallParams {
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub binary: Option<String>,
    pub package: Option<String>,
    /// The installer names the target when the machine's programs are 32-bit
    /// (`uname -m` and the CPU flags do not show a 32-bit userland).
    pub target: Option<String>,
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

/// Reads `host[:port]`, where an IPv6 address stands in brackets. Returns the
/// host alone, with its brackets.
pub fn validate_host(value: &str) -> Result<&str, &'static str> {
    if value.is_empty() || value.len() > 255 {
        return Err("Invalid host: length");
    }
    let (host, rest) = match value.find(']') {
        Some(end) if value.starts_with('[') => {
            value[1..end].parse::<std::net::Ipv6Addr>().map_err(|_| "Invalid host: not an IPv6 address")?;
            value.split_at(end + 1)
        }
        _ => value.split_at(value.find(':').unwrap_or(value.len())),
    };
    if !host.starts_with('[') && (host.is_empty() || !host.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))) {
        return Err("Invalid host: character not allowed");
    }
    if !rest.is_empty() {
        let port = rest.strip_prefix(':').filter(|p| p.bytes().all(|c| c.is_ascii_digit())).and_then(|p| p.parse::<u16>().ok());
        if port.is_none_or(|p| p == 0) {
            return Err("Invalid host: port");
        }
    }
    Ok(host)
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
    let scheme = if matches!(validate_host(host)?, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]") {
        "http"
    } else {
        "https"
    };
    Ok(format!("{}://{}", scheme, host))
}

/// The body of the installer's `translate`: for every language the texts of
/// this script. The words are quoted, so a translation can only be a text.
fn translations(template: &str) -> String {
    let mut out = String::from("    case \"$KOVAL_L\" in\n");
    for (code, po) in crate::LANGUAGES.files() {
        out += &format!("    {code}) case \"$1\" in\n");
        for (english, text) in koval_lang::read_po(po) {
            if template.contains(&format!(" \"{english}\"")) && english.matches("%s").count() == text.matches('%').count() {
                out += &format!("        {}) T={} ;;\n", shell_quote(&english), shell_quote(&text));
            }
        }
        out += "    esac ;;\n";
    }
    out + "    esac"
}

/// The line a person types on the other computer; it holds no secret.
pub fn command_line(server_url: &str, project: &str, git_ref: &str) -> String {
    let url = format!("{server_url}/install/{}?ref={}", percent_encode(project), percent_encode(git_ref));
    format!("curl -fsS {} | sh", shell_quote(&url))
}

/// Validate all inputs and render the installer template. Every substituted value
/// is emitted as a single-quoted shell literal (`{{X}}` placeholders include quotes);
/// `{{PROJECT_Q}}`/`{{REF_Q}}` are percent-encoded values for use in a query string.
pub fn render_install_script(
    template: &str,
    server_url: &str,
    project: &str,
    git_ref: &str,
    probe: ProbeChoice<'_>,
) -> Result<String, String> {
    // A strict list: the value ends up in a shell script.
    let level = match probe.level {
        None => "",
        Some(l @ ("quick" | "standard" | "full")) => l,
        Some(_) => return Err("Invalid probe level (quick, standard or full)".to_string()),
    };
    validate_install_project(project).map_err(String::from)?;
    crate::worker::validate_git_ref(git_ref)?;
    // server_url is built from validated parts, but re-check the charset defensively.
    let host_part = server_url
        .strip_prefix("https://")
        .or_else(|| server_url.strip_prefix("http://"))
        .ok_or_else(|| "Invalid server url".to_string())?;
    validate_host(host_part).map_err(String::from)?;

    Ok(template
        .replace("{{TRANSLATIONS}}", &translations(template))
        .replace("{{PROBE_LEVEL}}", &shell_quote(level))
        .replace("{{PROBE_ASK}}", if probe.ask { "1" } else { "0" })
        .replace("{{SERVER_URL}}", &shell_quote(server_url))
        .replace("{{PROJECT_Q}}", &percent_encode(project))
        .replace("{{REF_Q}}", &percent_encode(git_ref))
        .replace("{{PROJECT}}", &shell_quote(project))
        .replace("{{REF}}", &shell_quote(git_ref))
        // both charsets were checked above: neither needs escaping in JSON
        .replace("{{WHAT_JSON}}", &shell_quote(&format!("\"project\":\"{project}\",\"ref\":\"{git_ref}\""))))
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
    if let Err(e) = crate::source::check_request(&project) {
        return crate::apierr::err(StatusCode::BAD_REQUEST, &*e);
    }
    if params.token.is_some() {
        return crate::apierr::err(StatusCode::BAD_REQUEST, "?token= was removed: the installer asks for a one-time code (koval install-code), or takes KOVAL_TOKEN");
    }
    let template = include_str!("../assets/install.sh");

    // Without ?ref=: the project's default branch, whatever its name.
    let git_ref = params.git_ref.unwrap_or_else(|| "HEAD".to_string());

    let choice = ProbeChoice {
        level: params.probe.as_deref(),
        ask: std::env::var("KOVAL_ASK_PROBE_LEVEL").is_ok_and(|v| v == "1"),
    };
    let rendered = match render_install_script(template, &server_url, &project, &git_ref, choice) {
        Ok(r) => r,
        Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
    };

    (
        [
            (axum::http::header::CONTENT_TYPE, "text/x-shellscript"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"install.sh\""),
            // The script names the server by the Host of this one request.
            (axum::http::header::CACHE_CONTROL, "no-store"),
            (axum::http::header::VARY, "Host"),
        ],
        rendered,
    )
        .into_response()
}

// WARNING: The static probe binaries embedded here (probe_i686 and probe_armv6) must be pre-compiled
// and placed in core/server/src/assets/ before compiling the server crate, as include_bytes! is evaluated at compile time.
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
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Query(params): Query<ForgeInstallParams>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    // The pass itself is looked up again under the lock that stores.
    let token_str = crate::routes::passes::bearer(&headers).unwrap_or_default();
    let with_pass = caller.pass.is_some();
    let owner = caller.id;
    let now = crate::clock::now();
    let hardware: schema::HardwareProfile = match crate::routes::parse_json(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };

    // A pass says what is built; the request says only for what userland.
    let mut params = params;
    let request_hash = crate::passes::pass_hash(&format!("{}\n{}", params.target.as_deref().unwrap_or(""), String::from_utf8_lossy(&body)));
    if with_pass {
        let pass = {
            let conn = state.conn.lock().unwrap();
            match crate::passes::find(&conn, token_str, crate::clock::unix_now()) {
                Ok(p) => p,
                Err(e) => return crate::routes::passes::refusal(e),
            }
        };
        (params.project, params.git_ref, params.binary, params.package) = (pass.project, pass.git_ref, None, None);
    }

    if let Err(e) = crate::source::check_request(&params.project) {
        return crate::apierr::err(StatusCode::BAD_REQUEST, &*e);
    }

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

    if params.target.as_deref().is_some_and(|t| t != crate::ctarget::I686) {
        return crate::apierr::err(StatusCode::BAD_REQUEST, "Invalid target: only i686-unknown-linux-gnu");
    }

    // 2. The build cache is consulted by the worker after the ref has been
    //    resolved, so a cached result shows up as a job that finishes at once.

    // 3. Create job entity (for cache miss)
    let job_id = Uuid::new_v4().to_string();
    let job = Job {
        id: job_id.clone(),
        token_id: owner,
        project: params.project.clone(),
        git_ref: params.git_ref.clone(),
        hardware,
        binary: params.binary.clone(),
        package: params.package.clone(),
        target: params.target.clone(),
        job_type: "standard".to_string(),
        pgo_source_job_id: None,
        cmake_args: None,
        options: Default::default(),
    };

    // 4. Save job state in database. A pass makes one job: looked at and bound
    // under one lock, so two requests at once make one. In one transaction with
    // the job, so that a pass is never spent on a job that does not exist.
    let mut bound = None;
    {
        let conn = state.conn.lock().unwrap();
        if let Err(r) = crate::routes::still_active(&conn, job.token_id) {
            return r;
        }
        if let Err(r) = crate::routes::still_written(&state) {
            return r;
        }
        let failed = |e: rusqlite::Error| crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
        // Whatever returns below without the commit leaves nothing behind.
        let conn = match conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(e) => return failed(e),
        };
        if with_pass {
            let pass = match crate::passes::find(&conn, token_str, crate::clock::unix_now()) {
                Ok(p) => p,
                Err(e) => return crate::routes::passes::refusal(e),
            };
            if let Some(made) = pass.job_id {
                if pass.request_hash.as_deref() == Some(request_hash.as_str()) {
                    return (StatusCode::OK, Json(serde_json::json!({"status": "building", "job_id": made}))).into_response();
                }
                return crate::apierr::err(StatusCode::CONFLICT, "This install pass has made its one build");
            }
            if let Err(e) = crate::passes::bind(&conn, pass.id, Some(&job.id), Some(&request_hash)) {
                return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e));
            }
            bound = Some(pass.id);
        }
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
            return failed(e);
        }
        if let Err(e) = db::set_job_request(&conn, &job).and_then(|()| conn.commit()) {
            return failed(e);
        }
        if let Some(id) = bound {
            tracing::info!(job = %job.id, "install pass {id}: build begun");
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
        Err(e) => {
            let (status, why) = match e {
                QueueError::QueueFull => (StatusCode::SERVICE_UNAVAILABLE, "Build queue is full. Try again later.".to_string()),
                QueueError::SendError(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Job dispatch failed: {}", e)),
            };
            let conn = state.conn.lock().unwrap();
            let finished_now = crate::clock::now_stored();
            let note = "The build could not be queued. Service temporarily unavailable.";
            db::update_job_status(&conn, &job_id, "failed", None, Some(&finished_now), Some(note)).ok();
            // the pass may try again
            if let Some(id) = bound {
                crate::passes::bind(&conn, id, None, None).ok();
            }
            crate::apierr::err(status, why)
        }
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
#[path = "install_script_tests.rs"]
pub(crate) mod script_tests;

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
        auth::store_token(&conn, "test_bearer", "Test Client", &crate::clock::now_stored(), false).unwrap();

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

        let router = crate::router(state);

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
    async fn forge_install_takes_the_installers_32_bit_target_only() {
        let (app, mut rx) = build_test_router();
        let hardware = r#"{"cpu": {"flags": ["fpu", "sse2", "lm"], "cache_topology": "", "core_count": 1},
            "memory": {"total_bytes": 1, "available_bytes": 1, "bandwidth_mbs": 1.0},
            "storage": {"io_uring": false, "o_direct": false, "read_speed_mbs": 1.0, "write_speed_mbs": 1.0},
            "gpu": {"devices": []}}"#;
        let request = |query: &str| {
            Request::builder()
                .method("POST")
                .uri(format!("/forge/install?project=https://github.com/example/p&ref=main{}", query))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(hardware))
                .unwrap()
        };
        let res = app.clone().oneshot(request("&target=i686-unknown-linux-gnu")).await.unwrap();
        assert!(res.status().is_success(), "{}", res.status());
        assert_eq!(rx.recv().await.unwrap().target.as_deref(), Some("i686-unknown-linux-gnu"));
        let res = app.clone().oneshot(request("")).await.unwrap();
        assert!(res.status().is_success());
        assert_eq!(rx.recv().await.unwrap().target, None);
        let res = app.oneshot(request("&target=wasm32-unknown-unknown")).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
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
    async fn a_token_in_the_address_is_refused() {
        for t in ["abc_123", "%24%28id%29", ""] {
            let (st, _) = get_install(&format!("/install/proj?token={}", t), "localhost:8090").await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "token {}", t);
        }
    }

    #[test]
    fn only_this_computer_is_addressed_over_http() {
        for (host, scheme) in [("localhost:8090", "http"), ("127.0.0.1", "http"), ("[::1]:8090", "http"), ("127.0.0.1.example.org", "https"), ("localhost.example.org:80", "https")] {
            assert!(resolve_server_url(Some(host), None).unwrap().starts_with(&format!("{scheme}://")), "{host}");
        }
    }

    #[test]
    fn a_host_is_a_name_or_an_address_and_a_port() {
        for (value, host) in [("k.example.org", "k.example.org"), ("k.example.org:8443", "k.example.org"), ("10.0.0.1:80", "10.0.0.1"), ("[2001:db8::1]:80", "[2001:db8::1]"), ("[::1]", "[::1]")] {
            assert_eq!(validate_host(value), Ok(host));
        }
        for bad in ["", ":80", "k:", "k:0", "k:65536", "k:notaport", "k:+80", "a:b:c", "::1", "[::1", "::1]", "[::1]x", "[::1]80", "[k]", "[]", "k]:80", "a@b", "a/b"] {
            assert!(validate_host(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_script_is_rendered_for_one_host_only() {
        let (app, _rx) = build_test_router();
        let req = Request::builder().uri("/install/p").header(header::HOST, "k.example.org").body(Body::empty()).unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!([&res.headers()["vary"], &res.headers()["cache-control"]], ["Host", "no-store"]);
        assert_eq!(get_install("/install/p", "k.example.org:notaport").await.0, StatusCode::BAD_REQUEST);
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
            "/install/https%3A%2F%2Fgithub.com%2Fex%2Fp?ref=v1.0",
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
            assert!(render_install_script(TPL, "https://h", bad, "main", ProbeChoice::default()).is_err(), "project {:?}", bad);
            assert!(render_install_script(TPL, "https://h", "p", bad, ProbeChoice::default()).is_err(), "ref {:?}", bad);
        }
        assert!(render_install_script(TPL, "https://h\";id", "p", "main", ProbeChoice::default()).is_err());
    }

    #[test]
    fn render_valid_passes_sh_syntax_check() {
        let s = render_install_script(
            TPL,
            "https://koval.example.com:8443",
            "https://github.com/ex/p+q.git",
            "release/v1.0",
            ProbeChoice::default())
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

    /// Runs the level selection of the rendered script and returns the probe's arguments.
    fn probe_arguments(choice: ProbeChoice<'_>, env: &[(&str, &str)]) -> Result<String, String> {
        let script = render_install_script(include_str!("../assets/install.sh"), "https://h", "p", "main", choice)?;
        let part = |from: &str, to: &str| &script[script.find(from).unwrap()..script.find(to).unwrap()];
        // The selection speaks through the script's own message functions.
        let texts = part("KOVAL_L=", "# A line that replaces itself");
        let level = part("# >>> probe level", "# <<< probe level");
        let out = std::process::Command::new("sh")
            .args(["-ec", &format!("{texts}\n{level}\necho \"$@\"")])
            .env("KOVAL_LANG", "en")
            .env_remove("KOVAL_PROBE_LEVEL")
            .env_remove("XDG_CACHE_HOME")
            .env("HOME", "/h")
            .envs(env.iter().copied())
            // No controlling terminal: nobody can be asked.
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    #[test]
    fn the_probe_level_comes_from_the_user_then_the_author_then_quick() {
        let fixed = |l| ProbeChoice { level: Some(l), ask: false };
        let cache = "--cache /h/.cache/koval/probe.json";
        assert_eq!(probe_arguments(ProbeChoice::default(), &[]).unwrap(), format!("--level quick {cache}"));
        assert_eq!(probe_arguments(fixed("full"), &[]).unwrap(), format!("--level full {cache}"));
        assert_eq!(probe_arguments(fixed("full"), &[("KOVAL_PROBE_LEVEL", "quick")]).unwrap(), format!("--level quick {cache}"));
        assert_eq!(probe_arguments(fixed("standard"), &[("XDG_CACHE_HOME", "/x y")]).unwrap(), "--level standard --cache /x y/koval/probe.json");
        assert!(probe_arguments(ProbeChoice::default(), &[("KOVAL_PROBE_LEVEL", "full; id")]).unwrap_err().contains("must be quick, standard or full"));
    }

    /// Every text of the script in Polish, through the script's own functions.
    #[test]
    fn the_installer_speaks_polish_and_falls_back_to_english() {
        assert_eq!(crate::LANGUAGES.faults(), Vec::<String>::new());
        let script = render_install_script(TPL, "https://h", "p", "main", ProbeChoice::default()).unwrap();
        let from = script.find("KOVAL_L=").unwrap();
        let to = script.find("# A line that replaces itself").unwrap();
        let run = |lang: &str, call: &str| {
            let out = std::process::Command::new("sh").args(["-ec", &format!("{}\n{call}", &script[from..to])]).env("KOVAL_LANG", lang).output().unwrap();
            assert!(out.status.success(), "{call}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        assert_eq!(run("pl_PL.UTF-8", "say 'Ready, run it: %s' '/a b/%s\\n'"), "Gotowe, uruchom tak: /a b/%s\\n\n");
        for lang in ["en_US.UTF-8", "xx", "C"] {
            assert_eq!(run(lang, "say 'Ready, run it: %s' x"), "Ready, run it: x\n", "{lang}");
        }
        let words = TPL.lines().filter_map(|l| {
            let l = l.trim();
            let l = ["say \"", "warn \"", "translate \""].iter().find_map(|p| l.strip_prefix(p))?;
            (!l.starts_with('$')).then(|| l.split('"').next().unwrap())
        });
        let words: Vec<&str> = words.collect();
        assert!(words.len() > 35);
        let calls: String = words.iter().map(|w| format!("translate {0}; [ \"$T\" != {0} ] && echo ok || echo \"same: $T\"\n", shell_quote(w))).collect();
        assert_eq!(run("pl", &calls), "ok\n".repeat(words.len()));
    }

    #[test]
    fn the_probe_level_of_the_address_is_one_of_three_words() {
        const TPL: &str = "L={{PROBE_LEVEL}} A={{PROBE_ASK}}";
        let render = |level, ask| render_install_script(TPL, "https://h", "p", "main", ProbeChoice { level, ask });
        assert_eq!(render(None, false).unwrap(), "L='' A=0");
        assert_eq!(render(Some("standard"), true).unwrap(), "L='standard' A=1");
        for bad in ["", "Full", "quick ", "full';id;'", "$(id)"] {
            assert!(render(Some(bad), false).is_err(), "{bad:?}");
        }
    }

    /// Without `?ref=` the script asks for the default branch.
    #[tokio::test]
    async fn the_installer_builds_the_default_branch_unless_a_ref_is_given() {
        for (query, sent) in [("", "&ref=HEAD"), ("?ref=main", "&ref=main")] {
            let (status, script) = get_install(&format!("/install/p{query}"), "localhost:8090").await;
            assert_eq!(status, StatusCode::OK);
            assert!(script.contains(sent), "{query:?}: no {sent} in the script");
        }
    }

    #[tokio::test]
    async fn the_installer_does_not_ask_by_default() {
        let (status, script) = get_install("/install/p?probe=full", "localhost:8090").await;
        assert_eq!(status, StatusCode::OK);
        assert!(script.contains("PROBE_LEVEL='full'\nPROBE_ASK=0\n"), "{script}");
        assert_eq!(get_install("/install/p?probe=max", "localhost:8090").await.0, StatusCode::BAD_REQUEST);
    }
}
