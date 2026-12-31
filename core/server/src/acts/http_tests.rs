//! `routes::acts` behind the real gate, with tokens of a real
//! (test) provider. What the gate will add with KOVAL's own factor
//! ([`Standing`]) comes from a header here.

use super::*;
use crate::oidc_tests::{with, Idp, TestKey};
use crate::routes::AppState;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::Router;
use tower::ServiceExt as _;

struct Net {
    idp: Idp,
    key: TestKey,
    app: Router,
    conn: Arc<Mutex<Connection>>,
    oidc: Arc<crate::oidc::OidcVerifier>,
    dir: std::path::PathBuf,
    _jobs: tokio::sync::mpsc::Receiver<crate::queue::Job>,
}

/// Any code that starts with "ok" is right, once.
struct Easy;

impl Factors for Easy {
    fn confirm(&self, _: &Connection, _: &Confirm, proof: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        Ok(match proof {
            Proof::Phone(code) if code.starts_with("ok") => Ok(Used { factor: Factor::Phone, id: code.to_string() }),
            _ => Err(NoProof::Wrong),
        })
    }
    fn works(&self, _: &Connection, _: i64) -> Result<bool, rusqlite::Error> {
        Ok(true)
    }
}

const GLASS: &str = "break-glass-of-the-acts";

async fn net(factors: bool) -> Net {
    net_with(factors, 1000).await
}

async fn net_with(factors: bool, limit: usize) -> Net {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let mut cfg = idp.cfg();
    cfg.allowed_clients.extend(["gui".into(), "gui2".into()]);
    let dir = std::env::temp_dir().join(format!("koval_acts_http_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = crate::db::init_db(":memory:").unwrap();
    crate::db::insert_break_glass(&conn, &crate::auth::hash_token_fast(GLASS), &crate::auth::lookup_prefix(GLASS), "t", "9999-01-01T00:00:00+00:00").unwrap();
    let mut c = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
    (c.dir, c.reserve, c.free_floor) = (dir.join("log"), 4096, 0);
    let log = Logbook::open(c, &conn).unwrap();
    let conn = Arc::new(Mutex::new(conn));
    let (queue, _jobs) = crate::queue::JobQueue::new(4);
    std::fs::create_dir(dir.join("plugin-store")).unwrap();
    let store = Arc::new(crate::plugins::tests::store_in(&dir.join("plugin-store")));
    let engine = if factors {
        let easy: Arc<dyn Factors> = Arc::new(Easy);
        Engine::new("https://koval.example", easy.clone(), accounts::all(easy))
    } else {
        Engine::without_factor("https://koval.example")
    }
    .with_acts(plugins::all(&store))
    .with_panel(Some("https://panel.example".into()));
    let oidc = Arc::new(crate::oidc::OidcVerifier::new(cfg));
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.clone(),
        rate_limit_limit: limit,
        auth: crate::auth::AuthSettings { oidc: oidc.clone(), signin: Arc::new(crate::signin::SignIn::default().logged(log).with_acts(Arc::new(engine))) },
        streams: Default::default(),
        plans: Default::default(),
    };
    let app = crate::router(state).layer(axum::middleware::from_fn(|mut r: Request, next: axum::middleware::Next| async move {
        if let Some(v) = r.headers().get("test-standing").and_then(|v| v.to_str().ok()) {
            let standing = Standing { place: v.contains("place"), part_open: v.contains("open") };
            r.extensions_mut().insert(standing);
        }
        next.run(r).await
    }));
    let app = app.layer(axum::Extension(store));
    Net { idp, key, app, conn, oidc, dir, _jobs }
}

impl Net {
    fn token(&self, sub: &str, client: &str, roles: &[&str]) -> String {
        let c = with(&with(&self.idp.claims(roles), "sub", json!(sub)), "preferred_username", json!(sub));
        self.key.mint(&with(&c, "azp", json!(client)))
    }

    fn admin(&self, client: &str) -> String {
        self.token("anna", client, &["koval-admin"])
    }

    async fn send(&self, method: &str, path: &str, token: &str, standing: &str, body: &str) -> (u16, HeaderMap, String) {
        let r = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .header("test-standing", standing)
            .body(Body::from(body.to_string()))
            .unwrap();
        let (parts, body) = self.app.clone().oneshot(r).await.unwrap().into_parts();
        let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
        (parts.status.as_u16(), parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn row(&self, sub: &str, roles: &[&str]) -> i64 {
        assert_eq!(self.send("GET", "/whoami", &self.token(sub, "koval-cli", roles), "", "").await.0, 200);
        crate::db::principal_id_for_test(&locked(&self.conn), sub)
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn json_of(body: &str) -> Value {
    serde_json::from_str(body).unwrap()
}

fn restore(object: impl std::fmt::Display) -> String {
    json!({"act": "rights.grant", "object": object.to_string()}).to_string()
}

#[test]
fn the_address_of_the_panel() {
    let of = |v: &str| panel_address(&|k| (k == "KOVAL_PANEL_URL").then(|| v.to_string()));
    assert_eq!(panel_address(&|_| None), Ok(None));
    assert_eq!(of(" "), Ok(None));
    for good in ["https://panel.example/", "https://panel.example"] {
        assert_eq!(of(good), Ok(Some("https://panel.example".into())));
    }
    for bad in ["panel.example", "http://panel.example", "https://panel.example/x", "https://panel.example/?a=b", "https://a@panel.example", "javascript:alert(1)"] {
        assert!(of(bad).is_err(), "{bad}");
    }
}

/// Byte for byte but the number and the time, headers too.
#[tokio::test]
async fn a_stolen_sign_in_learns_nothing() {
    let n = net(true).await;
    let (blocked, active) = (n.row("bob", &["koval-read"]).await, n.row("eva", &["koval-build"]).await);
    crate::db::revoke_token(&locked(&n.conn), blocked).unwrap();
    let mut seen: Vec<(u16, String, String)> = Vec::new();
    for object in [blocked, active, 999_999] {
        for client in ["koval-cli"] {
            let (status, headers, body) = n.send("POST", "/acts", &n.admin(client), "", &restore(object)).await;
            let v = json_of(&body);
            let (number, until) = (v["number"].as_str().unwrap(), v["until"].as_str().unwrap());
            assert_eq!((number.len(), until.len()), (6, 25), "{body}");
            assert_eq!(v["link"], format!("https://panel.example/?act={number}"));
            let (s2, _, status_body) = n.send("GET", &format!("/acts/{number}"), &n.admin(client), "", "").await;
            assert_eq!(s2, 200);
            seen.push((status, format!("{headers:?}{}", body.replace(number, "N").replace(until, "T")), status_body.replace(number, "N")));
        }
    }
    assert_eq!(seen[0].0, 202);
    assert!(seen.iter().all(|s| *s == seen[0]), "{seen:#?}");
}

#[tokio::test]
async fn who_may_ask() {
    let n = net(true).await;
    let ask = |t: String| { let n = &n; async move { n.send("POST", "/acts", &t, "place open", &restore(1)).await } };
    // Through any program, whatever its ceiling; the role decides.
    for client in ["koval-cli", "koval-panel", "gui"] {
        assert_eq!(ask(n.admin(client)).await.0, 202, "{client}");
    }
    for t in [n.token("r", "gui", &["koval-read"]), n.token("b", "koval-cli", &["koval-build"]), n.token("svc", "ci-bot", &["koval-admin"]), GLASS.into(), "kip_x".into()] {
        assert_eq!(ask(t).await.0, 403);
    }
    // A newer sign-in came without the role: the older token asks for nothing.
    let now = crate::clock::unix_now();
    let at = |iat: i64, roles: &[&str]| n.key.mint(&with(&with(&n.idp.claims(roles), "sub", json!("late")), "iat", json!(iat)));
    let older = at(now - 60, &["koval-admin"]);
    assert_eq!(ask(older.clone()).await.0, 202);
    assert_eq!(n.send("GET", "/whoami", &at(now - 30, &["koval-read"]), "", "").await.0, 200);
    assert_eq!(ask(older).await.0, 403);
    let noted: i64 = locked(&n.conn).query_row("SELECT COUNT(*) FROM act_people a JOIN tokens t ON t.id = a.person WHERE t.subject = 'late' AND a.admin = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(noted, 0, "nor does it count as an administrator");
    // Nothing unknown is taken.
    let admin = n.admin("gui");
    for (body, want) in [(r#"{"act":"x","object":"1"}"#, 422), (r#"{"act":"rights.grant","object":"1","return_to":"x"}"#, 422), (r#"{"act":"rights.grant","object":"1","values":{"a":1}}"#, 422), (r#"{"act":"account.block","object":"1"}"#, 422)] {
        assert_eq!(n.send("POST", "/acts", &admin, "", body).await.0, want, "{body}");
    }
}

#[tokio::test]
async fn the_whole_way_and_every_other_surface() {
    let n = net(true).await;
    let bob = n.row("bob", &["koval-read"]).await;
    crate::db::revoke_token(&locked(&n.conn), bob).unwrap();
    let (_, _, body) = n.send("POST", "/acts", &n.admin("gui"), "", &restore(bob)).await;
    let number = json_of(&body)["number"].as_str().unwrap().to_string();
    let path = |what: &str| format!("/acts/{number}/{what}");
    let active = || crate::db::principal_is_active(&locked(&n.conn), bob, crate::clock::now()).unwrap();
    let proof = |code: &str| json!({"proof": {"phone": code}}).to_string();

    // A foreign GUI, a bare sign-in, and the same through koval without a key.
    for client in ["gui", "koval-cli", "koval-panel"] {
        let t = n.admin(client);
        assert_eq!(n.send("GET", "/acts", &t, "", "").await.0, 403);
        for what in ["show", "refuse", "disown"] {
            let (status, _, body) = n.send("POST", &path(what), &t, "", &proof("ok-1")).await;
            assert_eq!((status, json_of(&body)["reason"].as_str()), (403, Some("place")), "{client} {what}");
        }
        let yes = json!({"snapshot": "x", "word": "x", "proof": {"phone": "ok-2"}}).to_string();
        assert_eq!(n.send("POST", &path("approve"), &t, "", &yes).await.0, 403);
    }
    // A foreign GUI has no such right even when it could prove itself.
    let (status, _, body) = n.send("POST", &path("show"), &n.admin("gui"), "place open", "{}").await;
    assert_eq!((status, json_of(&body)["reason"].as_str()), (403, Some("right")));
    // The panel with a stolen sign-in: the list, and no more.
    let panel = n.admin("koval-panel");
    let (status, _, list) = n.send("GET", "/acts", &panel, "place", "").await;
    assert_eq!((status, json_of(&list)["acts"][0]["number"].as_str()), (200, Some(number.as_str())));
    assert!(!list.contains("bob") && !list.contains("object"), "{list}");
    assert_eq!(json_of(&n.send("POST", &path("show"), &panel, "place", "{}").await.2)["reason"], "no_factor");

    let (status, headers, body) = n.send("POST", &path("show"), &panel, "place open", "{}").await;
    let in_panel = json_of(&body);
    assert_eq!((status, headers["cache-control"].to_str().unwrap()), (200, "no-store"));
    let in_koval = json_of(&n.send("POST", &path("show"), &n.admin("koval-cli"), "place", &proof("ok-3")).await.2);
    for field in ["snapshot", "word", "text", "number", "address"] {
        assert_eq!(in_panel[field], in_koval[field], "{field}");
    }
    assert!(in_koval["text"]["en"].as_str().unwrap().contains("\"bob\"") && in_koval["text"]["pl"].as_str().unwrap().contains("zablokowane"));
    let yes = |word: &str, code: &str| json!({"snapshot": in_koval["snapshot"], "word": word, "proof": {"phone": code}}).to_string();
    let word = in_koval["word"].as_str().unwrap();
    let koval = n.admin("koval-cli");
    for (body, status, reason) in [(yes(word, "ok-3"), 403, "wrong_proof"), (yes(word, "no"), 403, "wrong_proof"), (yes("y", "ok-4"), 422, "word")] {
        let (s, _, b) = n.send("POST", &path("approve"), &koval, "place open", &body).await;
        assert_eq!((s, json_of(&b)["reason"].as_str()), (status, Some(reason)));
    }
    assert!(!active());
    assert_eq!(n.send("POST", &path("approve"), &koval, "place", &yes(word, "ok-5")).await.0, 200);
    assert!(active());
    let (s, _, b) = n.send("GET", &format!("/acts/{number}"), &n.admin("gui"), "", "").await;
    assert_eq!((s, json_of(&b)["status"].as_str()), (200, Some("approved")));
    let (s, h, _) = n.send("GET", &format!("/acts/{number}"), &n.admin("gui"), "", "").await;
    assert_eq!((s, h["retry-after"].to_str().unwrap()), (429, "2"));
    assert_eq!(n.send("POST", &path("approve"), &koval, "place", &yes(word, "ok-6")).await.0, 409);

    // Foreign, through another program, and a number that never was.
    let mut never = Vec::new();
    for (t, p) in [(n.admin("gui2"), number.as_str()), (n.token("eva", "gui", &["koval-admin"]), &number), (n.admin("gui"), "abc")] {
        let (s, h, b) = n.send("GET", &format!("/acts/{p}"), &t, "", "").await;
        never.push(format!("{s} {h:?} {b}"));
    }
    assert!(never[0].starts_with("404") && never.iter().all(|x| *x == never[0]), "{never:?}");
}

/// Roles that stand in the role file, as at every provider without roles of
/// its own, are in no token. The text has to name them all the same.
#[tokio::test]
async fn the_text_names_the_rights_that_the_role_file_gives() {
    let n = net(true).await;
    let file = json!({
        "schema": 1,
        "providers": [{
            "issuer": n.idp.issuer, "audience": "koval-api",
            "map": [{"provider_role": "koval-admin", "koval_roles": ["koval-admin"]}, {"provider_role": "koval-read", "koval_roles": ["koval-read"]}],
            "people": [{"subject": "bob", "koval_roles": ["koval-build"]}, {"subject": "eva", "koval_roles": ["koval-admin"]}],
            "clients": {"koval-cli": {"ceiling": ["koval-admin"], "protected_place": true}},
        }],
    });
    let checks = crate::rolemap::Checks { env_issuer: None, allow_no_admin: true, plugins: &Default::default() };
    n.oidc.set_map(crate::rolemap::read(file.to_string().as_bytes()).unwrap().check(&checks).unwrap());
    let anna = n.admin("koval-cli");
    for (sub, right, admin) in [("bob", "job.create:own", false), ("eva", "job.cancel:all", true)] {
        let id = n.row(sub, &["koval-read"]).await;
        crate::db::revoke_token(&locked(&n.conn), id).unwrap();
        let number = json_of(&n.send("POST", "/acts", &anna, "", &restore(id)).await.2)["number"].as_str().unwrap().to_string();
        let (_, _, body) = n.send("POST", &format!("/acts/{number}/show"), &anna, "place open", "{}").await;
        let v = json_of(&body);
        for lang in ["en", "pl"] {
            let text = v["text"][lang].as_str().unwrap_or_else(|| panic!("{body}"));
            assert!(text.contains(right) && text.contains("job.read:"), "{sub}: {text}");
            assert_eq!(text.contains("ADMINISTRATOR"), admin, "{sub}: {text}");
        }
    }
}

/// A body that is refused is not repeated in the answer.
#[tokio::test]
async fn a_broken_body_does_not_come_back() {
    let n = net(true).await;
    for body in [r#"{"proof":{"phone":123456}}"#, r#"{"snapshot":"x","word":"x","proof":{"phone":"ok"},"secrets":{"a":987654}}"#] {
        let (status, _, answer) = n.send("POST", "/acts/123456/approve", &n.admin("koval-cli"), "place", body).await;
        assert_eq!(status, 422);
        assert!(!answer.contains("123456") && !answer.contains("987654"), "{answer}");
    }
}

/// As the server would be with these rows today: no factor, nobody's standing.
#[tokio::test]
async fn without_the_factor_the_server_refuses_every_act() {
    let n = net(false).await;
    let bob = n.row("bob", &["koval-read"]).await;
    crate::db::revoke_token(&locked(&n.conn), bob).unwrap();
    let koval = n.admin("koval-cli");
    let number = json_of(&n.send("POST", "/acts", &koval, "", &restore(bob)).await.2)["number"].as_str().unwrap().to_string();
    let yes = json!({"snapshot": "x", "word": "x", "proof": {"phone": "ok-1"}}).to_string();
    for (standing, reason) in [("", "place"), ("place open", "no_factor")] {
        let (s, _, b) = n.send("POST", &format!("/acts/{number}/approve"), &koval, standing, &yes).await;
        assert_eq!((s, json_of(&b)["reason"].as_str()), (403, Some(reason)));
    }
    assert!(!crate::db::principal_is_active(&locked(&n.conn), bob, crate::clock::now()).unwrap());
}

/// Every refusal has one line in the event log, and it says what was refused.
#[tokio::test]
async fn a_refusal_is_one_true_line_in_the_log() {
    let n = net(true).await;
    let lines = || -> Vec<koval_log::record::Record> {
        let mut all = Vec::new();
        for path in koval_log::read::files(&n.dir.join("log")).unwrap() {
            for line in koval_log::read::Lines::open(&path).unwrap() {
                let text = String::from_utf8(line.unwrap().bytes).unwrap();
                koval_log::schema::strict(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
                all.push(serde_json::from_str::<koval_log::record::Record>(&text).unwrap());
            }
        }
        all.retain(|r| r.result.as_deref() == Some("refused"));
        all
    };
    let (panel, gui) = (n.admin("koval-panel"), n.admin("gui"));
    let number = json_of(&n.send("POST", "/acts", &gui, "", &restore(5)).await.2)["number"].as_str().unwrap().to_string();
    let path = |what: &str| format!("/acts/{number}/{what}");
    let yes = json!({"snapshot": "x", "word": "x", "proof": {"phone": "bad"}}).to_string();
    let (show, approve, disown) = (path("show"), path("approve"), path("disown"));
    let builder = n.token("b", "gui", &["koval-build"]);
    let ask = restore(5);
    // Event, act or action, why.
    let cases = [
        ("/acts", builder.as_str(), "", ask.as_str(), "access", "rights.grant", None),
        (show.as_str(), gui.as_str(), "", "{}", "act.denied", "rights.grant", Some("no_permission")),
        (show.as_str(), gui.as_str(), "place open", "{}", "access", "rights.grant", None),
        (show.as_str(), panel.as_str(), "place", "{}", "act.denied", "rights.grant", Some("no_factor")),
        (approve.as_str(), panel.as_str(), "place", yes.as_str(), "act.denied", "rights.grant", Some("wrong_proof")),
        (disown.as_str(), panel.as_str(), "place", r#"{"proof":{"phone":"bad"}}"#, "act.denied", "rights.grant", Some("wrong_proof")),
    ];
    let mut before = lines().len();
    for (path, token, standing, body, event, what, why) in cases {
        assert_eq!(n.send("POST", path, token, standing, body).await.0, 403, "{path}");
        let all = lines();
        assert_eq!(all.len(), before + 1, "{path} {standing}: {:#?}", all.iter().skip(before).collect::<Vec<_>>());
        before = all.len();
        let r = all.iter().max_by_key(|r| (r.class == "refused", r.seq)).unwrap();
        assert_eq!((r.event.as_str(), r.act.as_deref().or(r.action.as_deref()), r.why.as_deref()), (event, Some(what), why), "{path} {standing}");
    }
    // And the program that the person did not know.
    assert_eq!(n.send("POST", &disown, &panel, "place open", "{}").await.0, 200);
    let (status, _, body) = n.send("POST", "/acts", &gui, "", &ask).await;
    assert_eq!((status, json_of(&body)["reason"].as_str()), (403, Some("stopped")));
    let all = lines();
    let r = all.iter().max_by_key(|r| (r.class == "refused", r.seq)).unwrap();
    assert_eq!((all.len(), r.event.as_str(), r.why.as_deref()), (before + 1, "act.denied", Some("blocked")));
}

/// A program that floods, also one the person has stopped, takes the room of
/// no other program, and nobody takes the room of a proven one.
#[tokio::test]
async fn a_flood_of_one_program_leaves_the_others_their_room() {
    let n = net_with(true, 5).await;
    let (gui, koval) = (n.admin("gui"), n.admin("koval-cli"));
    let flood = |t: String| { let n = &n; async move {
        let mut last = 0;
        for _ in 0..12 {
            last = n.send("GET", "/whoami", &t, "", "").await.0;
        }
        last
    } };
    assert_eq!(flood(gui).await, 429);
    assert_eq!(n.send("GET", "/whoami", &koval, "", "").await.0, 200);
    assert_eq!(flood(koval.clone()).await, 429, "one that only calls itself koval has a limit too");
    assert_eq!(n.send("GET", "/acts", &koval, "place open", "").await.0, 200);
    assert_eq!(n.send("GET", "/acts", &n.admin("koval-panel"), "place", "").await.0, 200);
    // And the proven one is limited as well.
    for _ in 0..12 {
        n.send("GET", "/acts", &koval, "place", "").await;
    }
    assert_eq!(n.send("GET", "/acts", &koval, "place", "").await.0, 429);
}

/// Whoever is blocked cannot make the text about them harmless.
#[tokio::test]
async fn a_blocked_account_does_not_take_its_warning_away() {
    let n = net(true).await;
    let now = crate::clock::unix_now();
    let at = |iat: i64, roles: &[&str]| n.key.mint(&with(&with(&n.idp.claims(roles), "sub", json!("mallory")), "iat", json!(iat)));
    assert_eq!(n.send("GET", "/whoami", &at(now - 60, &["koval-admin"]), "", "").await.0, 200);
    let id = crate::db::principal_id_for_test(&locked(&n.conn), "mallory");
    crate::db::revoke_token(&locked(&n.conn), id).unwrap();
    let anna = n.admin("koval-cli");
    for roles in [&["koval-read"][..], &[]] {
        for path in ["/whoami", "/access/request"] {
            n.send("GET", path, &at(now - 10, roles), "", "").await;
        }
        let number = json_of(&n.send("POST", "/acts", &anna, "", &restore(id)).await.2)["number"].as_str().unwrap().to_string();
        let text = json_of(&n.send("POST", &format!("/acts/{number}/show"), &anna, "place open", "{}").await.2)["text"]["en"].as_str().unwrap().to_string();
        assert!(text.contains("ADMINISTRATOR") && text.contains("account.block:all"), "{roles:?}: {text}");
    }
}

/// A provider that does not say when a token was issued.
#[tokio::test]
async fn an_administrator_counts_without_a_time_of_issue() {
    let n = net(true).await;
    let mut claims = with(&n.idp.claims(&["koval-admin"]), "sub", json!("timeless"));
    claims.as_object_mut().unwrap().remove("iat");
    assert_eq!(n.send("GET", "/whoami", &n.key.mint(&claims), "", "").await.0, 200);
    let conn = locked(&n.conn);
    let id = crate::db::principal_id_for_test(&conn, "timeless");
    assert!(accounts::is_administrator(&conn, &Easy, id).unwrap());
}

#[tokio::test]
async fn every_answer_about_acts_is_private_and_repeats_nothing() {
    let n = net(true).await;
    let anna = n.admin("gui");
    let (status, headers, body) = n.send("POST", "/acts", &anna, "", r#"{"act":123456,"object":"1"}"#).await;
    assert_eq!((status, json_of(&body)["reason"].as_str()), (422, Some("body")), "{body}");
    assert_eq!(headers.get("cache-control").map(|v| v.to_str().unwrap()), Some("no-store"));
    assert!(!body.contains("123456"), "{body}");
    // "I did not ask for this" says whether the program is stopped now.
    for (standing, stopped) in [("place", false), ("", true)] {
        let number = json_of(&n.send("POST", "/acts", &n.admin("koval-cli"), standing, &restore(5)).await.2)["number"].as_str().unwrap().to_string();
        let (_, _, body) = n.send("POST", &format!("/acts/{number}/disown"), &n.admin("koval-panel"), "place open", "{}").await;
        assert_eq!(json_of(&body)["stopped"], json!(stopped), "{body}");
    }
}

/// Asks, reads the text and approves, as the proven koval does. The text is
/// given to `between`, which may change something before the yes.
async fn carry(n: &Net, act: &str, object: &str, values: Value, between: impl AsyncFnOnce(&Value)) -> (u16, Value) {
    static CODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let proof = || json!({"phone": format!("ok-plugin-{}", CODE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))});
    let koval = n.admin("koval-cli");
    let (status, _, body) = n.send("POST", "/acts", &koval, "place", &json!({"act": act, "object": object, "values": values}).to_string()).await;
    if status != 202 {
        return (status, json_of(&body));
    }
    let number = json_of(&body)["number"].as_str().unwrap().to_string();
    let (status, _, body) = n.send("POST", &format!("/acts/{number}/show"), &koval, "place", &json!({"proof": proof()}).to_string()).await;
    let shown = json_of(&body);
    if status != 200 {
        return (status, shown);
    }
    assert_ne!(shown["text"]["en"], shown["text"]["pl"]);
    between(&shown).await;
    let yes = json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": proof()}).to_string();
    let (status, _, body) = n.send("POST", &format!("/acts/{number}/approve"), &koval, "place", &yes).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

async fn nothing(_: &Value) {}

impl Net {
    async fn import(&self, version: &str) -> String {
        let (package, digest) = crate::plugins::tests::real_package("doctor", version);
        let name = format!("doctor-{version}.kovalplugin");
        std::fs::write(self.dir.join("plugin-store/import").join(&name), package).unwrap();
        let (status, _, body) = self.send("POST", "/admin/plugins/import", &self.admin("koval-cli"), "", &json!({"file": name}).to_string()).await;
        assert_eq!((status, json_of(&body)["digest"].as_str()), (201, Some(digest.as_str())), "{body}");
        digest
    }

    fn state(&self, digest: &str) -> String {
        locked(&self.conn).query_row("SELECT state FROM plugins WHERE digest = ?1", [digest], |r| r.get(0)).unwrap()
    }

    async fn enabled(&self) -> Vec<String> {
        let (_, _, body) = self.send("GET", "/plugins", &self.admin("koval-cli"), "", "").await;
        json_of(&body)["plugins"].as_array().unwrap().iter().map(|p| p["version"].as_str().unwrap().to_string()).collect()
    }
}

#[tokio::test]
async fn a_plugin_from_its_publisher_to_its_removal() {
    use crate::plugins::tests::publisher_file;
    let n = net(true).await;
    let anna = n.row("anna", &["koval-admin"]).await;
    // Without a publisher nothing comes in.
    let (package, _) = crate::plugins::tests::real_package("doctor", "0.1.0");
    std::fs::write(n.dir.join("plugin-store/import/doctor-0.1.0.kovalplugin"), package).unwrap();
    assert_eq!(n.send("POST", "/admin/plugins/import", &n.admin("koval-cli"), "", r#"{"file":"doctor-0.1.0.kovalplugin"}"#).await.0, 422);
    let add = json!({"do": "add_publisher", "file": publisher_file(1, "active")});
    assert_eq!(carry(&n, "plugin.authorize", "koval-project", add, nothing).await.0, 200);

    let one = n.import("0.1.0").await;
    let waits = || -> Vec<String> { locked(&n.conn).prepare("SELECT what FROM notice_inbox WHERE kind = 'plugin'").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap() };
    assert_eq!(waits(), ["doctor 0.1.0"]);
    let consent = json!({"do": "plugin", "grants": {"doctor.report.read": ["koval-read"]}});
    let (status, _) = carry(&n, "plugin.authorize", &one, consent.clone(), async |shown| {
        assert!(shown["word"].as_str().unwrap().starts_with("doctor 0.1.0 "), "{shown}");
        for (lang, says) in [("en", "Authorize the plugin doctor 0.1.0"), ("pl", "Dopuść wtyczkę doctor 0.1.0")] {
            let text = shown["text"][lang].as_str().unwrap();
            assert!(text.contains(says) && text.contains(&one) && text.contains("artifact.read"), "{text}");
        }
        assert_eq!(n.state(&one), "waiting", "nothing has happened yet");
        assert!(n.enabled().await.is_empty());
    })
    .await;
    assert_eq!((status, n.state(&one)), (200, "enabled".into()));
    assert_eq!(n.enabled().await, ["0.1.0"]);

    let policy = |scanners: Value| json!({"policy": {"scanners": scanners}});
    assert_eq!(carry(&n, "policy.write", "policy", policy(json!(["doctor"])), nothing).await.0, 200);
    assert_eq!(crate::plugins::tables::policy(&locked(&n.conn)).unwrap().scanners, ["doctor"]);
    let (status, no) = carry(&n, "plugin.remove", &one, json!({"do": "remove"}), nothing).await;
    assert_eq!((status, &no["reason"]), (409, &json!("impossible")), "the policy needs it: {no}");
    assert_eq!(carry(&n, "policy.write", "policy", policy(json!([])), nothing).await.0, 200);

    // A block stops the running job in the same step.
    let job = uuid::Uuid::new_v4().to_string();
    {
        let conn = locked(&n.conn);
        conn.execute("INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES (?1, ?2, 'p', 'r', '{}', 'building', '')", params![job, anna]).unwrap();
        conn.execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [&job, &one]).unwrap();
    }
    let (status, _) = carry(&n, "plugin.remove", &one, json!({"do": "block", "reason": "stolen key"}), async |shown| {
        assert!(shown["text"]["en"].as_str().unwrap().contains("Builds that stop now: 1"), "{shown}");
    })
    .await;
    let ended: String = locked(&n.conn).query_row("SELECT status FROM jobs WHERE id = ?1", [&job], |r| r.get(0)).unwrap();
    assert_eq!((status, n.state(&one).as_str(), ended.as_str()), (200, "blocked", "cancelled"));

    // The files go after the commit, by the engine's own last step.
    let files = n.dir.join("plugin-store/store").join(&one[7..]);
    assert!(files.exists());
    assert_eq!(carry(&n, "plugin.remove", &one, json!({"do": "remove"}), nothing).await.0, 200);
    assert_eq!((n.state(&one).as_str(), files.exists()), ("removed", false));
    let left: i64 = locked(&n.conn).query_row("SELECT COUNT(*) FROM act_work", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);

    assert_eq!(carry(&n, "plugin.remove", "koval-project", json!({"do": "revoke_publisher"}), nothing).await.0, 200);
    let log: String = std::fs::read_dir(n.dir.join("log")).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
    let begun: Vec<Value> = log.lines().filter(|l| l.contains(r#""event":"act.begun""#)).map(json_of).collect();
    assert_eq!(begun.len(), 7, "{begun:?}");
    assert_eq!(begun.iter().filter(|r| r["digest"] == json!(one) && r["plugin"] == "doctor").count(), 3);
    assert_eq!(log.matches(r#""event":"act.done""#).count(), 7);
}

/// What was shown is what is done, or nothing.
#[tokio::test]
async fn a_consent_holds_only_for_what_was_shown() {
    use crate::plugins::tests::publisher_file;
    let n = net(true).await;
    let add = json!({"do": "add_publisher", "file": publisher_file(1, "active")});
    assert_eq!(carry(&n, "plugin.authorize", "koval-project", add, nothing).await.0, 200);
    let (one, two) = (n.import("0.1.0").await, n.import("0.1.1").await);
    let consent = || json!({"do": "plugin", "grants": {}});
    assert_eq!(carry(&n, "plugin.authorize", &one, consent(), nothing).await.0, 200);
    // The version in use is switched off between text and yes.
    let (status, no) = carry(&n, "plugin.authorize", &two, consent(), async |_| {
        assert_eq!(n.send("POST", &format!("/admin/plugins/{one}/disable"), &n.admin("koval-cli"), "", "").await.0, 204);
    })
    .await;
    assert_eq!((status, &no["reason"], n.state(&two)), (409, &json!("changed"), "waiting".into()), "{no}");
    // Its key is retired between text and yes.
    let (status, no) = carry(&n, "plugin.authorize", &two, consent(), async |_| {
        let retire = json!({"do": "replace_publisher", "file": publisher_file(2, "retired")});
        assert_eq!(carry_plain(&n, "koval-project", retire).await, 200);
    })
    .await;
    assert_eq!((status, &no["reason"], n.state(&two)), (409, &json!("impossible"), "waiting".into()), "{no}");
}

/// `carry` inside `carry`: a future may not hold itself.
fn carry_plain<'a>(n: &'a Net, object: &'a str, values: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = u16> + 'a>> {
    Box::pin(async move { carry(n, "plugin.authorize", object, values, nothing).await.0 })
}

#[tokio::test]
async fn asking_about_plugins_tells_nothing_and_does_nothing() {
    let n = net(false).await;
    let sample = crate::plugins::tests::sample(&locked(&n.conn), crate::plugins::State::Waiting);
    let missing = format!("sha384:{}", "0".repeat(96));
    let koval = n.admin("koval-cli");
    let mut seen = Vec::new();
    for object in [&sample, &missing] {
        let ask = json!({"act": "plugin.authorize", "object": object, "values": {"do": "plugin", "grants": {}}}).to_string();
        let (status, _, body) = n.send("POST", "/acts", &koval, "", &ask).await;
        let mut v = json_of(&body);
        let number = v["number"].as_str().unwrap().to_string();
        v["until"] = Value::Null;
        seen.push((status, v.to_string().replace(&number, "N")));
        // Without KOVAL's own factor nobody sees the text.
        let (status, _, body) = n.send("POST", &format!("/acts/{number}/show"), &koval, "place", r#"{"proof":{"phone":"123456"}}"#).await;
        assert_eq!((status, &json_of(&body)["reason"]), (403, &json!("no_factor")));
    }
    assert_eq!((seen[0].0, &seen[0]), (202, &seen[1]));
    assert_eq!(n.state(&sample), "waiting");
    for (act, object, values) in [
        ("plugin.authorize", sample.as_str(), json!({"do": "plugin"})),
        ("plugin.remove", &sample, json!({"do": "block", "reason": ""})),
        ("plugin.remove", "../x", json!({"do": "remove"})),
        ("policy.write", "policy", json!({"policy": {"more": 1}})),
    ] {
        let (status, no) = carry(&n, act, object, values, nothing).await;
        assert_eq!(status, 422, "{act}");
        assert!(no["text"]["en"] != no["text"]["pl"], "{no}");
    }
}

/// Of a blocked account nothing is known here: its own sign-ins do not change
/// that into something harmless.
#[tokio::test]
async fn what_is_not_known_of_a_blocked_account_stays_unknown() {
    let n = net(true).await;
    let id = n.row("mallory", &["koval-read"]).await;
    {
        let conn = locked(&n.conn);
        crate::db::revoke_token(&conn, id).unwrap();
        conn.execute("DELETE FROM act_people WHERE person = ?1", [id]).unwrap();
    }
    let anna = n.admin("koval-cli");
    for roles in [&[][..], &["koval-read"]] {
        for path in ["/whoami", "/access/request"] {
            n.send("GET", path, &n.token("mallory", "koval-cli", roles), "", "").await;
        }
        let number = json_of(&n.send("POST", "/acts", &anna, "", &restore(id)).await.2)["number"].as_str().unwrap().to_string();
        let (_, _, body) = n.send("POST", &format!("/acts/{number}/show"), &anna, "place open", "{}").await;
        assert!(json_of(&body)["text"]["en"].as_str().unwrap().contains("NOT KNOWN"), "{roles:?}: {body}");
    }
}
