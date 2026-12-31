//! A server on this computer that knows only the key exchanges a test names, and says which one was used. A client
//! that does not trust its certificate can still be asked: the key exchange comes before the certificate.

use rustls::crypto::aws_lc_rs::default_provider;
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{HandshakeKind, RootCertStore, ServerConfig, ServerConnection};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use rustls::crypto::aws_lc_rs::kx_group as group;
pub use rustls::NamedGroup;

#[derive(Clone, Copy)]
pub enum Version {
    Any,
    Tls12,
}

/// One connection as the server saw it.
#[derive(Debug)]
pub struct Met {
    /// All the client offered, in its order.
    pub offered: Vec<NamedGroup>,
    pub used: Option<NamedGroup>,
    /// The client had sent no key share the server could use.
    pub asked_again: bool,
}

pub struct Peer {
    pub port: u16,
    server: JoinHandle<Met>,
}

impl Peer {
    /// Waits for one connection.
    pub fn start(known: &[&'static dyn SupportedKxGroup], version: Version) -> Peer {
        let provider = CryptoProvider { kx_groups: known.to_vec(), ..default_provider() };
        let versions = match version {
            Version::Any => rustls::ALL_VERSIONS,
            Version::Tls12 => &[&rustls::version::TLS12],
        };
        let offered = Arc::new(Mutex::new(Vec::new()));
        let shown = Arc::new(Shown { key: certificate().1.clone(), offered: offered.clone() });
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(versions)
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(shown);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut tcp = visitor(&listener);
            tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut tls = ServerConnection::new(Arc::new(config)).unwrap();
            while tls.is_handshaking() && tls.complete_io(&mut tcp).is_ok() {}
            let offered = std::mem::take(&mut *offered.lock().unwrap());
            Met {
                offered,
                used: tls.negotiated_key_exchange_group().map(|g| g.name()),
                asked_again: tls.handshake_kind() == Some(HandshakeKind::FullWithHelloRetryRequest),
            }
        });
        Peer { port, server }
    }

    /// To be asked after the client has connected.
    pub fn met(self) -> Met {
        self.server.join().unwrap()
    }
}

/// The first connection. A client that goes elsewhere is a failure of the test, not an endless wait.
fn visitor(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        match listener.accept() {
            Ok((tcp, _)) => {
                tcp.set_nonblocking(false).unwrap();
                return tcp;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("nobody connected: {e}"),
        }
    }
}

#[derive(Debug)]
struct Shown {
    key: Arc<CertifiedKey>,
    offered: Arc<Mutex<Vec<NamedGroup>>>,
}

impl ResolvesServerCert for Shown {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        *self.offered.lock().unwrap() = hello.named_groups().unwrap_or_default().to_vec();
        Some(self.key.clone())
    }
}

/// What a client must trust to accept the server.
pub fn roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.add(certificate().0.clone()).unwrap();
    roots
}

/// For `localhost`, made anew for each run, P-384.
fn certificate() -> &'static (CertificateDer<'static>, Arc<CertifiedKey>) {
    static MADE: OnceLock<(CertificateDer<'static>, Arc<CertifiedKey>)> = OnceLock::new();
    MADE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("koval_tls_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = r#"set -eu
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-384 -nodes -keyout key.pem -out ca.pem -sha384 -days 30 -subj "/CN=koval test" 2>&1
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-384 -nodes -keyout leaf.key -out leaf.csr -subj "/CN=localhost" 2>&1
printf 'basicConstraints=CA:FALSE\nsubjectAltName=DNS:localhost\n' > leaf.ext
openssl x509 -req -in leaf.csr -CA ca.pem -CAkey key.pem -CAcreateserial -sha384 -days 30 -extfile leaf.ext -out leaf.pem 2>&1"#;
        let out = std::process::Command::new("sh").args(["-c", script]).current_dir(&dir).output().unwrap();
        assert!(out.status.success(), "openssl is needed: {}", String::from_utf8_lossy(&out.stdout));
        let ca = CertificateDer::from_pem_file(dir.join("ca.pem")).unwrap();
        let leaf = CertificateDer::from_pem_file(dir.join("leaf.pem")).unwrap();
        let key = PrivateKeyDer::from_pem_file(dir.join("leaf.key")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (ca, Arc::new(CertifiedKey::from_der(vec![leaf], key, &default_provider()).unwrap()))
    })
}
