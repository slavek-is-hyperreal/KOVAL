//! The encryption of the server's outgoing connections, seen from the other side. Downloads and advisories are
//! asked in their own tests, with the functions of this file.

use koval_tls::testing::{group, NamedGroup, Peer, Version};

/// Knows a hybrid, but would rather take an old curve.
pub(crate) fn peer() -> Peer {
    Peer::start(&[group::X25519, group::SECP384R1, group::X25519MLKEM768], Version::Any)
}

pub(crate) fn post_quantum(peer: Peer) {
    assert_eq!(peer.met().used, Some(NamedGroup::X25519MLKEM768));
}

#[tokio::test]
async fn webhooks_use_a_post_quantum_exchange() {
    let peer = peer();
    let opts = crate::webhook::WebhookOptions { allow_http: false, allow_private: true };
    let (client, url) = crate::webhook::prepare_client(&format!("https://127.0.0.1:{}/hook", peer.port), &opts).await.unwrap();
    assert!(client.post(url).send().await.is_err(), "nobody's certificate");
    post_quantum(peer);
}

#[tokio::test]
async fn the_identity_provider_is_asked_with_a_post_quantum_exchange() {
    let peer = peer();
    let issuer = format!("https://localhost:{}/realms/koval", peer.port);
    let cfg = crate::oidc::config_from_lookup(&|k| (k == "KOVAL_OIDC_ISSUER").then(|| issuer.clone())).unwrap();
    // A token with a key nobody has heard of: the provider is asked for its keys.
    crate::oidc::OidcVerifier::new(cfg).prepare("eyJhbGciOiJFUzM4NCIsImtpZCI6ImEifQ.e30.AA").await;
    post_quantum(peer);
}
