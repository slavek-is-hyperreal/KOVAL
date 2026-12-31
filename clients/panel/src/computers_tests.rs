//! One's own computers and phone code in the panel.

use super::acts::{calls, says};
use super::*;
use axum::response::Response;

const SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

pub(super) fn routes() -> Router<Arc<World>> {
    async fn at(w: W, h: HeaderMap, what: &str, b: Option<Json<Value>>) -> Response {
        w.calls.lock().unwrap().push(format!("{what} {}", b.map(|b| b.0.to_string()).unwrap_or_default()));
        if h.get(koval_provenance::proof::HEADER).is_none() {
            return super::acts::refusal(403, "place");
        }
        match what {
            "SETUP" => (StatusCode::CREATED, Json(json!({"schema": 1, "setup": "0a1b2c", "secret": SECRET, "otpauth": format!("otpauth://totp/KOVAL?secret={SECRET}"), "until": "2026-12-31T10:10:00+00:00"}))).into_response(),
            "CONFIRM" => (StatusCode::CREATED, Json(json!({"schema": 1, "id": 9}))).into_response(),
            _ => StatusCode::NO_CONTENT.into_response(),
        }
    }
    Router::new()
        .route("/factors/phone", post(|w: W, h: HeaderMap, b: Json<Value>| at(w, h, "SETUP", Some(b))))
        .route("/factors/phone/confirm", post(|w: W, h: HeaderMap, b: Json<Value>| at(w, h, "CONFIRM", Some(b))))
        .route("/factors/:id", axum::routing::delete(|w: W, h: HeaderMap| at(w, h, "REMOVE", None)))
        .route("/parts", axum::routing::delete(|w: W, h: HeaderMap| at(w, h, "CLOSE", None)))
}

#[tokio::test]
async fn without_a_key_the_panel_says_how_and_does_nothing() {
    let r = rig(true).await;
    // Everybody has the screen: whoever may add a computer may see it.
    r.login(2, "bob").await;
    let s = r.go(2, "computers").await;
    look("computers-none", &s);
    says(&s, "x_head", "no computer");
    says(&s, "x_text", "your number is bob-7");
    assert_eq!(s["x_can"], json!(["server"]));
    *r.world.acts.computer.lock().unwrap() = true;
    r.login(1, "alice").await;
    let s = r.go(1, "computers").await;
    look("computers", &s);
    assert!(s["x_rows"].to_string().contains("laptop"));
    let s = r.go(1, "x_pick:3").await;
    look("computer", &s);
    assert_eq!(s["x_big"], "koval computer remove 3");
    for a in ["x_remove", "x_phone", "x_phone_code", "x_confirm"] {
        r.click(1, a, json!({"x_at": "3", "x_once": "ABCD", "x_code": "111111"})).await;
    }
    assert!(calls(&r, "REMOVE").is_empty() && calls(&r, "SETUP").is_empty() && calls(&r, "CONFIRM").is_empty());
}

/// The secret is on one screen, once, and on no way out of it.
#[tokio::test]
async fn a_phone_is_set_up_and_its_secret_leaves_with_the_screen() {
    let r = super::approve::keyed().await;
    for way in ["builds", "computers", "acts", "logout"] {
        if r.now(1)["authed"] != true { r.login(1, "alice").await; }
        r.go(1, "computers").await;
        r.go(1, "x_phone").await;
        let s = r.click(1, "x_phone_code", json!({"x_once": "ABCD-EFGH"})).await;
        look("phone-secret", &s);
        assert_eq!((&s["x_big"], &s["x_once"]), (&json!("JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP"), &json!("")));
        r.go(1, way).await;
        let s = serde_json::to_string(&r.now(1)).unwrap();
        assert!(!s.contains("JBSW"), "{way}");
        r.click(1, "x_confirm", json!({"x_code": "111111"})).await;
        assert!(calls(&r, "CONFIRM").is_empty(), "{way}: it is forgotten");
    }
    assert!(!LOGGED.lock().unwrap().contains("JBSW"));
    r.login(1, "alice").await;
    r.go(1, "computers").await;
    r.go(1, "x_phone").await;
    r.click(1, "x_phone_code", json!({"x_once": "ABCD-EFGH"})).await;
    let s = r.click(1, "x_confirm", json!({"x_code": "123456"})).await;
    says(&s, "x_head", "Your phone code works");
    assert_eq!(calls(&r, "CONFIRM"), [r#"CONFIRM {"phone":"123456","setup":"0a1b2c"}"#]);
}

#[tokio::test]
async fn with_the_open_part_a_computer_is_taken_away_and_the_part_is_closed() {
    let r = super::approve::keyed().await;
    *r.world.acts.computer.lock().unwrap() = true;
    r.go(1, "acts").await;
    r.click(1, "x_open", json!({"x_code": "444444"})).await;
    r.go(1, "computers").await;
    let s = r.go(1, "x_pick:3").await;
    look("computer-remove", &s);
    r.click(1, "x_remove", json!({"x_at": "4"})).await;
    assert!(calls(&r, "REMOVE").is_empty(), "that press was about another one");
    let s = r.click(1, "x_remove", json!({"x_at": "3"})).await;
    says(&s, "x_head", "taken away");
    let s = r.go(1, "x_lock").await;
    says(&s, "x_head", "part is closed");
    assert!(!s["x_can"].to_string().contains("lock"));
    assert_eq!(calls(&r, "CLOSE").len(), 1);
}
