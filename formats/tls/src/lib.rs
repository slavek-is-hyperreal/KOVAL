//! How every program of KOVAL encrypts its outgoing connections.
//!
//! Recorded traffic can be opened later by whoever breaks the key exchange, so every connection offers one with
//! ML-KEM first. Curves of 256 bits (X25519 alone, P-256) are not offered at all; in the hybrid with X25519 the
//! safety rests on ML-KEM-768. A server that knows no ML-KEM gets P-384, and one that does not know that either
//! gets no connection. TLS 1.2 has no hybrid: there it is P-384.
//!
//! Two exceptions take the old curves too, after all others: public files that are compared with a digest
//! ([`config_for_downloads`]), and mail when the administrator says so ([`install`]).
//!
//! Every client is made with [`config`]. Clients that take only the default of the process (mail) call
//! [`install`] first. No other provider is compiled in: a client that was forgotten panics, or, after [`install`],
//! gets the settings of mail. It never gets those of a library.

use rustls::client::{KeyShareSelection, KeyShareSelector};
use rustls::crypto::aws_lc_rs::{default_provider, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::{AlertDescription, ClientConfig, NamedGroup, RootCertStore};
use std::error::Error;
use std::sync::Arc;

#[cfg(feature = "testing")]
pub mod testing;

/// The strongest first; X25519MLKEM768 for the many servers that know only that one.
static GROUPS: [&dyn SupportedKxGroup; 3] = [kx_group::SECP384R1MLKEM1024, kx_group::X25519MLKEM768, kx_group::SECP384R1];

/// The same groups for a client that cannot choose its key shares: rustls then sends one hybrid and one more group,
/// P-384 as soon as it counts SecP384r1MLKEM1024 among the hybrids (0.23.49 does not). With the most common hybrid
/// first, a server that knows it is not left with P-384 as the only share it can use.
static GROUPS_FIXED_SHARES: [&dyn SupportedKxGroup; 3] = [kx_group::X25519MLKEM768, kx_group::SECP384R1MLKEM1024, kx_group::SECP384R1];

/// Whether X25519 and P-256 are taken from a server that knows nothing better.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldCurves {
    Refused,
    Last,
}

fn provider(groups: &[&'static dyn SupportedKxGroup], old: OldCurves) -> CryptoProvider {
    let mut kx_groups = groups.to_vec();
    if old == OldCurves::Last {
        kx_groups.extend([kx_group::X25519, kx_group::SECP256R1]);
    }
    CryptoProvider { kx_groups, ..default_provider() }
}

/// Key shares for the hybrids only. A server without them asks for P-384 in one more round trip; with a share of
/// P-384 in the first message, a server that knows a hybrid could take P-384 all the same.
#[derive(Debug)]
struct HybridShares;

impl KeyShareSelector for HybridShares {
    fn select_key_shares(&self, _earlier: Option<usize>, supported: &[&'static dyn SupportedKxGroup]) -> KeyShareSelection {
        supported
            .iter()
            .enumerate()
            // Not `post_quantum_secure()`: in rustls 0.23.49 it is false for the first one (rustls issue 3533).
            .filter(|(_, group)| matches!(group.name(), NamedGroup::secp384r1MLKEM1024 | NamedGroup::X25519MLKEM768))
            .fold(KeyShareSelection::new(), |chosen, (at, _)| chosen.with(at))
    }
}

/// The settings of an HTTP client, for `use_preconfigured_tls` of `reqwest`: our key exchanges and Mozilla's list of
/// certificate authorities. Made anew for each client, so that two clients share no sessions.
pub fn config() -> ClientConfig {
    trusting(mozilla(), OldCurves::Refused)
}

/// Like [`config`], but a server that knows only X25519 or P-256 is taken too: github.com was one on 31 Dec 2026.
/// Only for public files whose digest is checked or written down, never for a token or anything private. Where the
/// digest is only written down, the connection alone vouches for the file.
pub fn config_for_downloads() -> ClientConfig {
    trusting(mozilla(), OldCurves::Last)
}

fn mozilla() -> RootCertStore {
    RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }
}

fn trusting(roots: RootCertStore, old: OldCurves) -> ClientConfig {
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider(&GROUPS, old)))
        .with_safe_default_protocol_versions()
        .expect("the provider has suites for TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.kx_selector = &HybridShares;
    // What reqwest sets by itself, but not in a configuration made by others.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config
}

/// Makes our key exchanges the default of the process, for a library that takes no configuration of ours. The first
/// call decides.
pub fn install(old: OldCurves) {
    // An error means that it is there already.
    let _ = provider(&GROUPS_FIXED_SHARES, old).install_default();
}

/// For the messages of the server, which are English.
pub const NOTHING_IN_COMMON: &str = "the server there accepts nothing KOVAL offers; usually it knows none of the key exchanges SecP384r1MLKEM1024, X25519MLKEM768 and P-384, or has only TLS 1.2 with a P-256 certificate";

/// Whether the connection failed because the server accepts nothing of what we offer. The server does not say
/// which part it misses. With our settings it is usually the key exchange, or a certificate of P-256 in TLS 1.2: there
/// the list of groups also says which curves a certificate may have (RFC 8422, 5.3).
pub fn nothing_in_common(e: &(dyn Error + 'static)) -> bool {
    let mut next = Some(e);
    while let Some(e) = next {
        if let Some(rustls::Error::AlertReceived(alert)) = e.downcast_ref() {
            return matches!(alert, AlertDescription::HandshakeFailure | AlertDescription::InsufficientSecurity);
        }
        // `source` of an I/O error leaves out the error it carries.
        next = match e.downcast_ref::<std::io::Error>().and_then(std::io::Error::get_ref) {
            Some(inner) => Some(inner),
            None => e.source(),
        };
    }
    false
}

#[cfg(test)]
mod tests {
    use super::testing::{group, Met, Peer, Version};
    use super::*;
    use std::net::TcpStream;

    /// One connection that trusts the server; both sides must name the same group.
    fn meet(config: ClientConfig, peer: Peer) -> (Result<(), std::io::Error>, Met) {
        let mut tcp = TcpStream::connect(("127.0.0.1", peer.port)).unwrap();
        let mut tls = rustls::ClientConnection::new(Arc::new(config), "localhost".try_into().unwrap()).unwrap();
        let mut result = Ok(());
        while tls.is_handshaking() && result.is_ok() {
            result = tls.complete_io(&mut tcp).map(drop);
        }
        let used = tls.negotiated_key_exchange_group().map(|g| g.name());
        drop(tcp);
        let met = peer.met();
        if result.is_ok() {
            assert_eq!(used, met.used);
        }
        (result, met)
    }

    fn http(old: OldCurves) -> ClientConfig {
        trusting(testing::roots(), old)
    }

    /// As a library builds it from the default of the process.
    fn mail(old: OldCurves) -> ClientConfig {
        ClientConfig::builder_with_provider(Arc::new(provider(&GROUPS_FIXED_SHARES, old)))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(testing::roots())
            .with_no_client_auth()
    }

    #[test]
    fn the_strongest_common_exchange_is_used() {
        use group::*;
        // What the server knows, what is used, and whether it took one more round trip.
        let cases: [(&[_], _, bool); 7] = [
            (&[SECP384R1MLKEM1024], NamedGroup::secp384r1MLKEM1024, false),
            (&[X25519MLKEM768], NamedGroup::X25519MLKEM768, false),
            (&[SECP384R1], NamedGroup::secp384r1, true),
            (&[X25519, SECP256R1, SECP384R1], NamedGroup::secp384r1, true),
            // Servers that put the old ones first.
            (&[X25519, SECP256R1, SECP384R1, X25519MLKEM768], NamedGroup::X25519MLKEM768, false),
            (&[SECP384R1, X25519MLKEM768], NamedGroup::X25519MLKEM768, false),
            (&[SECP384R1, SECP384R1MLKEM1024], NamedGroup::secp384r1MLKEM1024, false),
        ];
        for (known, used, again) in cases {
            let (result, met) = meet(http(OldCurves::Refused), Peer::start(known, Version::Any));
            result.unwrap();
            assert_eq!((met.used, met.asked_again), (Some(used), again), "{known:?}");
            assert_eq!(met.offered, [NamedGroup::secp384r1MLKEM1024, NamedGroup::X25519MLKEM768, NamedGroup::secp384r1]);
        }
    }

    #[test]
    fn mail_uses_a_hybrid_where_the_server_knows_one() {
        use group::*;
        let cases: [(&[_], _); 5] = [
            (&[SECP384R1MLKEM1024], NamedGroup::secp384r1MLKEM1024),
            (&[X25519MLKEM768], NamedGroup::X25519MLKEM768),
            (&[SECP384R1, X25519MLKEM768], NamedGroup::X25519MLKEM768),
            (&[X25519MLKEM768, SECP384R1], NamedGroup::X25519MLKEM768),
            (&[SECP384R1], NamedGroup::secp384r1),
        ];
        for (known, used) in cases {
            let (result, met) = meet(mail(OldCurves::Refused), Peer::start(known, Version::Any));
            result.unwrap();
            assert_eq!(met.used, Some(used), "{known:?}");
        }
    }

    #[test]
    fn a_server_with_old_curves_only_is_refused() {
        for config in [http(OldCurves::Refused), mail(OldCurves::Refused)] {
            for version in [Version::Any, Version::Tls12] {
                let (result, met) = meet(config.clone(), Peer::start(&[group::X25519, group::SECP256R1], version));
                let e = result.unwrap_err();
                assert!(nothing_in_common(&e), "{e:?}");
                assert_eq!(met.used, None);
            }
        }
    }

    #[test]
    fn old_curves_are_the_last_choice_where_they_are_allowed() {
        use group::*;
        let cases: [(&[_], _); 5] = [
            (&[X25519, SECP256R1], NamedGroup::X25519),
            (&[SECP256R1], NamedGroup::secp256r1),
            (&[X25519, SECP256R1, SECP384R1], NamedGroup::secp384r1),
            (&[X25519, SECP256R1, X25519MLKEM768], NamedGroup::X25519MLKEM768),
            (&[X25519, SECP384R1MLKEM1024], NamedGroup::secp384r1MLKEM1024),
        ];
        for config in [http(OldCurves::Last), mail(OldCurves::Last)] {
            for (known, used) in cases {
                let (result, met) = meet(config.clone(), Peer::start(known, Version::Any));
                result.unwrap();
                assert_eq!(met.used, Some(used), "{known:?}");
            }
        }
        let offered = |c: ClientConfig| c.crypto_provider().kx_groups.len();
        assert_eq!((offered(config()), offered(config_for_downloads())), (3, 5));
    }

    #[test]
    fn a_server_of_tls_1_2_gets_p_384() {
        let known = [group::X25519MLKEM768, group::X25519, group::SECP256R1, group::SECP384R1];
        for config in [http(OldCurves::Refused), mail(OldCurves::Refused)] {
            let (result, met) = meet(config, Peer::start(&known, Version::Tls12));
            result.unwrap();
            assert_eq!(met.used, Some(NamedGroup::secp384r1));
        }
    }

    #[test]
    fn a_refused_certificate_is_another_failure() {
        let (result, met) = meet(config(), Peer::start(&[group::X25519MLKEM768], Version::Any));
        let e = result.unwrap_err();
        assert!(!nothing_in_common(&e) && e.to_string().contains("invalid peer certificate"), "{e:?}");
        assert_eq!(met.used, Some(NamedGroup::X25519MLKEM768));
    }

    #[test]
    fn mail_finds_ours_as_the_default_of_the_process() {
        install(OldCurves::Refused);
        install(OldCurves::Last);
        let names: Vec<_> = CryptoProvider::get_default().unwrap().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(names, [NamedGroup::X25519MLKEM768, NamedGroup::secp384r1MLKEM1024, NamedGroup::secp384r1]);
    }
}
