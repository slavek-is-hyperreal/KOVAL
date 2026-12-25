//! Black-box tests of the `koval` binary. stdout is always a pipe here, so
//! these also cover non-tty detection.

use std::process::{Command, Output};

fn koval(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    c.args(args)
        .env_remove("KOVAL_TOKEN")
        .env_remove("KOVAL_OIDC_ISSUER")
        .env_remove("KOVAL_OIDC_CLIENT_ID")
        .env_remove("KOVAL_OIDC_CLIENT_SECRET_FILE")
        .env_remove("KOVAL_SERVER")
        .env_remove("KOVAL_OUTPUT")
        .env_remove("NO_COLOR")
        .env("KOVAL_LANG", "en").env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json");
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().expect("run koval")
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("stdout is not one JSON doc: {e}\n{}", String::from_utf8_lossy(&o.stdout)))
}

#[test]
fn explain_json_document() {
    let o = koval(&["explain", "KV-A0002", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert_eq!(v["schema"], 1);
    assert_eq!(v["type"], "explain");
    assert_eq!(v["exit"], 6);
}

#[test]
fn missing_server_is_usage_error_exit_2() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(2));
    let v = json(&o);
    assert_eq!(v["type"], "error");
    assert_eq!(v["code"], "KV-U0002");
}

#[test]
fn missing_token_is_auth_error_exit_6() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_SERVER", "http://127.0.0.1:1")]);
    assert_eq!(o.status.code(), Some(6));
    assert_eq!(json(&o)["code"], "KV-A0001");
}

#[test]
fn unreachable_server_is_infra_exit_10() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_SERVER", "http://127.0.0.1:1"), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(10));
    let v = json(&o);
    assert_eq!(v["code"], "KV-I0002");
    assert_eq!(v["retryable"], true);
}

#[test]
fn bad_flag_in_json_mode_is_json_error_exit_2() {
    let o = koval(&["--json", "job", "bogus"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-U0001");
}

#[test]
fn piped_human_output_has_no_ansi_even_with_color_auto() {
    let o = koval(&["explain", "KV-A0002"], &[("TERM", "xterm-256color")]);
    assert_eq!(o.status.code(), Some(0));
    assert!(!o.stdout.contains(&0x1b), "ANSI escape in non-tty output");
}

#[test]
fn no_color_env_beats_auto_and_color_always_overrides_it() {
    let o = koval(&["explain", "KV-A0002", "--color", "auto"], &[("NO_COLOR", "1")]);
    assert!(!o.stdout.contains(&0x1b));
    let o = koval(&["explain", "KV-A0002", "--color", "always"], &[("NO_COLOR", "1")]);
    assert!(o.stdout.contains(&0x1b));
}

#[test]
fn koval_output_env_selects_json() {
    let o = koval(&["version"], &[("KOVAL_OUTPUT", "json")]);
    assert_eq!(json(&o)["type"], "version");
}

#[test]
fn schema_command_is_a_single_json_document() {
    let o = koval(&["schema", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert!(v["commands"].is_array() && v["errors"].is_array() && v["exit_codes"].is_array());
}

#[test]
fn login_in_agent_mode_never_waits_without_a_service_account() {
    // The issuer points at a closed port: the command must fail on policy,
    // before any network access, and must return immediately.
    let env = [("KOVAL_OIDC_ISSUER", "http://127.0.0.1:9/realms/koval")];
    let o = koval(&["login", "--json"], &env);
    assert_eq!(o.status.code(), Some(2));
    let v = json(&o);
    assert_eq!(v["code"], "KV-A0010");
    // --no-input behaves the same
    let o = koval(&["login", "--no-input"], &env);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn login_without_issuer_is_a_usage_error() {
    let o = koval(&["login", "--json"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-U0001");
}

// ---- issuer discovery and config ----

/// Serves `body` as JSON to every request on a loopback port (until the test ends).
fn mock_server(body: &'static str) -> String {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body);
        }
    });
    format!("http://{addr}")
}

fn temp_config(name: &str, content: Option<&str>) -> String {
    let dir = std::env::temp_dir().join(format!("koval-cli-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config.json");
    let _ = std::fs::remove_file(&p);
    if let Some(c) = content {
        std::fs::write(&p, c).unwrap();
    }
    p.to_string_lossy().to_string()
}

const AUTH_OIDC: &str = r#"{"schema":1,"mode":"oidc","issuer":"http://127.0.0.1:9/realms/koval","audience":"koval-api","cli_client_id":"koval-cli"}"#;
const AUTH_LEGACY: &str = r#"{"schema":1,"mode":"legacy","issuer":null,"audience":"koval-api","cli_client_id":"koval-cli"}"#;
const AUTH_HTTP_REMOTE: &str = r#"{"schema":1,"mode":"oidc","issuer":"http://idp.example/realms/koval","audience":"koval-api","cli_client_id":"koval-cli"}"#;

#[test]
fn set_issuer_validates_stores_and_shows() {
    let cfg = temp_config("setiss", None);
    let e = [("KOVAL_CONFIG", cfg.as_str())];
    let o = koval(&["config", "set-issuer", "http://idp.example/realms/koval", "--json"], &e);
    assert_eq!(o.status.code(), Some(6));
    assert_eq!(json(&o)["code"], "KV-A0014");
    let o = koval(&["config", "set-issuer", "https://idp.example/realms/koval/", "--json"], &e);
    assert_eq!(o.status.code(), Some(0));
    let o = koval(&["config", "show", "--json"], &e);
    let v = json(&o);
    assert_eq!(v["oidc_issuer"], "https://idp.example/realms/koval");
    assert_eq!(v["oidc_issuer_source"], "manual");
    // the environment variable shows as the effective issuer
    let o = koval(&["config", "show", "--json"], &[("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/r")]);
    assert_eq!(json(&o)["oidc_issuer"], "http://127.0.0.1:1/r");
}

#[test]
fn login_discovers_issuer_from_server_and_shows_nothing_for_legacy() {
    let cfg = temp_config("disc", None);
    let srv = mock_server(AUTH_OIDC);
    // discovered issuer found -> proceeds to the agent-mode policy refusal
    let o = koval(&["login", "--json"], &[("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(json(&o)["code"], "KV-A0010");
    // a legacy server announces no issuer
    let legacy = mock_server(AUTH_LEGACY);
    let o = koval(&["login", "--json"], &[("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_SERVER", legacy.as_str())]);
    assert_eq!(json(&o)["code"], "KV-U0001");
}

#[test]
fn discovered_plain_http_remote_issuer_is_rejected() {
    let cfg = temp_config("httpremote", None);
    let srv = mock_server(AUTH_HTTP_REMOTE);
    let o = koval(&["login", "--json"], &[("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(json(&o)["code"], "KV-A0014");
}

#[test]
fn explicit_env_and_manual_config_win_over_discovery() {
    let cfg = temp_config("prec", None);
    let srv = mock_server(AUTH_HTTP_REMOTE); // would be rejected if it were consulted
    let o = koval(&["login", "--json"], &[("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_SERVER", srv.as_str()), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:9/realms/koval")]);
    assert_eq!(json(&o)["code"], "KV-A0010");
    let manual = temp_config("prec2", Some(r#"{"oidc_issuer":"http://127.0.0.1:9/realms/koval","oidc_issuer_source":"manual"}"#));
    let o = koval(&["login", "--json"], &[("KOVAL_CONFIG", manual.as_str()), ("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(json(&o)["code"], "KV-A0010");
}

#[test]
fn cached_discovered_issuer_mismatch_is_refused_unless_accepted() {
    let cached = r#"{"oidc_issuer":"https://old.example/realms/koval","oidc_issuer_source":"discovered"}"#;
    let cfg = temp_config("mismatch", Some(cached));
    let srv = mock_server(AUTH_OIDC);
    let env = [("KOVAL_CONFIG", cfg.as_str()), ("KOVAL_SERVER", srv.as_str())];
    let o = koval(&["login", "--json"], &env);
    assert_eq!(o.status.code(), Some(6));
    let v = json(&o);
    assert_eq!(v["code"], "KV-A0015");
    assert!(v["hint"].as_str().unwrap().contains("--accept-new-issuer"));
    let o = koval(&["login", "--json", "--accept-new-issuer"], &env);
    assert_eq!(json(&o)["code"], "KV-A0010");
}

#[test]
fn there_is_no_command_that_makes_or_stores_a_token() {
    let o = koval(&["schema", "--commands"], &[]);
    let s = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(s.contains("restore") && s.contains("set-issuer") && s.contains("accept-new-issuer"), "{s}");
    assert!(!s.contains("token create") && !s.contains("set-token"), "{s}");
    for gone in [&["token", "create", "--name", "x", "--json"][..], &["config", "set-token", "t", "--json"]] {
        assert_eq!(koval(gone, &[]).status.code(), Some(2), "{gone:?}");
    }
}

// ---- job wait rate-limit handling, job list --all, error bodies ----

type Reply = (&'static str, &'static str, &'static str); // status line, extra header, body

/// Replies to successive requests from `script` (the last entry repeats) and
/// records each request line.
fn scripted_server(script: Vec<Reply>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().flatten().enumerate() {
            let mut s = s;
            let mut buf = [0u8; 4096];
            let len = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..len]);
            log.lock().unwrap().push(req.lines().next().unwrap_or("").to_string());
            let (status, header, body) = script[n.min(script.len() - 1)];
            let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n{header}content-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (format!("http://{addr}"), seen)
}

const RATE_LIMITED: Reply = ("429 Too Many Requests", "retry-after: 1\r\n", r#"{"schema":1,"code":"KV-R0001","message":"Rate limit exceeded"}"#);
const JOB_DONE: Reply = ("200 OK", "", r#"{"status":"done","queued_at":"t0","started_at":"t1","finished_at":"t2","error_msg":null,"position":null,"job_type":"standard","artifact_sha256":"ab"}"#);

#[test]
fn job_wait_survives_429_and_finishes() {
    let (srv, seen) = scripted_server(vec![RATE_LIMITED, RATE_LIMITED, JOB_DONE]);
    let o = koval(&["job", "wait", "j1", "--json", "--interval", "1"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(seen.lock().unwrap().len(), 3);
    let last = String::from_utf8_lossy(&o.stdout).lines().last().unwrap().to_string();
    assert!(last.contains("\"result\""), "{last}");
}

#[test]
fn job_wait_deadline_beats_endless_429() {
    let (srv, _) = scripted_server(vec![RATE_LIMITED]);
    let o = koval(&["job", "wait", "j1", "--json", "--timeout", "2"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(12));
    assert_eq!(json(&o)["code"], "KV-I0004");
}

#[test]
fn job_wait_default_interval_is_under_default_rate_limit() {
    let o = koval(&["job", "wait", "--help"], &[]);
    let s = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(s.contains("[default: 4]"), "{s}");
}

#[test]
fn job_list_all_requests_all_jobs() {
    let (srv, seen) = scripted_server(vec![("200 OK", "", "[]")]);
    let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
    assert_eq!(koval(&["job", "list", "--json"], &env).status.code(), Some(0));
    assert_eq!(koval(&["job", "list", "--all", "--json"], &env).status.code(), Some(0));
    let reqs = seen.lock().unwrap().clone();
    assert!(reqs[0].starts_with("GET /jobs HTTP"), "{reqs:?}");
    assert!(reqs[1].starts_with("GET /admin/jobs HTTP"), "{reqs:?}");
}

/// Things of others only with `--all`, on every command about a job; the
/// commands that are named for the next step say it too.
#[test]
fn a_job_of_somebody_else_is_asked_for_only_with_all() {
    let log = ("200 OK", "", "line\n");
    let gone = ("200 OK", "", r#"{"id":"j1","status":"cancelled"}"#);
    let missing = ("404 Not Found", "", r#"{"schema":1,"code":"KV-N0001","message":"Job not found"}"#);
    for (args, reply, path) in [
        (vec!["job", "status", "j1"], JOB_DONE, "GET {}/build/j1/status HTTP"),
        (vec!["job", "wait", "j1"], JOB_DONE, "GET {}/build/j1/status HTTP"),
        (vec!["job", "log", "j1"], log, "GET {}/build/j1/log HTTP"),
        (vec!["job", "log", "j1", "--follow"], missing, "GET {}/build/j1/log/stream HTTP"),
        (vec!["job", "cancel", "j1"], gone, "POST {}/build/j1/cancel HTTP"),
        (vec!["job", "download", "j1"], missing, "GET {}/build/j1/status HTTP"),
        (vec!["verify", "Cargo.toml", "--fetch-keys", "--job", "j1"], missing, "GET {}/build/j1/provenance HTTP"),
    ] {
        for (all, under) in [(false, ""), (true, "/admin")] {
            // `verify` asks for the keys first.
            let script = if args[0] == "verify" { vec![("200 OK", "", r#"{"schema":1,"keys":[]}"#), reply] } else { vec![reply] };
            let (srv, seen) = scripted_server(script);
            let mut args = args.clone();
            args.extend(all.then_some("--all"));
            args.push("--json");
            let o = koval(&args, &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
            let seen = seen.lock().unwrap().clone();
            assert!(seen.last().is_some_and(|r| r.starts_with(&path.replace("{}", under))), "{args:?}: {seen:?} {}", String::from_utf8_lossy(&o.stdout));
        }
    }
    // The hint can be typed as it stands.
    for (args, hint) in [(vec!["job", "wait", "j1", "--timeout", "1"], "koval job wait j1"), (vec!["job", "download", "j1"], "koval job wait j1")] {
        let (srv, _) = scripted_server(vec![("200 OK", "", r#"{"status":"building","queued_at":"t0","started_at":"t1","finished_at":null,"error_msg":null,"position":null,"job_type":"standard"}"#)]);
        let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
        let said = |all: &[&str]| {
            let o = koval(&[&args[..], all, &["--json"]].concat(), &env);
            let last = String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("").to_string();
            serde_json::from_str::<serde_json::Value>(&last).unwrap()["hint"].as_str().unwrap().to_string()
        };
        assert!(said(&["--all"]).ends_with(&format!("{hint} --all")), "{}", said(&["--all"]));
        assert!(said(&[]).ends_with(hint), "{}", said(&[]));
    }
}

/// The URL parser would resolve the dots: an id must not lead anywhere else.
#[test]
fn a_job_id_that_is_a_path_is_not_sent() {
    let (srv, seen) = scripted_server(vec![JOB_DONE]);
    for command in ["status", "cancel", "log", "wait", "download"] {
        let o = koval(&["job", command, "../admin/build/j1", "--json"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
        assert_eq!((o.status.code(), json(&o)["code"].as_str()), (Some(2), Some("KV-U0001")), "{command}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// What an older `koval` sees of a server that moved a route.
#[test]
fn the_sentence_of_a_moved_route_is_shown() {
    let (srv, _) = scripted_server(vec![("404 Not Found", "", r#"{"schema":1,"code":"KV-N0001","message":"/tokens is now /admin/tokens; this client is older than the server: update koval"}"#)]);
    let o = koval(&["token", "list"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&o.stderr).contains("update koval"), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn json_error_body_code_is_preferred() {
    let (srv, _) = scripted_server(vec![("400 Bad Request", "", r#"{"schema":1,"code":"KV-P0001","message":"flag not allowed"}"#)]);
    let o = koval(&["job", "status", "j1", "--json"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(5));
    let v = json(&o);
    assert_eq!(v["code"], "KV-P0001");
    assert!(v["message"].as_str().unwrap().contains("flag not allowed"));
    // Plain-text bodies (proxies, older servers) still map by status.
    let (srv, _) = scripted_server(vec![("403 Forbidden", "", "nope")]);
    let o = koval(&["job", "status", "j1", "--json"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(json(&o)["code"], "KV-A0003");
}

/// `koval verify` end to end on a bundle made like the server makes it:
/// exit 0 when valid; exit 20 with the right KV-V code and every check in
/// `details` when the artifact is changed or a signature is removed.
#[test]
fn verify_valid_tampered_and_one_signature_removed() {
    use koval_provenance::bundle::{self, Bundle};
    use koval_provenance::keys::{Algorithm, KeyList, SecretKey, Signer};
    use koval_provenance::merkle;
    let d = std::env::temp_dir().join(format!("koval-cli-verify-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let art = d.join("job.tar.gz");
    std::fs::write(&art, b"release archive").unwrap();
    let ml = SecretKey::generate(Algorithm::MlDsa87).unwrap();
    let slh = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
    let signers: [&dyn Signer; 2] = [&ml, &slh];
    let facts = koval_provenance::statement::BuildFacts {
        artifact_name: "job.tar.gz".into(),
        artifact_digests: koval_provenance::digest::digest_file(&art).unwrap(),
        job_id: "job".into(),
        ..Default::default()
    };
    let env = bundle::sign_statement(&facts, &signers).unwrap();
    let leaves = vec![merkle::leaf_hash(b"earlier"), merkle::leaf_hash(&merkle::statement_leaf_data(&env.payload_bytes().unwrap()))];
    let cp = bundle::sign_checkpoint("urn:koval:builder:test", &leaves, &signers).unwrap();
    let b = Bundle::new(env, bundle::log_proof(&leaves, 1, cp).unwrap());
    std::fs::write(d.join("job.provenance.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    let keys = d.join("keys.json");
    std::fs::write(&keys, serde_json::to_vec(&KeyList { keys: vec![ml.public_key("active", None), slh.public_key("active", None)] }).unwrap()).unwrap();
    let (a, k) = (art.to_str().unwrap(), keys.to_str().unwrap());

    // Valid; the bundle is found next to the artifact.
    let o = koval(&["verify", a, "--keys", k, "--json"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stdout));
    let v = json(&o);
    assert_eq!(v["type"], "verified");
    assert_eq!(v["verified"], true);
    assert_eq!(v["keys"]["kind"], "pinned");
    assert_eq!(v["checks"].as_array().unwrap().len(), 8);

    // One signature removed.
    let mut one = b.clone();
    one.dsse_envelope.signatures.retain(|s| s.alg != "ML-DSA-87");
    let p1 = d.join("one.json");
    std::fs::write(&p1, serde_json::to_vec(&one).unwrap()).unwrap();
    let o = koval(&["verify", a, "--bundle", p1.to_str().unwrap(), "--keys", k, "--json"], &[]);
    assert_eq!(o.status.code(), Some(20));
    let v = json(&o);
    assert_eq!(v["code"], "KV-V0002");
    assert_eq!(v["details"]["first_failure"], "statement.signature.ML-DSA-87");

    // Revocations of pinned keys: no server, said so.
    let o = koval(&["verify", a, "--keys", k, "--json"], &[]);
    assert_eq!(json(&o)["revocations"], serde_json::json!({ "checked": false, "reason": "no_server" }));
    let o = koval(&["verify", a, "--keys", k], &[]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("NOT CHECKED"));

    // A server that does not answer: the pinned keys still verify.
    let o = koval(&["verify", a, "--keys", k, "--json"], &[("KOVAL_SERVER", "http://127.0.0.1:1")]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stdout));
    assert_eq!(json(&o)["revocations"]["reason"], "unreachable");

    // The server's answer takes trust away and never adds it.
    let list = |ml_status: &str| serde_json::to_string(&KeyList { keys: vec![ml.public_key(ml_status, None), slh.public_key("active", None)] }).unwrap();
    let serve = |body: String| scripted_server(vec![("200 OK", "", Box::leak(body.into_boxed_str()))]).0;
    let srv = serve(list("active"));
    let o = koval(&["verify", a, "--keys", k, "--json"], &[("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(json(&o)["revocations"]["checked"], true, "{}", String::from_utf8_lossy(&o.stdout));
    let srv = serve("{\"keys\":[]}".to_string());
    let o = koval(&["verify", a, "--keys", k, "--json"], &[("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(json(&o)["revocations"]["reason"], "keys_not_listed");
    let srv = serve(list("revoked"));
    let o = koval(&["verify", a, "--keys", k, "--json"], &[("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(o.status.code(), Some(20), "{}", String::from_utf8_lossy(&o.stdout));
    let v = json(&o);
    assert_eq!(v["code"], "KV-V0005");
    assert!(v["message"].as_str().unwrap().contains("revoked"), "{v}");
    assert!(v["hint"].as_str().unwrap().contains("build the program again"), "{v}");
    assert_eq!(v["details"]["revocations"]["checked"], true);
    // Revoked in the file, active on the server: still refused.
    let revoked = d.join("revoked.json");
    std::fs::write(&revoked, list("revoked")).unwrap();
    let srv = serve(list("active"));
    let o = koval(&["verify", a, "--keys", revoked.to_str().unwrap(), "--json"], &[("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(o.status.code(), Some(20), "{}", String::from_utf8_lossy(&o.stdout));
    // A key only the server knows is not trusted.
    let only_slh = d.join("slh.json");
    std::fs::write(&only_slh, serde_json::to_vec(&KeyList { keys: vec![slh.public_key("active", None)] }).unwrap()).unwrap();
    let srv = serve(list("active"));
    let o = koval(&["verify", a, "--keys", only_slh.to_str().unwrap(), "--json"], &[("KOVAL_SERVER", srv.as_str())]);
    assert_eq!(o.status.code(), Some(20), "{}", String::from_utf8_lossy(&o.stdout));

    // Tampered artifact.
    std::fs::write(&art, b"release archivE").unwrap();
    let o = koval(&["verify", a, "--keys", k, "--json"], &[]);
    assert_eq!(o.status.code(), Some(20));
    let v = json(&o);
    assert_eq!(v["code"], "KV-V0004");
    assert!(v["details"]["checks"].as_array().unwrap().iter().any(|c| c["name"] == "artifact.digest" && c["ok"] == false));

    // No keys at all.
    let o = koval(&["verify", a, "--json"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-V0008");
}

// ---- job cancel, job log --follow ----

/// Like `scripted_server`, with a raw content type, and records whole requests.
fn sse_server(script: Vec<(&'static str, &'static str, &'static str)>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().flatten().enumerate() {
            let mut s = s;
            let mut buf = [0u8; 4096];
            let len = s.read(&mut buf).unwrap_or(0);
            log.lock().unwrap().push(String::from_utf8_lossy(&buf[..len]).to_lowercase());
            let (status, ctype, body) = script[n.min(script.len() - 1)];
            let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (format!("http://{addr}"), seen)
}

const SSE: &str = "text/event-stream";

#[test]
fn job_cancel_reports_and_finished_job_is_kv_c0002() {
    let (srv, seen) = sse_server(vec![
        ("202 Accepted", "application/json", r#"{"id":"j1","status":"cancelling"}"#),
        ("409 Conflict", "application/json", r#"{"schema":1,"code":"KV-C0002","message":"job j1 already finished (done); it cannot be cancelled"}"#),
    ]);
    let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
    let o = koval(&["job", "cancel", "j1", "--json"], &env);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert_eq!((v["type"].as_str(), v["status"].as_str()), (Some("job_cancel"), Some("cancelling")));
    assert!(seen.lock().unwrap()[0].starts_with("post /build/j1/cancel http"));
    let o = koval(&["job", "cancel", "j1", "--json"], &env);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-C0002");
    let o = koval(&["explain", "KV-C0002", "--json"], &[]);
    assert_eq!(json(&o)["name"], "job_already_finished");
}

#[test]
fn job_log_follow_streams_ndjson_resumes_and_exits_by_status() {
    // First connection drops after line 2 (no end): the CLI resumes with
    // the id of the last event and gets the rest.
    let (srv, seen) = sse_server(vec![
        ("200 OK", SSE, ": keep-alive\n\nevent: status\ndata: {\"status\":\"building\",\"phase\":\"build\"}\n\nevent: log\nid: 2-2\ndata: {\"seq\":2,\"first\":1,\"lines\":[\"a\",\"b\"]}\n\n"),
        ("200 OK", SSE, "event: reset\nid: 2-0\ndata: {\"reason\":\"second_build\"}\n\nevent: gap\nid: 2-9\ndata: {\"from\":3,\"to\":9}\n\nevent: log\nid: 10\ndata: {\"seq\":10,\"first\":10,\"lines\":[\"c\"]}\n\nevent: end\ndata: {\"status\":\"done\"}\n\n"),
    ]);
    let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
    let o = koval(&["job", "log", "j1", "--follow", "--json"], &env);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let docs: Vec<serde_json::Value> = String::from_utf8_lossy(&o.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let types: Vec<&str> = docs.iter().map(|d| d["type"].as_str().unwrap()).collect();
    assert_eq!(types, vec!["status", "log", "reset", "gap", "log", "log_end"]);
    assert_eq!(docs[1]["lines"], serde_json::json!(["a", "b"]));
    assert_eq!(docs[2]["reason"], "second_build");
    assert_eq!(docs[5]["status"], "done");
    let reqs = seen.lock().unwrap().clone();
    assert!(reqs[0].starts_with("get /build/j1/log/stream http") && !reqs[0].contains("last-event-id"), "{reqs:?}");
    assert!(reqs[1].contains("last-event-id: 2-2\r\n"), "{reqs:?}");

    // Human mode: lines on stdout, exit 14 for a cancelled job, 1 for failed.
    for (status, exit) in [("cancelled", 14), ("failed", 1)] {
        let body: &'static str = Box::leak(format!("event: log\nid: 1\ndata: {{\"seq\":1,\"first\":1,\"lines\":[\"hello\"]}}\n\nevent: end\ndata: {{\"status\":\"{status}\"}}\n\n").into_boxed_str());
        let (srv, _) = sse_server(vec![("200 OK", SSE, body)]);
        let o = koval(&["job", "log", "j1", "-f"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
        assert_eq!(o.status.code(), Some(exit), "{status}");
        assert_eq!(String::from_utf8_lossy(&o.stdout), "hello\n");
    }
}

#[test]
fn job_log_prints_the_stored_log() {
    let (srv, _) = sse_server(vec![("200 OK", "text/plain", "one\ntwo\n")]);
    let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
    assert_eq!(String::from_utf8_lossy(&koval(&["job", "log", "j1"], &env).stdout), "one\ntwo\n");
    let v = json(&koval(&["job", "log", "j1", "--json"], &env));
    assert_eq!((v["type"].as_str(), v["lines"].clone()), (Some("job_log"), serde_json::json!(["one", "two"])));
}

#[test]
fn job_wait_exits_14_for_a_cancelled_job() {
    let (srv, _) = scripted_server(vec![("200 OK", "", r#"{"status":"cancelled","queued_at":"t0","started_at":null,"finished_at":"t2","error_msg":"KV-C0001: cancelled on request","position":null,"job_type":"standard"}"#)]);
    let o = koval(&["job", "wait", "j1", "--json"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(14));
    assert!(String::from_utf8_lossy(&o.stdout).contains("KV-C0001"));
}

// ---- koval plan ----

const PLAN: Reply = ("200 OK", "", r#"{"schema":1,"type":"build_plan","project":"https://example.invalid/p","git_ref":"main","commit":"0123456789012345678901234567890123456789","submodules":[],"backend":"rust","build_system":"cargo, all binaries","job_type":"standard","target":null,"sandbox":"firecracker","image":{"kernel":"aa","rootfs":"bb"},"toolchain":null,"source_date_epoch":"1","flags":[{"kind":"rustflags","value":"-C opt-level=3","source":"koval.toml [[rules]] #1 (no conditions)"},{"kind":"env","value":"X=\u001b[31m","source":"s"}],"cache_defines":false,"swarog":{"mode":"auto","applied":"unknown","reason":"only a build can tell","isa_scan":"after_build","target_features":[],"allow":[],"plugin":null},"link_rules":[],"time_travel":null,"cache":{"status":"hit","key":"abc","reason":"stored"},"warnings":["w1"]}"#);

fn env_for(srv: &str) -> [(&str, &str); 2] {
    [("KOVAL_SERVER", srv), ("KOVAL_TOKEN", "t")]
}

#[test]
fn plan_prints_for_people_and_as_json() {
    let (srv, seen) = scripted_server(vec![PLAN]);
    let o = koval(&["plan", "https://example.invalid/p", "--json"], &env_for(&srv));
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let v = json(&o);
    assert_eq!((v["schema"].as_i64(), v["type"].as_str()), (Some(1), Some("build_plan")));
    assert_eq!(v["cache"]["status"], "hit");
    assert!(v["warnings"][0].as_str().unwrap().contains("--profile"), "{v}");
    assert_eq!(v["warnings"][1], "w1");
    assert!(seen.lock().unwrap()[0].starts_with("POST /plan "));

    let o = koval(&["plan", "https://example.invalid/p", "--color", "never"], &env_for(&srv));
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    for want in ["0123456789012345678901234567890123456789", "-C opt-level=3", "#1 (no conditions)", "applied: unknown", "result is unknown", "Cache:      hit", "abc", "warning: w1"] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    assert!(!text.contains("Recipe:") && !text.contains("Settings:"), "{text}");
    // text of the project cannot drive the terminal
    assert!(!o.stdout.contains(&0x1b));
}

#[test]
fn plan_shows_the_recipe_and_what_it_decides() {
    let recipe = temp_config("plan-recipe", Some("[c]\n"));
    use sha2::Digest;
    let digest = format!("{:x}", sha2::Sha384::digest("[c]\n"));
    let more = format!(r#"{{"recipe":{{"sha384":"{digest}"}},"settings":[{{"table":"rules","sources":["koval.toml"]}},{{"table":"c","sources":["request","recipe"]}},{{"table":"cache","sources":["default"]}},{{"table":"swarog","sources":["recipe","koval.toml"],"keys":[{{"key":"on_violation","value":"error","source":"recipe"}}]}}],"#);
    let body: &'static str = Box::leak(PLAN.2.replacen('{', &more, 1).into_boxed_str());
    let (srv, _) = scripted_server(vec![("200 OK", "", body)]);
    let o = koval(&["plan", "https://example.invalid/p", "--recipe", &recipe, "--color", "never"], &env_for(&srv));
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    for want in [&format!("sha384 {digest}"), "[rules] from: koval.toml", "[c] from: options, recipe", "[swarog] on_violation = error from: recipe"] {
        assert!(text.contains(want), "missing {want:?} in\n{text}{}", String::from_utf8_lossy(&o.stderr));
    }
    assert!(!text.contains("[cache] from"), "{text}");
    // A plan of a server that ignored the recipe is no answer.
    let (srv, _) = scripted_server(vec![PLAN]);
    let o = koval(&["plan", "https://example.invalid/p", "--recipe", &recipe, "--json"], &env_for(&srv));
    assert_eq!(json(&o)["code"], "KV-I0003");
}

#[test]
fn plan_errors_keep_their_codes_and_exit_classes() {
    let cases: [(Reply, i32, &str); 4] = [
        (("422 Unprocessable Entity", "", r#"{"schema":1,"code":"KV-B0004","message":"expired"}"#), 1, "KV-B0004"),
        (("404 Not Found", "", r#"{"schema":1,"code":"KV-N0001","message":"Not found"}"#), 7, "KV-N0001"),
        (("504 Gateway Timeout", "", r#"{"schema":1,"code":"KV-I0004","message":"too long"}"#), 12, "KV-I0004"),
        (RATE_LIMITED, 11, "KV-R0001"),
    ];
    for (reply, exit, code) in cases {
        let (srv, _) = scripted_server(vec![reply]);
        let o = koval(&["plan", "https://example.invalid/p", "--json"], &env_for(&srv));
        assert_eq!(o.status.code(), Some(exit), "{code}");
        assert_eq!(json(&o)["code"], code);
    }
}

#[test]
fn plan_reads_the_profile_and_sends_the_request() {
    let bad = temp_config("plan-bad-profile", Some("{}"));
    let o = koval(&["plan", "https://example.invalid/p", "--profile", &bad, "--json"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-U0001");
    let o = koval(&["plan", "https://example.invalid/p", "--profile", "/no/such/file", "--json"], &[]);
    assert_eq!(json(&o)["code"], "KV-U0005");

    let good = temp_config("plan-profile", Some(&serde_json::to_string(&schema::HardwareProfile::default()).unwrap()));
    let (srv, _) = scripted_server(vec![PLAN]);
    let o = koval(&["plan", "https://example.invalid/p", "--profile", &good, "--cmake-arg", "-DA=1", "--json"], &env_for(&srv));
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(json(&o)["warnings"], serde_json::json!(["w1"]));
}

/// `koval probe` in both forms, on a profile file (measuring is the probe's own tests' job).
#[test]
fn probe_shows_a_saved_profile() {
    let path = std::env::temp_dir().join(format!("koval-cli-profile-{}.json", std::process::id()));
    std::fs::write(&path, r#"{"cpu":{"flags":["sse2"],"cache_topology":"","core_count":1},"memory":{"total_bytes":1073741824,"available_bytes":0,"bandwidth_mbs":0},"storage":{"io_uring":false,"o_direct":false,"read_speed_mbs":0,"write_speed_mbs":0},"gpu":{"devices":[]}}"#).unwrap();
    let file = path.to_str().unwrap();
    let o = koval(&["probe", "--read", file, "--json"], &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert_eq!((v["type"].as_str(), v["profile"]["cpu"]["core_count"].as_i64()), (Some("hardware_profile"), Some(1)));
    let o = koval(&["probe", "--read", file], &[]);
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(text.contains("1.0 GiB total") && text.contains("Copy speed:  unknown"), "{text}");
    assert_eq!(koval(&["probe", "--level", "max"], &[]).status.code(), Some(2));
    std::fs::remove_file(path).ok();
}

// ---- text from builds and users ----

#[test]
fn control_characters_of_a_build_or_of_another_user_do_not_reach_the_terminal() {
    const HOSTILE: &str = "\u{202e}\u{200b}\u{1b}]0;title\u{7}\u{1b}[2J\u{9b}31m\r";
    let clean = |o: &Output| {
        let all = [o.stdout.as_slice(), o.stderr.as_slice()].concat();
        let text = String::from_utf8(all).unwrap();
        assert!(!text.chars().any(|c| (c.is_control() && c != '\n' && c != '\t') || matches!(c, '\u{200b}' | '\u{202e}')), "{text:?}");
        assert!(text.contains("title"), "{text:?}");
    };
    let body = |v: serde_json::Value| -> &'static str { Box::leak(v.to_string().into_boxed_str()) };
    let msg = format!("{HOSTILE}\nsecond line");
    // stored log, job list, job status, error body
    let (srv, _) = sse_server(vec![("200 OK", "text/plain", Box::leak(msg.clone().into_boxed_str()))]);
    clean(&koval(&["job", "log", "j1"], &env_for(&srv)));
    let raw = koval(&["job", "log", "j1", "--raw"], &env_for(&srv));
    assert_eq!(raw.stdout, msg.as_bytes());
    let jobs = body(serde_json::json!([{"id":"j1","project":HOSTILE,"git_ref":HOSTILE,"status":"done","queued_at":"t","started_at":null,"finished_at":null}]));
    let (srv, _) = scripted_server(vec![("200 OK", "", jobs)]);
    clean(&koval(&["job", "list", "--color", "never"], &env_for(&srv)));
    let status = body(serde_json::json!({"status":"failed","queued_at":"t","started_at":null,"finished_at":null,"error_msg":msg,"position":null,"job_type":"standard"}));
    let (srv, _) = scripted_server(vec![("200 OK", "", status)]);
    let o = koval(&["job", "status", "j1"], &env_for(&srv));
    clean(&o);
    assert!(String::from_utf8_lossy(&o.stdout).contains("\nsecond line"));
    clean(&koval(&["job", "wait", "j1"], &env_for(&srv)));
    let error = body(serde_json::json!({"schema":1,"code":"KV-U0004","message":HOSTILE}));
    let (srv, _) = scripted_server(vec![("400 Bad Request", "", error)]);
    clean(&koval(&["job", "status", "j1"], &env_for(&srv)));
}

// ---- languages ----

/// People read their language; programs read the same document in every one.
#[test]
fn the_language_changes_the_text_for_people_only() {
    let pl = [("KOVAL_LANG", "pl_PL.UTF-8")];
    let out = |o: &Output| [String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)].concat();
    for (args, want) in [
        (&["--help"][..], "Zbuduj projekt dla konkretnego komputera"),
        (&["job", "download", "--help"], "domyślnie: "),
        (&["help", "job"], "Pokaż dokładny stan zlecenia"),
        (&["explain", "KV-A0002"], "Zaloguj się jeszcze raz"),
        (&["job", "list"], "nie ustawiono adresu serwera"),
        (&["biuld"], "nie ma polecenia biuld; może chodzi o build?"),
        (&["build", "x", "--prfile", "y"], "nie ma opcji --prfile; może chodzi o --profile?"),
        (&["probe", "--level", "max"], "„max” nie pasuje do --level"),
        (&["login"], "Co zrobić:"),
    ] {
        let shown = out(&koval(args, &pl));
        assert!(shown.contains(want), "{args:?}: missing {want:?} in\n{shown}");
        for english in ["Usage:", "Options:", "Commands:", "Print help", "Hint:", "[default", "[possible"] {
            assert!(!shown.contains(english), "{args:?}: {english:?} in\n{shown}");
        }
        assert_eq!(koval(args, &pl).status.code(), koval(args, &[]).status.code(), "{args:?}");
    }
    for args in [&["schema", "--json"][..], &["explain", "KV-A0002", "--json"], &["job", "list", "--json"], &["biuld", "--json"], &["login", "--json"], &["config", "show", "--json"]] {
        assert_eq!(out(&koval(args, &pl)), out(&koval(args, &[])), "{args:?}");
    }
    assert!(out(&koval(&["--help"], &[("KOVAL_LANG", "xx")])).contains("Usage:"));
}

#[test]
fn a_damaged_config_file_stops_the_command_and_stays_as_it_is() {
    for (name, content) in [("cut", "{\"token\":\"SECRET\""), ("text", "\"SECRET\""), ("number", "{\"server_url\":123456789}"), ("empty", "")] {
        let cfg = temp_config(&format!("damaged-{name}"), Some(content));
        for args in [&["config", "set-server", "http://127.0.0.1:1", "--json"][..], &["config", "set-server", "http://127.0.0.1:1"], &["config", "show", "--json"]] {
            let o = koval(args, &[("KOVAL_CONFIG", cfg.as_str())]);
            let shown = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert_eq!(std::fs::read_to_string(&cfg).unwrap(), content, "{name}: the file changed");
            assert_eq!(o.status.code(), Some(2), "{name}: {shown}");
            assert!(shown.contains("KV-U0005") && shown.contains(&cfg), "{name}: {shown}");
            assert!(!shown.contains("SECRET") && !shown.contains("123456789"), "{name}: {shown}");
        }
        for args in [&["explain", "KV-U0005", "--json"][..], &["version"], &["schema", "--json"]] {
            let o = koval(args, &[("KOVAL_CONFIG", cfg.as_str())]);
            assert_eq!(o.status.code(), Some(0), "{name}: {args:?}");
        }
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), content, "{name}: the file changed");
    }
}

/// The umask is that of one child process, not of the test runner.
#[cfg(unix)]
#[test]
fn a_new_config_file_is_owner_only_under_umask_022() {
    use std::os::unix::fs::PermissionsExt;
    let cfg = temp_config("umask", None);
    let status = Command::new("sh")
        .args(["-c", "umask 022; exec \"$0\" \"$@\"", env!("CARGO_BIN_EXE_koval"), "config", "set-server", "http://127.0.0.1:1", "--json"])
        .env("KOVAL_CONFIG", &cfg)
        .env_remove("KOVAL_OIDC_SESSION")
        .output()
        .expect("run sh");
    assert!(status.status.success());
    assert_eq!(std::fs::metadata(&cfg).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn an_install_code_is_shown_with_the_command_and_the_warning() {
    let made = r#"{"id":1,"code":"ABCD-EFGH","expires_in":600,"server":"https://koval.example","project":"https://example.com/p","ref":"main","command":"curl -fsS 'https://koval.example/install/p?ref=main' | sh"}"#;
    let srv = scripted_server(vec![("201 Created", "", made)]).0;
    let env = [("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t")];
    let o = koval(&["install-code", "https://example.com/p", "--ref", "main"], &env);
    let text = String::from_utf8_lossy(&o.stdout);
    for part in ["ABCD-EFGH", "10 minutes", "curl -fsS 'https://koval.example/install/p?ref=main' | sh", "https://koval.example", "that you started yourself"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let o = koval(&["install-code", "https://example.com/p", "--json"], &env);
    assert_eq!(json(&o)["code"], "ABCD-EFGH");
    let o = koval(&["install-code", "https://example.com/p"], &[("KOVAL_SERVER", srv.as_str()), ("KOVAL_TOKEN", "t"), ("KOVAL_LANG", "pl_PL.UTF-8")]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("Nie podawaj go nikomu"), "{}", String::from_utf8_lossy(&o.stdout));
    assert_eq!(koval(&["install-code", "--json"], &env).status.code(), Some(2));
}
