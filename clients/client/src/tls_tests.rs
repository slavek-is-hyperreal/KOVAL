//! The encryption of the library's connections, seen from the server's side.

use crate::error::ErrorCode;
use crate::{oidc, verify, ApiClient, KovalError, StaticToken};
use koval_tls::testing::{group, NamedGroup, Peer, Version};

type Call = fn(&str) -> KovalError;

const CALLS: [(&str, Call); 3] = [
    ("api", |base| ApiClient::new(Some(base.into()), &StaticToken(Some("t".into()))).unwrap().list_webhooks().unwrap_err()),
    ("identity provider", |base| oidc::discover(&oidc::http_client().unwrap(), base).unwrap_err()),
    ("keys", |base| verify::fetch_key_list(base).unwrap_err()),
];

#[test]
fn every_connection_uses_the_strongest_exchange_of_the_server() {
    for (name, call) in CALLS {
        for (known, used) in [
            (&[group::X25519, group::X25519MLKEM768, group::SECP384R1MLKEM1024][..], NamedGroup::secp384r1MLKEM1024),
            (&[group::X25519, group::SECP384R1, group::X25519MLKEM768], NamedGroup::X25519MLKEM768),
            (&[group::X25519, group::SECP384R1], NamedGroup::secp384r1),
        ] {
            let peer = Peer::start(known, Version::Any);
            // The certificate is nobody's: refused, after the exchange.
            call(&format!("https://localhost:{}", peer.port));
            assert_eq!(peer.met().used, Some(used), "{name}");
        }
    }
}

#[test]
fn a_server_without_a_common_exchange_is_named_as_such() {
    for (name, call) in CALLS {
        let peer = Peer::start(&[group::X25519, group::SECP256R1], Version::Any);
        let e = call(&format!("https://localhost:{}", peer.port));
        assert_eq!(peer.met().used, None, "{name}");
        assert_eq!(e.code, ErrorCode::Network, "{name}");
        assert!(e.hint.as_deref().is_some_and(|h| h.contains("X25519MLKEM768")), "{name}: {e:?}");
        // Asking again changes nothing.
        assert!(!e.is_temporary(), "{name}");
    }
}
