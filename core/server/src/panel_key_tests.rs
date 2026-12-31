//! The panel's own key over HTTP: a place for its requests, and no right.

use crate::factors_tests::{net, Net, ADDRESS};
use crate::oidc_tests::with;
use crate::panel_key::{self, PanelKey};
use crate::parts_tests::{admin, computer, now, open, raw, signed};
use axum::body::Body;
use base64::Engine as _;
use koval_provenance::proof::{FactorKey, Level, Request as Said};
use serde_json::{json, Value};

pub(crate) fn public_file(key: &FactorKey) -> String {
    format!("{} {}\n", panel_key::PUBLIC, base64::engine::general_purpose::STANDARD.encode(key.public_key()))
}

/// Entered by root, for the client koval-panel.
pub(crate) fn enter(n: &Net) -> FactorKey {
    let key = FactorKey::generate().unwrap();
    let of = PanelKey::of_file(&public_file(&key)).unwrap();
    panel_key::write(&n.conn.lock().unwrap(), Some(&of)).unwrap();
    key
}

/// A sign-in at the panel.
pub(crate) fn at_panel(n: &Net, sub: &str, roles: &[&str]) -> String {
    let claims = with(&with(&n.idp.claims(roles), "sub", json!(sub)), "preferred_username", json!(sub));
    n.key.mint(&with(&claims, "azp", json!("koval-panel")))
}

pub(crate) fn proof(key: &FactorKey, method: &str, path: &str, token: &str, body: &str) -> String {
    let digest = |b: &[u8]| koval_provenance::digest::sha384(b);
    key.sign_request(&Said { method, path, body: digest(body.as_bytes()), token: digest(token.as_bytes()), server: ADDRESS }, Level::Full, now()).unwrap()
}

pub(crate) async fn by(n: &Net, key: &FactorKey, method: &str, path: &str, token: &str, body: &str) -> (u16, Value) {
    raw(n, method, path, token, Body::from(body.to_string()), &[&proof(key, method, path, token, body)]).await
}

#[tokio::test]
async fn the_panel_has_a_place_and_no_open_part() {
    let n = net().await;
    let anna = at_panel(&n, "anna", &["koval-admin"]);
    let stranger = FactorKey::generate().unwrap();
    assert_eq!(by(&n, &stranger, "GET", "/acts", &anna, "").await.1["reason"], "part", "no key is entered");
    let key = enter(&n);
    assert_eq!(by(&n, &stranger, "GET", "/acts", &anna, "").await.1["reason"], "part");
    assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[]).await.1["reason"], "place");
    assert_eq!(by(&n, &key, "GET", "/acts", &anna, "").await.0, 200);

    // A wish asked for by the panel is proven; its text needs a factor all the same.
    let wish = json!({"act": "rights.grant", "object": "1"}).to_string();
    let (status, asked) = by(&n, &key, "POST", "/acts", &anna, &wish).await;
    assert_eq!(status, 202, "{asked}");
    assert_eq!(by(&n, &key, "GET", "/acts", &anna, "").await.1["acts"][0]["proven"], true);
    let number = asked["number"].as_str().unwrap();
    for what in ["show", "refuse", "disown"] {
        assert_eq!(by(&n, &key, "POST", &format!("/acts/{number}/{what}"), &anna, "{}").await.1["reason"], "no_factor", "{what}");
    }
    // What needs an open part does not take the panel's key for one.
    computer(&n, "anna").await;
    let id = n.count("SELECT id FROM factors");
    assert_eq!(by(&n, &key, "DELETE", &format!("/factors/{id}"), &anna, "").await.1["reason"], "part");
    assert_eq!(by(&n, &key, "DELETE", "/parts", &anna, "").await.1["reason"], "part");
    assert_eq!(by(&n, &key, "POST", "/admin/root-acts/seen", &anna, "{\"ids\": []}").await.1["reason"], "part");
    assert_eq!(by(&n, &key, "GET", "/whoami", &anna, "").await.1["part"], Value::Null);
    assert_eq!(n.count("SELECT COUNT(*) FROM factors WHERE removed_at IS NULL"), 1);
}

#[tokio::test]
async fn the_key_is_good_for_the_panels_sign_ins_and_one_request_each() {
    let n = net().await;
    let key = enter(&n);
    // Taken from another program.
    let elsewhere = admin(&n, "anna");
    // The server knows her, so that nothing else is the reason.
    assert_eq!(raw(&n, "GET", "/factors", &elsewhere, Body::empty(), &[]).await.0, 200);
    assert_eq!(by(&n, &key, "GET", "/acts", &elsewhere, "").await.1["reason"], "part");
    let anna = at_panel(&n, "anna", &["koval-admin"]);
    assert_eq!(by(&n, &key, "GET", "/acts", &anna, "").await.0, 200);
    let once = proof(&key, "GET", "/acts", &anna, "");
    let send = |path: &'static str, body: &'static str| {
        let (n, anna, once) = (&n, &anna, &once);
        async move { raw(n, "GET", path, anna, Body::from(body), &[once]).await }
    };
    for (path, body) in [("/acts?x=1", ""), ("/acts", "x"), ("/whoami", "")] {
        assert_eq!(send(path, body).await.1["reason"], "proof", "{path}");
    }
    assert_eq!(send("/acts", "").await.0, 200);
    assert_eq!(send("/acts", "").await.1["reason"], "proof", "twice");
    // Of another person.
    let bob = at_panel(&n, "bob", &["koval-admin"]);
    assert_eq!(raw(&n, "GET", "/acts", &bob, Body::empty(), &[&proof(&key, "GET", "/acts", &anna, "")]).await.0, 403);
}

#[tokio::test]
async fn another_key_counts_at_once_and_a_computer_is_left_alone() {
    let n = net().await;
    let old = enter(&n);
    let anna = at_panel(&n, "anna", &["koval-admin"]);
    // The server knows a person from their first request on.
    assert_eq!(raw(&n, "GET", "/factors", &anna, Body::empty(), &[]).await.0, 200);
    assert_eq!(by(&n, &old, "GET", "/acts", &anna, "").await.0, 200);
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let new = enter(&n);
    assert_eq!(by(&n, &old, "GET", "/acts", &anna, "").await.0, 403);
    assert_eq!(by(&n, &new, "GET", "/acts", &anna, "").await.0, 200);
    panel_key::write(&n.conn.lock().unwrap(), None).unwrap();
    assert_eq!(by(&n, &new, "GET", "/acts", &anna, "").await.0, 403);
    assert_eq!(signed(&n, &part, "GET", "/acts", &admin(&n, "anna"), "").await.0, 200);
}

#[test]
fn only_a_public_key_is_entered() {
    let key = FactorKey::generate().unwrap();
    let file = public_file(&key);
    let of = PanelKey::of_file(&file).unwrap();
    assert_eq!(of.id(), key.id());
    assert!(of.name().starts_with("koval-panel ") && of.name().len() == 20);
    let secret = format!("koval-panel-key-v1 {}", base64::engine::general_purpose::STANDARD.encode(key.public_key()));
    for bad in ["", "x", &secret, &file[..200], file.trim_start_matches(panel_key::PUBLIC)] {
        assert!(PanelKey::of_file(bad).is_err(), "{:.40}", bad);
    }
}
