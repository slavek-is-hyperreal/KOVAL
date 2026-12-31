//! Over HTTP, with real tokens and the key of an added computer.

use super::*;
use crate::acts::root::Origin;
use crate::factors_tests::{net, Net};
use crate::parts_tests::{admin, computer, open, signed};
use axum::body::Body;
use koval_provenance::proof::Level;
use tower::ServiceExt as _;

fn did(n: &Net, act: &str, origin: &Origin) {
    let line = Line { en: format!("Root did {act}."), pl: format!("Root zrobił {act}.") };
    root::note(&n.conn.lock().unwrap(), act, "x 1", &line, origin).unwrap();
}

/// Status, the header, the body.
async fn ask(n: &Net, method: &str, path: &str, token: &str, body: Value) -> (u16, Option<String>, Value) {
    let r = axum::http::Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}")).header("content-type", "application/json");
    let answer = n.app.clone().oneshot(r.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let (status, header) = (answer.status().as_u16(), answer.headers().get(HEADER).map(|v| v.to_str().unwrap().to_string()));
    let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    (status, header, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn each_administrator_is_told_until_that_one_has_seen_it() {
    let n = net().await;
    let (ada, eva, bob) = (admin(&n, "ada"), admin(&n, "eva"), n.token("bob", &["koval-build"]));
    assert_eq!(ask(&n, "GET", "/whoami", &ada, Value::Null).await.1, None, "nothing was done yet");
    did(&n, "plugin.authorize", &Origin { sudo: Some("slawek".into()), release: None });
    did(&n, "plugin.stop", &Origin { sudo: None, release: Some("0.1.0".into()) });
    // On any answer, and to nobody who may not read it.
    for (who, want) in [(&ada, Some("2")), (&eva, Some("2")), (&bob, None)] {
        assert_eq!(ask(&n, "GET", "/whoami", who, Value::Null).await.1.as_deref(), want);
    }
    assert_eq!(ask(&n, "GET", "/admin/root-acts", &bob, Value::Null).await.0, 403);
    let (status, _, v) = ask(&n, "GET", "/admin/root-acts", &ada, Value::Null).await;
    assert_eq!((status, &v["unseen"], v["acts"].as_array().unwrap().len()), (200, &json!(2), 2));
    let (first, second) = (&v["acts"][0], &v["acts"][1]);
    assert_eq!((&first["by"], &first["sudo_claims"], &first["text"]["pl"]), (&json!("root"), &json!("slawek"), &json!("Root zrobił plugin.authorize.")));
    assert_eq!((&second["by"], &second["release"]), (&json!("release list"), &json!("0.1.0")));
    // Reading is not seeing; and only what was named is seen.
    assert_eq!(ask(&n, "GET", "/admin/root-acts", &ada, Value::Null).await.1.as_deref(), Some("2"));
    let (status, header, v) = ask(&n, "POST", "/admin/root-acts/seen", &ada, json!({"ids": [first["id"], 77]})).await;
    assert_eq!((status, header.as_deref(), &v["unseen"]), (200, Some("1"), &json!(1)));
    did(&n, "account.block", &Origin::default());
    assert_eq!(ask(&n, "GET", "/admin/root-acts", &ada, Value::Null).await.2["acts"].as_array().unwrap().len(), 2, "what came later is new");
    assert_eq!(ask(&n, "GET", "/whoami", &eva, Value::Null).await.1.as_deref(), Some("3"), "nobody hides it from another");
    // All of it stays readable.
    let v = ask(&n, "GET", "/admin/root-acts?all=true", &ada, Value::Null).await.2;
    assert_eq!((v["acts"].as_array().unwrap().len(), &v["acts"][0]["act"]), (3, &json!("account.block")));
    assert_eq!(ask(&n, "GET", &format!("/admin/root-acts?all=true&before={}", second["id"]), &ada, Value::Null).await.2["acts"].as_array().unwrap().len(), 1);
    for bad in [json!({}), json!({"ids": "all"}), json!({"ids": [1], "all": true}), json!({"ids": vec![1; 101]})] {
        assert_eq!(ask(&n, "POST", "/admin/root-acts/seen", &ada, bad).await.0, 422);
    }
    assert_eq!(ask(&n, "POST", "/admin/root-acts/seen", &bob, json!({"ids": [1]})).await.0, 403);
}

/// Whoever has only stolen a sign-in cannot put it out of the person's sight.
#[tokio::test]
async fn with_a_computer_only_the_open_part_says_seen() {
    let n = net().await;
    let key = computer(&n, "ada").await;
    let ada = admin(&n, "ada");
    did(&n, "account.unblock", &Origin::default());
    // The code for the computer was root's too.
    let acts = ask(&n, "GET", "/admin/root-acts", &ada, Value::Null).await.2["acts"].clone();
    let of = |field: &str| acts.as_array().unwrap().iter().map(|a| a[field].clone()).collect::<Vec<_>>();
    assert_eq!(of("act"), ["factor.code", "account.unblock"]);
    let body = json!({"ids": of("id")});
    let (status, _, v) = ask(&n, "POST", "/admin/root-acts/seen", &ada, body.clone()).await;
    assert_eq!((status, &v["reason"]), (403, &json!("part")));
    let reading = open(&n, &key, "ada", Level::ReadOnly).await;
    assert_eq!(signed(&n, &reading, "GET", "/admin/root-acts", &ada, "").await.0, 200);
    assert_eq!(signed(&n, &reading, "POST", "/admin/root-acts/seen", &ada, &body.to_string()).await.0, 403);
    assert_eq!(ask(&n, "GET", "/whoami", &ada, Value::Null).await.1.as_deref(), Some("2"));
    let full = open(&n, &key, "ada", Level::Full).await;
    let (status, v) = signed(&n, &full, "POST", "/admin/root-acts/seen", &ada, &body.to_string()).await;
    assert_eq!((status, &v["unseen"]), (200, &json!(0)));
    assert_eq!(ask(&n, "GET", "/whoami", &ada, Value::Null).await.1, None);
}
