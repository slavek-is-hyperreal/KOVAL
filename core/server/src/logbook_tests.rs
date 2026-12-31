//! The log as the server writes it: over the real routes, into a real folder.

use super::*;
use crate::queue::JobQueue;
use crate::routes::AppState;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use koval_log::check::check;
use koval_log::read;
use koval_log::record::Record;
use std::io::Write as _;
use tower::util::ServiceExt as _;

struct World {
    app: Router,
    conn: Arc<Mutex<Connection>>,
    log: Logbook,
    dir: PathBuf,
    admin: i64,
    user: i64,
    _jobs: tokio::sync::mpsc::Receiver<crate::queue::Job>,
}

const ADMIN: &str = "koval_00112233445566aa_adminsecretadminsecretadmin00";
const USER: &str = "koval_99887766554433bb_usersecretusersecretuser00000";

fn folder(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("koval-logbook-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn config(dir: &Path) -> Config {
    let mut c = Settings::from_lookup(&|_| None).unwrap().config();
    c.dir = dir.to_path_buf();
    (c.reserve, c.free_floor) = (4096, 0);
    c
}

fn with_log(log: Logbook) -> crate::auth::AuthSettings {
    crate::auth::AuthSettings { signin: Arc::new(crate::signin::SignIn::default().logged(log)), ..Default::default() }
}

fn world(name: &str) -> World {
    let conn = crate::db::init_db(":memory:").unwrap();
    let at = crate::clock::now_stored();
    let admin = crate::auth::store_token(&conn, ADMIN, "Root", &at, true).unwrap();
    let user = crate::auth::store_token(&conn, USER, "Somebody", &at, false).unwrap();
    let dir = folder(name);
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let conn = Arc::new(Mutex::new(conn));
    let (queue, jobs) = JobQueue::new(5);
    let auth = with_log(log.clone());
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.join("artifacts"),
        rate_limit_limit: 1000,
        auth,
        streams: Default::default(),
        plans: Default::default(),
    };
    World { app: crate::router(state), conn, log, dir, admin, user, _jobs: jobs }
}

impl World {
    async fn ask(&self, method: &str, uri: &str, bearer: &str, body: &str) -> (StatusCode, axum::http::HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(uri).header(header::CONTENT_TYPE, "application/json");
        if !bearer.is_empty() {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        let mut request = request.body(Body::from(body.to_string())).unwrap();
        request.extensions_mut().insert(ConnectInfo(std::net::SocketAddr::from(([192, 0, 2, 9], 1))));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
        (parts.status, parts.headers, String::from_utf8_lossy(&body).into_owned())
    }

    /// The notes written, every chain whole, every line fitting the schema.
    #[track_caller]
    fn lines(&self) -> Vec<Record> {
        self.log.drain(&self.conn);
        lines(&self.dir)
    }
}

#[track_caller]
fn lines(dir: &Path) -> Vec<Record> {
    let report = check(dir, &[]).unwrap();
    assert!(report.is_whole(), "{:?}", report.broken);
    let mut all = Vec::new();
    for path in read::files(dir).unwrap() {
        for line in read::Lines::open(&path).unwrap() {
            let text = String::from_utf8(line.unwrap().bytes).unwrap();
            koval_log::schema::strict(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
            all.push(serde_json::from_str::<Record>(&text).unwrap());
        }
    }
    all
}

fn everything(dir: &Path) -> String {
    read::files(dir).unwrap().into_iter().map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

fn named<'a>(all: &'a [Record], event: &str) -> Vec<&'a Record> {
    all.iter().filter(|r| r.event == event).collect()
}

fn build(project: &str, git_ref: &str) -> String {
    let hardware = r#"{"cpu":{"flags":["avx2"],"cache_topology":"L1:32KB","core_count":4},"memory":{"total_bytes":8589934592,"available_bytes":4294967296,"bandwidth_mbs":12000.0},"storage":{"io_uring":false,"o_direct":true,"read_speed_mbs":450.0,"write_speed_mbs":400.0},"gpu":{"devices":[]}}"#;
    format!(r#"{{"project":{project:?},"git_ref":{git_ref:?},"hardware":{hardware}}}"#)
}

#[tokio::test]
async fn a_job_from_start_to_end() {
    let w = world("job");
    let (status, headers, body) = w.ask("POST", "/build", USER, &build("https://github.com/example/lib", "v1")).await;
    assert_eq!((status, headers.get("koval-log")), (StatusCode::ACCEPTED, None), "{body}");
    let job = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"].as_str().unwrap().to_string();
    let (status, ..) = w.ask("POST", &format!("/admin/build/{job}/cancel"), ADMIN, "").await;
    assert_eq!(status, StatusCode::OK);
    let all = w.lines();
    let created = named(&all, "job.created")[0];
    assert_eq!((created.job.as_deref(), created.person), (Some(job.as_str()), Some(w.user as u64)));
    assert_eq!(created.foreign.as_ref().unwrap()["project"], "https://github.com/example/lib");
    assert_eq!(named(&all, "job.cancelled").len(), 1, "one ending line");
    // who asked
    let asked: Vec<_> = named(&all, "access").into_iter().filter(|r| r.action.as_deref() == Some("job.cancel")).collect();
    assert_eq!((asked[0].person, asked[0].job.as_deref()), (Some(w.admin as u64), Some(job.as_str())));
    assert_eq!(named(&all, "sign.in").len(), 2, "once for each, not for every request");
    assert_eq!(named(&all, "address").len(), 2);
    assert_eq!(named(&all, "server.start").len(), 1);
    w.log.stop(&w.conn);
    assert_eq!(named(&w.lines(), "server.stop").len(), 1);
}

/// Whose things an `access` line speaks of, and of which job: by the address,
/// not by what the caller could do elsewhere.
#[tokio::test]
async fn an_access_line_tells_own_from_all_and_names_the_job() {
    let w = world("scopes");
    let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
    let job = |owner: i64| {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = w.conn.lock().unwrap();
        crate::db::insert_job(&conn, &id, owner, "p", "main", &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
        let file = w.dir.join(format!("{id}.artifact"));
        std::fs::write(&file, b"x").unwrap();
        crate::db::insert_artifact(&conn, &id, &file.to_string_lossy(), 1, "00").unwrap();
        id
    };
    let (own, foreign, missing) = (job(w.admin), job(w.user), uuid::Uuid::new_v4().to_string());
    let mut seen = std::collections::HashSet::new();
    let mut asked = async |method: &str, uri: String, who: &str| {
        let (status, ..) = w.ask(method, &uri, who, "").await;
        let mut new = w.lines();
        new.retain(|r| seen.insert(r.id.clone()) && matches!(r.event.as_str(), "access" | "download"));
        (status.as_u16(), new.iter().map(|r| serde_json::to_value(r).unwrap()).collect::<Vec<_>>())
    };
    asked("GET", "/whoami".into(), ADMIN).await;
    for (under, id, status, scope) in [("", &own, 200, "own"), ("/admin", &own, 200, "all"), ("/admin", &foreign, 200, "all"), ("", &foreign, 404, "own"), ("", &missing, 404, "own")] {
        let (got, lines) = asked("GET", format!("{under}/build/{id}/binary"), ADMIN).await;
        assert_eq!((got, lines[0]["scope"].as_str(), lines[0]["job"].as_str()), (status, Some(scope), Some(id.as_str())), "{under} {lines:?}");
        assert_eq!(lines.len(), if status == 200 { 2 } else { 1 }, "{lines:?}");
        assert!(lines.iter().all(|l| l["job"] == id.as_str()), "{lines:?}");
    }
    // Written in another way, the same job.
    let (got, lines) = asked("GET", format!("/admin/build/%{:x}{}/binary", foreign.as_bytes()[0], &foreign[1..]), ADMIN).await;
    assert_eq!((got, lines[0]["job"].as_str()), (200, Some(foreign.as_str())), "{lines:?}");
    // A foreign job and none: lines that differ in nothing but the asked id.
    let plain = |lines: Vec<serde_json::Value>, id: &str| -> Vec<serde_json::Value> {
        lines.into_iter().map(|mut l| {
            assert_eq!(l["job"], id);
            for varies in ["job", "id", "seq", "prev", "time"] {
                l.as_object_mut().unwrap().remove(varies);
            }
            l
        }).collect()
    };
    for (method, what, who) in [("GET", "binary", ADMIN), ("GET", "log", ADMIN), ("POST", "cancel", ADMIN), ("POST", "cancel", USER)] {
        let (id_foreign, id_missing) = (if who == USER { &own } else { &foreign }, &missing);
        let (a, there) = asked(method, format!("/build/{id_foreign}/{what}"), who).await;
        let (b, not) = asked(method, format!("/build/{id_missing}/{what}"), who).await;
        assert_eq!((a, b), (404, 404));
        assert_eq!(plain(there, id_foreign), plain(not, id_missing), "{method} {what}");
    }
}

/// Whatever way the code takes to end a job, the database notes it.
#[tokio::test]
async fn every_way_a_job_ends_writes_one_line() {
    let w = world("ends");
    {
        let conn = w.conn.lock().unwrap();
        let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
        for id in ["done", "failed", "revoked"] {
            crate::db::insert_job(&conn, id, w.user, "p", "main", &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
            crate::db::start_job(&conn, id, &crate::clock::now_stored()).unwrap();
        }
        crate::db::insert_artifact(&conn, "done", "/nowhere", 77, "00").unwrap();
        crate::db::finish_job(&conn, "done", "done", &crate::clock::now_stored(), None).unwrap();
        crate::db::finish_job(&conn, "failed", "failed", &crate::clock::now_stored(), Some("boom")).unwrap();
        // said again, nothing changes
        crate::db::finish_job(&conn, "failed", "failed", &crate::clock::now_stored(), Some("boom")).unwrap();
        crate::db::finish_job(&conn, "revoked", "cancelled", &crate::clock::now_stored(), Some(crate::worker::OWNER_REVOKED_MSG)).unwrap();
    }
    let all = w.lines();
    let ended: Vec<_> = named(&all, "job.ended").iter().map(|r| (r.result.clone().unwrap(), r.bytes)).collect();
    assert_eq!(ended, [("ok".to_string(), Some(77)), ("failed".to_string(), None)]);
    assert_eq!(named(&all, "job.cancelled")[0].why.as_deref(), Some("blocked"));
    assert_eq!(named(&all, "job.started").len(), 3);
}

#[tokio::test]
async fn block_restore_codes_invitations_and_break_glass() {
    let w = world("acts");
    let (status, ..) = w.ask("DELETE", &format!("/admin/tokens/{}", w.user), ADMIN, "").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    {
        let conn = w.conn.lock().unwrap();
        let now = crate::clock::unix_now();
        let made = crate::passes::make(&conn, w.admin, "https://example.org/a", "HEAD", "192.0.2.9", now).unwrap();
        crate::passes::exchange(&conn, &made.code, "https://example.org/a", "HEAD", "192.0.2.9", now).map_err(|e| e.0).unwrap();
        crate::passes::withdraw(&conn, w.admin, made.id, now).unwrap();
        let invited = crate::access_request::invite(&conn, w.admin, "for a friend", now).unwrap();
        crate::access_request::withdraw(&conn, invited.id, now).unwrap();
        crate::admin::break_glass(&conn, &w.dir, crate::clock::secs(60), crate::clock::now()).unwrap();
    }
    let all = w.lines();
    let begun = named(&all, "act.begun")[0];
    assert_eq!((begun.act.as_deref(), begun.target, begun.class.as_str()), (Some("account.block"), Some(w.user as u64), "lasting"));
    assert_eq!(named(&all, "act.done")[0].of.as_deref(), Some(begun.id.as_str()));
    for event in ["code.made", "pass.given", "code.withdrawn", "invitation.made", "invitation.withdrawn", "break_glass.made"] {
        assert_eq!(named(&all, event).len(), 1, "{event}");
    }
}

#[tokio::test]
async fn callers_without_identity_are_only_counted() {
    let w = world("unknown");
    for _ in 0..50 {
        let (status, ..) = w.ask("GET", "/jobs", "koval_guess", "").await;
        assert!(status == StatusCode::UNAUTHORIZED || status == StatusCode::TOO_MANY_REQUESTS);
    }
    w.log.stop(&w.conn);
    let all = w.lines();
    assert!(all.len() < 6, "{}", all.len());
    let counted: u64 = named(&all, "callers.unknown").iter().map(|r| r.count.unwrap()).sum();
    assert_eq!(counted, 50, "also those answered 429");
}

/// Each secret that goes through the server today, put where a stranger's
/// words go.
#[tokio::test]
async fn no_secret_reaches_the_disk() {
    use base64::Engine as _;
    let w = world("secrets");
    let hook = "wh-Secret_Value-0123456789";
    {
        let conn = w.conn.lock().unwrap();
        crate::db::insert_webhook(&conn, w.user, "https://example.org/h", hook, &crate::clock::now_stored()).unwrap();
        w.log.learn_secrets();
    }
    let (code, password) = {
        let conn = w.conn.lock().unwrap();
        let now = crate::clock::unix_now();
        let made = crate::passes::make(&conn, w.admin, "https://example.org/a", "HEAD", "-", now).unwrap();
        (made.code, crate::access_request::invite(&conn, w.admin, "", now).unwrap().code)
    };
    let pass = format!("{}0123456789abcdef0123456789abcdef", crate::passes::PASS_PREFIX);
    let jwt = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlLXZhbHVl";
    let encoded = base64::engine::general_purpose::STANDARD.encode(hook);
    let secrets = [USER, jwt, &pass, &code, &password, hook, &encoded];
    for secret in secrets {
        let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
        let conn = w.conn.lock().unwrap();
        let project = format!("https://joe:{secret}@example.org/{secret}?token={secret}");
        crate::db::insert_job(&conn, &uuid::Uuid::new_v4().to_string(), w.user, &project, secret, &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
    }
    w.log.password_wrong(Some(&format!("a {password} b")), "192.0.2.1".parse().unwrap());
    assert_eq!(named(&w.lines(), "job.created").len(), secrets.len());
    let all = everything(&w.dir);
    for secret in secrets {
        assert!(!all.contains(secret), "{secret}: {all}");
    }
}

#[tokio::test]
async fn while_the_log_is_down_rights_are_not_given_and_are_still_taken() {
    let w = world("down");
    w.log.drain(&w.conn);
    assert!(w.log.record(&Entry::default(), Event::RolesRefused {}));
    w.log.stop(&w.conn);
    // A last line that cannot be read closes its class at the next start.
    let file = read::files(&w.dir).unwrap().into_iter().find(|p| p.to_string_lossy().contains("lasting-"));
    let file = match file {
        Some(f) => f,
        None => {
            assert!(w.log.record(&Entry::default(), Event::RolesRefused {}));
            read::files(&w.dir).unwrap().into_iter().find(|p| p.to_string_lossy().contains("lasting-")).unwrap()
        }
    };
    let sound = std::fs::read(&file).unwrap();
    std::fs::write(&file, [&sound[..], b"not a line\n"].concat()).unwrap();
    let (user, dir) = (w.user, w.dir.clone());
    let conn = w.conn.clone();
    drop(w);
    let log = Logbook::open(config(&dir), &conn.lock().unwrap()).unwrap();
    assert!(!log.may_give());
    assert!(log.begun(1, Act::RightsGrant, user).is_err());
    let block = log.begun(1, Act::AccountBlock, user).unwrap();
    assert!(!log.finish(&person(1), block, true), "goes on, and it is shown");
    drop(log);
    // The way out of docs/log.md: move the line aside, start again.
    std::fs::write(dir.join("torn").join(format!("{}.{}", file.file_name().unwrap().to_string_lossy(), sound.len())), "not a line\n").unwrap();
    std::fs::write(&file, &sound).unwrap();
    let log = Logbook::open(config(&dir), &conn.lock().unwrap()).unwrap();
    assert!(log.may_give());
    assert!(!named(&lines(&dir), "recovered").is_empty());
}

#[tokio::test]
async fn while_the_log_is_down_the_routes_refuse_new_things() {
    let w = world("routes-down");
    // As if the folder could never be opened.
    let not_a_folder = w.dir.join("file");
    std::fs::write(&not_a_folder, "").unwrap();
    let log = Logbook::open(config(&not_a_folder), &w.conn.lock().unwrap()).unwrap();
    let auth = with_log(log);
    let (queue, _jobs) = JobQueue::new(5);
    let state = AppState { conn: w.conn.clone(), queue: Arc::new(queue), artifacts_dir: w.dir.join("a"), rate_limit_limit: 1000, auth, streams: Default::default(), plans: Default::default() };
    let w = World { app: crate::router(state), ..w };
    let (status, _, body) = w.ask("POST", "/build", USER, &build("https://github.com/example/lib", "v1")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("KV-L0001"), "{body}");
    let (status, ..) = w.ask("POST", &format!("/admin/tokens/{}/restore", w.user), ADMIN, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // Accepting an advisory gives a right as well, for oneself and for all; asked
    // by somebody who may.
    for path in ["/guard/exceptions", "/admin/guard/exceptions"] {
        let (status, _, body) = w.ask("POST", path, ADMIN, "{}").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {body}");
    }
    let (status, headers, _) = w.ask("DELETE", &format!("/admin/tokens/{}", w.user), ADMIN, "").await;
    assert_eq!((status, headers["koval-log"].to_str().unwrap()), (StatusCode::NO_CONTENT, "not-written"));
    let (status, ..) = w.ask("GET", "/jobs", ADMIN, "").await;
    assert_eq!(status, StatusCode::OK, "reading goes on");
}

/// Every unblocking is announced in the log first, also while somebody else
/// blocks the same account again and again.
#[tokio::test]
async fn no_account_is_restored_without_its_line() {
    let w = world("restore");
    w.conn.lock().unwrap().execute_batch(&format!(
        "UPDATE tokens SET subject = 'somebody' WHERE id = {};
         CREATE TABLE unannounced (n INTEGER);
         CREATE TRIGGER watch BEFORE UPDATE OF restored_by ON tokens
           WHEN NOT EXISTS (SELECT 1 FROM log_pending WHERE target = NEW.id AND act = 'rights.grant')
           BEGIN INSERT INTO unannounced VALUES (1); END;",
        w.user
    )).unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let others = {
        let (conn, stop, user) = (w.conn.clone(), stop.clone(), w.user);
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                conn.lock().unwrap().execute("UPDATE tokens SET is_active = 1 - is_active WHERE id = ?1", [user]).unwrap();
                std::thread::yield_now();
            }
        })
    };
    let mut wrong = Vec::new();
    for _ in 0..400 {
        let (status, _, body) = w.ask("POST", &format!("/admin/tokens/{}/restore", w.user), ADMIN, "").await;
        // 409: blocked since it was looked at.
        if !matches!(status, StatusCode::NO_CONTENT | StatusCode::CONFLICT) {
            wrong.push(body);
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    others.join().unwrap();
    assert!(wrong.is_empty(), "{wrong:?}");
    let count = |sql: &str| w.conn.lock().unwrap().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM unannounced"), 0);
    let restored = count("SELECT COUNT(*) FROM tokens WHERE restored_by IS NOT NULL");
    assert!(restored == 1 && !named(&w.lines(), "act.begun").is_empty(), "nothing was restored");
}

#[test]
fn keys_are_noticed_once() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let (dir, keys) = (folder("keys"), folder("keys-k").join("k"));
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let conn = Mutex::new(conn);
    log.keys(&conn, &keys);
    crate::provenance::generate_keys(&keys, false, &crate::clock::now_stored()).unwrap();
    log.keys(&conn, &keys);
    log.keys(&conn, &keys);
    let all = lines(&dir);
    assert_eq!(named(&all, "key.made").len(), 2, "one for each algorithm");
}

#[test]
fn settings_refuse_what_they_cannot_read() {
    let s = Settings::from_lookup(&|k| (k == "KOVAL_DB").then(|| "/data/db/koval.db".to_string())).unwrap();
    assert_eq!((s.dir, s.file_mib, s.keep_days), (PathBuf::from("/data/db/log"), 64, [730, 90, 30]));
    for (name, value) in [("KOVAL_LOG_FILE_MIB", "0"), ("KOVAL_LOG_ORDINARY_DAYS", "ever"), ("KOVAL_LOG_RESERVE_MIB", "-1")] {
        let e = Settings::from_lookup(&|k| (k == name).then(|| value.to_string())).unwrap_err();
        assert!(e.contains(name), "{e}");
    }
}

#[test]
fn every_action_of_the_table_has_its_word() {
    for name in crate::routes::table::ROUTES.iter().filter_map(|r| match r.access {
        crate::routes::table::Access::Needs(n) => Some(n),
        _ => None,
    }) {
        for (action, _) in name {
            assert!(Action::of_word(action).is_some(), "{action}");
        }
    }
}

#[test]
fn the_check_of_a_copy() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let dir = folder("check");
    let log = Logbook::open(config(&dir), &conn).unwrap();
    log.record(&Entry::default(), Event::RolesRefused {});
    let copy = folder("copy");
    for file in read::files(&dir).unwrap() {
        std::fs::copy(&file, copy.join(file.file_name().unwrap())).unwrap();
    }
    let run = |args: &[&str]| {
        let mut out = Vec::new();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = crate::admin::log_command(&args, &|_| None, &mut out);
        (code, String::from_utf8(out).unwrap())
    };
    assert_eq!(run(&["check", copy.to_str().unwrap()]).0, 0);
    assert_eq!(run(&["check", folder("empty").to_str().unwrap()]).0, 1, "nothing looked at is not fine");
    assert_eq!(run(&["check", copy.join("missing").to_str().unwrap()]).0, 1);
    assert_eq!(run(&["show"]).0, 2);
    let file = read::files(&copy).unwrap().into_iter().find(|p| p.to_string_lossy().contains("ordinary-")).unwrap();
    let text = std::fs::read_to_string(&file).unwrap().replace("server.start", "server.stopp");
    std::fs::write(&file, format!("{text}{text}")).unwrap();
    let (code, said) = run(&["check", copy.to_str().unwrap()]);
    assert_eq!(code, 1, "{said}");
}

/// A role file that gives more waits for the log; one that takes away does not.
#[test]
fn while_the_log_is_down_a_role_file_may_only_take_away() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let dir = folder("roles");
    let file = dir.join("roles.json");
    let write = |people: serde_json::Value| {
        let text = serde_json::json!({"schema": 1, "providers": [{
            "issuer": "https://id.example.org/realms/koval", "audience": "koval-api", "sign_in_algs": ["ES384"], "people": people,
            "map": [{"provider_role": "koval-admin", "koval_roles": ["koval-admin"]}],
            "clients": {"koval-cli": {"ceiling": ["koval-admin"], "protected_place": true}},
        }]});
        std::fs::write(&file, text.to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    };
    let ada = serde_json::json!([{"subject": "ada", "koval_roles": ["koval-admin"]}]);
    write(serde_json::json!([]));
    let owner = std::fs::metadata(&dir).unwrap().uid();
    let map = crate::rolefile::load(&file, owner, None).unwrap().0;
    let oidc = crate::oidc::OidcVerifier::new(crate::oidc::with_role_file(file.clone(), map, None, &|_| None));
    let conn = Mutex::new(crate::db::init_db(":memory:").unwrap());
    let not_a_folder = dir.join("file");
    std::fs::write(&not_a_folder, "").unwrap();
    let down = Logbook::open(config(&not_a_folder), &conn.lock().unwrap()).unwrap();

    write(ada.clone());
    let refused = crate::rolefile::reload_logged(&file, owner, None, &oidc, &conn, &down).unwrap_err();
    assert!(refused.contains("event log"), "{refused}");
    // In force already (put there while the log worked), then taken away.
    crate::rolefile::reload(&file, owner, None, &oidc, &conn).unwrap();
    write(serde_json::json!([]));
    let said = crate::rolefile::reload_logged(&file, owner, None, &oidc, &conn, &down).unwrap();
    assert!(said.contains("could not be written"), "{said}");
}

/// What the log adds, on a database file: `cargo test --release -p server
/// logbook_speed -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn logbook_speed() {
    let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
    let job = |conn: &Connection, id: &str| {
        let at = crate::clock::now_stored();
        crate::db::insert_job(conn, id, 1, "p", "main", &hardware, &at, "standard", None).unwrap();
        crate::db::start_job(conn, id, &at).unwrap();
        crate::db::finish_job(conn, id, "done", &at, None).unwrap();
    };
    const N: u32 = 300;
    let run = |logged: bool| {
        let dir = folder("speed");
        let conn = crate::db::init_db(dir.join("koval.db").to_str().unwrap()).unwrap();
        crate::auth::store_token(&conn, ADMIN, "Root", &crate::clock::now_stored(), true).unwrap();
        let log = if logged { Logbook::open(config(&dir.join("log")), &conn).unwrap() } else { Logbook::default() };
        let start = std::time::Instant::now();
        for i in 0..N {
            job(&conn, &format!("00000000-0000-4000-8000-{i:012}"));
        }
        let jobs = start.elapsed() / N;
        let conn = Mutex::new(conn);
        let start = std::time::Instant::now();
        log.drain(&conn);
        let drain = start.elapsed() / (3 * N);
        let start = std::time::Instant::now();
        for _ in 0..N {
            log.access(1, "job.create", Scope::Own, true, None);
            assert!(log.may_give());
        }
        let request = start.elapsed() / N;
        let start = std::time::Instant::now();
        for _ in 0..N {
            log.record(&Entry::default(), Event::RolesRefused {});
        }
        println!("speed: a line forced to disk {:?}", start.elapsed() / N);
        std::fs::remove_dir_all(dir).unwrap();
        (jobs, drain, request)
    };
    let (without, with) = (run(false), run(true));
    println!("speed: a job's three changes of state {:?} without the log, {:?} with it; a noted line written later {:?}; a request's line and gate {:?}", without.0, with.0, with.1, with.2);
}

#[tokio::test]
async fn a_blocked_account_that_comes_back_is_named() {
    use crate::oidc_tests::{auth_app, with, Idp, TestKey};
    let k = TestKey::new("k1", true);
    let idp = Idp::start(&[&k]).await;
    let dir = folder("blocked");
    let log = Logbook::open(config(&dir), &crate::db::init_db(":memory:").unwrap()).unwrap();
    let auth = crate::auth::AuthSettings { oidc: Arc::new(crate::oidc::OidcVerifier::new(idp.cfg())), ..with_log(log.clone()) };
    let (app, conn) = auth_app(auth);
    let token = k.mint(&with(&idp.claims(&["koval-build"]), "sub", serde_json::json!("sub-u")));
    let get = || async {
        let request = Request::builder().uri("/jobs").header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()).unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    };
    assert_eq!(get().await, StatusCode::OK);
    let person: i64 = conn.lock().unwrap().query_row("SELECT id FROM tokens", [], |r| r.get(0)).unwrap();
    crate::db::revoke_token(&conn.lock().unwrap(), person).unwrap();
    assert_eq!(get().await, StatusCode::UNAUTHORIZED);
    log.stop(&conn);
    let all = lines(&dir);
    let line = named(&all, "sign.refused")[0];
    assert_eq!((line.person, line.why.as_deref(), line.class.as_str()), (Some(person as u64), Some("blocked"), "refused"));
    assert!(named(&all, "callers.unknown").is_empty(), "somebody KOVAL knows is not counted as unknown");
}

#[test]
fn the_fetch_of_a_job_is_noted_with_its_commit() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let dir = folder("fetch");
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let user = crate::auth::store_token(&conn, USER, "Somebody", &crate::clock::now_stored(), false).unwrap();
    let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
    crate::db::insert_job(&conn, "j", user, "p", "main", &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
    crate::db::set_job_resolved_commit(&conn, "j", "0123456789012345678901234567890123456789").unwrap();
    let conn = Mutex::new(conn);
    log.drain(&conn);
    assert_eq!(named(&lines(&dir), "fetch").len(), 1);
}

/// Somebody's webhook secret hides nothing in other people's lines.
#[tokio::test]
async fn a_secret_of_one_person_stays_that_persons() {
    let w = world("own");
    let words = "https://github.com/someone/else-entirely-0123456789";
    {
        let conn = w.conn.lock().unwrap();
        crate::db::insert_webhook(&conn, w.admin, "https://example.org/h", words, &crate::clock::now_stored()).unwrap();
        w.log.learn_secrets();
        let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
        crate::db::insert_job(&conn, "a", w.user, words, "main", &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
    }
    let all = w.lines();
    assert_eq!(named(&all, "job.created")[0].foreign.as_ref().unwrap()["project"], words);
    let huge = "x".repeat(1 << 20);
    assert!(crate::webhook::validate_registration("https://example.org/h", &huge, 0, &Default::default()).is_err());
}

#[tokio::test]
async fn a_line_that_cannot_be_written_holds_back_no_other_class() {
    let w = world("drain");
    w.log.drain(&w.conn);
    let file = read::files(&w.dir).unwrap().into_iter().find(|p| p.to_string_lossy().contains("ordinary-")).unwrap();
    let World { conn, log, dir, app, .. } = w;
    drop(app);
    log.stop(&conn);
    drop(log);
    std::fs::OpenOptions::new().append(true).open(file).unwrap().write_all(b"not a line\n").unwrap();
    let log = Logbook::open(config(&dir), &conn.lock().unwrap()).unwrap();
    {
        let conn = conn.lock().unwrap();
        note(&conn, "cache.hit", None, None, None);
        note(&conn, "invitation.withdrawn", None, None, None);
    }
    log.drain(&conn);
    assert!(everything(&dir).contains("invitation.withdrawn"));
}

#[test]
fn an_act_that_changed_nothing_is_not_called_done() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let active = crate::auth::store_token(&conn, ADMIN, "Root", &crate::clock::now_stored(), true).unwrap();
    let dir = folder("resolve");
    let log = Logbook::open(config(&dir), &conn).unwrap();
    log.begun(active, Act::RightsGrant, active).unwrap();
    drop(log);
    // One whose change was made, with its mark, and no ending.
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let begun = log.begun(active, Act::AccountBlock, active).unwrap();
    expect(&conn, &begun).unwrap();
    crate::db::revoke_token(&conn, active).unwrap();
    drop(log);
    drop(Logbook::open(config(&dir), &conn).unwrap());
    let all = lines(&dir);
    let endings: Vec<_> = all.iter().filter(|r| r.event.starts_with("act.") && r.event != "act.begun").map(|r| (r.event.as_str(), r.act.as_deref().unwrap())).collect();
    assert_eq!(endings, [("act.not_done", "rights.grant"), ("act.done", "account.block")]);
}

#[test]
fn a_role_file_that_takes_away_is_written_on_a_nearly_full_disk() {
    let dir = folder("floor");
    let conn = crate::db::init_db(":memory:").unwrap();
    let mut c = config(&dir);
    c.free_floor = u64::MAX;
    let log = Logbook::open(c, &conn).unwrap();
    assert!(log.record(&Entry::default(), Event::RolesLoaded { sha384: None, gives: false }));
    assert!(everything(&dir).contains("roles.loaded"));
}

#[tokio::test]
async fn every_refusal_has_its_line() {
    let w = world("refusals");
    let (status, ..) = w.ask("GET", "/admin/jobs", USER, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let all = w.lines();
    let refused: Vec<_> = named(&all, "access").iter().filter(|r| r.allowed == Some(false)).map(|r| (r.action.clone().unwrap(), r.scope.clone().unwrap())).collect();
    assert_eq!(refused, [("job.read".to_string(), "all".to_string())]);
}

#[test]
fn a_break_glass_before_the_first_start_is_noted() {
    let dir = folder("early");
    let db = dir.join("koval.db");
    drop(crate::db::init_db(db.to_str().unwrap()).unwrap());
    let conn = crate::admin::open_existing(db.to_str().unwrap()).unwrap();
    crate::admin::break_glass(&conn, &dir, crate::clock::secs(60), crate::clock::now()).unwrap();
    let log = Logbook::open(config(&dir.join("log")), &conn).unwrap();
    let conn = Mutex::new(conn);
    log.drain(&conn);
    assert_eq!(named(&lines(&dir.join("log")), "break_glass.made").len(), 1);
}

#[test]
fn what_the_check_prints_is_safe_for_a_terminal() {
    let dir = folder("escape");
    std::fs::write(dir.join("x\u{1b}[31m\rbad.jsonl"), "bad\n").unwrap();
    let mut out = Vec::new();
    crate::admin::log_command(&["check".to_string(), dir.to_str().unwrap().to_string()], &|_| None, &mut out);
    assert!(!out.contains(&0x1b) && !out.contains(&b'\r'), "{}", String::from_utf8_lossy(&out));
}

#[test]
fn the_share_of_the_counts_follows_the_room() {
    let c = Settings::from_lookup(&|k| (k == "KOVAL_LOG_ADDRESS_MIB").then(|| "16".to_string())).unwrap().config();
    assert!(c.count_bytes_a_day <= (16 << 20) / 4 / 30, "{}", c.count_bytes_a_day);
}

#[tokio::test]
async fn no_job_starts_while_the_log_is_down() {
    let w = world("waiting");
    let not_a_folder = w.dir.join("file");
    std::fs::write(&not_a_folder, "").unwrap();
    let down = Logbook::open(config(&not_a_folder), &w.conn.lock().unwrap()).unwrap();
    let hardware: schema::HardwareProfile = serde_json::from_str::<schema::JobRequest>(&build("p", "main")).unwrap().hardware;
    crate::db::insert_job(&w.conn.lock().unwrap(), "j", w.user, "p", "main", &hardware, &crate::clock::now_stored(), "standard", None).unwrap();
    let (_send, receiver) = tokio::sync::mpsc::channel(1);
    let job = crate::queue::Job {
        id: "j".into(),
        token_id: w.user,
        project: "p".into(),
        git_ref: "main".into(),
        hardware,
        binary: None,
        package: None,
        target: None,
        job_type: "standard".into(),
        pgo_source_job_id: None,
        cmake_args: None,
        options: Default::default(),
    };
    crate::worker::BuildWorker::new(w.conn.clone(), receiver, w.dir.join("a")).logged(down).start(vec![job]);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(crate::db::get_job_status(&w.conn.lock().unwrap(), "j").unwrap().unwrap().status, "queued");
}

#[test]
fn webhooks_sent_just_before_the_stop_are_written_and_nothing_after_it() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let dir = folder("stop");
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let conn = Mutex::new(conn);
    let job = uuid::Uuid::new_v4().to_string();
    crate::webhook::note_sent(&job, true, 42);
    log.poll();
    log.stop(&conn);
    assert!(!log.record(&Entry::default(), Event::RolesRefused {}));
    assert!(!log.may_give());
    let all = lines(&dir);
    assert!(all.iter().any(|r| r.event == "webhook.sent" && r.job.as_deref() == Some(&job)), "{:?}", all.iter().map(|r| &r.event).collect::<Vec<_>>());
    assert_eq!(all.iter().rfind(|r| r.class == "ordinary").unwrap().event, "server.stop");
}

#[test]
fn a_start_without_a_log_keeps_the_marks_of_acts() {
    let conn = crate::db::init_db(":memory:").unwrap();
    let who = crate::auth::store_token(&conn, ADMIN, "Root", &crate::clock::now_stored(), true).unwrap();
    let dir = folder("marks");
    let log = Logbook::open(config(&dir), &conn).unwrap();
    let begun = log.begun(who, Act::AccountBlock, who).unwrap();
    expect(&conn, &begun).unwrap();
    crate::db::revoke_token(&conn, who).unwrap();
    drop(log);
    let not_a_folder = dir.join("file");
    std::fs::write(&not_a_folder, "").unwrap();
    drop(Logbook::open(config(&not_a_folder), &conn).unwrap());
    drop(Logbook::open(config(&dir), &conn).unwrap());
    let all = lines(&dir);
    assert_eq!((named(&all, "act.done").len(), named(&all, "act.not_done").len()), (1, 0));
}
