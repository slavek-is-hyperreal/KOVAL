use axum::{
    routing::{get, post},
    Router,
};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

koval_lang::languages!("pl");

pub mod auth;
pub mod backend;
pub mod buildid;
pub mod db;
pub mod forge;
pub mod hwdefaults;
pub mod queue;
pub mod recovery;
pub mod routes;
mod signin;
pub mod webhook;
pub mod worker;
pub mod cache;
pub mod cachedefs;
pub mod ctarget;
pub mod targets;
pub mod pgo;
pub mod leftout;
pub mod unread;
pub mod options;
pub mod outputs;
pub mod planning;
pub mod plan_report;
pub mod sandbox;
pub mod swarog;
pub mod swarog_hint;
pub mod isaguard;
pub mod submodules;
pub mod source;
pub mod timetravel;
pub mod extlink;
pub mod extlink_sites;
pub mod fetch;
pub mod oidc;
pub mod admin;
pub mod provenance;
pub mod live;
pub mod apierr;
pub mod clock;
pub mod advisories;
#[cfg(test)]
mod oidc_tests;
#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod pgo_tests;
#[cfg(test)]
mod revoke_tests;

use crate::queue::JobQueue;
use crate::routes::AppState;
use crate::worker::BuildWorker;

/// Name of the file (inside the database directory) that receives a generated bootstrap token.
pub const ADMIN_TOKEN_FILE: &str = "admin_token";

/// Convenience wrapper: reads `KOVAL_ADMIN_TOKEN` from the environment and writes
/// status lines to stdout. A generated token is not written anywhere (no directory).
pub fn bootstrap_admin_token(conn: &rusqlite::Connection) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let env_token = std::env::var("KOVAL_ADMIN_TOKEN").ok();
    bootstrap_admin_token_with(conn, env_token, None, &mut std::io::stdout())
}

/// Ensures an active admin token exists.
///
/// - An env-provided token is stored hashed and never written to `out`.
/// - A generated token is written once to `<secret_dir>/admin_token` with mode 0600
///   (when `secret_dir` is given); `out` only receives the file path.
pub fn bootstrap_admin_token_with(
    conn: &rusqlite::Connection,
    env_token: Option<String>,
    secret_dir: Option<&std::path::Path>,
    out: &mut dyn std::io::Write,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    if env_token.as_deref() == Some(auth::KNOWN_DEFAULT_ADMIN_TOKEN) {
        return Err("KOVAL_ADMIN_TOKEN is set to a publicly known value; choose a different secret".into());
    }
    if let Some(t) = env_token.as_deref() {
        if t.len() < 16 {
            return Err("KOVAL_ADMIN_TOKEN must be at least 16 characters".into());
        }
    }
    // A token equal to the old published default must never stay usable.
    auth::revoke_known_default_tokens(conn)?;

    if db::has_active_admin(conn)? {
        return Ok(None);
    }

    let (admin_token, is_generated) = match env_token {
        Some(token) => (token, false),
        None => (auth::generate_token(), true),
    };

    // Persist the secret file first so a failure cannot leave an admin nobody can use.
    let token_file = if is_generated {
        match secret_dir {
            Some(dir) => {
                let path = dir.join(ADMIN_TOKEN_FILE);
                write_secret_file(&path, &admin_token)?;
                Some(path)
            }
            None => None,
        }
    } else {
        None
    };

    auth::store_token(
        conn,
        &admin_token,
        "Default Admin Token",
        &crate::clock::now_stored(),
        true,
    )?;

    if is_generated {
        writeln!(out, "Admin bootstrap: KOVAL_ADMIN_TOKEN is not set; a random admin token was generated.")?;
        match token_file {
            Some(path) => {
                writeln!(out, "Admin bootstrap: token written once to {} (mode 0600). Read it, store it safely, then delete the file.", path.display())?;
            }
            None => {
                writeln!(out, "Admin bootstrap: no secret directory available; the generated token was not persisted.")?;
            }
        }
    } else {
        writeln!(out, "Admin bootstrap: admin token created from KOVAL_ADMIN_TOKEN.")?;
    }
    Ok(Some(admin_token))
}

/// Writes `secret` to `path`, replacing any existing file, readable by the owner only.
pub(crate) fn write_secret_file(path: &std::path::Path, secret: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // mode() only applies on creation; tighten a pre-existing file as well.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    writeln!(f, "{}", secret)?;
    f.sync_all()
}

#[tokio::main]
async fn main() {
    // Local administration (no HTTP): `server admin break-glass ...`
    let args: Vec<String> = std::env::args().collect();
    // Child of the ISA scan (no configuration, no database, no network).
    if args.get(1).map(|s| s.as_str()) == Some(isaguard::SUBCOMMAND) {
        std::process::exit(isaguard::child_main(&args[2..]));
    }
    // The same analysis as a scan runs it, child process included.
    if args.get(1).map(|s| s.as_str()) == Some("__isa-judge") {
        std::process::exit(isaguard::judge_main(&args[2..]));
    }
    if args.get(1).map(|s| s.as_str()) == Some("admin") {
        std::process::exit(admin::run(&args[2..]));
    }
    println!("Starting Koval Server...");

    // 1. Load configuration from environment variables
    let db_path = std::env::var("KOVAL_DB").unwrap_or_else(|_| "koval.db".to_string());
    let queue_capacity = std::env::var("KOVAL_QUEUE_CAPACITY")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    let rate_limit = std::env::var("KOVAL_RATE_LIMIT")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(20);
    // Absolute: tar packages the results from another working directory.
    let artifacts_dir = std::path::absolute(std::env::var("KOVAL_ARTIFACTS_DIR").unwrap_or_else(|_| "artifacts".to_string()))
        .expect("KOVAL_ARTIFACTS_DIR must not be empty");
    let port = std::env::var("KOVAL_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(8080);

    // The cache key names the running executable: read it before anything can
    // replace it, and do not serve a cache without it.
    if let Err(e) = buildid::server() {
        eprintln!("{e}");
        std::process::exit(1);
    }

    if let Some(warning) = source::start_warning() {
        eprintln!("{warning}");
    }

    // One server per database: the queue and the running builds live in the
    // memory of one process. Held until the process ends.
    let _database_lock = match recovery::lock_database(std::path::Path::new(&db_path)) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    // 2. Initialize Persistent Database
    let conn = db::init_db(&db_path).expect("Failed to initialize database");
    
    // 3. Bootstrap default developer token if table is empty
    let secret_dir = std::path::Path::new(&db_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = bootstrap_admin_token_with(
        &conn,
        std::env::var("KOVAL_ADMIN_TOKEN").ok(),
        Some(&secret_dir),
        &mut std::io::stdout(),
    )
    .expect("Failed to bootstrap default admin token");

    let shared_conn = Arc::new(Mutex::new(conn));

    // 4. Initialize Job Dispatcher Queue
    let (queue, receiver) = JobQueue::new(queue_capacity);
    let shared_queue = Arc::new(queue);

    // Rebuild logs of older servers go into their job's log.
    let merged = worker::merge_old_rebuild_logs(&artifacts_dir);
    if merged > 0 {
        println!("Merged {merged} old rebuild log(s) into their job logs.");
    }

    // 5. Authentication settings
    let (auth_mode, oidc_cfg) = oidc::config_from_lookup(&|k| std::env::var(k).ok()).unwrap_or_else(|e| panic!("{e}"));
    println!("Auth mode: {:?}", auth_mode);
    let auth = auth::AuthSettings {
        mode: auth_mode,
        oidc: oidc_cfg.map(|c| Arc::new(oidc::OidcVerifier::new(c))),
        signin: Default::default(),
    };
    // Bind the port now: a clash ends the start before any job is touched.
    // KOVAL_BIND: listen address (default 0.0.0.0 for containers; use
    // 127.0.0.1 behind a local TLS-terminating reverse proxy).
    let bind_ip: std::net::IpAddr = std::env::var("KOVAL_BIND")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap_or_else(|_| panic!("KOVAL_BIND is not an IP address: {}", s)))
        .unwrap_or(std::net::IpAddr::from([0, 0, 0, 0]));
    let addr = SocketAddr::new(bind_ip, port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|_| panic!("Failed to bind to {}", addr));

    // 6. What the last run left behind: interrupted jobs end, waiting jobs go
    // back into the queue, their work directories are removed.
    let recovered = {
        let conn = shared_conn.lock().unwrap_or_else(|e| e.into_inner());
        let recovered = recovery::recover(&conn).expect("Failed to recover the jobs of the last run");
        let jobs_dir = sandbox::jobs_dir(std::env::var("KOVAL_FC_JOBS_DIR").ok());
        let swept = recovery::sweep(&conn, &std::env::temp_dir(), &jobs_dir);
        if swept > 0 {
            println!("Removed {swept} work directories of an earlier run.");
        }
        recovered
    };
    if recovered.ended > 0 || !recovered.backlog.is_empty() {
        println!("After the restart: {} job(s) failed, {} back in the queue.", recovered.ended, recovered.backlog.len());
    }
    for (payload, hooks) in recovered.notices {
        tokio::spawn(webhook::deliver(payload, hooks));
    }

    // 7. Spawn background compilation worker loop
    let worker = BuildWorker::new(shared_conn.clone(), receiver, artifacts_dir.clone());
    worker.start(recovered.backlog);
    println!("Background build worker pipeline started successfully.");

    // 8. Build App State and Axum Router
    let state = AppState {
        conn: shared_conn,
        queue: shared_queue,
        artifacts_dir,
        rate_limit_limit: rate_limit,
        auth,
        streams: Default::default(),
        plans: Default::default(),
    };

    let routes = Router::new()
        .route("/build", post(routes::build::build_handler))
        .route("/plan", post(routes::plan::plan_handler))
        .route("/build/:id/status", get(routes::status::status_handler))
        .route("/build/:id/binary", get(routes::binary::binary_handler))
        .route("/build/:id/log", get(routes::log::log_handler))
        .route("/build/:id/log/stream", get(routes::log::log_stream_handler))
        .route("/build/:id/cancel", post(routes::cancel::cancel_handler))
        .route("/build/:id/provenance", get(routes::provenance::bundle_handler))
        .route("/keys", get(routes::provenance::keys_handler))
        .route("/log/checkpoint", get(routes::provenance::checkpoint_handler))
        .route("/webhooks", post(routes::webhooks::register_webhook_handler).get(routes::webhooks::list_webhooks_handler))
        .route("/webhooks/:id", axum::routing::delete(routes::webhooks::delete_webhook_handler))
        .route("/tokens", post(routes::tokens::create_token_handler).get(routes::tokens::list_tokens_handler))
        .route("/tokens/:id", axum::routing::delete(routes::tokens::delete_token_handler))
        .route("/tokens/:id/restore", post(routes::tokens::restore_token_handler))
        .route("/auth/config", get(routes::auth_config::auth_config_handler))
        .route("/", get(|| async { "KOVAL server. The panel is the program koval-panel, the command line is koval.\n" }))
        .route("/jobs", get(routes::jobs::list_jobs_handler))
        .route("/whoami", get(routes::whoami::whoami_handler))
        .route("/install/:project", get(routes::install::install_script_handler))
        .route("/probe/static/:arch", get(routes::install::static_probe_handler))
        .route("/forge/install", post(routes::install::forge_install_handler))
        .route("/pgo/profiles/:instrument_job_id", post(routes::pgo::upload_profiles_handler))
        .route("/pgo/profiles/:instrument_job_id/merged.profdata", get(routes::pgo::get_merged_profile_handler));
    let app = signin::guard(routes, &state)
        .fallback(apierr::not_found_fallback)
        .layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(state.clone(), routes::oidc_prefetch))
        .with_state(state);

    println!("Koval API listening on http://{}...", addr);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .await.expect("Axum engine runtime failure");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{header, Request, StatusCode},
    };
    use tower::util::ServiceExt; // for oneshot
    use serde_json::Value;

    fn build_test_router() -> (Router, Arc<Mutex<rusqlite::Connection>>, Arc<JobQueue>, tokio::sync::mpsc::Receiver<crate::queue::Job>) {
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

        let app = Router::new()
            .route("/build", post(routes::build::build_handler))
            .route("/build/:id/status", get(routes::status::status_handler))
            .route("/build/:id/log", get(routes::log::log_handler))
            .route("/install/:project", get(routes::install::install_script_handler))
            .route("/probe/static/:arch", get(routes::install::static_probe_handler))
            .route("/forge/install", post(routes::install::forge_install_handler))
            .route("/pgo/profiles/:instrument_job_id", post(routes::pgo::upload_profiles_handler))
            .route("/pgo/profiles/:instrument_job_id/merged.profdata", get(routes::pgo::get_merged_profile_handler))
            .layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024))
            .with_state(state);

        (app, shared_conn, shared_queue, rx)
    }

    #[tokio::test]
    async fn test_e2e_unauthorized_access() {
        let (app, _, _, _rx) = build_test_router();

        let payload = r#"{
            "project": "url",
            "git_ref": "main",
            "hardware": {
                "cpu": {
                    "flags": ["avx2"],
                    "cache_topology": "L1:32KB",
                    "core_count": 4
                },
                "memory": {
                    "total_bytes": 8589934592,
                    "available_bytes": 4294967296,
                    "bandwidth_mbs": 12000.0
                },
                "storage": {
                    "io_uring": false,
                    "o_direct": true,
                    "read_speed_mbs": 450.0,
                    "write_speed_mbs": 400.0
                },
                "gpu": {
                    "devices": []
                }
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling() {
        let (app, _conn, _, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {
                    "flags": ["avx2"],
                    "cache_topology": "L1:32KB",
                    "core_count": 4
                },
                "memory": {
                    "total_bytes": 8589934592,
                    "available_bytes": 4294967296,
                    "bandwidth_mbs": 12000.0
                },
                "storage": {
                    "io_uring": false,
                    "o_direct": true,
                    "read_speed_mbs": 450.0,
                    "write_speed_mbs": 400.0
                },
                "gpu": {
                    "devices": []
                }
            }
        }"#;

        // 1. Submit valid build request
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // Extract job ID from JSON response
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("Response should contain string ID");
        assert!(!job_id.is_empty());

        // 2. Query status for the newly queued job
        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.clone().oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);

        let status_bytes = axum::body::to_bytes(res_status.into_body(), usize::MAX).await.unwrap();
        let status_json: Value = serde_json::from_slice(&status_bytes).unwrap();
        assert_eq!(status_json["status"], "queued");
        assert_eq!(status_json["position"], 1); // first in line

        // 3. Fail on wrong/invalid job ID status query
        let req_not_found = Request::builder()
            .method("GET")
            .uri("/build/non-existent-id/status")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_not_found = app.oneshot(req_not_found).await.unwrap();
        assert_eq!(res_not_found.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling_without_binary_field() {
        let (app, _conn, _, _rx) = build_test_router();

        // Submit request without "binary" field (defaults to None)
        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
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

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling_with_binary_field() {
        let (app, _conn, _, _rx) = build_test_router();

        // Submit request with "binary" field
        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "mybinary",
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

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_integration_case_21_invalid_binary_name() {
        let (app, _conn, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "-invalid",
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
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_integration_case_22_valid_binary_name() {
        let (app, _conn, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "valid-name-123",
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
    async fn test_e2e_build_never_returns_existing_job_id() {
        // The build cache is consulted by the worker after the ref has been
        // resolved to a commit. The /build route must always create a new job
        // owned by the caller and never hand out the id of an existing job.
        let (app, _conn_mutex, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/cachetest",
            "git_ref": "v1.1",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let mut ids = Vec::new();
        for _ in 0..2 {
            let req = Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(payload))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::ACCEPTED);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let json: Value = serde_json::from_slice(&body).unwrap();
            ids.push(json["id"].as_str().unwrap().to_string());
        }
        assert_ne!(ids[0], ids[1]);
    }

    #[tokio::test]
    async fn test_integration_package_routes() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 22. POST /build without package field -> 202 (backward compatible)
        let payload_no_pkg = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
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
            .body(Body::from(payload_no_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 23. POST /build with "package": "server" -> 202, job_id returned
        let payload_with_pkg = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
            "package": "server",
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
            .body(Body::from(payload_with_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("ID must be string");
        assert!(!job_id.is_empty());

        // 24. POST /build with "binary": "probe" and "package": "cli" -> 202 (both accepted)
        let payload_both = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
            "binary": "probe",
            "package": "cli",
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
            .body(Body::from(payload_both))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 25. POST /build with invalid token -> 401
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer invalid_token")
            .body(Body::from(payload_with_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 26. Two identical POST /build requests -> two distinct jobs (cache is resolved in the worker)
        let payload_cache = r#"{
            "project": "https://github.com/example/cachepkg",
            "git_ref": "v2.0",
            "package": "core",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req1 = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_cache))
            .unwrap();
        let res1 = app.clone().oneshot(req1).await.unwrap();
        assert_eq!(res1.status(), StatusCode::ACCEPTED);
        let bytes1 = axum::body::to_bytes(res1.into_body(), usize::MAX).await.unwrap();
        let json1: Value = serde_json::from_slice(&bytes1).unwrap();
        let job_id1 = json1["id"].as_str().unwrap().to_string();

        // Create the temp archive to simulate build success
        let temp_dir = std::env::temp_dir().join("artifacts");
        std::fs::create_dir_all(&temp_dir).unwrap();
        let dummy_archive = temp_dir.join(format!("{}.tar.gz", job_id1));
        std::fs::write(&dummy_archive, b"dummy compiled binaries content").unwrap();

        // Register done state and artifact in DB
        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, &job_id1, "done", None, Some("2026-05-17T17:00:00Z"), None).unwrap();
            db::insert_artifact(&conn, &job_id1, &dummy_archive.to_string_lossy(), 100, "dummysha").unwrap();

        }

        // Send second identical request
        let req2 = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_cache))
            .unwrap();
        let res2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::ACCEPTED);
        let bytes2 = axum::body::to_bytes(res2.into_body(), usize::MAX).await.unwrap();
        let json2: Value = serde_json::from_slice(&bytes2).unwrap();
        let job_id2 = json2["id"].as_str().unwrap().to_string();

        assert_ne!(job_id1, job_id2); // the route never hands out an existing job id
        std::fs::remove_file(&dummy_archive).unwrap();
    }

    #[tokio::test]
    async fn test_build_log_route_auth_and_path_safety() {
        let (app, _conn, _queue, _rx) = build_test_router();
        let no_auth = Request::builder()
            .uri("/build/5361e122-9288-48fb-882c-a99b9aff6e5b/log")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(no_auth).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        for uri in ["/build/..%2F..%2Fetc%2Fpasswd/log", "/build/not-a-job/log", "/build/5361e122-9288-48fb-882c-a99b9aff6e5b/log"] {
            let req = Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::NOT_FOUND, "{}", uri);
        }
    }

    #[tokio::test]
    async fn test_build_target_validation() {
        let (app, _conn, _queue, _rx) = build_test_router();

        // 14. target: None -> returns 202
        let payload_none = r#"{
            "project": "https://github.com/example/target_none",
            "git_ref": "v1.0",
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
            .body(Body::from(payload_none))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 15. target: Some("aarch64-unknown-linux-gnu") -> returns 202
        let payload_valid = r#"{
            "project": "https://github.com/example/target_valid",
            "git_ref": "v1.0",
            "target": "aarch64-unknown-linux-gnu",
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
            .body(Body::from(payload_valid))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 16. target: Some("unsupported-target") -> returns 400
        let payload_invalid = r#"{
            "project": "https://github.com/example/target_invalid",
            "git_ref": "v1.0",
            "target": "unsupported-target",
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
            .body(Body::from(payload_invalid))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 17. target: Some("") -> returns 400
        let payload_empty = r#"{
            "project": "https://github.com/example/target_empty",
            "git_ref": "v1.0",
            "target": "",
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
            .body(Body::from(payload_empty))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_get_install_script() {
        let (app, _, _, _rx) = build_test_router();

        let req = Request::builder()
            .method("GET")
            .uri("/install/myapp?ref=v1.0.0&token=test_bearer")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_str = String::from_utf8(body_bytes.to_vec()).unwrap();
        // Values are rendered as single-quoted shell literals.
        assert!(body_str.contains("PROJECT='myapp'"));
        assert!(body_str.contains("REF='v1.0.0'"));
        assert!(body_str.contains("TOKEN='test_bearer'"));
    }

    #[tokio::test]
    async fn test_get_static_probe() {
        let (app, _, _, _rx) = build_test_router();

        let req = Request::builder()
            .method("GET")
            .uri("/probe/static/x86_64")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_post_forge_install() {
        let (app, conn_mutex, _, mut rx) = build_test_router();

        let payload = r#"{
            "cpu": {
                "flags": ["avx2"],
                "cache_topology": "L1d:32K",
                "core_count": 4,
                "cache_line_size": 64,
                "kernel_version": "Linux",
                "cpu_base_freq_mhz": 2000,
                "cpu_max_freq_mhz": 3000
            },
            "memory": {
                "total_bytes": 8589934592,
                "available_bytes": 4294967296,
                "bandwidth_mbs": 12000.0,
                "latency_ns_l1": 1.5,
                "latency_ns_l2": 3.5,
                "latency_ns_l3": 15.0,
                "latency_ns_ram": 75.0
            },
            "storage": {
                "io_uring": false,
                "o_direct": true,
                "read_speed_mbs": 450.0,
                "write_speed_mbs": 400.0
            },
            "gpu": {
                "devices": []
            }
        }"#;

        // Verify unauthorized requests fail!
        let req_unauth = Request::builder()
            .method("POST")
            .uri("/forge/install?project=myapp&ref=v1.0.0")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();

        let res_unauth = app.clone().oneshot(req_unauth).await.unwrap();
        assert_eq!(res_unauth.status(), StatusCode::UNAUTHORIZED);

        // Verify authorized request works
        let req = Request::builder()
            .method("POST")
            .uri("/forge/install?project=myapp&ref=v1.0.0")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        assert!(body_json.get("status").is_some());
        let job = rx.try_recv().expect("job queued");
        let restored = recovery::recover(&conn_mutex.lock().unwrap()).unwrap().backlog;
        assert_eq!(format!("{restored:?}"), format!("{:?}", [&job]));
    }

    #[tokio::test]
    async fn test_integration_pgo_build_phases() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 11. POST /build with pgo_phase: Some("instrument") -> 202 Accepted, job_type pgo_instrument in DB
        let payload_instrument = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "instrument",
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
            .body(Body::from(payload_instrument))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("ID must be string");
        
        {
            let conn = conn_mutex.lock().unwrap();
            let job_status = db::get_job_status(&conn, job_id).unwrap().expect("Job should exist");
            assert_eq!(job_status.job_type, "pgo_instrument");
        }

        // 12. POST /build with pgo_phase: Some("optimize") -> 400 Bad Request
        let payload_optimize = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "optimize",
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
            .body(Body::from(payload_optimize))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 13. POST /build with pgo_phase: Some("invalid") -> 400 Bad Request
        let payload_invalid = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "invalid",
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
            .body(Body::from(payload_invalid))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 14. POST /build with pgo_phase: Some("instrument") does NOT trigger build cache hit even when standard identical build exists
        // Setup standard build first in cache
        let payload_std = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req_std = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_std))
            .unwrap();

        let res_std = app.clone().oneshot(req_std).await.unwrap();
        assert_eq!(res_std.status(), StatusCode::ACCEPTED);
        let bytes_std = axum::body::to_bytes(res_std.into_body(), usize::MAX).await.unwrap();
        let json_std: Value = serde_json::from_slice(&bytes_std).unwrap();
        let std_job_id = json_std["id"].as_str().unwrap().to_string();

        // Create standard artifact
        let temp_dir = std::env::temp_dir().join("artifacts");
        std::fs::create_dir_all(&temp_dir).unwrap();
        let dummy_archive = temp_dir.join(format!("{}.tar.gz", std_job_id));
        std::fs::write(&dummy_archive, b"compiled standard binary").unwrap();

        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, &std_job_id, "done", None, Some("2026-05-17T17:00:00Z"), None).unwrap();
            db::insert_artifact(&conn, &std_job_id, &dummy_archive.to_string_lossy(), 100, "dummysha").unwrap();

        }

        // Request instrumented build - must NOT hit cache
        let req_inst = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_instrument))
            .unwrap();

        let res_inst = app.clone().oneshot(req_inst).await.unwrap();
        assert_eq!(res_inst.status(), StatusCode::ACCEPTED);
        let bytes_inst = axum::body::to_bytes(res_inst.into_body(), usize::MAX).await.unwrap();
        let json_inst: Value = serde_json::from_slice(&bytes_inst).unwrap();
        let inst_job_id = json_inst["id"].as_str().unwrap().to_string();

        assert_ne!(std_job_id, inst_job_id); // CACHE BYPASSED!
        std::fs::remove_file(&dummy_archive).unwrap();
    }

    #[tokio::test]
    async fn test_integration_pgo_profiles_errors() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 18. POST /pgo/profiles/non-existent -> 404
        let boundary = "------------------------1234567890";
        let body_content = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"profile1\"; filename=\"test.profraw\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n\
             dummy content\r\n\
             --{boundary}--\r\n"
        );
        let req = Request::builder()
            .method("POST")
            .uri("/pgo/profiles/non-existent-id")
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        // Create job but with standard type instead of pgo_instrument
        let job_std_id = "job-std-123";
        let hardware = schema::HardwareProfile { ..Default::default() };
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_std_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "standard",
                None,
            ).unwrap();
            db::update_job_status(&conn, job_std_id, "done", None, None, None).unwrap();
        }

        // Rejects because not pgo_instrument -> 400
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_std_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Create job with pgo_instrument type but status "queued"
        let job_queued_id = "job-queued-123";
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_queued_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "pgo_instrument",
                None,
            ).unwrap();
        }

        // 17. Rejects because not done -> 400 Bad Request
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_queued_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Update queued job to "done"
        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, job_queued_id, "done", None, None, None).unwrap();
        }

        // 16. Rejects non-.profraw files -> 400 Bad Request
        let body_invalid_file = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"profile1\"; filename=\"test.txt\"\r\n\
             Content-Type: text/plain\r\n\r\n\
             dummy content\r\n\
             --{boundary}--\r\n"
        );
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_queued_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_invalid_file))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_integration_case_23_invalid_project_url() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();

        let payload = r#"{
            "project": "file:///etc/passwd",
            "git_ref": "main",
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

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let job = rx.recv().await.expect("Job should be queued");
        assert_eq!(job.id, job_id);

        let artifacts_dir = std::env::temp_dir();
        let res_process = crate::worker::process_job(&conn_mutex, job, &artifacts_dir);
        assert!(res_process.is_ok());

        let conn = conn_mutex.lock().unwrap();
        let job_status = db::get_job_status(&conn, job_id).unwrap().unwrap();
        assert_eq!(job_status.status, "failed");
        assert_eq!(job_status.error_msg.unwrap(), "Only https:// project URLs are permitted");
    }

    fn build_payload_with(cmake_args: &str) -> String {
        format!(
            r#"{{
            "project": "https://github.com/example/llama.cpp",
            "git_ref": "main",
            "cmake_args": {},
            "hardware": {{
                "cpu": {{"flags": ["avx"], "cache_topology": "L1:32KB", "core_count": 4}},
                "memory": {{"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0}},
                "storage": {{"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0}},
                "gpu": {{"devices": []}}
            }}
        }}"#,
            cmake_args
        )
    }

    #[tokio::test]
    async fn test_build_options_validated_and_carried() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();
        let post = |extra: Value| {
            let mut body: Value = serde_json::from_str(&build_payload_with("[]")).unwrap();
            for (k, v) in extra.as_object().unwrap() {
                body[k] = v.clone();
            }
            Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let bad = app.clone().oneshot(post(serde_json::json!({ "make_args": ["SHELL=/x"] }))).await.unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        assert!(rx.try_recv().is_err(), "an invalid request must not enqueue a job");

        let good = serde_json::json!({
            "configure_args": ["--enable-a"], "make_args": ["V=1"], "submodules": true,
            "binaries": ["a"], "swarog": { "enable": true },
            "package": "p", "target": "x86_64-unknown-linux-musl",
        });
        let res = app.clone().oneshot(post(good.clone())).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let job = rx.recv().await.expect("job queued");
        let expected: schema::BuildOptions = serde_json::from_value(good).unwrap();
        assert_eq!(job.options, expected);
        let conn = conn_mutex.lock().unwrap();
        assert_eq!(db::get_job_options(&conn, &job.id).unwrap(), expected);
        // A restart would queue exactly this job again.
        let restored = recovery::recover(&conn).unwrap().backlog;
        assert_eq!(format!("{restored:?}"), format!("{:?}", [&job]));
    }

    #[tokio::test]
    async fn test_build_cmake_args_validated_and_carried() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();
        let post = |body: String| {
            Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(body))
                .unwrap()
        };

        for bad in [
            r#"["-DCMAKE_C_COMPILER=gcc"]"#,
            r#"["-DOK=1", "-DCMAKE_BUILD_TYPE=Debug"]"#,
            r#"["-DA=b c"]"#,
            r#"["-DA=1;2"]"#,
            r#"["-DA=$X"]"#,
            r#"["-DA=1", "-DA=2"]"#,
        ] {
            let res = app.clone().oneshot(post(build_payload_with(bad))).await.unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{}", bad);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            assert!(String::from_utf8_lossy(&body).contains("Invalid cmake_args"), "{}", bad);
        }
        let too_many: Vec<String> = (0..65).map(|i| format!("-DV{}=1", i)).collect();
        let res = app
            .clone()
            .oneshot(post(build_payload_with(&serde_json::to_string(&too_many).unwrap())))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(rx.try_recv().is_err(), "an invalid request must not enqueue a job");

        // Valid arguments are queued with the job and stored for PGO inheritance.
        let good = r#"["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL:BOOL=OFF"]"#;
        let res = app.clone().oneshot(post(build_payload_with(good))).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let job = rx.recv().await.expect("job queued");
        let expected = vec!["-DBUILD_SHARED_LIBS=OFF".to_string(), "-DLLAMA_OPENSSL:BOOL=OFF".to_string()];
        assert_eq!(job.cmake_args.as_deref(), Some(expected.as_slice()));
        {
            let conn = conn_mutex.lock().unwrap();
            assert_eq!(db::get_job_cmake_args(&conn, &job.id).unwrap(), Some(expected));
        }

        // null and an empty list both mean "none".
        for none in ["[]"] {
            let res = app.clone().oneshot(post(build_payload_with(none))).await.unwrap();
            assert_eq!(res.status(), StatusCode::ACCEPTED);
            assert_eq!(rx.recv().await.unwrap().cmake_args, None);
        }
    }

    #[tokio::test]
    async fn test_secure_default_token_generation_case_25() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let conn = db::init_db(":memory:").unwrap();

        std::env::set_var("KOVAL_ADMIN_TOKEN", "test-env-token-123");
        let token_from_env = bootstrap_admin_token(&conn).unwrap().unwrap();
        assert_eq!(token_from_env, "test-env-token-123");

        let active_tokens = db::get_active_tokens(&conn).unwrap();
        assert_eq!(active_tokens.len(), 1);
        assert_eq!(active_tokens[0].name, "Default Admin Token");

        let authenticated_token = auth::authenticate_and_rate_limit(
            &conn,
            "test-env-token-123",
            crate::clock::now(),
            100,
        ).unwrap();
        assert_eq!(authenticated_token.name, "Default Admin Token");

        std::env::remove_var("KOVAL_ADMIN_TOKEN");
        let conn2 = db::init_db(":memory:").unwrap();

        let generated_token = bootstrap_admin_token(&conn2).unwrap().unwrap();
        assert!(generated_token.starts_with("koval_"));

        let authenticated_token2 = auth::authenticate_and_rate_limit(
            &conn2,
            &generated_token,
            crate::clock::now(),
            100,
        ).unwrap();
        assert_eq!(authenticated_token2.name, "Default Admin Token");
    }

    #[tokio::test]
    async fn test_integration_pgo_upload_limits_case_31() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        let job_id = "job-limit-123";
        let hardware = schema::HardwareProfile { ..Default::default() };
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "pgo_instrument",
                None,
            ).unwrap();
            db::update_job_status(&conn, job_id, "done", None, None, None).unwrap();
        }

        let boundary = "------------------------1234567890";
        let mut multipart_body = Vec::new();
        for i in 1..=33 {
            multipart_body.extend_from_slice(
                format!(
                    "--{boundary}\r\n\
                     Content-Disposition: form-data; name=\"profile{i}\"; filename=\"test{i}.profraw\"\r\n\
                     Content-Type: application/octet-stream\r\n\r\n\
                     dummy content\r\n"
                )
                .as_bytes(),
            );
        }
        multipart_body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(multipart_body))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        let large_body = vec![0u8; 51 * 1024 * 1024];
        let req_large = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(large_body))
            .unwrap();

        let res_large = app.oneshot(req_large).await.unwrap();
        let status_large = res_large.status();
        assert!(
            status_large == StatusCode::BAD_REQUEST || status_large == StatusCode::PAYLOAD_TOO_LARGE,
            "Expected BAD_REQUEST or PAYLOAD_TOO_LARGE, got {:?}",
            status_large
        );
    }

    // Serializes tests that touch process-wide environment variables.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn tokens_test_app(conn: rusqlite::Connection) -> Router {
        let (queue, _rx) = JobQueue::new(5);
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(queue),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 100,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };
        Router::new()
            .route("/tokens", post(routes::tokens::create_token_handler).get(routes::tokens::list_tokens_handler))
            .route("/tokens/:id", axum::routing::delete(routes::tokens::delete_token_handler))
            .route("/tokens/:id/restore", post(routes::tokens::restore_token_handler))
            .route("/whoami", get(routes::whoami::whoami_handler))
            .with_state(state)
    }

    #[tokio::test]
    async fn whoami_reports_admin_flag_from_database() {
        let conn = db::init_db(":memory:").unwrap();
        let now = crate::clock::now_stored();
        let (_, admin) = auth::create_token(&conn, "admin", &now, true).unwrap();
        let (_, user) = auth::create_token(&conn, "user", &now, false).unwrap();
        let app = tokens_test_app(conn);
        for (token, expected) in [(admin, true), (user, false)] {
            let req = Request::builder()
                .uri("/whoami")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let json: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(json["is_admin"], Value::Bool(expected));
        }
        let req = Request::builder().uri("/whoami").body(Body::empty()).unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn non_admin_token_cannot_manage_tokens() {
        let conn = db::init_db(":memory:").unwrap();
        let (_, user_token) =
            auth::create_token(&conn, "regular user", &crate::clock::now_stored(), false).unwrap();
        let app = tokens_test_app(conn);
        let bearer = format!("Bearer {}", user_token);
        for (method, uri, body) in [
            ("POST", "/tokens", r#"{"name":"x"}"#),
            ("GET", "/tokens", ""),
            ("DELETE", "/tokens/1", ""),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, bearer.as_str())
                .body(Body::from(body))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{} {} must require admin", method, uri);
        }
    }

    #[tokio::test]
    async fn admin_is_db_flag_not_literal() {
        let conn = db::init_db(":memory:").unwrap();
        {
            let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            std::env::set_var("KOVAL_ADMIN_TOKEN", "s3cret-long-value-0123");
            let r = bootstrap_admin_token(&conn);
            std::env::remove_var("KOVAL_ADMIN_TOKEN");
            r.unwrap();
        }
        let app = tokens_test_app(conn);
        let req = Request::builder()
            .method("POST")
            .uri("/tokens")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer s3cret-long-value-0123")
            .body(Body::from(r#"{"name":"x"}"#))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    #[tokio::test]
    async fn token_equal_to_old_literal_is_not_admin() {
        let conn = db::init_db(":memory:").unwrap();
        auth::store_token(&conn, "koval_tkn_default_admin", "Plain", &crate::clock::now_stored(), false).unwrap();
        let app = tokens_test_app(conn);
        let req = Request::builder()
            .method("GET")
            .uri("/tokens")
            .header(header::AUTHORIZATION, "Bearer koval_tkn_default_admin")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn bootstrap_rejects_known_default_token() {
        let conn = db::init_db(":memory:").unwrap();
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("KOVAL_ADMIN_TOKEN", "koval_tkn_default_admin");
        let r = bootstrap_admin_token(&conn);
        std::env::remove_var("KOVAL_ADMIN_TOKEN");
        assert!(r.is_err());
    }

    fn test_scratch_dir(name: &str) -> PathBuf {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("target")
            .join("test-tmp")
            .join(format!("{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn bootstrap_does_not_log_env_token() {
        let conn = db::init_db(":memory:").unwrap();
        let mut out: Vec<u8> = Vec::new();
        let secret = "env-admin-secret-value-0123456789";
        bootstrap_admin_token_with(&conn, Some(secret.to_string()), None, &mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(!text.contains(secret), "env token leaked to log output: {}", text);
    }

    #[cfg(unix)]
    #[test]
    fn generated_bootstrap_token_goes_to_0600_file_not_log() {
        use std::os::unix::fs::PermissionsExt;
        let conn = db::init_db(":memory:").unwrap();
        let dir = test_scratch_dir("bootstrap_file");
        let mut out: Vec<u8> = Vec::new();
        let token = bootstrap_admin_token_with(&conn, None, Some(&dir), &mut out).unwrap().unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(!text.contains(&token), "generated token leaked to log output");
        let file = dir.join("admin_token");
        assert!(text.contains(file.to_string_lossy().as_ref()), "log should name the file");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "token file must not be group/world accessible");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), token);
        let _ = std::fs::remove_file(&file);
    }

    async fn get_status(app: &Router, uri: &str, bearer: &str) -> StatusCode {
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", bearer))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(req).await.unwrap().status()
    }

    #[tokio::test]
    async fn status_and_binary_denied_for_other_token() {
        let conn = db::init_db(":memory:").unwrap();
        let ts = crate::clock::now_stored();
        let owner = auth::store_token(&conn, "owner_bearer", "Owner", &ts, false).unwrap();
        auth::store_token(&conn, "other_bearer", "Other", &ts, false).unwrap();
        auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
        let hw = schema::HardwareProfile { ..Default::default() };
        db::insert_job(&conn, "job-own-1", owner, "https://example.com/r", "main", &hw, &ts, "standard", None).unwrap();
        let artifact = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        db::insert_artifact(&conn, "job-own-1", &artifact, 1, "abc").unwrap();

        let (queue, _rx) = JobQueue::new(5);
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(queue),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 100,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };
        let app = Router::new()
            .route("/build/:id/status", get(routes::status::status_handler))
            .route("/build/:id/binary", get(routes::binary::binary_handler))
            .route("/build/:id/log", get(routes::log::log_handler))
            .with_state(state);

        // Foreign token: indistinguishable from a missing job.
        assert_eq!(get_status(&app, "/build/job-own-1/status", "other_bearer").await, StatusCode::NOT_FOUND);
        assert_eq!(get_status(&app, "/build/job-own-1/binary", "other_bearer").await, StatusCode::NOT_FOUND);
        // Owner and admin keep access.
        assert_eq!(get_status(&app, "/build/job-own-1/status", "owner_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, "/build/job-own-1/binary", "owner_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, "/build/job-own-1/status", "admin_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, "/build/job-own-1/binary", "admin_bearer").await, StatusCode::OK);
    }

    /// The bundle follows the rule of status and binary: owner or admin, and
    /// for anyone else the job looks missing.
    #[tokio::test]
    async fn provenance_bundle_denied_for_other_token() {
        const JOB: &str = "5361e122-9288-48fb-882c-a99b9aff6e5b";
        let conn = db::init_db(":memory:").unwrap();
        let ts = crate::clock::now_stored();
        let owner = auth::store_token(&conn, "owner_bearer", "Owner", &ts, false).unwrap();
        auth::store_token(&conn, "other_bearer", "Other", &ts, false).unwrap();
        auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
        db::insert_job(&conn, JOB, owner, "https://example.com/r", "main", &schema::HardwareProfile::default(), &ts, "standard", None).unwrap();
        let dir = std::env::temp_dir().join(format!("koval-prov-route-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(crate::provenance::bundle_path(&dir, JOB), b"{}").unwrap();
        let (queue, _rx) = JobQueue::new(5);
        let state = AppState { conn: Arc::new(Mutex::new(conn)), queue: Arc::new(queue), artifacts_dir: dir, rate_limit_limit: 100, auth: Default::default(), streams: Default::default(), plans: Default::default() };
        let app = Router::new().route("/build/:id/provenance", get(routes::provenance::bundle_handler)).with_state(state);
        let uri = format!("/build/{JOB}/provenance");
        assert_eq!(get_status(&app, &uri, "other_bearer").await, StatusCode::NOT_FOUND);
        assert_eq!(get_status(&app, &uri, "unknown").await, StatusCode::UNAUTHORIZED);
        assert_eq!(get_status(&app, &uri, "owner_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, &uri, "admin_bearer").await, StatusCode::OK);
    }

    const PROFILE: &str = r#"{"cpu":{"flags":["avx2"],"cache_topology":"L1:32KB","core_count":4},
        "memory":{"total_bytes":8589934592,"available_bytes":4294967296,"bandwidth_mbs":12000.0},
        "storage":{"io_uring":false,"o_direct":true,"read_speed_mbs":450.0,"write_speed_mbs":400.0},
        "gpu":{"devices":[]}}"#;

    async fn send_json(app: &Router, uri: &str, body: String) -> (StatusCode, String) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// Refused at the door: nothing is stored or queued, and the answer does not repeat it.
    #[tokio::test]
    async fn test_project_url_with_credentials_or_inner_address_is_refused_at_request() {
        for url in [
            "https://someone:s3cretpw@github.com/x/y",
            "https://s3cretpw@github.com/x/y",
            "HTTPS://someone:s3cretpw@github.com/x/y",
            "http://someone:s3cretpw@github.com/x/y",
            "someone:s3cretpw@github.com/x/y",
            "https://someone:s3cret/pw@github.com/x/y",
            "https://10.0.0.1/x",
            "https://127.0.0.1:8443/x",
            "https://[::1]/x",
        ] {
            // A router each: the rate limit counts per token.
            let (app, conn, _queue, mut rx) = build_test_router();
            let body = format!(r#"{{"project":"{url}","git_ref":"main","hardware":{PROFILE}}}"#);
            let (status, answer) = send_json(&app, "/build", body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "/build {url}: {answer}");
            assert!(answer.contains("KV-U0004") && !answer.contains("s3cret"), "{answer}");
            let query = url.replace(':', "%3A").replace('/', "%2F").replace('@', "%40").replace('[', "%5B").replace(']', "%5D");
            let (status, answer) = send_json(&app, &format!("/forge/install?project={query}&ref=main"), PROFILE.to_string()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "/forge/install {url}: {answer}");
            let req = Request::builder().uri(format!("/install/{query}")).header(header::HOST, "koval.test").body(Body::empty()).unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST, "/install {url}");
            assert!(rx.try_recv().is_err(), "nothing may be queued for {url}");
            let jobs: i64 = conn.lock().unwrap().query_row("SELECT count(*) FROM jobs", [], |r| r.get(0)).unwrap();
            assert_eq!(jobs, 0, "nothing may be stored for {url}");
        }
    }

    /// A port on this machine that counts who connects, and hangs up.
    fn counting_listener() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                drop(c);
            }
        });
        (port, count)
    }

    #[test]
    fn test_fetch_does_not_connect_to_an_inner_address() {
        let (port, seen) = counting_listener();
        let dir = std::env::temp_dir().join(format!("koval_inner_{}", uuid::Uuid::new_v4()));
        for (n, url) in [
            // A name: only resolving it shows where it leads.
            format!("https://localhost:{port}/r"),
            format!("https://127.0.0.1:{port}/r"),
            format!("http://127.0.0.1:{port}/r"),
            format!("git://127.0.0.1:{port}/r"),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(crate::worker::fetch_source(&url, "main", &dir.join(n.to_string())).is_err());
            assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 0, "connected for {url}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_submodule_on_an_inner_address_is_refused() {
        for url in ["https://127.0.0.1/x", "https://10.0.0.1/x", "https://[fe80::1]/x"] {
            assert!(crate::submodules::validate_url(url).is_err(), "{url}");
        }
    }
}
