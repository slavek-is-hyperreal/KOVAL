//! What signing in with an API token needs before a handler takes the shared
//! database lock, and the limits of signing in.
//!
//! [`crate::auth::authenticate_request`] runs under the caller's lock and does
//! fast comparisons only. A token that needs bcrypt is checked here first: by
//! the middleware [`guard`], outside the lock, on a blocking thread.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use rusqlite::Connection;
use schema::Token;

use crate::auth::{self, AuthError};
use crate::db;
use crate::oidc::{self, AuthMode};
use crate::routes::AppState;

/// Comparisons with rows of old tokens that run at once, in the whole server.
const SLOW_CHECKS: usize = 1;
/// Requests that may run or wait for such a comparison, in the whole server;
/// one more gets 429. Not divided by address: many people can share one.
const SLOW_QUEUE: usize = 16;
/// Failed sign-ins of one client address that are answered 401 within
/// [`WINDOW`]; further ones are answered 429.
pub const FAILURES: u32 = 20;
const WINDOW: Duration = Duration::from_secs(60);
/// Client addresses remembered at once.
const ADDRESSES: usize = 4096;

/// Shared state of signing in (one per server, held by `AuthSettings`).
pub struct SignIn {
    slots: Arc<tokio::sync::Semaphore>,
    waiting: Arc<tokio::sync::Semaphore>,
    failures: Mutex<HashMap<IpAddr, (Instant, u32)>>,
    /// Tokens whose bcrypt comparison already succeeded: SHA-256 of the token
    /// to the stored hash it matched.
    verified: Mutex<HashMap<String, String>>,
    /// Comparisons with rows of old tokens so far.
    slow_checks: AtomicUsize,
}

impl Default for SignIn {
    fn default() -> Self {
        SignIn {
            slots: Arc::new(tokio::sync::Semaphore::new(SLOW_CHECKS)),
            waiting: Arc::new(tokio::sync::Semaphore::new(SLOW_QUEUE)),
            failures: Default::default(),
            verified: Default::default(),
            slow_checks: AtomicUsize::new(0),
        }
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl SignIn {
    /// True when the bcrypt comparison of this token with `stored` succeeded before.
    pub fn is_verified(&self, raw_token: &str, stored: &str) -> bool {
        locked(&self.verified).get(&auth::sha256_hex(raw_token)).is_some_and(|h| h == stored)
    }

    fn remember(&self, raw_token: &str, stored: &str) {
        locked(&self.verified).insert(auth::sha256_hex(raw_token), stored.to_string());
    }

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
fn address_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// The form of the tokens that versions before the lookup key generated.
fn is_uuid_v4(t: &str) -> bool {
    t.len() == 36
        && t.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            14 => c == b'4',
            _ => matches!(c, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The form of [`auth::generate_token`]; such a token was never stored
/// without its lookup key.
fn is_generated_form(t: &str) -> bool {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit());
    t.strip_prefix("koval_").and_then(|r| r.split_once('_')).is_some_and(|(a, b)| hex(a, 16) && hex(b, 32))
}

/// Rows without a lookup key that the token could belong to. Old versions
/// generated UUIDs; a token of any other form can only be the administrator
/// token the operator chose. Only rows with a bcrypt hash count (a Keycloak
/// principal has no lookup key either).
fn old_rows(conn: &Connection, raw_token: &str) -> Result<Vec<Token>, rusqlite::Error> {
    if is_generated_form(raw_token) {
        return Ok(Vec::new());
    }
    let uuid = is_uuid_v4(raw_token);
    let mut rows = Vec::new();
    for t in db::get_active_legacy_tokens(conn)? {
        if t.token_hash.starts_with("$2") && (uuid || db::is_token_admin(conn, t.id)?) {
            rows.push(t);
        }
    }
    Ok(rows)
}

enum Pending {
    /// Nothing slow to do.
    None,
    /// The row under the token's lookup key still holds a bcrypt hash.
    Keyed(String),
    /// The token may be one of the rows without a lookup key.
    Old,
}

fn pending(signin: &SignIn, conn: &Connection, raw_token: &str) -> Result<Pending, rusqlite::Error> {
    let rows = db::get_active_tokens_by_prefix(conn, &auth::lookup_prefix(raw_token))?;
    for t in &rows {
        if auth::verify_fast(raw_token, &t.token_hash) {
            return Ok(Pending::None);
        }
    }
    // Only the token itself leads to its lookup key.
    if let Some(t) = rows.into_iter().find(|t| !auth::is_fast(&t.token_hash)) {
        return Ok(if signin.is_verified(raw_token, &t.token_hash) { Pending::None } else { Pending::Keyed(t.token_hash) });
    }
    Ok(if old_rows(conn, raw_token)?.is_empty() { Pending::None } else { Pending::Old })
}

/// Compares the token with the old rows, the lock released meanwhile, and
/// upgrades the row that matches. Runs on a blocking thread.
fn upgrade_old_row(signin: &SignIn, conn: &Mutex<Connection>, raw_token: &str) -> Result<(), rusqlite::Error> {
    let rows = {
        let conn = locked(conn);
        // An earlier request may have upgraded the row while this one waited.
        match pending(signin, &conn, raw_token)? {
            Pending::Old => old_rows(&conn, raw_token)?,
            _ => return Ok(()),
        }
    };
    for t in rows {
        signin.slow_checks.fetch_add(1, Ordering::SeqCst);
        if !bcrypt::verify(raw_token, &t.token_hash).unwrap_or(false) {
            continue;
        }
        let conn = locked(conn);
        // Revoked during the comparison: leave it alone.
        if !db::get_active_legacy_tokens(&conn)?.iter().any(|r| r.id == t.id) {
            return Ok(());
        }
        let fast = (raw_token.len() >= 32).then(|| auth::hash_token_fast(raw_token));
        db::update_token_lookup(&conn, t.id, &auth::lookup_prefix(raw_token), fast.as_deref())?;
        if fast.is_none() {
            signin.remember(raw_token, &t.token_hash);
        }
        return Ok(());
    }
    Ok(())
}

/// Does the slow part of signing in with `raw_token`. `Err` when it cannot be
/// done now (too many waiting) or the database fails.
async fn prepare(state: &AppState, raw_token: String) -> Result<(), AuthError> {
    let signin = state.auth.signin.clone();
    let what = pending(&signin, &locked(&state.conn), &raw_token)?;
    let conn = state.conn.clone();
    let done = match what {
        Pending::None => return Ok(()),
        Pending::Keyed(stored) => tokio::task::spawn_blocking(move || {
            if bcrypt::verify(&raw_token, &stored).unwrap_or(false) {
                signin.remember(&raw_token, &stored);
            }
            Ok(())
        }),
        Pending::Old => {
            let place = signin.waiting.clone().try_acquire_owned().map_err(|_| AuthError::RateLimitExceeded)?;
            let slot = signin.slots.clone().acquire_owned().await.map_err(|_| AuthError::RateLimitExceeded)?;
            tokio::task::spawn_blocking(move || {
                // Held until the comparison ends, also if the client leaves.
                let _held = (place, slot);
                upgrade_old_row(&signin, &conn, &raw_token)
            })
        }
    };
    done.await.map_err(|e| AuthError::DatabaseError(e.to_string()))??;
    Ok(())
}

async fn sign_in(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::to_string);
    let mode = state.auth.mode;
    // Keycloak tokens are not this module's business.
    let Some(token) = bearer.filter(|t| mode == AuthMode::Legacy || !oidc::looks_like_jwt(t)) else {
        return next.run(req).await;
    };
    // The address of the connection. Forwarded headers are not trusted.
    let addr = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| address_key(c.0.ip()))
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    // In `oidc` mode old rows are refused anyway (they never expire).
    if mode != AuthMode::Oidc {
        if let Err(e) = prepare(&state, token).await {
            return auth::error_response(&e);
        }
    }
    let response = next.run(req).await;
    // Only a request that failed is limited here: failures of others at an
    // address never turn a successful answer into a refusal.
    if response.status() == StatusCode::UNAUTHORIZED && state.auth.signin.failed(addr, Instant::now()) {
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
    use axum::body::Body;
    use axum::routing::get;
    use tower::util::ServiceExt;

    const HERE: &str = "192.0.2.1:1000";

    fn app(mode: AuthMode) -> (Router, AppState) {
        let conn = db::init_db(":memory:").unwrap();
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(crate::queue::JobQueue::new(1).0),
            artifacts_dir: std::env::temp_dir(),
            rate_limit_limit: 1000,
            auth: auth::AuthSettings { mode, ..Default::default() },
            streams: Default::default(),
            plans: Default::default(),
        };
        let routes = Router::new().route("/whoami", get(crate::routes::whoami::whoami_handler));
        (guard(routes, &state).with_state(state.clone()), state)
    }

    /// A row as versions before the lookup key wrote it.
    fn old_row(state: &AppState, token: &str, cost: u32, admin: bool) -> i64 {
        let hash = bcrypt::hash(token, cost).unwrap();
        db::insert_token_ex(&locked(&state.conn), &hash, "old", "2026-05-17T16:53:00+00:00", None, admin).unwrap()
    }

    fn stored_hash(state: &AppState, id: i64) -> String {
        locked(&state.conn).query_row("SELECT token_hash FROM tokens WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    async fn ask(app: &Router, from: &str, token: &str) -> StatusCode {
        let mut req = Request::builder()
            .uri("/whoami")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
        let res = app.clone().oneshot(req).await.unwrap();
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            assert!(res.headers().contains_key(header::RETRY_AFTER));
        }
        res.status()
    }

    fn checks(state: &AppState) -> usize {
        state.auth.signin.slow_checks.load(Ordering::SeqCst)
    }

    fn uuid() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    #[tokio::test]
    async fn slow_checks_of_unknown_tokens_are_bounded() {
        let (app, state) = app(AuthMode::Legacy);
        for _ in 0..3 {
            old_row(&state, &uuid(), 4, false);
        }
        old_row(&state, "chosen by the operator", 4, true);
        let (_, valid) = auth::create_token(&locked(&state.conn), "new", "2026-12-24T00:00:00+00:00", false).unwrap();

        // Not a form that old versions generated: the administrator's row only.
        for i in 0..5 {
            assert_eq!(ask(&app, HERE, &format!("wrong-{i}")).await, StatusCode::UNAUTHORIZED);
        }
        assert_eq!(checks(&state), 5);
        // The form of today's tokens: no old row at all.
        assert_eq!(ask(&app, HERE, &auth::generate_token()).await, StatusCode::UNAUTHORIZED);
        assert_eq!(checks(&state), 5);

        // While one comparison is running, only so many more wait for theirs.
        let signin = state.auth.signin.clone();
        let running = signin.slots.clone().acquire_owned().await.unwrap();
        let mut many = tokio::task::JoinSet::new();
        for _ in 0..40 {
            let app = app.clone();
            many.spawn(async move { ask(&app, HERE, &uuid()).await });
        }
        while signin.waiting.available_permits() > 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(ask(&app, HERE, &valid).await, StatusCode::OK);
        assert_eq!(checks(&state), 5);
        drop(running);
        let answers = many.join_all().await;
        assert!(answers.iter().all(|s| *s == StatusCode::UNAUTHORIZED || *s == StatusCode::TOO_MANY_REQUESTS), "{answers:?}");
        assert_eq!(checks(&state), 5 + SLOW_QUEUE * 4);
        assert_eq!(signin.waiting.available_permits(), SLOW_QUEUE, "a place was not freed");
    }

    #[tokio::test]
    async fn a_keycloak_principal_is_no_old_row() {
        let (app, state) = app(AuthMode::Both);
        db::upsert_oidc_principal(&locked(&state.conn), "sub", "oidc$0", "oidc:someone", "2026-12-24T00:00:00+00:00", false).unwrap();
        assert!(old_rows(&locked(&state.conn), &uuid()).unwrap().is_empty());
        assert_eq!(ask(&app, HERE, &uuid()).await, StatusCode::UNAUTHORIZED);
        assert_eq!(checks(&state), 0);
    }

    #[tokio::test]
    async fn failures_are_limited_per_address_and_valid_tokens_are_not() {
        let (app, state) = app(AuthMode::Legacy);
        let (_, valid) = auth::create_token(&locked(&state.conn), "new", "2026-12-24T00:00:00+00:00", false).unwrap();
        let old = uuid();
        let id = old_row(&state, &old, 4, false);
        for i in 0..FAILURES {
            assert_eq!(ask(&app, HERE, &format!("wrong-{i}")).await, StatusCode::UNAUTHORIZED, "{i}");
        }
        assert_eq!(ask(&app, HERE, "wrong").await, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(ask(&app, "192.0.2.2:1000", "wrong").await, StatusCode::UNAUTHORIZED);
        // The same address: valid tokens are served, an old one is upgraded.
        assert_eq!(ask(&app, HERE, &valid).await, StatusCode::OK);
        assert_eq!(ask(&app, HERE, &old).await, StatusCode::OK);
        assert!(auth::is_fast(&stored_hash(&state, id)));
        assert_eq!(ask(&app, HERE, &old).await, StatusCode::OK);
        assert_eq!(checks(&state), 1);
    }

    #[tokio::test]
    async fn a_short_old_token_is_compared_slowly_only_once() {
        let (app, state) = app(AuthMode::Legacy);
        let id = old_row(&state, "short-admin-token", 4, true);
        assert_eq!(ask(&app, HERE, "short-admin-token").await, StatusCode::OK);
        assert_eq!(ask(&app, HERE, "short-admin-token").await, StatusCode::OK);
        assert_eq!(checks(&state), 1);
        // As before, it keeps its bcrypt hash; after a restart it works again.
        assert!(!auth::is_fast(&stored_hash(&state, id)));
        let restarted = AppState { auth: Default::default(), ..state.clone() };
        let routes = Router::new().route("/whoami", get(crate::routes::whoami::whoami_handler));
        let app = guard(routes, &restarted).with_state(restarted.clone());
        assert_eq!(ask(&app, HERE, "short-admin-token").await, StatusCode::OK);
        db::revoke_token(&locked(&state.conn), id).unwrap();
        assert_eq!(ask(&app, HERE, "short-admin-token").await, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_revocation_during_the_first_use_holds() {
        let (app, state) = app(AuthMode::Legacy);
        let old = uuid();
        let id = old_row(&state, &old, 10, false);
        let request = tokio::spawn({
            let (app, old) = (app.clone(), old.clone());
            async move { ask(&app, HERE, &old).await }
        });
        while checks(&state) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        // The comparison runs now.
        db::revoke_token(&state.conn.try_lock().expect("the database is free"), id).unwrap();
        assert!(!request.is_finished());
        assert_eq!(request.await.unwrap(), StatusCode::UNAUTHORIZED);
        assert!(!auth::is_fast(&stored_hash(&state, id)));
    }

    #[tokio::test]
    async fn oidc_mode_does_not_look_at_old_rows() {
        let (app, state) = app(AuthMode::Oidc);
        let old = uuid();
        old_row(&state, &old, 4, false);
        assert_eq!(ask(&app, HERE, &old).await, StatusCode::UNAUTHORIZED);
        assert_eq!(checks(&state), 0);
    }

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
