//! The limit of failed sign-ins with a bearer that is no identity-provider
//! token: what remains to guess is a break-glass token.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;

use crate::auth::{self, AuthError};
use crate::oidc;
use crate::routes::AppState;

/// Failed sign-ins of one client address that are answered 401 within
/// [`WINDOW`]; further ones are answered 429.
pub const FAILURES: u32 = 20;
const WINDOW: Duration = Duration::from_secs(60);
/// Client addresses remembered at once.
const ADDRESSES: usize = 4096;

/// Shared state of signing in (one per server, held by `AuthSettings`).
pub struct SignIn {
    /// Wrong pairing codes per address (`passes`).
    pub codes: crate::passes::Throttle,
    /// Requests per install pass.
    pub passes: crate::passes::PassRequests,
    /// Refused requests for access per address (`routes::access`).
    pub access: crate::passes::Throttle,
    /// The event log; off in most tests.
    pub log: crate::logbook::Logbook,
    /// Reading the event log (`routes::events`).
    pub events: crate::routes::events::Reads,
    /// The way to the administrators' mailbox, if a mail server is set.
    pub mailer: Option<std::sync::Arc<crate::mail::Mailer>>,
    /// Dangerous acts: wishes and their approval.
    pub acts: std::sync::Arc<crate::acts::Engine>,
    /// KOVAL's own second factor.
    pub factors: std::sync::Arc<crate::factors::Service>,
    /// What is counted for the administrators' notices.
    pub notices: std::sync::Arc<crate::notices::Watch>,
    failures: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl Default for SignIn {
    fn default() -> Self {
        SignIn {
            codes: crate::passes::Throttle::named("install codes"),
            passes: Default::default(),
            access: crate::passes::Throttle::named("requests for access"),
            log: Default::default(),
            events: Default::default(),
            mailer: None,
            acts: std::sync::Arc::new(crate::acts::Engine::without_factor("")),
            factors: std::sync::Arc::new(crate::factors::Service::without_key()),
            notices: Default::default(),
            failures: Default::default(),
        }
    }
}

impl SignIn {
    pub fn with_mailer(mailer: Option<std::sync::Arc<crate::mail::Mailer>>) -> SignIn {
        SignIn { mailer, ..Default::default() }
    }

    /// The same, with the acts of this server.
    pub fn with_acts(mut self, acts: std::sync::Arc<crate::acts::Engine>) -> SignIn {
        self.acts = acts;
        self
    }

    /// The same, with the second factor of this server.
    pub fn with_factors(mut self, factors: std::sync::Arc<crate::factors::Service>) -> SignIn {
        self.factors = factors;
        self
    }

    /// The same, writing into the event log.
    pub fn logged(mut self, log: crate::logbook::Logbook) -> SignIn {
        log.watched_by(self.notices.clone());
        self.log = log;
        self
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl SignIn {
    /// Counts one failed sign-in; true when the address is over the limit.
    fn failed(&self, addr: IpAddr, now: Instant) -> bool {
        let mut table = locked(&self.failures);
        if !table.contains_key(&addr) && table.len() >= ADDRESSES {
            table.retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
            if table.len() >= ADDRESSES {
                if let Some(oldest) = table.iter().min_by_key(|(_, (start, _))| *start).map(|(a, _)| *a) {
                    table.remove(&oldest);
                }
            }
        }
        let e = table.entry(addr).or_insert((now, 0));
        if now.duration_since(e.0) >= WINDOW {
            *e = (now, 0);
        }
        e.1 = e.1.saturating_add(1);
        e.1 > FAILURES
    }
}

/// The key of a client address: IPv4 as it is, IPv6 by its /64 (one host
/// usually has a whole /64).
pub(crate) fn address_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

async fn sign_in(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let other_bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|t| !oidc::looks_like_jwt(t));
    // Identity-provider tokens are not this module's business.
    if !other_bearer {
        return next.run(req).await;
    }
    // The address of the connection. Forwarded headers are not trusted.
    let addr = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| address_key(c.0.ip()))
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let from = crate::routes::caller_address(req.headers(), req.extensions());
    let response = next.run(req).await;
    // Only a request that failed is limited here: failures of others at an
    // address never turn a successful answer into a refusal.
    if response.status() == StatusCode::UNAUTHORIZED && state.auth.signin.failed(addr, Instant::now()) {
        // Still counted: the 401 it stands for is not seen outside.
        state.auth.signin.log.unknown(from);
        return auth::error_response(&AuthError::RateLimitExceeded);
    }
    response
}

/// Puts signing in in front of the routes of `router`.
pub fn guard(router: Router<AppState>, state: &AppState) -> Router<AppState> {
    router.route_layer(axum::middleware::from_fn_with_state(state.clone(), sign_in))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_addresses_is_bounded() {
        let signin = SignIn::default();
        let start = Instant::now();
        for i in 0..(ADDRESSES as u32 + 100) {
            signin.failed(IpAddr::V4(Ipv4Addr::from(i)), start + Duration::from_micros(i.into()));
        }
        assert_eq!(locked(&signin.failures).len(), ADDRESSES);
        // After the window the count starts again.
        let addr = IpAddr::V4(Ipv4Addr::from(ADDRESSES as u32));
        for _ in 0..FAILURES {
            signin.failed(addr, start + Duration::from_secs(1));
        }
        assert!(signin.failed(addr, start + Duration::from_secs(1)));
        assert!(!signin.failed(addr, start + Duration::from_secs(62)));
    }

    #[test]
    fn an_ipv6_host_is_one_address() {
        let key = |s: &str| address_key(s.parse().unwrap());
        assert_eq!(key("2001:db8:1:2::1"), key("2001:db8:1:2:ffff::9"));
        assert_ne!(key("2001:db8:1:2::1"), key("2001:db8:1:3::1"));
        assert_eq!(key("::ffff:192.0.2.1"), key("192.0.2.1"));
    }
}
