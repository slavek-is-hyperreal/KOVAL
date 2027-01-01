//! Tests of the role file: one test per row of the tables of the design
//! (actions; situations of the mapping file), the two examples, made-up tokens
//! and hostile claims. All names, numbers and addresses here are made up.

use super::*;
use serde_json::{json, Value};

const KEYCLOAK: &str = include_str!("testdata/role-mapping.example.json");
const GOOGLE: &str = include_str!("testdata/role-mapping.google.example.json");
const ISS: &str = "https://id.example.org/realms/koval";
const TENANT: &str = "11111111-2222-3333-4444-555555555555";

/// What the three names meant before there was a mapping: the measure of the built-in one.
struct Roles {
    read: bool,
    build: bool,
    admin: bool,
}

impl Roles {
    fn from_names<'a>(names: impl Iterator<Item = &'a str> + Clone) -> Roles {
        let has = |name| names.clone().any(|n| n == name);
        let admin = has("koval-admin");
        let build = admin || has("koval-build");
        Roles { read: build || has("koval-read"), build, admin }
    }
}

fn no_plugins() -> PluginActions {
    PluginActions::new()
}

fn load_with(text: &str, env_issuer: Option<&str>, allow_no_admin: bool, plugins: &PluginActions) -> Result<RoleMap, Refusal> {
    read(text.as_bytes())?.check(&Checks { env_issuer, allow_no_admin, plugins })
}

fn load(text: &str) -> Result<RoleMap, Refusal> {
    load_with(text, None, false, &no_plugins())
}

/// The smallest good file, as a value to change.
fn base() -> Value {
    json!({"schema": 1, "providers": [{
        "issuer": ISS, "audience": "koval-api",
        "map": [
            {"provider_role": "koval-read", "koval_roles": ["koval-read"]},
            {"provider_role": "koval-build", "koval_roles": ["koval-build"]},
            {"provider_role": "koval-admin", "koval_roles": ["koval-admin"]}
        ],
        "clients": {
            "koval-cli": {"ceiling": ["koval-admin"], "protected_place": true},
            "koval-panel": {"ceiling": ["koval-admin"], "protected_place": true},
            "gui": {}
        }
    }]})
}

fn changed(edit: impl FnOnce(&mut Value)) -> String {
    let mut v = base();
    edit(&mut v);
    serde_json::to_string_pretty(&v).unwrap()
}

fn with_provider(edit: impl FnOnce(&mut Value)) -> String {
    changed(|v| edit(&mut v["providers"][0]))
}

/// The file is refused and the message names `field`.
#[track_caller]
fn refused(text: &str, field: &str) -> Refusal {
    match load(text) {
        Ok(_) => panic!("accepted: {text}"),
        Err(e) => {
            assert!(e.field().contains(field) || e.to_string().contains(field), "{e} does not name {field}");
            assert!(e.line() >= 1, "{e}");
            e
        }
    }
}

/// An access token in Keycloak's shape (seen with 26.8.3, fale/raporty/t2a.md).
fn keycloak(azp: &str, roles: &[&str]) -> Value {
    json!({"iss": ISS, "aud": "koval-api", "sub": "aaaaaaaa-0000-0000-0000-000000000001", "azp": azp,
           "typ": "Bearer", "iat": 1, "exp": 2, "acr": "1", "sid": "s",
           "preferred_username": "made.up", "resource_access": {"koval-api": {"roles": roles}}})
}

fn ask(map: &RoleMap, claims: &Value) -> Result<Decision, Refused> {
    map.decide(claims, Some("JWT"), None, &no_plugins())
}

fn may(d: &Decision, action: &str) -> Option<Scope> {
    d.rights().iter().find(|r| r.action() == action).map(|r| r.scope())
}

/// (action, scope) of a decision, for comparing.
fn set(d: &Decision) -> Vec<(String, Scope)> {
    d.rights().iter().map(|r| (r.action().to_string(), r.scope())).collect()
}

fn within(small: &Decision, big: &Decision) -> bool {
    small.rights().iter().all(|r| may(big, r.action()).is_some_and(|s| s >= r.scope()))
}

// ---- the table of actions (WZORCE 8), one row per line -------------------

#[test]
fn the_table_of_actions_is_the_one_of_the_design() {
    // name, scopes, read, build, admin, dangerous
    let rows: &[(&str, &str, &str, &str, &str, bool)] = &[
        ("self.read", "own", "own", "own", "own", false),
        ("job.read", "own all", "own", "own", "all", false),
        ("artifact.read", "own all", "own", "own", "all", false),
        ("job.plan", "own", "-", "own", "own", false),
        ("job.create", "own", "-", "own", "own", false),
        ("job.cancel", "own all", "-", "own", "all", false),
        ("guard.allow", "own all", "-", "-", "all", false),
        ("pgo.read", "own", "own", "own", "own", false),
        ("pgo.write", "own", "-", "own", "own", false),
        ("webhook.create", "own", "-", "own", "own", false),
        ("webhook.read", "own", "own", "own", "own", false),
        ("webhook.delete", "own", "own", "own", "own", false),
        ("account.read", "all", "-", "-", "all", false),
        ("account.block", "all", "-", "-", "all", false),
        ("plugin.read", "global", "global", "global", "global", false),
        ("plugin.import", "all", "-", "-", "all", false),
        ("plugin.stop", "all", "-", "-", "all", false),
        ("cache.purge", "own", "-", "own", "own", false),
        ("pair.create", "own", "-", "own", "own", false),
        ("pair.revoke", "own", "-", "own", "own", false),
        ("factor.read", "own all", "-", "-", "own", false),
        ("factor.remove", "own", "own", "own", "own", false),
        ("notice.write", "own", "-", "-", "own", false),
        ("invite.write", "all", "-", "-", "all", false),
        ("audit.read", "all", "-", "-", "all", false),
        ("plugin.authorize", "all", "-", "-", "all", true),
        ("plugin.remove", "all", "-", "-", "all", true),
        ("admin.lock", "all", "-", "-", "all", true),
        ("notice.lower", "own", "-", "-", "own", true),
        ("factor.enrol", "own all", "-", "-", "all", true),
        ("policy.write", "all", "-", "-", "all", true),
        ("rights.grant", "all", "-", "-", "all", true),
        ("key.revoke", "all", "-", "-", "all", true),
        ("data.purge", "all", "-", "-", "all", true),
    ];
    let word = |s: Option<Scope>| s.map(|s| s.word()).unwrap_or("-").to_string();
    for (name, scopes, read, build, admin, dangerous) in rows {
        let a = action(name).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(a.scopes.iter().map(|s| s.word()).collect::<Vec<_>>().join(" "), *scopes, "{name}");
        assert_eq!(
            [Bundle::Read, Bundle::Build, Bundle::Admin].map(|b| word(a.in_bundle(b))),
            [read, build, admin].map(|s| s.to_string()),
            "{name}"
        );
        assert_eq!(a.dangerous, *dangerous, "{name}");
    }
    assert_eq!(ACTIONS.len(), rows.len(), "an action without a row here");
}

#[test]
fn every_bundle_contains_the_one_below() {
    for a in ACTIONS {
        assert!(a.in_bundle(Bundle::Read) <= a.in_bundle(Bundle::Build), "{}", a.name);
        assert!(a.in_bundle(Bundle::Build) <= a.in_bundle(Bundle::Admin), "{}", a.name);
        assert!(a.in_bundle(Bundle::Admin).is_some(), "{}: nobody has it", a.name);
    }
}

// ---- the examples ---------------------------------------------------------

#[test]
fn the_keycloak_example_loads_and_means_what_it_says() {
    // One action of a plugin that is not installed: a warning, nothing more.
    let m = load_with(KEYCLOAK, Some(ISS), false, &no_plugins()).unwrap();
    assert_eq!(m.warnings().len(), 1);
    assert!(m.warnings()[0].english().contains("doctor.report.read"));
    assert_eq!((m.issuer(), m.audience(), m.algorithm(), m.token_kind()), (ISS, Some("koval-api"), Algorithm::Es384, TokenKind::Access));

    let admin = ask(&m, &keycloak("koval-cli", &["koval-admin"])).unwrap();
    assert_eq!((may(&admin, "job.read"), may(&admin, "plugin.authorize")), (Some(Scope::All), Some(Scope::All)));
    assert!(admin.protected_place());
    assert_eq!(admin.kind(), Kind::Person);
    assert_eq!((admin.issuer(), admin.subject()), (ISS, "aaaaaaaa-0000-0000-0000-000000000001"));

    let sec = ask(&m, &keycloak("koval-panel", &["company-security"])).unwrap();
    assert_eq!((may(&sec, "job.read"), may(&sec, "audit.read"), may(&sec, "job.create")), (Some(Scope::All), Some(Scope::All), None));

    let tooling = ask(&m, &keycloak("koval-panel", &["company-tooling"])).unwrap();
    assert_eq!((may(&tooling, "job.create"), may(&tooling, "plugin.import"), may(&tooling, "plugin.authorize")), (Some(Scope::Own), Some(Scope::All), None));
    assert_eq!(tooling.koval_roles(), ["koval-build", "plugin-keeper"]);
}

#[test]
fn auditor_under_a_build_ceiling_sees_only_own_jobs() {
    let m = load(KEYCLOAK).unwrap();
    let d = ask(&m, &keycloak("somebody-elses-gui", &["company-security"])).unwrap();
    assert_eq!(may(&d, "job.read"), Some(Scope::Own));
    assert_eq!((may(&d, "audit.read"), may(&d, "self.read"), may(&d, "plugin.read")), (None, Some(Scope::Own), Some(Scope::Global)));
    assert!(!d.protected_place());
}

#[test]
fn every_right_names_the_role_it_comes_from() {
    let m = load(KEYCLOAK).unwrap();
    let d = ask(&m, &keycloak("koval-cli", &["koval-read", "company-security"])).unwrap();
    let from = |a: &str| d.rights().iter().find(|r| r.action() == a).unwrap().from().iter().map(|s| s.role.clone()).collect::<Vec<_>>();
    // Only the auditor gives "all"; both give self.read.
    assert_eq!(from("job.read"), ["auditor"]);
    assert_eq!(from("self.read"), ["auditor", "koval-read"]);
    assert_eq!(from("artifact.read"), ["koval-read"]);
    assert!(d.rights().iter().all(|r| r.from().iter().all(|s| matches!(&s.by, By::Map(p) if p == "company-security" || p == "koval-read"))));
}

#[test]
fn what_is_beyond_the_build_bundle_is_marked_for_the_own_factor() {
    let m = load(KEYCLOAK).unwrap();
    let d = ask(&m, &keycloak("koval-cli", &["koval-admin"])).unwrap();
    for r in d.rights() {
        let in_build = action(r.action()).unwrap().in_bundle(Bundle::Build);
        assert_eq!(r.needs_factor(), in_build.is_none_or(|s| s < r.scope()), "{}", r.action());
    }
    assert!(d.holds_bundle(Bundle::Admin));
}

#[test]
fn a_program_that_is_not_protected_never_confirms_but_may_ask() {
    // WZORCE 8 (ceilings) and PACZKA 5 (one way, like BLIK): asking is open to
    // every client of the file, the right to do it is not.
    let m = load(&with_provider(|p| p["clients"]["koval-panel"] = json!({"ceiling": ["koval-admin"]}))).unwrap();
    let d = ask(&m, &keycloak("koval-panel", &["koval-admin"])).unwrap();
    assert_eq!((may(&d, "plugin.authorize"), may(&d, "job.read")), (None, Some(Scope::All)));
    assert!(d.may_ask("plugin.authorize"));
    let gui = ask(&m, &keycloak("gui", &["koval-admin"])).unwrap();
    assert!(gui.may_ask("data.purge") && may(&gui, "data.purge").is_none());
    assert!(!ask(&m, &keycloak("gui", &["koval-build"])).unwrap().may_ask("data.purge"));
    assert!(!d.may_ask("job.create"), "not a dangerous act");
}

#[test]
fn the_google_example_takes_roles_from_people() {
    let m = load(GOOGLE).unwrap();
    assert_eq!((m.algorithm(), m.token_kind(), m.audience()), (Algorithm::Rs256, TokenKind::Id, None));
    let cli = "000000000000-cli.apps.googleusercontent.com";
    // Claims as listed for Google's ID token:
    // https://developers.google.com/identity/openid-connect/openid-connect#an-id-tokens-payload
    let token = |sub: &str, email: &str| {
        json!({"iss": "https://accounts.google.com", "aud": cli, "azp": cli, "sub": sub, "email": email,
               "email_verified": true, "name": "Made Up", "iat": 1, "exp": 2, "nonce": "n"})
    };
    let admin = ask(&m, &token("000000000000000000001", "a@example.org")).unwrap();
    assert!(admin.protected_place() && may(&admin, "policy.write").is_some());
    let two = ask(&m, &token("000000000000000000002", "b@example.org")).unwrap();
    assert_eq!(two.koval_roles(), ["auditor", "koval-build"]);
    assert_eq!((may(&two, "job.create"), may(&two, "job.read"), may(&two, "account.block")), (Some(Scope::Own), Some(Scope::All), None));
    // The right e-mail with another number is another person, with nothing.
    let stranger = ask(&m, &token("000000000000000000003", "a@example.org")).unwrap();
    assert!(stranger.rights().is_empty() && !stranger.has_any());
    assert_eq!(stranger.subject(), "000000000000000000003");
}

#[test]
fn googles_id_token_must_be_made_for_one_of_our_programs() {
    let m = load(GOOGLE).unwrap();
    let cli = "000000000000-cli.apps.googleusercontent.com";
    let ok = json!({"iss": "https://accounts.google.com", "aud": cli, "sub": "000000000000000000001"});
    assert!(ask(&m, &ok).unwrap().has_any());
    for (field, value) in [
        ("aud", json!("999-foreign.apps.googleusercontent.com")),
        ("aud", json!([cli, "999-foreign.apps.googleusercontent.com"])),
        ("aud", json!([[cli]])),
        ("azp", json!("000000000000-panel.apps.googleusercontent.com")),
        ("azp", json!(7)),
        // Google also documents the issuer without the scheme: only the exact one passes.
        ("iss", json!("accounts.google.com")),
        ("sub", json!(1)),
    ] {
        let mut t = ok.clone();
        t[field] = value.clone();
        assert!(ask(&m, &t).is_err(), "{field} {value}");
    }
}

#[test]
fn a_service_of_google_is_told_apart_by_azp_and_sub() {
    // The shape of a Google service account's ID token is taken from PACZKA
    // 5.2 and WZORCE 8, not checked against Google's page.
    let text = GOOGLE.replace("\"people\": [", "\"services\": [{\"client\": \"ci\", \"subject\": \"100000000000000000009\"}],\n      \"people\": [");
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["providers"][0]["services"][0]["koval_roles"] = json!(["koval-admin"]);
    let m = load(&v.to_string()).unwrap();
    let token = json!({"iss": "https://accounts.google.com", "aud": "https://koval.example", "azp": "100000000000000000009", "sub": "100000000000000000009"});
    let d = m.decide(&token, Some("JWT"), Some("https://koval.example"), &no_plugins()).unwrap();
    assert_eq!((d.kind(), d.client()), (Kind::Service, "ci"));
    assert_eq!((may(&d, "job.create"), may(&d, "account.block")), (Some(Scope::Own), None), "no ceiling written: build");
    assert!(m.decide(&token, Some("JWT"), Some("https://other.example"), &no_plugins()).is_err());
    assert!(m.decide(&token, Some("JWT"), None, &no_plugins()).is_err());
    let mut other = token.clone();
    other["azp"] = json!("100000000000000000008");
    assert!(m.decide(&other, Some("JWT"), Some("https://koval.example"), &no_plugins()).is_err());
}

// ---- Microsoft ------------------------------------------------------------

fn ms_issuer() -> String {
    format!("https://login.microsoftonline.com/{TENANT}/v2.0")
}

fn microsoft_file(edit: impl FnOnce(&mut Value)) -> String {
    with_provider(|p| {
        p["issuer"] = json!(ms_issuer());
        p["audience"] = json!("99999999-8888-7777-6666-555555555555");
        p["sign_in_algs"] = json!(["RS256"]);
        p["subject_at"] = json!(["oid"]);
        p["roles_at"] = json!(["roles"]);
        p["services"] = json!([{"client": "cccccccc-0000-0000-0000-000000000001", "subject": "dddddddd-0000-0000-0000-000000000001"}]);
        p["clients"] = json!({
            "koval-cli": {"id": "eeeeeeee-0000-0000-0000-000000000001", "ceiling": ["koval-admin"], "protected_place": true},
            "koval-panel": {"id": "eeeeeeee-0000-0000-0000-000000000002", "ceiling": ["koval-admin"], "protected_place": true}
        });
        edit(p)
    })
}

/// A version 2.0 access token, with the claims of
/// https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference
fn ms_user() -> Value {
    json!({"iss": ms_issuer(), "aud": "99999999-8888-7777-6666-555555555555", "tid": TENANT, "ver": "2.0",
           "azp": "eeeeeeee-0000-0000-0000-000000000001", "azpacr": "0", "scp": "access_as_user",
           "sub": "pairwise-value", "oid": "bbbbbbbb-0000-0000-0000-000000000001", "roles": ["koval-build"],
           "preferred_username": "made.up@example.org", "iat": 1, "nbf": 1, "exp": 2})
}

/// An app-only token; `idtyp` = `app` as at
/// https://learn.microsoft.com/en-us/entra/identity-platform/optional-claims-reference
fn ms_app() -> Value {
    json!({"iss": ms_issuer(), "aud": "99999999-8888-7777-6666-555555555555", "tid": TENANT, "ver": "2.0",
           "azp": "cccccccc-0000-0000-0000-000000000001", "azpacr": "2", "idtyp": "app",
           "sub": "dddddddd-0000-0000-0000-000000000001", "oid": "dddddddd-0000-0000-0000-000000000001", "roles": ["koval-build"]})
}

#[test]
fn microsoft_names_a_person_by_oid_and_marks_services() {
    let m = load(&microsoft_file(|_| {})).unwrap();
    let person = ask(&m, &ms_user()).unwrap();
    assert_eq!((person.kind(), person.subject()), (Kind::Person, "bbbbbbbb-0000-0000-0000-000000000001"));
    assert_eq!(may(&person, "job.create"), Some(Scope::Own));
    // Two `sub` with one `oid` are one person.
    let mut again = ms_user();
    again["sub"] = json!("another-pairwise-value");
    assert_eq!(ask(&m, &again).unwrap().subject(), person.subject());
    // `idtyp` = `user` can be switched on for people.
    again["idtyp"] = json!("user");
    assert_eq!(ask(&m, &again).unwrap().kind(), Kind::Person);

    let app = ask(&m, &ms_app()).unwrap();
    assert_eq!((app.kind(), app.client()), (Kind::Service, "cccccccc-0000-0000-0000-000000000001"));

    let without = |mut t: Value, k: &str| {
        t.as_object_mut().unwrap().remove(k);
        t
    };
    let with = |mut t: Value, k: &str, v: Value| {
        t[k] = v;
        t
    };
    for (why, t) in [
        ("no oid, never another field", without(ms_user(), "oid")),
        ("person without scp", without(ms_user(), "scp")),
        ("person marked as app", with(ms_user(), "idtyp", json!("app"))),
        ("unknown idtyp", with(ms_user(), "idtyp", json!("device"))),
        ("person's token through the service's client", with(ms_user(), "azp", json!("cccccccc-0000-0000-0000-000000000001"))),
        ("service without the mark", without(ms_app(), "idtyp")),
        ("service with scp", with(ms_app(), "scp", json!("x"))),
        ("service with another subject", with(ms_app(), "oid", json!("dddddddd-0000-0000-0000-000000000002"))),
        ("another tenant", with(ms_user(), "tid", json!("22222222-2222-3333-4444-555555555555"))),
        ("no tenant", without(ms_user(), "tid")),
    ] {
        assert!(ask(&m, &t).is_err(), "{why}");
    }
}

#[test]
fn issuers_of_microsoft_have_one_form() {
    for bad in [
        "https://login.microsoftonline.com/common/v2.0",
        "https://login.microsoftonline.com/organizations/v2.0",
        "https://login.microsoftonline.com/consumers/v2.0",
        "https://login.microsoftonline.com/example.onmicrosoft.com/v2.0",
        "https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0",
        "https://login.microsoftonline.com/11111111-2222-3333-4444-555555555555",
        "https://login.microsoftonline.com/11111111-2222-3333-4444-555555555555/v2.0/",
        "https://LOGIN.microsoftonline.com/11111111-2222-3333-4444-555555555555/v2.0",
        "https://login.microsoftonline.com:443/11111111-2222-3333-4444-555555555555/v2.0",
        "https://login.microsoftonline.com./11111111-2222-3333-4444-555555555555/v2.0",
        "https://login.microsoftonline.us/11111111-2222-3333-4444-555555555555/v2.0",
        "https://login.microsoft.com/11111111-2222-3333-4444-555555555555/v2.0",
        "https://sts.windows.net/11111111-2222-3333-4444-555555555555/",
        "https://made.ciamlogin.com/11111111-2222-3333-4444-555555555555/v2.0",
        "https://made.b2clogin.com/11111111-2222-3333-4444-555555555555/v2.0/",
        "https://login.partner.microsoftonline.cn/11111111-2222-3333-4444-555555555555/v2.0",
        "https://login.chinacloudapi.cn/11111111-2222-3333-4444-555555555555/v2.0",
    ] {
        refused(&microsoft_file(|p| p["issuer"] = json!(bad)), "issuer");
    }
    refused(&microsoft_file(|p| p["subject_at"] = json!(["sub"])), "subject_at");
    refused(&microsoft_file(|p| drop(p.as_object_mut().unwrap().remove("subject_at"))), "subject_at");
}

// ---- the reader -----------------------------------------------------------

#[test]
fn unknown_repeated_and_missing_fields_are_refused_with_line_and_name() {
    for (text, field) in [
        (changed(|v| v["extra"] = json!(1)), "extra"),
        (with_provider(|p| p["jwks_uri"] = json!("https://x.example")), "jwks_uri"),
        (with_provider(|p| p["map"][0]["deny"] = json!(true)), "deny"),
        // Was in a draft of the design for a day: no longer a field.
        (with_provider(|p| p["clients"]["gui"]["return_to"] = json!("https://gui.example.org/")), "return_to"),
        (with_provider(|p| p["clients"]["gui"]["celing"] = json!([])), "celing"),
        (changed(|v| drop(v.as_object_mut().unwrap().remove("schema"))), "schema"),
        (changed(|v| drop(v.as_object_mut().unwrap().remove("providers"))), "providers"),
        (with_provider(|p| drop(p.as_object_mut().unwrap().remove("issuer"))), "issuer"),
        (with_provider(|p| drop(p.as_object_mut().unwrap().remove("audience"))), "audience"),
        (with_provider(|p| drop(p.as_object_mut().unwrap().remove("clients"))), "clients"),
        (with_provider(|p| drop(p["map"][0].as_object_mut().unwrap().remove("koval_roles"))), "koval_roles"),
        (with_provider(|p| drop(p["map"][0].as_object_mut().unwrap().remove("provider_role"))), "provider_role"),
        (changed(|v| v["schema"] = json!(2)), "schema"),
        (changed(|v| v["schema"] = json!("1")), "schema"),
        (changed(|v| v["providers"] = json!({})), "providers"),
    ] {
        refused(&text, field);
    }
    let twice = "{\n  \"schema\": 1,\n  \"providers\": [],\n  \"providers\": []\n}";
    assert_eq!(refused(twice, "providers").line(), 4);
    // The same name written with an escape is the same name; so is a repeated
    // client or role, which a map would silently overwrite.
    refused("{\"schema\": 1, \"\\u0073chema\": 1, \"providers\": []}", "schema");
    let cli = KEYCLOAK.replace("\"somebody-elses-gui\"", "\"koval-cli\"");
    refused(&cli, "koval-cli");
    let role = KEYCLOAK.replace("\"plugin-keeper\": {", "\"auditor\": {");
    refused(&role, "auditor");
}

#[test]
fn the_line_of_a_wrong_value_is_the_line_it_stands_on() {
    let text = KEYCLOAK.replace("[\"koval-build\", \"plugin-keeper\"]", "[\"koval-build\", \"plugin-kepeer\"]");
    let line = text.lines().position(|l| l.contains("plugin-kepeer")).unwrap() + 1;
    let e = refused(&text, "providers[0].map[4].koval_roles");
    assert_eq!(e.line(), line);
    assert!(e.to_string().contains("plugin-kepeer"), "{e}");
}

#[test]
fn size_depth_and_form_are_bounded() {
    assert!(read(&vec![b' '; MAX_FILE + 1]).is_err());
    assert!(read("[".repeat(10_000).as_bytes()).is_err());
    for bad in ["", "{", "{}x", "{\"schema\":1,}", "[1]", "\u{feff}{}", "{\"schema\": 1 /* c */}"] {
        assert!(load(bad).is_err(), "{bad:?}");
    }
    assert!(read(b"{\"a\": \"\xff\"}").is_err());
    refused(&with_provider(|p| p["map"][0]["provider_role"] = json!("x".repeat(3000))), "provider_role");
    // Text of strangers ends on root's terminal: no control or direction signs.
    for bad in ["a\u{1b}[2J", "a\nb", "a\u{202e}b", "a\u{2066}b", "a\u{200b}b", "a\u{34f}b", "a\u{3164}b"] {
        refused(&with_provider(|p| p["map"][0]["provider_role"] = json!(bad)), "provider_role");
        refused(&changed(|v| v["roles"] = json!({"r": {"description": bad, "allow": []}})), "description");
    }
}

// ---- the table of situations (WZORCE 8), one test per row -----------------

#[test]
fn row_one_provider_with_an_exact_issuer() {
    refused(&changed(|v| v["providers"] = json!([])), "providers");
    let two = changed(|v| {
        let mut p = v["providers"][0].clone();
        p["issuer"] = json!("https://two.example.org");
        v["providers"].as_array_mut().unwrap().push(p);
    });
    assert!(refused(&two, "providers[1]").to_string().contains("this version"));
    let same = changed(|v| {
        let p = v["providers"][0].clone();
        v["providers"].as_array_mut().unwrap().push(p);
    });
    assert!(refused(&same, "issuer").to_string().contains("twice"));
    for bad in ["http://idp.example", "idp.example", "", "https://idp.example/?x"] {
        refused(&with_provider(|p| p["issuer"] = json!(bad)), "issuer");
    }
    let m = load(&changed(|_| {})).unwrap();
    for other in [format!("{ISS}/"), ISS.to_uppercase(), "https://evil.example".into()] {
        let mut t = keycloak("koval-cli", &["koval-admin"]);
        t["iss"] = json!(other);
        assert!(ask(&m, &t).is_err(), "{other}");
    }
    let mut t = keycloak("koval-cli", &["koval-admin"]);
    t["aud"] = json!("another-server");
    assert!(ask(&m, &t).is_err());
    t["aud"] = json!(["account", "koval-api"]);
    assert!(ask(&m, &t).is_ok());
}

fn today() -> Today<'static> {
    Today {
        issuer: ISS,
        audience: "koval-api",
        role_client: "koval-api",
        cli_client_id: "koval-cli",
        allowed_clients: &["koval-cli", "koval-panel", "other-app", "ci-bot"],
        service_clients: &["ci-bot"],
    }
}

#[test]
fn row_without_a_file_the_built_in_mapping_is_todays_effect() {
    let m = RoleMap::built_in(&today());
    let names = ["koval-read", "koval-build", "koval-admin", "auditor"];
    for mask in 0..16u32 {
        let roles: Vec<&str> = (0..4).filter(|i| mask & (1 << i) != 0).map(|i| names[i]).collect();
        let today = Roles::from_names(roles.iter().copied());
        for client in ["koval-cli", "koval-panel", "other-app", "ci-bot"] {
            let d = ask(&m, &keycloak(client, &roles)).unwrap();
            let limited = !client.starts_with("koval-");
            assert_eq!(d.has_any(), today.read, "{client} {roles:?}");
            assert_eq!(d.holds_bundle(Bundle::Read), today.read, "{client} {roles:?}");
            assert_eq!(d.holds_bundle(Bundle::Build), today.build, "{client} {roles:?}");
            assert_eq!(d.holds_bundle(Bundle::Admin), today.admin && !limited, "{client} {roles:?}");
            assert_eq!(d.protected_place(), !limited);
            // A service account of the environment stays one: no codes, no factor.
            assert_eq!(d.kind(), if client == "ci-bot" { Kind::Service } else { Kind::Person });
        }
    }
    assert!(ask(&m, &keycloak("unlisted", &["koval-admin"])).is_err());
    // Today's settings decide the names and the place of the roles.
    let mine = RoleMap::built_in(&Today { role_client: "rc", cli_client_id: "my-cli", allowed_clients: &["my-cli", "koval-cli"], service_clients: &[], ..today() });
    let mut t = keycloak("my-cli", &[]);
    t["resource_access"] = json!({"rc": {"roles": ["koval-admin"]}});
    assert!(ask(&mine, &t).unwrap().protected_place());
    t["azp"] = json!("koval-cli");
    assert!(!ask(&mine, &t).unwrap().protected_place(), "with another CLI name, koval-cli is any client");
    t["azp"] = json!("koval-panel");
    assert!(ask(&mine, &t).is_err(), "not on today's list");
    assert_eq!(mine.cli_client(), Some("my-cli"));
}

#[test]
fn row_a_broken_file_is_never_replaced_by_a_default() {
    for (text, field) in [
        (with_provider(|p| p["map"][0]["koval_roles"] = json!(["koval-root"])), "koval-root"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["job.raed:own"]}})), "job.raed"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["self.write"]}})), "self.write"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["job.read"]}})), "job.read"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["job.read:every"]}})), "job.read:every"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["job.plan:all"]}})), "job.plan:all"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["audit.read:own"]}})), "audit.read:own"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["job.*"]}})), "job.*"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["*"]}})), "*"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["koval.anything.at_all"]}})), "koval.anything"),
        (changed(|v| v["roles"] = json!({"r": {"allow": ["self.read", "self.read"]}})), "self.read"),
        (changed(|v| v["roles"] = json!({"r": {}})), "allow"),
        (changed(|v| v["roles"] = json!({"koval-admin": {"allow": []}})), "koval-admin"),
        (changed(|v| v["roles"] = json!({"Koval Admin": {"allow": []}})), "Koval Admin"),
        (changed(|v| v["roles"] = json!({"koval-\u{430}dmin": {"allow": []}})), "roles"),
        (with_provider(|p| p["map"].as_array_mut().unwrap().push(json!({"provider_role": "koval-read", "koval_roles": ["koval-admin"]}))), "provider_role"),
    ] {
        refused(&text, field);
    }
    // An issuer that ends in a slash, written the same in both places.
    let slashed = with_provider(|p| p["issuer"] = json!("https://id.example.org/"));
    assert!(load_with(&slashed, Some("https://id.example.org/"), false, &no_plugins()).is_ok());
    assert!(load_with(&slashed, Some("https://id.example.org"), false, &no_plugins()).is_err());
    // Another issuer than the one still set in the environment.
    assert!(load_with(KEYCLOAK, Some(ISS), false, &no_plugins()).is_ok());
    assert!(load_with(KEYCLOAK, Some(&format!("{ISS}/")), false, &no_plugins()).is_ok(), "today's setting loses its last slash");
    let e = load_with(KEYCLOAK, Some("https://other.example"), false, &no_plugins()).err().unwrap();
    assert!(e.to_string().contains("KOVAL_OIDC_ISSUER") && e.field().contains("issuer"));
    assert!(load_with(KEYCLOAK, Some("  "), false, &no_plugins()).is_ok(), "an empty setting is none");
}

fn doctor() -> PluginActions {
    PluginActions::from([("doctor.report.read".to_string(), vec![Bundle::Read])])
}

#[test]
fn row_an_action_of_a_plugin_that_is_not_installed_gives_nothing() {
    let text = changed(|v| {
        v["roles"] = json!({"r": {"allow": ["doctor.report.read", "doctor.check.run"]}});
        v["providers"][0]["map"].as_array_mut().unwrap().push(json!({"provider_role": "x", "koval_roles": ["r"]}));
    });
    let m = load(&text).unwrap();
    assert_eq!(m.warnings().len(), 2);
    let d = ask(&m, &keycloak("koval-cli", &["x"])).unwrap();
    assert!(d.rights().is_empty());
    let installed = load_with(&text, None, false, &doctor()).unwrap();
    assert_eq!(installed.warnings().len(), 1);
}

/// A file that gives somebody an action of a plugin gives more, whether the
/// plugin is enabled at this moment or not.
#[test]
fn an_action_of_a_plugin_counts_when_two_files_are_compared() {
    let with = |allow: Value| {
        load(&changed(|v| {
            v["roles"] = json!({"r": {"allow": allow}});
            v["providers"][0]["map"].as_array_mut().unwrap().push(json!({"provider_role": "x", "koval_roles": ["r"]}));
        }))
        .unwrap()
    };
    let (less, more) = (with(json!(["plugin.read"])), with(json!(["plugin.read", "doctor.report.read"])));
    assert!(compare(&less, &more, &no_plugins()).gives_more());
    assert!(!compare(&more, &less, &no_plugins()).gives_more());
}

#[test]
fn actions_of_plugins_follow_grants_and_ceilings() {
    let plugins = PluginActions::from([
        ("doctor.report.read".to_string(), vec![Bundle::Read]),
        ("doctor.check.run".to_string(), vec![Bundle::Admin]),
    ]);
    let m = load_with(KEYCLOAK, None, false, &plugins).unwrap();
    let get = |client: &str, role: &str| m.decide(&keycloak(client, &[role]), None, None, &plugins).unwrap();
    // Granted to read: every bundle inherits it.
    for role in ["koval-read", "koval-build", "koval-admin", "company-support"] {
        assert!(may(&get("somebody-elses-gui", role), "doctor.report.read").is_some(), "{role}");
    }
    assert!(may(&get("koval-cli", "koval-build"), "doctor.check.run").is_none());
    assert!(may(&get("koval-cli", "koval-admin"), "doctor.check.run").is_some());
    assert!(may(&get("somebody-elses-gui", "koval-admin"), "doctor.check.run").is_none(), "the ceiling");
    // Uninstalled between the load and the request: gone.
    assert!(may(&ask(&m, &keycloak("koval-cli", &["koval-admin"])).unwrap(), "doctor.check.run").is_none());
}

#[test]
fn row_unknown_roles_give_nothing_and_unlisted_clients_are_refused() {
    let m = load(KEYCLOAK).unwrap();
    let d = ask(&m, &keycloak("koval-cli", &["offline_access", "uma_authorization"])).unwrap();
    assert!(!d.has_any() && d.rights().is_empty() && d.subject().starts_with("aaaa"));
    for client in ["koval-gui", "Koval-CLI", "koval-cli ", "", "koval\u{2010}cli"] {
        assert!(ask(&m, &keycloak(client, &["koval-admin"])).is_err(), "{client:?}");
    }
}

#[test]
fn row_protected_place_and_high_ceilings_belong_to_our_two_programs() {
    for edit in [json!({"protected_place": true}), json!({"ceiling": ["koval-admin"]}), json!({"ceiling": ["koval-build", "koval-admin"]})] {
        refused(&with_provider(|p| p["clients"]["gui"] = edit.clone()), "gui");
    }
    for bad in [json!({"ceiling": ["auditor"]}), json!({"ceiling": []}), json!({"ceiling": "koval-build"}), json!({"protected_place": "yes"}), json!({"id": "other"})] {
        refused(&with_provider(|p| p["clients"]["gui"] = bad.clone()), "gui");
    }
    refused(&with_provider(|p| p["clients"]["koval-cli"]["ceiling"] = json!(["koval-admin", "koval-read"])), "ceiling");
    // Another name at another provider.
    let m = load(&with_provider(|p| p["clients"]["koval-cli"]["id"] = json!("abc123"))).unwrap();
    assert!(ask(&m, &keycloak("abc123", &["koval-admin"])).unwrap().protected_place());
    assert!(ask(&m, &keycloak("koval-cli", &["koval-admin"])).is_err());
    assert_eq!(m.cli_client(), Some("abc123"));
    refused(&with_provider(|p| p["clients"]["koval-cli"]["id"] = json!("gui")), "gui");
    refused(&with_provider(|p| p["clients"]["koval-cli"]["id"] = json!("koval-panel")), "koval-panel");
    // A ceiling that is not written means the build bundle; "read" is lower.
    let low = load(&with_provider(|p| p["clients"]["koval-panel"] = json!({"ceiling": ["koval-read"]}))).unwrap();
    let d = ask(&low, &keycloak("koval-panel", &["koval-admin"])).unwrap();
    assert!(may(&d, "job.create").is_none() && may(&d, "job.read") == Some(Scope::Own));
    let d = ask(&low, &keycloak("gui", &["koval-admin"])).unwrap();
    assert!(d.holds_bundle(Bundle::Build) && !d.holds_bundle(Bundle::Admin));
}

#[test]
fn row_roles_at_and_client_at_are_paths_of_names() {
    for bad in [json!([]), json!("groups"), json!("a.b"), json!(["a", "b", "c", "d", "e", "f"]), json!([""]), json!([1]), json!([["a"]])] {
        for field in ["roles_at", "client_at", "subject_at"] {
            refused(&with_provider(|p| p[field] = bad.clone()), field);
        }
    }
    for (path, claims) in [
        (json!(["groups"]), json!({"groups": ["koval-build"]})),
        (json!(["roles"]), json!({"roles": ["koval-build"]})),
        (json!(["https://koval.example/roles"]), json!({"https://koval.example/roles": ["koval-build"]})),
        (json!(["a.b"]), json!({"a.b": ["koval-build"]})),
    ] {
        let m = load(&with_provider(|p| {
            p["roles_at"] = path.clone();
            p["client_at"] = json!(["client_id"]);
        }))
        .unwrap();
        // RFC 9068: `client_id`, header type `at+jwt`.
        let mut t = json!({"iss": ISS, "aud": "koval-api", "sub": "u1", "client_id": "koval-cli", "jti": "x"});
        for (k, v) in claims.as_object().unwrap() {
            t[k] = v.clone();
        }
        let d = m.decide(&t, Some("at+jwt"), None, &no_plugins()).unwrap();
        assert_eq!(may(&d, "job.create"), Some(Scope::Own), "{path}");
    }
    // A dot in a path step is a name, never a way down.
    let m = load(&with_provider(|p| p["roles_at"] = json!(["a.b"]))).unwrap();
    let mut t = keycloak("koval-cli", &[]);
    t["a"] = json!({"b": ["koval-admin"]});
    let d = ask(&m, &t).unwrap();
    assert!(!d.has_any() && d.roles_missing());
    for client in [json!(["koval-cli"]), json!(1), json!(null), json!({"a": "koval-cli"})] {
        let mut t = keycloak("koval-cli", &["koval-admin"]);
        t["azp"] = client.clone();
        assert!(ask(&m, &t).unwrap_err().to_string().contains("azp"), "{client}");
    }
}

#[test]
fn row_token_types() {
    let m = load(&changed(|_| {})).unwrap();
    let t = keycloak("koval-cli", &["koval-admin"]);
    let mut bare = t.clone();
    bare.as_object_mut().unwrap().remove("typ");
    for header in [None, Some("JWT"), Some("at+jwt"), Some("jwt")] {
        assert!(m.decide(&bare, header, None, &no_plugins()).is_ok(), "{header:?}");
    }
    for header in ["ID", "dpop+jwt", "logout+jwt", ""] {
        assert!(m.decide(&bare, Some(header), None, &no_plugins()).is_err(), "{header:?}");
    }
    // The header counts also beside a good `typ` in the body.
    assert!(m.decide(&t, Some("JWT"), None, &no_plugins()).is_ok());
    assert!(m.decide(&t, Some("logout+jwt"), None, &no_plugins()).is_err());
    for body in [json!("ID"), json!("Refresh"), json!(1), json!(null)] {
        let mut t = t.clone();
        t["typ"] = body.clone();
        assert!(ask(&m, &t).is_err(), "{body}");
    }
    // The audience keeps ID tokens out: it is never a client's name.
    for bad in ["koval-cli", "koval-panel", "gui"] {
        refused(&with_provider(|p| p["audience"] = json!(bad)), "audience");
    }
    refused(&with_provider(|p| {
        p["audience"] = json!("x1");
        p["clients"]["koval-cli"]["id"] = json!("x1");
    }), "audience");
}

#[test]
fn row_subject_at() {
    let m = load(&with_provider(|p| {
        p["subject_at"] = json!(["uid"]);
        p["subject_never_reused"] = json!(true);
    })).unwrap();
    let mut t = keycloak("koval-cli", &["koval-read"]);
    assert!(ask(&m, &t).unwrap_err().to_string().contains("uid"), "never `sub` instead");
    t["uid"] = json!("u-7");
    assert_eq!(ask(&m, &t).unwrap().subject(), "u-7");
    for bad in [json!(""), json!(7), json!(["u-7"]), json!(null), json!("x".repeat(256)), json!("a\u{0}b")] {
        t["uid"] = bad.clone();
        assert!(ask(&m, &t).is_err(), "{bad}");
    }
}

#[test]
fn row_services() {
    let ok = json!({"client": "ci", "subject": "s-9"});
    let file = |s: Value| with_provider(|p| p["services"] = json!([s]));
    let m = load(&file(ok.clone())).unwrap();
    let mut t = keycloak("ci", &["koval-admin"]);
    t["sub"] = json!("s-9");
    let d = ask(&m, &t).unwrap();
    assert_eq!((d.kind(), d.protected_place()), (Kind::Service, false));
    assert!(d.holds_bundle(Bundle::Build) && !d.holds_bundle(Bundle::Admin));
    // A person's token through a service's client.
    t["sub"] = json!("s-10");
    assert!(ask(&m, &t).is_err());
    // The same subject through a person's client is a person.
    let mut t = keycloak("koval-cli", &["koval-read"]);
    t["sub"] = json!("s-9");
    assert_eq!(ask(&m, &t).unwrap().kind(), Kind::Person);

    // Root's own decision: a ceiling above build; still never a dangerous act.
    let high = load(&file(json!({"client": "ci", "subject": "s-9", "ceiling": ["koval-admin"], "koval_roles": ["koval-admin"]}))).unwrap();
    let mut t = keycloak("ci", &[]);
    t["sub"] = json!("s-9");
    let d = ask(&high, &t).unwrap();
    assert!(may(&d, "account.block").is_some() && d.rights().iter().all(|r| !action(r.action()).unwrap().dangerous && !r.needs_factor()));
    assert!(!d.may_ask("plugin.authorize"));
    assert!(matches!(d.rights()[0].from()[0].by, By::Service));

    for (bad, field) in [
        (json!({"client": "gui", "subject": "s"}), "gui"),
        (json!({"client": "koval-cli", "subject": "s"}), "koval-cli"),
        (json!({"client": "ci"}), "subject"),
        (json!({"subject": "s"}), "client"),
        (json!({"client": "ci", "subject": "s", "protected_place": true}), "protected_place"),
        (json!({"client": "ci", "subject": "s", "koval_roles": []}), "koval_roles"),
    ] {
        refused(&file(bad), field);
    }
    refused(&with_provider(|p| p["services"] = json!([ok.clone(), ok.clone()])), "services[1]");
    refused(&with_provider(|p| {
        p["services"] = json!([ok.clone()]);
        p["people"] = json!([{"subject": "s-9", "koval_roles": ["koval-admin"]}]);
    }), "s-9");
}

#[test]
fn row_sign_in_algs() {
    assert_eq!(load(&changed(|_| {})).unwrap().algorithm(), Algorithm::Es384);
    let weak = load(&with_provider(|p| p["sign_in_algs"] = json!(["RS256"]))).unwrap();
    assert!(weak.algorithm() == Algorithm::Rs256 && weak.warnings()[0].english().contains("weaker"));
    for bad in [
        json!([]), json!(["none"]), json!(["HS256"]), json!(["ES256"]), json!(["EdDSA"]), json!(["ES512"]), json!(["PS256"]), json!(["es384"]),
        json!(["ES384 "]), json!(["ES384", "RS256"]), json!(["ES384", "ES384"]), json!("ES384"), json!(["ML-DSA-87"]),
    ] {
        let e = refused(&with_provider(|p| p["sign_in_algs"] = bad.clone()), "sign_in_algs");
        assert!(e.line() > 1);
    }
}

#[test]
fn row_token_access_or_id() {
    refused(&with_provider(|p| p["token"] = json!("refresh")), "token");
    refused(&with_provider(|p| p["token"] = json!("id")), "audience");
    refused(&with_provider(|p| {
        p["token"] = json!("id");
        p.as_object_mut().unwrap().remove("audience");
        p["client_at"] = json!(["azp"]);
    }), "client_at");
}

#[test]
fn row_people_add_to_the_token_and_the_ceiling_cuts() {
    let m = load(&changed(|v| {
        v["roles"] = json!({"auditor": {"allow": ["audit.read", "job.read:all"]}});
        v["providers"][0]["people"] = json!([{"subject": "aaaaaaaa-0000-0000-0000-000000000001", "koval_roles": ["auditor"], "note": "n"}]);
    }))
    .unwrap();
    let d = ask(&m, &keycloak("koval-cli", &["koval-build"])).unwrap();
    assert_eq!((may(&d, "job.create"), may(&d, "job.read")), (Some(Scope::Own), Some(Scope::All)));
    let job_read = d.rights().iter().find(|r| r.action() == "job.read").unwrap();
    assert!(job_read.from().iter().all(|s| s.role == "auditor" && matches!(s.by, By::People)));
    let d = ask(&m, &keycloak("gui", &["koval-build"])).unwrap();
    assert_eq!((may(&d, "job.create"), may(&d, "job.read"), may(&d, "audit.read")), (Some(Scope::Own), Some(Scope::Own), None));

    let person = |v: Value| with_provider(|p| p["people"] = v);
    for (bad, field) in [
        (json!([{"subject": "s", "koval_roles": ["ghost"]}]), "ghost"),
        (json!([{"subject": "s", "koval_roles": ["koval-read", "koval-read"]}]), "koval_roles"),
        (json!([{"subject": "s", "koval_roles": []}]), "koval_roles"),
        (json!([{"subject": "s", "koval_roles": ["koval-read"]}, {"subject": "s", "koval_roles": ["koval-build"]}]), "people[1]"),
        (json!([{"koval_roles": ["koval-read"]}]), "subject"),
        (json!([{"subject": "", "koval_roles": ["koval-read"]}]), "subject"),
        (json!([{"subject": "s", "koval_roles": ["koval-read"], "email": "a@example.org"}]), "email"),
    ] {
        refused(&person(bad), field);
    }
}

#[test]
fn row_an_admin_line_is_demanded() {
    let none = with_provider(|p| drop(p["map"].as_array_mut().unwrap().pop()));
    assert!(load(&none).err().unwrap().to_string().contains("koval-admin"));
    assert!(load_with(&none, None, true, &no_plugins()).is_ok());
    // A service with the role does not count: no person can then administer.
    let service = with_provider(|p| {
        p["map"].as_array_mut().unwrap().pop();
        p["services"] = json!([{"client": "ci", "subject": "s", "koval_roles": ["koval-admin"], "ceiling": ["koval-admin"]}]);
    });
    assert!(load(&service).is_err());
}

// ---- hostile claims -------------------------------------------------------

#[test]
fn hostile_claims_give_nothing() {
    let m = load(&changed(|_| {})).unwrap();
    let long = "x".repeat(1 << 20);
    for roles in [
        json!([["koval-admin"]]),
        json!(["koval-admin", 5]),
        json!(["koval-admin", null]),
        json!("koval-admin"),
        json!({"koval-admin": true}),
        json!(1),
        json!([long]),
        json!(["Koval-Admin", "KOVAL-ADMIN", "koval-admin ", "koval\u{2010}admin", "koval-\u{430}dmin", "koval-admin\u{0}", "koval.admin"]),
        Value::Array(vec![json!("koval-admin"); 100_000]),
    ] {
        let mut t = keycloak("koval-cli", &[]);
        t["resource_access"] = json!({"koval-api": {"roles": roles}});
        let d = ask(&m, &t).unwrap();
        assert!(!d.has_any(), "{}", d.rights().len());
    }
    for access in [json!(null), json!([]), json!("koval-api"), json!({"koval-api": []}), json!({"koval-api.roles": ["koval-admin"]}), json!({"other": {"roles": ["koval-admin"]}})] {
        let mut t = keycloak("koval-cli", &[]);
        t["resource_access"] = access;
        assert!(!ask(&m, &t).unwrap().has_any());
    }
    for claims in [json!(null), json!([keycloak("koval-cli", &["koval-admin"])]), json!("x"), json!({})] {
        assert!(ask(&m, &claims).is_err());
    }
    // Places a person can write into (realm roles, groups, name) are not read.
    let mut t = keycloak("koval-cli", &[]);
    t["realm_access"] = json!({"roles": ["koval-admin"]});
    t["roles"] = json!(["koval-admin"]);
    t["preferred_username"] = json!("koval-admin");
    assert!(!ask(&m, &t).unwrap().has_any());
}

#[test]
fn nobody_gets_more_by_a_wrong_line() {
    let good = load(KEYCLOAK).unwrap();
    let tokens: Vec<Value> = ["koval-cli", "koval-panel", "somebody-elses-gui"]
        .iter()
        .flat_map(|c| ["koval-read", "koval-build", "company-security", "company-support", "nothing"].map(|r| keycloak(c, &[r])))
        .collect();
    let lines: Vec<&str> = KEYCLOAK.lines().collect();
    let mut loaded = 0;
    // Every line doubled, and every line left out.
    for i in 0..lines.len() {
        for doubled in [true, false] {
            let mut new = lines.clone();
            if doubled {
                new.insert(i, lines[i]);
            } else {
                new.remove(i);
            }
            let Ok(m) = load_with(&new.join("\n"), None, true, &no_plugins()) else { continue };
            loaded += 1;
            for t in &tokens {
                if let Ok(d) = ask(&m, t) {
                    let before = ask(&good, t).unwrap();
                    assert!(within(&d, &before), "line {} {}: {:?} > {:?}", i + 1, doubled, set(&d), set(&before));
                }
            }
        }
    }
    assert!(loaded > 0, "the test looked at nothing");
}

// ---- the comparison -------------------------------------------------------

#[test]
fn a_comparison_says_who_gains_what_and_from_which_role() {
    let old = load(&changed(|_| {})).unwrap();
    let new = load(KEYCLOAK).unwrap();
    let c = compare(&old, &new, &no_plugins());
    assert!(c.gives_more());
    let text = c.show(koval_lang::Lang::ENGLISH);
    assert!(text.contains("job.read:all from auditor"), "{text}");
    assert!(text.contains("company-security"), "{text}");
    assert!(text.contains("roles that the provider adds in a token are not known here"), "{text}");
    assert!(c.changes().iter().any(|c| c.gives_more && c.what == What::MapLine && c.key == "company-security"));
    assert!(c.changes().iter().any(|c| c.gives_more && c.what == What::Client && c.key == "somebody-elses-gui"));

    let back = compare(&new, &old, &no_plugins());
    assert!(back.changes().iter().any(|c| !c.gives_more && c.what == What::MapLine && c.key == "company-security"));

    let same = compare(&new, &new, &no_plugins());
    assert!(same.changes().is_empty() && !same.gives_more());
    assert!(!same.entries().is_empty(), "the rights of every entry are listed also without a change");
}

#[test]
fn a_comparison_shows_in_red_what_changes_persons_and_signatures() {
    let old = load(&changed(|_| {})).unwrap();
    let new = load(&with_provider(|p| {
        p["subject_at"] = json!(["uid"]);
        p["subject_never_reused"] = json!(true);
        p["sign_in_algs"] = json!(["RS256"]);
        p["services"] = json!([{"client": "ci", "subject": "s", "ceiling": ["koval-admin"], "koval_roles": ["koval-admin"]}]);
        p["people"] = json!([{"subject": "n-1", "koval_roles": ["koval-build"]}]);
    }))
    .unwrap();
    let c = compare(&old, &new, &no_plugins());
    let red = |what: What| c.changes().iter().any(|c| c.what == what && c.red);
    assert!(red(What::SubjectAt) && red(What::Algorithm) && red(What::Service));
    let text = c.show(koval_lang::Lang::ENGLISH);
    assert!(text.contains("no own factor"), "{text}");
    assert!(c.changes().iter().any(|c| c.what == What::Person && c.key == "n-1" && c.gives_more));
}

#[test]
fn a_changed_field_of_the_provider_may_give_more() {
    let old = load(&changed(|_| {})).unwrap();
    for (field, value) in [
        ("issuer", json!("https://two.example.org")),
        ("audience", json!("other-api")),
        ("roles_at", json!(["groups"])),
        ("client_at", json!(["client_id"])),
        ("subject_at", json!(["uid"])),
        ("sign_in_algs", json!(["RS256"])),
    ] {
        let new = load(&with_provider(|p| {
            p[field] = value.clone();
            if field == "subject_at" {
                p["subject_never_reused"] = json!(true);
            }
        }))
        .unwrap();
        let c = compare(&old, &new, &no_plugins());
        assert!(c.gives_more() && c.changes().len() == 1 && c.changes()[0].red, "{field}");
    }
}

#[test]
fn a_comparison_speaks_polish_and_every_text_is_translated() {
    let old = RoleMap::built_in(&today());
    let new = load(KEYCLOAK).unwrap();
    let c = compare(&old, &new, &no_plugins());
    let pl = koval_lang::Lang::find("pl").unwrap();
    assert_ne!(c.show(pl), c.show(koval_lang::Lang::ENGLISH));
    assert!(c.show(pl).contains("job.read:all"), "names stay");
    assert_eq!(crate::LANGUAGES.faults(), Vec::<String>::new());
    // Every text of this module has a Polish one.
    for source in [include_str!("file.rs"), include_str!("decide.rs"), include_str!("diff.rs"), include_str!("json.rs")] {
        // Written in two pieces: `scripts/lang.py` reads this file too.
        for part in source.split(concat!("text!", "(")).skip(1) {
            let Some(rest) = part.trim_start().strip_prefix('"') else { continue };
            let mut end = 0;
            let b = rest.as_bytes();
            while b[end] != b'"' {
                end += if b[end] == b'\\' { 2 } else { 1 };
            }
            let english = rest[..end].replace("\\\"", "\"").replace("\\n", "\n");
            assert!(crate::LANGUAGES.lookup(pl, &english).is_some(), "no Polish for: {english}");
        }
    }
}

// ---- second round ---------------------------------------------------------

/// OpenID Connect Core 1.0, 5.7: only `sub` with `iss` is stable and unique.
#[test]
fn a_persons_number_is_one_that_is_never_given_to_another() {
    let with = |at: Value, promise: Option<Value>| {
        with_provider(|p| {
            p["subject_at"] = at;
            if let Some(v) = promise {
                p["subject_never_reused"] = v;
            }
        })
    };
    assert!(load(&with(json!(["sub"]), None)).unwrap().warnings().is_empty());
    refused(&with(json!(["uid"]), None), "subject_never_reused");
    refused(&with(json!(["uid"]), Some(json!(false))), "subject_never_reused");
    refused(&with(json!(["uid"]), Some(json!("yes"))), "subject_never_reused");
    refused(&with(json!(["sub"]), Some(json!(true))), "subject_never_reused");
    let promised = load(&with(json!(["uid"]), Some(json!(true)))).unwrap();
    assert!(promised.warnings().iter().any(|w| w.english().contains("uid")), "said at each start");
    // Nobody can promise it for what a person or an administrator changes.
    for name in ["email", "Email", "preferred_username", "upn", "unique_name", "name", "nickname", "given_name", "phone_number", "username", "login", "mail"] {
        for at in [json!([name]), json!(["user", name])] {
            refused(&with(at, Some(json!(true))), "subject_at");
        }
    }
    refused(&microsoft_file(|p| p["subject_never_reused"] = json!(true)), "subject_never_reused");
}

#[test]
fn an_access_token_and_an_id_token_do_not_stand_for_each_other() {
    let google = load(GOOGLE).unwrap();
    let client = "000000000000-cli.apps.googleusercontent.com";
    let id = json!({"iss": "https://accounts.google.com", "aud": client, "azp": client, "sub": "000000000000000000001", "iat": 1, "exp": 2, "at_hash": "x", "nonce": "n"});
    let with = |t: &Value, name: &str, v: Value| {
        let mut t = t.clone();
        t[name] = v;
        t
    };
    for header in [None, Some("JWT")] {
        assert!(google.decide(&id, header, None, &no_plugins()).is_ok());
    }
    assert!(ask(&google, &with(&id, "typ", json!("ID"))).is_ok(), "as Keycloak marks its ID tokens");
    for header in ["at+jwt", "application/at+jwt"] {
        assert!(google.decide(&id, Some(header), None, &no_plugins()).is_err(), "{header}");
    }
    assert!(ask(&google, &with(&id, "typ", json!("Bearer"))).is_err());

    let access = load(&changed(|_| {})).unwrap();
    let t = keycloak("koval-cli", &["koval-read"]);
    assert!(access.decide(&t, Some("application/at+jwt"), None, &no_plugins()).is_ok(), "RFC 9068, 4");
    // OpenID Connect Core 1.0, 3.1.3.6 and 3.3.2.11: claims of ID tokens alone.
    for name in ["at_hash", "c_hash"] {
        assert!(ask(&access, &with(&t, name, json!("x"))).is_err(), "{name}");
    }
    assert!(ask(&access, &with(&t, "nonce", json!("n"))).is_ok(), "Keycloak before 25 put it into both");
}

/// A program that signs in for itself is no person, whatever list it is in.
#[test]
fn a_program_without_a_person_is_no_person() {
    let m = load(&changed(|_| {})).unwrap();
    let built_in = RoleMap::built_in(&today());
    let t = |edit: Value| {
        let mut t = keycloak("koval-panel", &["koval-admin"]);
        for (k, v) in edit.as_object().unwrap() {
            t[k] = v.clone();
        }
        t
    };
    for mark in [
        json!({"preferred_username": "service-account-koval-panel"}),
        json!({"clientHost": "192.0.2.1", "clientAddress": "192.0.2.1"}),
        json!({"sub": "koval-panel"}),
        json!({"sub": "koval-panel@clients"}),
        json!({"gty": "client-credentials"}),
    ] {
        for m in [&m, &built_in] {
            assert!(ask(m, &t(mark.clone())).is_err(), "{mark}");
        }
    }
    // RFC 9068, 2.2: `client_id` stands in every access token.
    for person in [json!({"client_id": "koval-panel"}), json!({"preferred_username": "service-account-ada"})] {
        assert_eq!(ask(&m, &t(person)).unwrap().kind(), Kind::Person);
    }
    // One that is listed as a service still is one.
    let mut ci = keycloak("ci-bot", &["koval-build"]);
    ci["preferred_username"] = json!("service-account-ci-bot");
    assert_eq!(ask(&built_in, &ci).unwrap().kind(), Kind::Service);
}

#[test]
fn a_file_that_lets_no_administrator_through_is_refused() {
    let only = |clients: Value| with_provider(|p| p["clients"] = clients);
    for clients in [json!({"koval-cli": {}}), json!({"koval-cli": {"protected_place": true}, "gui": {}}), json!({"koval-panel": {"ceiling": ["koval-read"]}})] {
        let e = refused(&only(clients.clone()), "clients");
        assert!(e.to_string().contains("koval-admin"), "{clients}: {e}");
        assert!(load_with(&only(clients), None, true, &no_plugins()).is_ok());
    }
    let open = load(&only(json!({"koval-cli": {"ceiling": ["koval-admin"]}}))).unwrap();
    assert!(open.warnings().iter().any(|w| w.english().contains("protected_place")));
    refused(&microsoft_file(|p| {
        p["token"] = json!("id");
        p.as_object_mut().unwrap().remove("audience");
    }), "token");
    // Google puts no roles into its tokens, so a line of `map` leads nobody anywhere.
    let google = |edit: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_str(GOOGLE).unwrap();
        edit(&mut v["providers"][0]);
        serde_json::to_string_pretty(&v).unwrap()
    };
    refused(
        &google(&|p| {
            p["people"] = json!([]);
            p["map"] = json!([{"provider_role": "admins", "koval_roles": ["koval-admin"]}]);
        }),
        "providers",
    );
    let idle = load(&google(&|p| p["services"] = json!([{"client": "nightly", "subject": "5005"}]))).unwrap();
    assert!(idle.warnings().iter().any(|w| w.english().contains("nightly")), "a service without any role");
}

#[test]
fn a_blank_at_the_end_of_a_name_is_refused() {
    for bad in [" x", "x ", "x\u{a0}"] {
        for (file, field) in [
            (with_provider(|p| p["audience"] = json!(bad)), "audience"),
            (with_provider(|p| p["map"][0]["provider_role"] = json!(bad)), "provider_role"),
            (with_provider(|p| p["people"] = json!([{"subject": bad, "koval_roles": ["koval-read"]}])), "subject"),
            (with_provider(|p| p["clients"]["koval-cli"]["id"] = json!(bad)), "id"),
            (with_provider(|p| p["clients"][bad] = json!({})), "clients"),
            (with_provider(|p| p["services"] = json!([{"client": "ci", "subject": bad}])), "subject"),
            (with_provider(|p| p["services"] = json!([{"client": bad, "subject": "s"}])), "client"),
            (with_provider(|p| p["roles_at"] = json!([bad])), "roles_at"),
        ] {
            refused(&file, field);
        }
    }
    // Inside it may stand: some providers have such roles.
    assert!(load(&with_provider(|p| p["map"][0]["provider_role"] = json!("Koval readers"))).is_ok());
}
