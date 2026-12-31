//! A server with a role file: providers that sign with RS256 or ES384, tokens
//! in the shapes of Google's and Microsoft's documentation, a file that changes
//! while the server runs, and requests for access. Every name and number here
//! is made up. Sources of the shapes: `rolemap/tests.rs`.

use crate::auth::{self, AuthError, AuthSettings};
use crate::db;
use crate::oidc::*;
use crate::oidc_tests::{auth_app, check, with, Idp, TestKey};
use crate::rolefile;
use crate::rolemap::{RoleMap, Scope};
use axum::body::Body;
use axum::http::{header, HeaderMap, Request};
use axum::Router;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

const GOOGLE: &str = "https://accounts.google.com";
const CLI: &str = "000000000000-cli.apps.googleusercontent.com";
const PANEL: &str = "000000000000-panel.apps.googleusercontent.com";
const TENANT: &str = "11111111-2222-3333-4444-555555555555";
const API: &str = "99999999-aaaa-bbbb-cccc-000000000001";

/// A role file in a folder of its own, written as root would.
struct File {
    dir: PathBuf,
    path: PathBuf,
}

impl File {
    fn new(content: &Value) -> File {
        let dir = std::env::temp_dir().join(format!("koval_roles_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = File { path: dir.join("roles.json"), dir };
        f.write(content);
        f
    }
    fn write(&self, content: &Value) {
        self.write_text(&serde_json::to_string_pretty(content).unwrap());
    }
    fn write_text(&self, text: &str) {
        std::fs::remove_file(&self.path).ok();
        std::fs::write(&self.path, text).unwrap();
        self.mode(0o640);
    }
    fn mode(&self, mode: u32) {
        std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    /// Whose files the tests write: here in the place of root.
    fn owner(&self) -> u32 {
        std::fs::metadata(&self.dir).unwrap().uid()
    }
    fn map(&self) -> RoleMap {
        rolefile::load(&self.path, self.owner(), None).unwrap().0
    }
    fn verifier(&self) -> OidcVerifier {
        OidcVerifier::new(self.config())
    }
    fn config(&self) -> OidcConfig {
        with_role_file(self.path.clone(), self.map(), Some("https://builds.example.org".into()), &|_| None)
    }
    fn reload(&self, oidc: &OidcVerifier, conn: &Mutex<Connection>) -> Result<String, String> {
        rolefile::reload(&self.path, self.owner(), None, oidc, conn)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn person(subject: &str, roles: &[&str]) -> Value {
    json!({"subject": subject, "koval_roles": roles})
}

fn google(people: Value) -> Value {
    json!({
        "schema": 1,
        "roles": {"auditor": {"allow": ["self.read", "job.read:all", "audit.read"]}},
        "providers": [{
            "issuer": GOOGLE, "sign_in_algs": ["RS256"], "token": "id", "people": people,
            "clients": {
                "koval-cli": {"id": CLI, "ceiling": ["koval-admin"], "protected_place": true},
                "koval-panel": {"id": PANEL, "ceiling": ["koval-admin"], "protected_place": true},
            },
        }],
    })
}

/// An ID token as in Google's documentation ("An ID token's payload").
fn google_claims(client: &str, sub: &str) -> Value {
    let now = crate::clock::unix_now();
    json!({
        "iss": GOOGLE, "azp": client, "aud": client, "sub": sub, "at_hash": "HK6E_P6Dh8Y93mRNtsDB1Q", "hd": "example.com",
        "email": "jsmith@example.com", "email_verified": true, "iat": now, "exp": now + 3600, "nonce": "0394852-3190485-2490358",
        "name": "J. Smith", "picture": "https://example.com/p.png",
    })
}

fn microsoft() -> Value {
    json!({"schema": 1, "providers": [{
        "issuer": format!("https://login.microsoftonline.com/{TENANT}/v2.0"), "audience": API, "sign_in_algs": ["RS256"],
        "roles_at": ["roles"], "client_at": ["azp"], "subject_at": ["oid"],
        "map": [{"provider_role": "Koval.Admin", "koval_roles": ["koval-admin"]}, {"provider_role": "Koval.Build", "koval_roles": ["koval-build"]}],
        "clients": {"koval-cli": {"id": "c-cli", "ceiling": ["koval-admin"], "protected_place": true}},
        "services": [{"client": "c-ci", "subject": "o-ci"}],
    }]})
}

/// An access token of version 2 as in Microsoft's reference of its claims.
fn microsoft_claims(oid: &str, roles: &[&str]) -> Value {
    let now = crate::clock::unix_now();
    json!({
        "aud": API, "iss": format!("https://login.microsoftonline.com/{TENANT}/v2.0"), "iat": now, "nbf": now, "exp": now + 4000,
        "aio": "x", "azp": "c-cli", "azpacr": "0", "name": "Made Up", "oid": oid, "preferred_username": "made.up@example.com",
        "rh": "x", "roles": roles, "scp": "builds", "sub": format!("pairwise-{oid}"), "tid": TENANT, "uti": "x", "ver": "2.0",
    })
}

/// A provider in Keycloak's shape on this machine.
fn local(issuer: &str, alg: &str, people: Value) -> Value {
    let map = ["koval-read", "koval-build", "koval-admin"].map(|r| json!({"provider_role": r, "koval_roles": [r]}));
    json!({
        "schema": 1,
        "roles": {"auditor": {"allow": ["audit.read"]}},
        "providers": [{
            "issuer": issuer, "audience": "koval-api", "sign_in_algs": [alg], "people": people,
            "map": map,
            "clients": {
                "koval-cli": {"ceiling": ["koval-admin"], "protected_place": true},
                "gui": {},
            },
            "services": [
                {"client": "ci", "subject": "s-ci"},
                {"client": "ops", "subject": "s-ops", "ceiling": ["koval-admin"]},
            ],
        }],
    })
}

fn settings(oidc: OidcVerifier) -> AuthSettings {
    AuthSettings { oidc: Arc::new(oidc), signin: Default::default() }
}

struct Answer {
    status: u16,
    headers: HeaderMap,
    body: Value,
}

async fn ask(app: &Router, method: &str, uri: &str, token: &str, body: Value) -> Answer {
    let r = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let a = app.clone().oneshot(r.body(body).unwrap()).await.unwrap();
    let (status, headers) = (a.status().as_u16(), a.headers().clone());
    let bytes = axum::body::to_bytes(a.into_body(), 1 << 20).await.unwrap();
    Answer { status, headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
}

async fn get(app: &Router, uri: &str, token: &str) -> Answer {
    ask(app, "GET", uri, token, Value::Null).await
}

fn count(conn: &Mutex<Connection>, sql: &str) -> i64 {
    conn.lock().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

const ROWS: &str = "SELECT COUNT(*) FROM tokens";
const OPEN_INVITATIONS: &str = "SELECT COUNT(*) FROM access_invitations WHERE used_at IS NULL AND ended_at IS NULL";
const OPEN_CODES: &str = "SELECT COUNT(*) FROM install_grants WHERE ended_at IS NULL";

// ---- signatures -------------------------------------------------------------

#[tokio::test]
async fn google_signs_with_rs256_and_people_have_the_roles_of_the_file() {
    let file = File::new(&google(json!([person("1001", &["koval-admin"]), person("1002", &["koval-build", "auditor"])])));
    let key = TestKey::rsa("g1", 2048);
    let v = file.verifier();
    v.give_keys(&[key.jwk()]);
    let token = |client: &str, sub: &str| key.mint(&google_claims(client, sub));
    let admin = v.read(&token(CLI, "1001")).unwrap();
    assert!(admin.decision.allows("account.block", Scope::All));
    assert_eq!((admin.decision.issuer(), admin.decision.subject(), admin.shown_name.as_str()), (GOOGLE, "1001", "jsmith@example.com"));
    // Two roles add up, also through the panel.
    let two = v.read(&token(PANEL, "1002")).unwrap().decision;
    assert!(two.allows("job.create", Scope::Own) && two.allows("job.read", Scope::All) && two.allows("audit.read", Scope::All));
    assert!(!two.allows("account.block", Scope::All));
    // Anybody has an account at Google; the e-mail address of an administrator gives nothing.
    let stranger = v.read(&token(CLI, "6666")).unwrap();
    assert!(!stranger.decision.has_any());
    // An address the provider has not checked is not shown as a name.
    let unchecked = v.read(&key.mint(&with(&google_claims(CLI, "1001"), "email_verified", json!("true")))).unwrap();
    assert!(!unchecked.email_verified);
    assert_eq!(unchecked.shown_name, "1001");
    // A program without a person names this server as the audience, and is known by its number.
    let mut with_service = google(json!([person("1001", &["koval-admin"])]));
    with_service["providers"][0]["services"] = json!([{"client": "nightly", "subject": "5005", "koval_roles": ["koval-build"]}]);
    let other = File::new(&with_service).verifier();
    other.give_keys(&[key.jwk()]);
    let of_service = |aud: &str| key.mint(&with(&google_claims("5005", "5005"), "aud", json!(aud)));
    let service = other.read(&of_service("https://builds.example.org")).unwrap().decision;
    assert!(service.kind() == crate::rolemap::Kind::Service && service.client() == "nightly" && service.allows("job.create", Scope::Own));
    assert!(other.read(&of_service("https://other.example.org")).is_err(), "made for another KOVAL");
    assert!(v.read(&of_service("https://builds.example.org")).is_err(), "not in the file");
    // Made for another program, or issued by a name that is nearly the same.
    for (claim, bad) in [("aud", json!("666.apps.googleusercontent.com")), ("azp", json!(PANEL)), ("iss", json!("accounts.google.com")), ("iss", json!("https://accounts.google.com/"))] {
        assert!(v.read(&key.mint(&with(&google_claims(CLI, "1001"), claim, bad.clone()))).is_err(), "{claim}: {bad}");
    }
}

#[tokio::test]
async fn at_microsoft_a_person_is_the_oid() {
    let file = File::new(&microsoft());
    let key = TestKey::rsa("m1", 2048);
    let auth = settings(file.verifier());
    // Its list of keys names no `alg`.
    let mut jwk = key.jwk();
    jwk.as_object_mut().unwrap().remove("alg");
    auth.oidc.give_keys(&[jwk]);
    let conn = db::init_db(":memory:").unwrap();
    let sign_in = |claims: &Value| auth::authenticate(&auth, &conn, &key.mint(claims), crate::clock::now(), 100, false);
    let first = sign_in(&microsoft_claims("o-1", &["Koval.Build"])).unwrap();
    assert_eq!(first.token.name, "oidc:made.up@example.com");
    // Another program of the tenant sees another `sub`: the same person.
    let again = sign_in(&with(&microsoft_claims("o-1", &["Koval.Build"]), "sub", json!("other"))).unwrap();
    assert_eq!(first.token.id, again.token.id);
    assert_ne!(first.token.id, sign_in(&with(&microsoft_claims("o-2", &["Koval.Build"]), "sub", json!("pairwise-o-1"))).unwrap().token.id);
    let mut bare = microsoft_claims("o-1", &["Koval.Build"]);
    bare.as_object_mut().unwrap().remove("oid");
    assert!(matches!(sign_in(&bare), Err(AuthError::Oidc(_))), "never read by sub");
    assert!(sign_in(&with(&microsoft_claims("o-1", &["Koval.Build"]), "tid", json!("66666666-2222-3333-4444-555555555555"))).is_err());
    // The role is gone: seen by the oid, although no `sub` is known.
    crate::passes::make(&conn, first.token.id, "https://example.invalid/p", "main", "x", crate::clock::unix_now()).unwrap();
    assert_eq!(sign_in(&microsoft_claims("o-1", &[])).unwrap_err(), AuthError::Forbidden("token carries no KOVAL role"));
    let open: i64 = conn.query_row(OPEN_CODES, [], |r| r.get(0)).unwrap();
    assert_eq!(open, 0);
    // A service is marked as one, and has at most the build bundle.
    let mut service = with(&with(&microsoft_claims("o-ci", &["Koval.Admin"]), "azp", json!("c-ci")), "idtyp", json!("app"));
    service.as_object_mut().unwrap().remove("scp");
    let service = sign_in(&service).unwrap();
    assert_eq!(service.kind, crate::rights::Kind::Service);
    assert!(service.rights.allows("job.create", Scope::Own) && !service.rights.allows("account.read", Scope::All));
}

/// One algorithm per provider: the token's own `alg` chooses nothing, whatever
/// keys the provider lists beside its own.
#[tokio::test]
async fn each_algorithm_counts_only_where_the_file_names_it() {
    let (rsa, ec) = (TestKey::rsa("k1", 2048), TestKey::new("k1", true));
    let issuer = "https://id.example.org/realms/koval";
    let claims = {
        let now = crate::clock::unix_now();
        json!({"iss": issuer, "aud": "koval-api", "sub": "u", "azp": "koval-cli", "exp": now + 300, "iat": now, "resource_access": {"koval-api": {"roles": ["koval-admin"]}}})
    };
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
    let signed_by_secret = |secret: &[u8]| crate::test_signer::mint(crate::test_signer::Alg::HS256, "k1", secret, &claims);
    let relabelled = |token: &str, alg: &str| {
        let (_, rest) = token.split_once('.').unwrap();
        format!("{}.{rest}", B64.encode(json!({"alg": alg, "kid": "k1"}).to_string()))
    };
    let n = B64.decode(rsa.jwk()["n"].as_str().unwrap()).unwrap();
    for (alg, right, wrong) in [("RS256", &rsa, &ec), ("ES384", &ec, &rsa)] {
        let file = File::new(&local(issuer, alg, json!([])));
        // Both keys are listed, the wrong one last and under the same name.
        for keys in [vec![right.jwk(), wrong.jwk()], vec![wrong.jwk(), right.jwk()]] {
            let v = file.verifier();
            v.give_keys(&keys);
            assert!(v.read(&right.mint(&claims)).is_ok(), "{alg}");
            assert_eq!(v.read(&wrong.mint(&claims)), Err(OidcError::Invalid("algorithm not allowed")), "{alg}");
            assert_eq!(v.read(&relabelled(&wrong.mint(&claims), alg)), Err(OidcError::Invalid("bad signature")), "{alg}");
            for other in ["none", "None", "HS256", "RS384", "RS512", "PS256", "ES256", "EdDSA", "rs256", ""] {
                assert_eq!(v.read(&relabelled(&right.mint(&claims), other)), Err(OidcError::Invalid("algorithm not allowed")), "{alg}: {other}");
            }
            for secret in [&n[..], right.jwk().to_string().as_bytes(), right.jwk()["n"].to_string().as_bytes()] {
                assert_eq!(v.read(&signed_by_secret(secret)), Err(OidcError::Invalid("algorithm not allowed")), "{alg}");
                assert!(v.read(&relabelled(&signed_by_secret(secret), alg)).is_err(), "{alg}");
            }
        }
    }
}

/// `ring` alone would take this one: it counts whole bytes.
#[tokio::test]
async fn an_rsa_key_of_2047_bits_signs_nobody_in() {
    let file = File::new(&google(json!([person("1001", &["koval-admin"])])));
    for (bits, good) in [(2048, true), (2047, false)] {
        let key = TestKey::rsa("g1", bits);
        let v = file.verifier();
        v.give_keys(&[key.jwk()]);
        let r = v.read(&key.mint_with_openssl(&google_claims(CLI, "1001")));
        assert_eq!(r.is_ok(), good, "{bits}: {r:?}");
    }
}

/// Two providers with keys of the same name, one signing with RS256 and one with ES384.
#[tokio::test]
async fn a_key_of_one_provider_signs_nothing_for_another() {
    let (rsa, rsa2, ec, ec2) = (TestKey::rsa("k1", 2048), TestKey::rsa("k1", 3072), TestKey::new("k1", true), TestKey::new("k1", true));
    let (a, b, c) = (Idp::start(&[&rsa]).await, Idp::start(&[&ec]).await, Idp::start(&[&ec2]).await);
    let files = [(&a, "RS256"), (&b, "ES384"), (&c, "ES384")].map(|(idp, alg)| File::new(&local(&idp.issuer, alg, json!([]))));
    let [va, vb, vc] = [&files[0], &files[1], &files[2]].map(|f| f.verifier());
    let claims = [&a, &b, &c].map(|idp| idp.claims(&["koval-admin"]));
    for (v, own, idp, name) in [(&va, &rsa, 0, "a"), (&vb, &ec, 1, "b"), (&vc, &ec2, 2, "c")] {
        assert!(check(v, &own.mint(&claims[idp])).await.is_ok(), "{name}");
        for (i, key) in [&rsa, &rsa2, &ec, &ec2].into_iter().enumerate() {
            for (j, claims) in claims.iter().enumerate() {
                let own = std::ptr::eq(key, own) && j == idp;
                assert_eq!(check(v, &key.mint(claims)).await.is_ok(), own, "{name}: key {i}, issuer {j}");
            }
        }
        let slash = with(&claims[idp], "iss", json!(format!("{}/", claims[idp]["iss"].as_str().unwrap())));
        assert_eq!(check(v, &own.mint(&slash)).await, Err(OidcError::Invalid("wrong issuer")), "{name}");
    }
}

/// The issuer counts as written, also with a last slash; only the address of
/// the discovery document is made without it.
#[tokio::test]
async fn an_issuer_with_a_last_slash() {
    let key = TestKey::rsa("k1", 2048);
    let idp = Idp::start(&[&key]).await;
    let issuer = format!("{}/", idp.issuer);
    idp.calls_itself(&issuer);
    let file = File::new(&local(&issuer, "RS256", json!([])));
    let v = file.verifier();
    assert!(check(&v, &key.mint(&with(&idp.claims(&["koval-read"]), "iss", json!(issuer)))).await.is_ok());
    assert_eq!(check(&v, &key.mint(&idp.claims(&["koval-read"]))).await, Err(OidcError::Invalid("wrong issuer")));
}

// ---- who may do what --------------------------------------------------------

#[tokio::test]
async fn a_service_reaches_what_its_ceiling_says_and_never_a_persons_things() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([])));
    let (app, conn) = auth_app(settings(file.verifier()));
    let service = |client: &str, sub: &str| key.mint(&with(&with(&idp.claims(&["koval-admin"]), "azp", json!(client)), "sub", json!(sub)));
    let (ci, ops) = (service("ci", "s-ci"), service("ops", "s-ops"));
    let me = get(&app, "/whoami", &ops).await.body;
    assert_eq!((&me["kind"], &me["is_admin"], &me["rights"]["account.block"]), (&json!("service"), &json!(true), &json!("all")));
    assert!(me["rights"].get("rights.grant").is_none(), "{me}");
    let victim = db::upsert_principal(&conn.lock().unwrap(), &idp.issuer, "victim", db::KIND_PERSON, "oidc:v", "t").unwrap().0.id;
    let restore = format!("/admin/tokens/{victim}/restore");
    for (method, uri, for_ci, for_ops) in [
        ("GET", "/admin/tokens", 403, 200),
        ("POST", restore.as_str(), 403, 403),
        ("GET", "/admin/access/requests", 403, 200),
        ("POST", "/admin/access/invitations", 403, 403),
        ("GET", "/access/request", 403, 403),
        ("POST", "/install-codes", 403, 403),
        ("GET", "/jobs", 200, 200),
    ] {
        assert_eq!(ask(&app, method, uri, &ci, json!({})).await.status, for_ci, "{method} {uri} ci");
        assert_eq!(ask(&app, method, uri, &ops, json!({})).await.status, for_ops, "{method} {uri} ops");
    }
    // A person who comes through the program of a service.
    assert_eq!(get(&app, "/whoami", &service("ops", "somebody")).await.status, 401);
}

/// A role that reads the jobs of everybody and nothing else of them.
#[tokio::test]
async fn an_auditor_reads_under_admin_what_the_role_says() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let mut file = local(&idp.issuer, "ES384", json!([person("audit", &["auditor"])]));
    file["roles"]["auditor"]["allow"] = json!(["self.read", "job.read:all", "audit.read"]);
    let file = File::new(&file);
    let (app, conn) = auth_app(settings(file.verifier()));
    let token = |sub: &str, roles: &[&str]| key.mint(&with(&with(&idp.claims(roles), "azp", json!("koval-cli")), "sub", json!(sub)));
    let audit = token("audit", &[]);
    let job = uuid::Uuid::new_v4().to_string();
    {
        let conn = conn.lock().unwrap();
        let ola = db::upsert_principal(&conn, &idp.issuer, "ola", db::KIND_PERSON, "oidc:ola", "t").unwrap().0.id;
        db::insert_job(&conn, &job, ola, "https://example.com/a", "main", &Default::default(), "t", "standard", None).unwrap();
    }
    assert_eq!(get(&app, "/jobs", &audit).await.body, json!([]));
    assert_eq!(get(&app, "/admin/jobs", &audit).await.body[0]["id"], json!(job));
    assert_eq!(get(&app, &format!("/build/{job}/status"), &audit).await.status, 404);
    assert_eq!(get(&app, &format!("/admin/build/{job}/status"), &audit).await.status, 200);
    let missing = uuid::Uuid::new_v4().to_string();
    for id in [&job, &missing] {
        // Past the gate; there is no file here.
        for what in ["log", "provenance"] {
            assert_eq!(get(&app, &format!("/admin/build/{id}/{what}"), &audit).await.status, 404, "{what}");
        }
        assert_eq!(get(&app, &format!("/admin/build/{id}/binary"), &audit).await.status, 403);
        assert_eq!(ask(&app, "POST", &format!("/admin/build/{id}/cancel"), &audit, Value::Null).await.status, 403);
    }
    for uri in ["/admin/tokens", "/admin/access/invitations", "/admin/access/requests"] {
        assert_eq!(get(&app, uri, &audit).await.status, 403, "{uri}");
    }
    // Everybody's event log, and no change of anything.
    for uri in ["/events".to_string(), "/admin/events".to_string(), format!("/admin/build/{job}/events")] {
        assert_eq!(get(&app, &uri, &audit).await.status, 200, "{uri}");
    }
    assert_eq!(get(&app, &format!("/build/{job}/events"), &audit).await.status, 404);
    for (method, uri) in [("DELETE", "/admin/tokens/1"), ("POST", "/admin/tokens/1/restore"), ("POST", "/admin/access/invitations"), ("POST", "/build")] {
        assert_eq!(ask(&app, method, uri, &audit, Value::Null).await.status, 403, "{method} {uri}");
    }
}

#[tokio::test]
async fn whoever_has_no_right_gets_no_row() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([person("audit", &["auditor"])])));
    let (app, conn) = auth_app(settings(file.verifier()));
    let token = |client: &str, sub: &str, roles: &[&str]| key.mint(&with(&with(&idp.claims(roles), "azp", json!(client)), "sub", json!(sub)));
    let none = get(&app, "/whoami", &token("koval-cli", "nobody", &[])).await;
    assert_eq!((none.status, none.body["message"].as_str().unwrap()), (403, "token carries no KOVAL role"));
    // The role reads the audit log, which the ceiling of this program does not let through.
    let cut = get(&app, "/whoami", &token("gui", "audit", &[])).await;
    assert_eq!((cut.status, cut.body["message"].as_str().unwrap()), (403, "none of your roles may do anything through this program"));
    assert_eq!(count(&conn, ROWS), 0);
    assert_eq!(get(&app, "/access/request", &token("gui", "audit", &[])).await.body["has_role"], json!(true));
    // Through `koval` the same role is a right, though not the one to see oneself.
    assert_eq!(get(&app, "/whoami", &token("koval-cli", "audit", &[])).await.status, 403);
    assert_eq!(count(&conn, ROWS), 1);
}

#[tokio::test]
async fn auth_config_says_what_a_client_needs() {
    let file = File::new(&google(json!([person("1001", &["koval-admin"])])));
    let (app, _) = auth_app(settings(file.verifier()));
    let c = get(&app, "/auth/config", "x").await.body;
    assert_eq!(c, json!({"schema": 1, "mode": "oidc", "issuer": GOOGLE, "audience": CLI, "cli_client_id": CLI, "token": "id"}));
    let file = File::new(&microsoft());
    let (app, _) = auth_app(settings(file.verifier()));
    let c = get(&app, "/auth/config", "x").await.body;
    assert_eq!((&c["audience"], &c["cli_client_id"], c.get("token")), (&json!(API), &json!("c-cli"), None));
}

// ---- the file while the server runs -----------------------------------------

#[tokio::test]
async fn a_changed_file_counts_from_the_next_request_and_keeps_the_keys() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([person("ada", &["koval-admin"])])));
    let auth = settings(file.verifier());
    let (app, conn) = auth_app(auth.clone());
    let ada = key.mint(&with(&idp.claims(&[]), "sub", json!("ada")));
    assert_eq!(get(&app, "/admin/tokens", &ada).await.status, 200);
    // A request that is already signed in when the file changes keeps what it was let in with.
    let inside = auth::authenticate(&auth, &conn.lock().unwrap(), &ada, crate::clock::now(), 100, false).unwrap();
    file.write(&local(&idp.issuer, "ES384", json!([person("ada", &["koval-read"]), person("eve", &["koval-build"])])));
    assert_eq!(get(&app, "/admin/tokens", &ada).await.status, 200, "nothing changes before the server is told");
    let said = file.reload(&auth.oidc, &conn).unwrap();
    assert!(said.contains("person ada: changed, no more rights") && said.contains("! person eve: new") && said.contains("osoba"), "{said}");
    // What is only worth a warning is said again.
    assert!(!said.contains("koval-cli is not in"), "{said}");
    assert!(inside.rights.allows("account.read", Scope::All));
    assert_eq!(get(&app, "/admin/tokens", &ada).await.status, 403);
    assert_eq!(get(&app, "/jobs", &ada).await.status, 200);
    assert_eq!(idp.jwks_hits(), 1, "the same provider is not asked again");
    let mut without_cli = local(&idp.issuer, "ES384", json!([]));
    without_cli["providers"][0]["clients"] = json!({"koval-panel": {"ceiling": ["koval-admin"], "protected_place": true}});
    file.write(&without_cli);
    let said = file.reload(&auth.oidc, &conn).unwrap();
    assert!(said.contains("koval-cli is not in") && said.contains("nie ma koval-cli"), "{said}");
}

#[tokio::test]
async fn a_bad_file_keeps_the_roles_of_before() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let good = local(&idp.issuer, "ES384", json!([]));
    let file = File::new(&good);
    let auth = settings(file.verifier());
    let (app, conn) = auth_app(auth.clone());
    let admin = key.mint(&idp.claims(&["koval-admin"]));
    let (_, glass) = auth::create_token(&conn.lock().unwrap(), "glass", "t", true).unwrap();
    let without_admin = {
        let mut f = good.clone();
        f["providers"][0]["map"].as_array_mut().unwrap().pop();
        f
    };
    let text = |v: &Value| v.to_string();
    for (what, content, why) in [
        ("half", text(&good)[..200].to_string(), "not JSON"),
        ("empty", String::new(), "not JSON"),
        ("long", format!("{}{}", text(&good), " ".repeat(300 * 1024)), "larger than"),
        ("no administrator", text(&without_admin), "nobody could administer the server"),
        ("a second provider", text(&{ let mut f = good.clone(); let p = with(&f["providers"][0], "issuer", json!("https://other.example")); f["providers"].as_array_mut().unwrap().push(p); f }), "several providers"),
        ("a 256-bit curve", text(&good).replace("ES384", "ES256"), "sign_in_algs"),
    ] {
        file.write_text(&content);
        let e = file.reload(&auth.oidc, &conn).unwrap_err();
        assert!(e.contains("NOT taken") && e.contains("NIE") && e.contains(why), "{what}: {e}");
        assert_eq!(get(&app, "/admin/tokens", &admin).await.status, 200, "{what}");
        assert_eq!(get(&app, "/admin/tokens", &glass).await.status, 200, "{what}: break-glass");
    }
    // A good one that others could have written, or that is no file at all.
    file.write(&good);
    for mode in [0o660, 0o642, 0o666] {
        file.mode(mode);
        assert!(file.reload(&auth.oidc, &conn).unwrap_err().contains("can write it"), "{mode:o}");
    }
    file.mode(0o640);
    let e = rolefile::reload(&file.path, file.owner() + 1, None, &auth.oidc, &conn).unwrap_err();
    assert!(e.contains("must belong to root"), "{e}");
    assert!(rolefile::load(&file.dir, file.owner(), None).unwrap_err().english().contains("not an ordinary file"));
    std::fs::remove_file(&file.path).unwrap();
    assert!(file.reload(&auth.oidc, &conn).unwrap_err().contains("no such file"));
    let fifo = std::ffi::CString::new(file.path.to_str().unwrap()).unwrap();
    // SAFETY: a path that ends with zero.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(file.reload(&auth.oidc, &conn).unwrap_err().contains("not an ordinary file"), "and does not wait for a writer");
    assert_eq!(get(&app, "/admin/tokens", &admin).await.status, 200);
}

/// The provider changes while the old one is still being asked for its keys:
/// they never come to check a token of the new one.
#[tokio::test(flavor = "multi_thread")]
async fn keys_that_come_late_belong_to_the_provider_of_before() {
    let (old, new) = (TestKey::new("k1", true), TestKey::new("k1", true));
    let (before, after) = (Idp::start(&[&old]).await, Idp::start(&[&new]).await);
    let file = File::new(&local(&before.issuer, "ES384", json!([])));
    let v = Arc::new(file.verifier());
    let conn = Mutex::new(db::init_db(":memory:").unwrap());
    before.slow(700);
    let first = old.mint(&before.claims(&["koval-admin"]));
    let asking = {
        let (v, t) = (v.clone(), first.clone());
        tokio::spawn(async move { check(&v, &t).await })
    };
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(before.jwks_hits(), 1, "it is being asked");
    file.write(&local(&after.issuer, "ES384", json!([])));
    file.reload(&v, &conn).unwrap();
    // The new one is asked at once, not 30 seconds after the old one.
    assert!(check(&v, &new.mint(&after.claims(&["koval-admin"]))).await.is_ok());
    assert!(asking.await.unwrap().is_err(), "a token of before is not good any more");
    assert_eq!(before.jwks_hits(), 1);
    assert_eq!(check(&v, &old.mint(&after.claims(&["koval-admin"]))).await, Err(OidcError::Invalid("bad signature")));
    assert!(check(&v, &first).await.is_err());
    assert!(check(&v, &new.mint(&after.claims(&["koval-admin"]))).await.is_ok());
}

/// From ES384 to RS256 at the same provider: keys of the old kind go at once.
#[tokio::test]
async fn another_algorithm_drops_the_keys() {
    let (ec, rsa) = (TestKey::new("k1", true), TestKey::rsa("k2", 2048));
    let idp = Idp::start(&[&ec, &rsa]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([])));
    let v = file.verifier();
    let conn = Mutex::new(db::init_db(":memory:").unwrap());
    let claims = idp.claims(&["koval-admin"]);
    assert!(check(&v, &ec.mint(&claims)).await.is_ok() && check(&v, &rsa.mint(&claims)).await.is_err());
    file.write(&local(&idp.issuer, "RS256", json!([])));
    assert!(file.reload(&v, &conn).unwrap().contains("! sign_in_algs: ES384 becomes RS256"));
    assert!(check(&v, &ec.mint(&claims)).await.is_err() && check(&v, &rsa.mint(&claims)).await.is_ok());
}

// ---- what ends with a role --------------------------------------------------

async fn invite(app: &Router, token: &str) -> Answer {
    ask(app, "POST", "/admin/access/invitations", token, json!({"label": "for Ola"})).await
}

#[tokio::test]
async fn codes_and_invitations_end_with_the_role() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let with_ada = |roles: &[&str]| local(&idp.issuer, "ES384", json!([person("ada", roles), person("bob", &["koval-admin"])]));
    let file = File::new(&with_ada(&["koval-admin"]));
    let auth = settings(file.verifier());
    let (app, conn) = auth_app(auth.clone());
    let now = crate::clock::unix_now();
    let token = |client: &str, iat: i64| key.mint(&with(&with(&with(&idp.claims(&[]), "sub", json!("ada")), "azp", json!(client)), "iat", json!(iat)));
    let code = json!({"project": "https://example.invalid/p", "ref": "main"});
    assert_eq!(ask(&app, "POST", "/install-codes", &token("koval-cli", now - 100), code.clone()).await.status, 201);
    assert_eq!(invite(&app, &token("koval-cli", now - 100)).await.status, 201);
    // A program that may only build takes nothing away.
    assert_eq!(get(&app, "/jobs", &token("gui", now - 90)).await.status, 200);
    assert_eq!((count(&conn, OPEN_CODES), count(&conn, OPEN_INVITATIONS)), (1, 1));

    // From administrator to builder: the invitation goes, the code stays.
    file.write(&with_ada(&["koval-build"]));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!((count(&conn, OPEN_CODES), count(&conn, OPEN_INVITATIONS)), (1, 1), "nobody was here yet");
    assert_eq!(get(&app, "/jobs", &token("koval-cli", now - 80)).await.status, 200);
    assert_eq!((count(&conn, OPEN_CODES), count(&conn, OPEN_INVITATIONS)), (1, 0));
    // From builder to nothing.
    file.write(&local(&idp.issuer, "ES384", json!([person("bob", &["koval-admin"])])));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!(get(&app, "/jobs", &token("koval-cli", now - 70)).await.status, 403);
    assert_eq!(count(&conn, OPEN_CODES), 0);
}

/// Where the provider gives the roles: an older token still has the role, and
/// makes nothing any more that would outlive it.
#[tokio::test]
async fn an_older_token_makes_no_invitation_after_the_role_is_gone() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([])));
    let (app, conn) = auth_app(settings(file.verifier()));
    let now = crate::clock::unix_now();
    let token = |roles: &[&str], iat: i64| key.mint(&with(&idp.claims(roles), "iat", json!(iat)));
    let old = token(&["koval-admin"], now - 100);
    assert_eq!(invite(&app, &old).await.status, 201);
    // An older token without the role takes nothing away; a newer one does.
    assert_eq!(get(&app, "/jobs", &token(&["koval-read"], now - 200)).await.status, 200);
    assert_eq!(count(&conn, OPEN_INVITATIONS), 1);
    assert_eq!(get(&app, "/jobs", &token(&[], now - 50)).await.status, 403);
    assert_eq!(count(&conn, OPEN_INVITATIONS), 0);
    let refused = invite(&app, &old).await;
    assert_eq!(refused.status, 403);
    assert!(refused.body["message"].as_str().unwrap().contains("newer sign-in"), "{}", refused.body);
    assert_eq!(invite(&app, &token(&["koval-admin"], now - 40)).await.status, 201, "given back");
}

#[tokio::test]
async fn another_provider_ends_what_the_people_of_before_had_open() {
    let key = TestKey::new("k1", true);
    let (before, after) = (Idp::start(&[&key]).await, Idp::start(&[&key]).await);
    let file = File::new(&local(&before.issuer, "ES384", json!([])));
    let auth = settings(file.verifier());
    let (app, conn) = auth_app(auth.clone());
    let ada = key.mint(&before.claims(&["koval-admin"]));
    assert_eq!(invite(&app, &ada).await.status, 201);
    assert_eq!(ask(&app, "POST", "/install-codes", &ada, json!({"project": "https://example.invalid/p"})).await.status, 201);
    file.write(&local(&after.issuer, "ES384", json!([])));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!((count(&conn, OPEN_CODES), count(&conn, OPEN_INVITATIONS)), (0, 0));
    assert_eq!(get(&app, "/whoami", &ada).await.status, 401);
    // The same `sub` at the new one is another person with a row of their own.
    assert_eq!(get(&app, "/whoami", &key.mint(&after.claims(&["koval-admin"]))).await.status, 200);
    assert_eq!(count(&conn, ROWS), 2);
}

// ---- requests for access ----------------------------------------------------

#[tokio::test]
async fn a_request_for_access_from_the_invitation_to_the_role() {
    let file = File::new(&google(json!([person("1001", &["koval-admin"])])));
    let key = TestKey::rsa("g1", 2048);
    let mail = crate::mail::Settings::from_lookup(&|k| {
        let v = match k {
            "KOVAL_SMTP_HOST" => "mail.example.org",
            "KOVAL_MAIL_FROM" => "koval@example.org",
            "KOVAL_MAIL_TO" => "admin@example.org",
            _ => return None,
        };
        Some(v.into())
    });
    let mailer = Arc::new(crate::mail::Mailer::new(mail.unwrap().unwrap()));
    let signin = crate::signin::SignIn::with_mailer(Some(mailer));
    let auth = AuthSettings { oidc: Arc::new(file.verifier()), signin: Arc::new(signin) };
    auth.oidc.give_keys(&[key.jwk()]);
    let (app, conn) = auth_app(auth.clone());
    let (admin, ola) = (key.mint(&google_claims(CLI, "1001")), key.mint(&google_claims(PANEL, "2002")));
    let no_store = |a: &Answer| assert_eq!(a.headers[header::CACHE_CONTROL], "no-store");

    let invited = invite(&app, &admin).await;
    assert_eq!(invited.status, 201);
    no_store(&invited);
    let password = invited.body["password"].as_str().unwrap().to_string();
    let listed = get(&app, "/admin/access/invitations", &admin).await;
    no_store(&listed);
    assert_eq!((&listed.body[0]["state"], &listed.body[0]["label"]), (&json!("open"), &json!("for Ola")));
    assert!(!listed.body.to_string().contains(&password[..5]), "{}", listed.body);

    let mine = get(&app, "/access/request", &ola).await;
    no_store(&mine);
    assert_eq!(mine.body, json!({"schema": 1, "issuer": GOOGLE, "number": "2002", "has_role": false, "waiting_since": null}));
    let wrong = ask(&app, "POST", "/access/request", &ola, json!({"password": "AAAAA-AAAAA-AAAAA-AAAAA"})).await;
    no_store(&wrong);
    assert_eq!((wrong.status, &wrong.body["reason"], &wrong.body["code"]), (403, &json!("wrong_password"), &json!("KV-A0003")));
    assert_eq!(ask(&app, "POST", "/access/request", &ola, json!({"code": "x"})).await.status, 422);
    for body in [json!("marker-7315"), json!({"password": 7315})] {
        let a = ask(&app, "POST", "/access/request", &ola, body).await;
        assert_eq!((a.status, a.body.to_string().contains("7315")), (422, false), "{}", a.body);
    }
    assert_eq!(ask(&app, "POST", "/access/request", &ola, json!({"password": "x".repeat(5000)})).await.status, 413);
    let asked = ask(&app, "POST", "/access/request", &ola, json!({"password": password})).await;
    assert_eq!((asked.status, &asked.body["number"]), (201, &json!("2002")));
    assert!(get(&app, "/access/request", &ola).await.body["waiting_since"].is_i64());
    let twice = ask(&app, "POST", "/access/request", &ola, json!({"password": password})).await;
    assert_eq!((twice.status, &twice.body["reason"]), (409, &json!("waiting")));
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM tokens WHERE subject = '2002'"), 0, "asking makes no account");
    assert_eq!(get(&app, "/whoami", &ola).await.status, 403, "and gives nothing");

    // The thread of the notices hands it out, and a minute later there is a letter.
    let mailer = auth.signin.mailer.as_deref();
    let state = async || get(&app, "/admin/access/requests", &admin).await.body["requests"][0]["mail"].clone();
    assert_eq!(state().await, Value::Null);
    let now = crate::clock::unix_now();
    crate::notices::tick(&conn, mailer, now).unwrap();
    assert_eq!(state().await, json!("waiting"));
    assert!(crate::notices::tick(&conn, mailer, now + crate::notices::GATHER_S).unwrap());
    let requests = get(&app, "/admin/access/requests", &admin).await;
    no_store(&requests);
    let r = &requests.body["requests"][0];
    assert_eq!((&requests.body["mail_server"], &requests.body["mail_trouble"], &r["mail"]), (&json!(true), &Value::Null, &json!("waiting")));
    assert_eq!((&r["subject"], &r["invitation_label"], &r["email_verified"]), (&json!("2002"), &json!("for Ola"), &json!(true)));

    // Root writes the prepared line into the file, with a role.
    let mut line: Value = serde_json::from_str(r["role_entry"].as_str().unwrap()).unwrap();
    let people = |line: &Value| google(json!([person("1001", &["koval-admin"]), line]));
    file.write(&people(&line));
    assert!(file.reload(&auth.oidc, &conn).unwrap_err().contains("the list of roles is empty"));
    line["koval_roles"] = json!(["koval-build"]);
    file.write(&people(&line));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!(get(&app, "/whoami", &ola).await.status, 200);
    assert_eq!(get(&app, "/admin/access/requests", &admin).await.body["requests"], json!([]), "settled by itself");
    let done = ask(&app, "POST", "/access/request", &ola, json!({"password": password})).await;
    assert_eq!((done.status, &done.body["reason"]), (409, &json!("has_role")));

    // The role is taken away again and she asks once more, with a new password; the request is closed by hand.
    file.write(&google(json!([person("1001", &["koval-admin"])])));
    file.reload(&auth.oidc, &conn).unwrap();
    let password = invite(&app, &admin).await.body["password"].clone();
    let id = ask(&app, "POST", "/access/request", &ola, json!({"password": password})).await.body["id"].as_i64().unwrap();
    assert_eq!(ask(&app, "DELETE", &format!("/admin/access/requests/{id}"), &admin, Value::Null).await.status, 204);
    assert_eq!(ask(&app, "DELETE", &format!("/admin/access/requests/{id}"), &admin, Value::Null).await.status, 404);
    // An account that an administrator blocked cannot ask.
    let row = db::principal_id_for_test(&conn.lock().unwrap(), "2002");
    assert_eq!(ask(&app, "DELETE", &format!("/admin/tokens/{row}"), &admin, Value::Null).await.status, 204);
    assert_eq!(get(&app, "/access/request", &ola).await.status, 401);
}

#[tokio::test]
async fn wrong_passwords_are_counted_by_account_and_by_address() {
    let file = File::new(&google(json!([person("1001", &["koval-admin"])])));
    let key = TestKey::rsa("g1", 2048);
    let auth = settings(file.verifier());
    auth.oidc.give_keys(&[key.jwk()]);
    let (app, conn) = auth_app(auth.clone());
    let token = |sub: &str| key.mint(&google_claims(CLI, sub));
    let good = invite(&app, &token("1001")).await.body["password"].clone();
    let tried = async |app: &Router, sub: &str, password: Value| {
        let a = ask(app, "POST", "/access/request", &token(sub), json!({"password": password})).await;
        (a.status, a.body["reason"].as_str().unwrap_or("").to_string(), a.headers.get(header::RETRY_AFTER).cloned())
    };
    // Five accounts, one address.
    for i in 0..5 {
        assert_eq!(tried(&app, &format!("30{i}"), json!("nonsense")).await.1, "wrong_password");
    }
    let (status, reason, wait) = tried(&app, "306", good.clone()).await;
    assert_eq!((status, reason.as_str(), wait.unwrap().to_str().unwrap()), (429, "address", "60"));
    assert!(get(&app, "/access/request", &token("306")).await.status == 200, "looking is not a try");
    // A new minute (a new table of addresses): one account has five a day.
    let another_minute = || {
        let auth = AuthSettings { oidc: auth.oidc.clone(), signin: Default::default() };
        let (queue, _rx) = crate::queue::JobQueue::new(5);
        crate::router(crate::routes::AppState { conn: conn.clone(), queue: Arc::new(queue), artifacts_dir: "/nonexistent".into(), rate_limit_limit: 1000, auth, streams: Default::default(), plans: Default::default() })
    };
    let app = another_minute();
    for _ in 0..4 {
        assert_eq!(tried(&app, "300", json!("nonsense")).await.1, "wrong_password");
    }
    let (status, reason, wait) = tried(&app, "300", good.clone()).await;
    assert_eq!((status, reason.as_str(), wait.unwrap().to_str().unwrap()), (429, "too_many_wrong", "86400"));
    // The password itself is still good.
    assert_eq!(tried(&another_minute(), "307", good).await.0, 201);
}

// ---- start, check, old databases --------------------------------------------

#[test]
fn the_settings_name_the_file_and_the_file_wins() {
    let file = File::new(&local("https://id.example.org/realms/koval", "RS256", json!([])));
    let at = file.path.to_str().unwrap().to_string();
    let get = |name: &str, value: &str| {
        let (at, name, value) = (at.clone(), name.to_string(), value.to_string());
        move |k: &str| match k {
            _ if k == name => Some(value.clone()),
            "KOVAL_ROLE_MAP" => Some(at.clone()),
            _ => None,
        }
    };
    // Through the settings the file must be root's.
    if file.owner() != 0 {
        let e = config_from_lookup(&get("", "")).unwrap_err();
        assert!(e.contains("must belong to root") && e.contains("musi należeć do roota") && e.contains(&at), "{e}");
    }
    for (value, why) in [("roles.json", "path from the root folder"), ("/nonexistent/roles.json", "no such file")] {
        let e = config_from_lookup(&get("KOVAL_ROLE_MAP", value)).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let e = config_from_lookup(&get("KOVAL_ROLE_MAP", " ")).unwrap_err();
    assert!(e.contains("KOVAL_OIDC_ISSUER"), "a blank setting is none: {e}");
    let other = rolefile::load(&file.path, file.owner(), Some("https://other.example")).unwrap_err().english();
    assert!(other.contains("KOVAL_OIDC_ISSUER names another issuer"), "{other}");

    let cfg = with_role_file(file.path.clone(), file.map(), None, &get("KOVAL_OIDC_CLIENTS", "koval-cli"));
    assert_eq!(cfg.issuer, "https://id.example.org/realms/koval");
    let said = cfg.warnings.join("\n");
    assert!(said.contains("KOVAL_OIDC_CLIENTS is ignored") && said.contains("weaker signature") && !said.contains("KOVAL_OIDC_ALGS"), "{said}");
}

#[test]
fn roles_check_says_what_a_file_would_do() {
    let issuer = "https://id.example.org/realms/koval";
    let (now, draft) = (File::new(&local(issuer, "ES384", json!([]))), File::new(&local(issuer, "RS256", json!([person("ada", &["koval-build"])]))));
    let run = |args: &[&str], env: &[(&str, &str)]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let mut out = Vec::new();
        let code = rolefile::check_command(&args, &|k| env.iter().find(|e| e.0 == k).map(|e| e.1.to_string()), &mut out, true);
        (code, String::from_utf8(out).unwrap())
    };
    koval_lang::set(koval_lang::Lang::ENGLISH);
    let (draft_at, now_at) = (draft.path.to_str().unwrap(), now.path.to_str().unwrap());
    let (code, out) = run(&["check", draft_at], &[("KOVAL_ROLE_MAP", now_at)]);
    assert_eq!(code, 0);
    assert!(out.contains(&format!("Compared with {now_at}")), "{out}");
    assert!(out.contains("\x1b[31m! sign_in_algs: ES384 becomes RS256\x1b[0m") && out.contains("\x1b[31m! person ada: new"), "{out}");
    assert!(out.contains("job.create:own from koval-build") && out.contains("The service ops / s-ops may do more than build"), "{out}");
    assert!(out.contains(rolefile::SIGNAL) && !out.contains("No change"), "{out}");
    assert!(!out.contains("restart it"), "{out}");
    if draft.owner() != 0 {
        assert!(out.contains("As it lies here the server would refuse it"), "{out}");
    }
    // Against the server without a file.
    let (code, out) = run(&["check", draft_at], &[("KOVAL_OIDC_ISSUER", issuer)]);
    assert!(code == 0 && out.contains("without a role file") && out.contains("program gui: new"), "{out}");
    // A server that runs without a file cannot be told to read one.
    assert!(out.contains("name it in KOVAL_ROLE_MAP") && !out.contains(rolefile::SIGNAL), "{out}");
    // Nothing to compare with is said, and never "no change".
    let copy = File::new(&json!({}));
    copy.write_text(&std::fs::read_to_string(&now.path).unwrap());
    for (args, env) in [([now_at], vec![("KOVAL_ROLE_MAP", now_at)]), ([copy.path.to_str().unwrap()], vec![("KOVAL_ROLE_MAP", now_at)]), ([draft_at], vec![])] {
        let (code, out) = run(&["check", args[0]], &env);
        // The file in use must be root's already.
        let refused = i32::from(args[0] == now_at && now.owner() != 0);
        assert!(code == refused && out.contains("Not compared with anything") && !out.contains("No change"), "{out}");
        assert!(out.contains("role of the provider koval-admin"), "{out}");
    }
    // Refused: with the line, and nothing on the ordinary output.
    draft.write_text("{\n  \"schema\": 1,\n  \"providers\": []\n}");
    assert_eq!(run(&["check", draft_at], &[]), (1, String::new()));
    assert_eq!(run(&["check", "/nonexistent"], &[]).0, 1);
    for wrong in [&[][..], &["check"], &["reload"], &["check", "a", "b"]] {
        assert_eq!(run(wrong, &[]).0, 2, "{wrong:?}");
    }
}

/// A database of the version before gets its columns once, and an invitation
/// made there still counts.
#[tokio::test]
async fn a_database_of_before_gets_the_new_columns() {
    let at = std::env::temp_dir().join(format!("koval_role_db_{}.db", uuid::Uuid::new_v4()));
    let issuer = "https://id.example.org/realms/koval";
    let row = {
        let conn = db::init_db(&at).unwrap();
        let row = db::upsert_principal(&conn, issuer, "ada", db::KIND_PERSON, "oidc:ada", "t").unwrap().0.id;
        crate::access_request::invite(&conn, row, "", crate::clock::unix_now()).unwrap();
        conn.execute_batch("ALTER TABLE tokens DROP COLUMN invite_iat; ALTER TABLE tokens DROP COLUMN no_invite_iat;").unwrap();
        row
    };
    for _ in 0..2 {
        let conn = db::init_db(&at).unwrap();
        crate::access_request::note_invite_role(&conn, row, true, Some(5), 10).unwrap();
        let open: i64 = conn.query_row(OPEN_INVITATIONS, [], |r| r.get(0)).unwrap();
        assert_eq!(open, 1);
    }
    let conn = db::init_db(&at).unwrap();
    crate::access_request::note_invite_role(&conn, row, false, Some(6), 10).unwrap();
    let open: i64 = conn.query_row(OPEN_INVITATIONS, [], |r| r.get(0)).unwrap();
    assert_eq!(open, 0);
    std::fs::remove_file(&at).unwrap();
}

// ---- second round -----------------------------------------------------------

/// The rights are those of the newest token the server has seen: one that was
/// issued before it has at most the same, and its own things to read.
#[tokio::test]
async fn an_older_token_has_no_more_than_the_newest_one() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let mut file = local(&idp.issuer, "ES384", json!([person("eve", &["koval-build"])]));
    file["providers"][0]["map"].as_array_mut().unwrap().push(json!({"provider_role": "audit", "koval_roles": ["auditor"]}));
    let auth = settings(File::new(&file).verifier());
    let (app, conn) = auth_app(auth.clone());
    let now = crate::clock::unix_now();
    let token = |sub: &str, client: &str, roles: &[&str], iat: i64| {
        key.mint(&with(&with(&with(&idp.claims(roles), "sub", json!(sub)), "azp", json!(client)), "iat", json!(iat)))
    };
    let hook = json!({"url": "https://example.invalid/h", "secret": "0123456789abcdef"});
    let old = token("ada", "koval-cli", &["koval-admin"], now - 100);
    assert_eq!(get(&app, "/admin/tokens", &old).await.status, 200);
    assert_eq!(get(&app, "/whoami", &token("ada", "koval-cli", &[], now - 50)).await.status, 403);
    for (method, uri) in [("GET", "/admin/tokens"), ("DELETE", "/admin/tokens/999"), ("POST", "/admin/tokens/999/restore"), ("POST", "/webhooks"), ("POST", "/build"), ("GET", "/admin/jobs"), ("DELETE", "/admin/access/requests/999")] {
        let a = ask(&app, method, uri, &old, hook.clone()).await;
        assert_eq!(a.status, 403, "{method} {uri}: {}", a.body);
        assert!(a.body["message"].as_str().unwrap().contains("newer sign-in"), "{method} {uri}: {}", a.body);
    }
    assert_eq!(get(&app, "/jobs", &old).await.status, 200, "one's own things");
    assert_eq!(get(&app, "/whoami", &old).await.body["is_admin"], json!(false));
    // The role is given back: a token issued later shows it.
    assert_eq!(get(&app, "/admin/tokens", &token("ada", "koval-cli", &["koval-admin"], now - 40)).await.status, 200);

    // From administrator to builder: an older token still builds.
    let bob = token("bob", "koval-cli", &["koval-admin"], now - 100);
    assert_eq!(get(&app, "/admin/tokens", &bob).await.status, 200);
    assert_eq!(get(&app, "/jobs", &token("bob", "koval-cli", &["koval-build"], now - 50)).await.status, 200);
    assert_eq!((get(&app, "/admin/tokens", &bob).await.status, ask(&app, "POST", "/plan", &bob, json!({})).await.status), (403, 422));
    // Two programs, the same roles: neither stops the other, nor does a ceiling count as a loss.
    let first = token("kim", "koval-cli", &["koval-admin"], now - 100);
    assert_eq!(get(&app, "/jobs", &token("kim", "gui", &["koval-admin"], now - 50)).await.status, 200);
    assert_eq!(get(&app, "/admin/tokens", &first).await.status, 200);
    // What the file itself gives has no age.
    let eve = token("eve", "koval-cli", &["koval-admin"], now - 100);
    assert_eq!(get(&app, "/jobs", &token("eve", "koval-cli", &[], now - 50)).await.status, 200);
    assert_eq!((get(&app, "/admin/tokens", &eve).await.status, ask(&app, "POST", "/plan", &eve, json!({})).await.status), (403, 422));

    // Also a role of root's own making.
    let conn = conn.lock().unwrap();
    let rights = |t: &str| auth::authenticate(&auth, &conn, t, crate::clock::now(), 1000, false).unwrap().rights;
    let audit = token("ole", "koval-cli", &["koval-read", "audit"], now - 100);
    assert!(rights(&audit).allows("audit.read", Scope::All));
    rights(&token("ole", "koval-cli", &["koval-read"], now - 50));
    assert!(!rights(&audit).allows("audit.read", Scope::All) && rights(&audit).allows("job.read", Scope::Own));
    // A token that does not say when it was issued is no newer than any.
    let mut timeless = idp.claims(&["koval-admin"]);
    timeless.as_object_mut().unwrap().remove("iat");
    assert!(!rights(&key.mint(&with(&timeless, "sub", json!("ole")))).allows("account.read", Scope::All));
}

/// Root writes more into the file: it counts for the token somebody has already.
#[tokio::test]
async fn a_role_from_the_file_needs_no_new_token() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let of = |roles: &[&str]| local(&idp.issuer, "ES384", json!([person("ada", roles)]));
    let file = File::new(&of(&["koval-build"]));
    let auth = settings(file.verifier());
    let (app, conn) = auth_app(auth.clone());
    let ada = key.mint(&with(&idp.claims(&[]), "sub", json!("ada")));
    assert_eq!(invite(&app, &ada).await.status, 403);
    file.write(&of(&["koval-admin"]));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!(invite(&app, &ada).await.status, 201);
    // And back: what is open ends at the next request, with the same token.
    file.write(&of(&["koval-build"]));
    file.reload(&auth.oidc, &conn).unwrap();
    assert_eq!(get(&app, "/jobs", &ada).await.status, 200);
    assert_eq!(count(&conn, OPEN_INVITATIONS), 0);
}

#[tokio::test]
async fn names_in_the_list_of_accounts_are_one_clean_line() {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let (app, conn) = auth_app(settings(File::new(&local(&idp.issuer, "ES384", json!([]))).verifier()));
    let admin = key.mint(&with(&idp.claims(&["koval-admin"]), "sub", json!("admin")));
    let named = |name: &str| key.mint(&with(&idp.claims(&["koval-read"]), "preferred_username", json!(name)));
    let shown = async || {
        let list = get(&app, "/admin/tokens", &admin).await.body;
        let row = list.as_array().unwrap().iter().find(|r| r["id"] != json!(1)).unwrap().clone();
        (row["id"].as_i64().unwrap(), row["name"].as_str().unwrap().to_string())
    };
    get(&app, "/whoami", &admin).await;
    for (name, clean) in [("a\u{1b}[31m\u{202e}\r\nb", "oidc:a[31mb"), ("\u{200b}\n", "oidc:user-1"), (&"x".repeat(5000), &format!("oidc:{}…", "x".repeat(63)))] {
        assert_eq!(get(&app, "/whoami", &named(name)).await.body["name"], json!(clean));
        assert_eq!(shown().await.1, clean);
    }
    // A blocked account changes nothing any more, and an old row is shown clean too.
    let id = shown().await.0;
    assert_eq!(ask(&app, "DELETE", &format!("/admin/tokens/{id}"), &admin, Value::Null).await.status, 204);
    assert_eq!(get(&app, "/whoami", &named("other")).await.status, 401);
    assert_eq!(shown().await.1, format!("oidc:{}…", "x".repeat(63)));
    conn.lock().unwrap().execute("UPDATE tokens SET name = 'oidc:a' || char(27) || 'b' WHERE id = ?1", [id]).unwrap();
    assert_eq!(shown().await.1, "oidc:ab");
}

/// `https://host/` and `https://host` are one server.
#[test]
fn the_servers_own_address_is_taken_without_its_last_slash() {
    let mut f = google(json!([person("1001", &["koval-admin"])]));
    f["providers"][0]["services"] = json!([{"client": "nightly", "subject": "5005", "koval_roles": ["koval-build"]}]);
    let file = File::new(&f);
    let of = |url: Option<&str>| with_role_file(file.path.clone(), file.map(), url.map(String::from), &|_| None);
    assert_eq!(of(Some("https://builds.example.org/")).public_url.as_deref(), Some("https://builds.example.org"));
    let hint = |c: OidcConfig| c.warnings.iter().any(|w| w.contains("KOVAL_PUBLIC_URL"));
    assert!(hint(of(None)) && !hint(of(Some("https://builds.example.org"))));
}

/// The event log names the file that is in force by the bytes that were read,
/// and a right refused because of a newer sign-in stands there like any other.
#[tokio::test]
async fn the_event_log_has_the_file_and_the_refusals() {
    use koval_log::read;
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let file = File::new(&local(&idp.issuer, "ES384", json!([])));
    let mut config = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
    config.dir = file.dir.join("log");
    std::fs::create_dir(&config.dir).unwrap();
    (config.reserve, config.free_floor) = (4096, 0);
    let dir = config.dir.clone();
    let log = crate::logbook::Logbook::open(config, &db::init_db(":memory:").unwrap()).unwrap();
    let auth = AuthSettings { oidc: Arc::new(file.verifier()), signin: Arc::new(crate::signin::SignIn::default().logged(log.clone())) };
    let (app, conn) = auth_app(auth.clone());

    let bytes = std::fs::read(&file.path).unwrap();
    rolefile::reload_logged(&file.path, file.owner(), None, &auth.oidc, &conn, &log).unwrap();
    let now = crate::clock::unix_now();
    let token = |roles: &[&str], iat: i64| key.mint(&with(&idp.claims(roles), "iat", json!(iat)));
    let old = token(&["koval-admin"], now - 100);
    assert_eq!(get(&app, "/admin/tokens", &old).await.status, 200);
    assert_eq!(get(&app, "/jobs", &token(&["koval-read"], now - 50)).await.status, 200);
    assert_eq!(get(&app, "/admin/tokens", &old).await.status, 403);

    let lines: Vec<Value> = read::files(&dir)
        .unwrap()
        .iter()
        .flat_map(|p| read::Lines::open(p).unwrap().map(|l| serde_json::from_slice(&l.unwrap().bytes).unwrap()).collect::<Vec<_>>())
        .collect();
    let named = |event: &str| lines.iter().filter(|l| l["event"] == json!(event)).collect::<Vec<_>>();
    let digest = koval_log::event::Digest::of(&bytes);
    assert!(named("roles.loaded").iter().any(|l| l.to_string().contains(digest.as_str())), "{lines:#?}");
    let refused: Vec<_> = named("access").into_iter().filter(|l| l["action"] == json!("account.read") && l["allowed"] == json!(false)).collect();
    assert_eq!(refused.len(), 1, "{lines:#?}");
}

/// Who counts as an administrator that remains follows the role file at once:
/// nobody who can never sign in again as themselves keeps the last one from
/// being the last.
#[tokio::test]
async fn administrators_follow_the_role_file() {
    let mut content = google(json!([person("ada", &["koval-admin"]), person("eva", &["koval-admin"]), person("bob", &["koval-build"])]));
    let file = File::new(&content);
    let v = file.verifier();
    let conn = Mutex::new(db::init_db(":memory:").unwrap());
    let row = |sub: &str| {
        let c = conn.lock().unwrap();
        db::upsert_principal(&c, GOOGLE, sub, db::KIND_PERSON, "oidc:x", "t").unwrap().0.id
    };
    let (ada, eva) = (row("ada"), row("eva"));
    for id in [ada, eva] {
        crate::acts::note_person(&conn.lock().unwrap(), id, true, "rights.grant:all").unwrap();
    }
    let admins = || -> Vec<i64> {
        let c = conn.lock().unwrap();
        let mut s = c.prepare("SELECT person FROM act_people WHERE admin = 1 ORDER BY person").unwrap();
        let rows = s.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    file.reload(&v, &conn).unwrap();
    assert_eq!(admins(), [ada, eva]);
    // Taken out of the file: not counted from this moment on.
    content["providers"][0]["people"] = json!([person("ada", &["koval-admin"]), person("bob", &["koval-build"])]);
    file.write(&content);
    file.reload(&v, &conn).unwrap();
    assert_eq!(admins(), [ada]);
    // Another number for everybody: nobody of before comes back.
    content["providers"][0]["subject_at"] = json!(["employee"]);
    content["providers"][0]["subject_never_reused"] = json!(true);
    file.write(&content);
    file.reload(&v, &conn).unwrap();
    assert_eq!(admins(), Vec::<i64>::new());
}

/// What root's command and the next start read about the provider follows a
/// reload, so that a start after it takes nobody for renumbered.
#[tokio::test]
async fn a_reload_is_known_to_the_next_start() {
    let mut content = google(json!([person("ada", &["koval-admin"])]));
    let file = File::new(&content);
    let v = file.verifier();
    let conn = db::init_db(":memory:").unwrap();
    let (_, key) = crate::factors::start(&conn, &file.dir, GOOGLE, "sub", 8080, &|_| None).unwrap();
    drop(key);
    let conn = Mutex::new(conn);
    content["providers"][0]["subject_at"] = json!(["employee"]);
    content["providers"][0]["subject_never_reused"] = json!(true);
    file.write(&content);
    file.reload(&v, &conn).unwrap();
    let conn = conn.into_inner().unwrap();
    let id = db::upsert_principal(&conn, GOOGLE, "ada", db::KIND_PERSON, "oidc:x", "t").unwrap().0.id;
    crate::acts::note_person(&conn, id, true, "rights.grant:all").unwrap();
    let facts = crate::factors::Facts::read(&conn).unwrap().unwrap();
    assert_eq!((facts.issuer.as_str(), facts.subject_at.as_str()), (GOOGLE, "employee"));
}

/// Only people of the provider in force, with a role that still gives it, are
/// administrators that remain.
#[tokio::test]
async fn administrators_are_of_the_provider_and_the_map_in_force() {
    let conn = Mutex::new(db::init_db(":memory:").unwrap());
    let admin = |issuer: &str, sub: &str| {
        let c = conn.lock().unwrap();
        let id = db::upsert_principal(&c, issuer, sub, db::KIND_PERSON, "oidc:x", "t").unwrap().0.id;
        crate::acts::note_person(&c, id, true, "rights.grant:all").unwrap();
        id
    };
    let admins = || -> Vec<i64> {
        let c = conn.lock().unwrap();
        let mut s = c.prepare("SELECT person FROM act_people WHERE admin = 1 ORDER BY person").unwrap();
        let rows = s.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let mut content = microsoft();
    let ours = content["providers"][0]["issuer"].as_str().unwrap().to_string();
    let file = File::new(&content);
    let v = file.verifier();
    let (_old, ada) = (admin("https://old.example", "ada"), admin(&ours, "ada"));
    file.reload(&v, &conn).unwrap();
    assert_eq!(admins(), [ada], "the other provider's people cannot sign in");
    // No role of the token gives it any more, only the file's line of eva.
    content["providers"][0]["map"] = json!([{"provider_role": "Koval.Admin", "koval_roles": ["koval-build"]}]);
    content["providers"][0]["people"] = json!([person("eva", &["koval-admin"])]);
    file.write(&content);
    file.reload(&v, &conn).unwrap();
    assert_eq!(admins(), Vec::<i64>::new());
}
