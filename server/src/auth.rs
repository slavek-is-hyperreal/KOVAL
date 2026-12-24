use bcrypt::{hash, verify, BcryptError};
use crate::clock::Timestamp;
use rusqlite::Connection;
use schema::Token;
use crate::db;
use crate::oidc::{self, AuthMode, OidcError, OidcVerifier};
use std::sync::Arc;

#[derive(Debug, PartialEq, Clone)]
pub enum AuthError {
    InvalidToken,
    InactiveToken,
    RateLimitExceeded,
    /// JWT rejected; coarse static reason (never echoes token content).
    Oidc(&'static str),
    /// Authenticated, but the role is insufficient (HTTP 403).
    Forbidden(&'static str),
    DatabaseError(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::InvalidToken => write!(f, "Invalid token"),
            AuthError::InactiveToken => write!(f, "Inactive token"),
            AuthError::RateLimitExceeded => write!(f, "Rate limit exceeded"),
            AuthError::Oidc(r) => write!(f, "Invalid token: {}", r),
            AuthError::Forbidden(r) => write!(f, "{}", r),
            AuthError::DatabaseError(err) => write!(f, "Database error: {}", err),
        }
    }
}

impl std::error::Error for AuthError {}

impl From<rusqlite::Error> for AuthError {
    fn from(err: rusqlite::Error) -> Self {
        AuthError::DatabaseError(err.to_string())
    }
}

impl From<BcryptError> for AuthError {
    fn from(_: BcryptError) -> Self {
        AuthError::InvalidToken
    }
}

fn get_bcrypt_cost() -> u32 {
    let default_cost = if cfg!(test) { 4 } else { 12 };
    match std::env::var("KOVAL_BCRYPT_COST") {
        Ok(val) => match val.parse::<u32>() {
            Ok(cost) if (4..=31).contains(&cost) => cost,
            _ => {
                eprintln!("Warning: Invalid KOVAL_BCRYPT_COST '{}'. Must be between 4 and 31. Falling back to default: {}.", val, default_cost);
                default_cost
            }
        },
        Err(_) => default_cost,
    }
}

/// Hashes a plain text token using bcrypt
pub fn hash_token(raw_token: &str) -> Result<String, BcryptError> {
    hash(raw_token, get_bcrypt_cost())
}

/// A fixed admin token string that used to be published in the docs.
/// It is never accepted as the bootstrap token, and any stored token that
/// matches it is revoked at startup.
pub const KNOWN_DEFAULT_ADMIN_TOKEN: &str = "koval_tkn_default_admin";

/// Revokes every active token whose plaintext is the publicly known default.
/// Returns the number of tokens revoked.
pub fn revoke_known_default_tokens(conn: &Connection) -> Result<usize, AuthError> {
    let mut n = 0;
    for t in db::get_active_tokens(conn)? {
        if verify(KNOWN_DEFAULT_ADMIN_TOKEN, &t.token_hash).unwrap_or(false) {
            db::revoke_token(conn, t.id)?;
            n += 1;
        }
    }
    Ok(n)
}

const FAST_HASH_PREFIX: &str = "sha256$";

fn sha256_hex(input: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest.iter() {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Fast hash for high-entropy API tokens (random 122+ bit secrets). Not suitable for passwords.
pub fn hash_token_fast(raw_token: &str) -> String {
    format!("{}{}", FAST_HASH_PREFIX, sha256_hex(raw_token))
}

fn verify_stored(raw_token: &str, stored: &str) -> bool {
    match stored.strip_prefix(FAST_HASH_PREFIX) {
        Some(hex) => constant_time_eq(sha256_hex(raw_token).as_bytes(), hex.as_bytes()),
        None => verify(raw_token, stored).unwrap_or(false),
    }
}

/// Derives the database lookup key from a presented token.
/// Tokens of the form `koval_<16 hex>_<secret>` carry their key; any other
/// string (for example an operator-chosen bootstrap token) maps to a key
/// derived from its SHA-256 digest.
pub fn lookup_prefix(raw_token: &str) -> String {
    if let Some(rest) = raw_token.strip_prefix("koval_") {
        if let Some((p, secret)) = rest.split_once('_') {
            if p.len() == 16 && p.bytes().all(|c| c.is_ascii_hexdigit()) && !secret.is_empty() {
                return p.to_ascii_lowercase();
            }
        }
    }
    format!("h{}", &sha256_hex(raw_token)[..16])
}

/// Generates a new random token: `koval_<16 hex lookup id>_<32 hex secret>`.
pub fn generate_token() -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let secret = uuid::Uuid::new_v4().simple().to_string();
    format!("koval_{}_{}", &id[..16], secret)
}

/// Stores an existing plaintext token (hashed, with lookup prefix). Returns the row id.
pub fn store_token(
    conn: &Connection,
    plaintext: &str,
    name: &str,
    created_at: &str,
    is_admin: bool,
) -> Result<i64, rusqlite::Error> {
    db::insert_token_ex(
        conn,
        &hash_token_fast(plaintext),
        name,
        created_at,
        Some(&lookup_prefix(plaintext)),
        is_admin,
    )
}

/// Generates and stores a new token. Returns (row id, plaintext token).
pub fn create_token(
    conn: &Connection,
    name: &str,
    created_at: &str,
    is_admin: bool,
) -> Result<(i64, String), rusqlite::Error> {
    let plaintext = generate_token();
    let id = store_token(conn, &plaintext, name, created_at, is_admin)?;
    Ok((id, plaintext))
}

/// Authenticates a token and applies sliding window rate-limiting
pub fn authenticate_and_rate_limit(
    conn: &Connection,
    raw_token: &str,
    now: Timestamp,
    limit: usize,
) -> Result<Token, AuthError> {
    let token = authenticate_legacy(conn, raw_token, now)?;
    rate_limit_check(conn, token.id, now, limit, false)?;
    Ok(token)
}

/// Verifies a legacy token (active, not expired) without touching the rate limit.
fn authenticate_legacy(conn: &Connection, raw_token: &str, now: Timestamp) -> Result<Token, AuthError> {
    // 1. Look up the candidate row by key and verify it (one comparison).
    let prefix = lookup_prefix(raw_token);
    let mut matched_token: Option<Token> = None;
    for t in db::get_active_tokens_by_prefix(conn, &prefix)? {
        if verify_stored(raw_token, &t.token_hash) {
            matched_token = Some(t);
            break;
        }
    }

    // 2. Migration path: tokens created before lookup keys existed carry a bcrypt
    //    hash and no prefix. They are matched by scanning only those rows, and on
    //    success they receive a prefix (and a fast hash if the token is long enough
    //    to be high-entropy) so later requests use the indexed path.
    if matched_token.is_none() {
        for t in db::get_active_legacy_tokens(conn)? {
            if verify(raw_token, &t.token_hash).unwrap_or(false) {
                let upgraded = if raw_token.len() >= 32 { Some(hash_token_fast(raw_token)) } else { None };
                db::update_token_lookup(conn, t.id, &prefix, upgraded.as_deref())?;
                matched_token = Some(t);
                break;
            }
        }
    }

    let token = match matched_token {
        Some(t) => t,
        None => return Err(AuthError::InvalidToken),
    };

    if !token.is_active {
        return Err(AuthError::InactiveToken);
    }
    if let Some(exp) = db::token_expiry(conn, token.id)? {
        let expired = crate::clock::parse_stored(&exp).map(|e| now >= e).unwrap_or(true);
        if expired {
            return Err(AuthError::InvalidToken);
        }
    }

    Ok(token)
}

/// Status polls (`Need::Poll`) are counted in their own bucket whose limit is
/// this many times `KOVAL_RATE_LIMIT`, so waiting for a job never starves the
/// token's other requests.
pub const POLL_LIMIT_FACTOR: usize = 6;

/// Sliding window rate limit (last 60 seconds) per principal row. `poll`
/// selects the separate bucket of cheap status polls.
fn rate_limit_check(conn: &Connection, token_id: i64, now: Timestamp, limit: usize, poll: bool) -> Result<(), AuthError> {
    let limit = if poll { limit.saturating_mul(POLL_LIMIT_FACTOR) } else { limit };
    let window_duration = crate::clock::secs(60);
    let since_time = now - window_duration;
    let since_str = crate::clock::stored(since_time);

    // Prune old rate limit entries to keep table clean
    db::prune_rate_limits(conn, &since_str)?;

    // Calculate current sliding count
    let current_requests = db::get_sliding_window_count(conn, token_id, &since_str, poll)?;

    if current_requests >= limit {
        return Err(AuthError::RateLimitExceeded);
    }

    // Increment count for current window (store with millisecond precision)
    let mut now_str = crate::clock::millis_z(now);
    if poll {
        now_str.push_str(db::POLL_BUCKET_SUFFIX);
    }
    db::increment_rate_limit(conn, token_id, &now_str)?;
    Ok(())
}

/// Which KOVAL permission a request needs (OIDC tokens; legacy tokens are not
/// role-scoped and keep their admin flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Read,
    Build,
    /// Read access for cheap status polls; rate-limited in a separate bucket.
    Poll,
}

/// Authentication settings shared by all handlers.
#[derive(Clone)]
pub struct AuthSettings {
    pub mode: AuthMode,
    pub oidc: Option<Arc<OidcVerifier>>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        AuthSettings { mode: AuthMode::Legacy, oidc: None }
    }
}

/// `Retry-After` hint (seconds) sent with every 429.
pub const RETRY_AFTER_S: u64 = 5;

/// HTTP response for an authentication failure. 401 for bad credentials,
/// 403 (with a KV code) for a valid token without enough role.
pub fn error_response(e: &AuthError) -> axum::response::Response {
    use axum::http::StatusCode;
    match e {
        AuthError::InvalidToken => crate::apierr::err(StatusCode::UNAUTHORIZED, "Invalid token"),
        AuthError::InactiveToken => crate::apierr::err(StatusCode::UNAUTHORIZED, "Token is inactive"),
        AuthError::Oidc(_) => crate::apierr::err(StatusCode::UNAUTHORIZED, e.to_string()),
        AuthError::RateLimitExceeded => crate::apierr::err_retry(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded", RETRY_AFTER_S),
        AuthError::Forbidden(_) => crate::apierr::err(StatusCode::FORBIDDEN, e.to_string()),
        AuthError::DatabaseError(m) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", m)),
    }
}

/// Single entry point for request authentication.
///
/// - `legacy`: KOVAL API tokens only (a JWT-shaped string is just an unknown token).
/// - `both`: JWT-shaped bearers go to OIDC (and never fall back to legacy
///   when they fail), everything else is a legacy token.
/// - `oidc`: legacy tokens are rejected.
///
/// The OIDC principal is the row of the token's `sub`; ownership checks, quotas
/// and rate limits use its id exactly as they use a legacy token id.
pub fn authenticate_request(
    settings: &AuthSettings,
    conn: &Connection,
    raw_token: &str,
    now: Timestamp,
    limit: usize,
    need: Need,
) -> Result<Token, AuthError> {
    let jwt = settings.mode != AuthMode::Legacy && oidc::looks_like_jwt(raw_token);
    if !jwt {
        if settings.mode == AuthMode::Oidc {
            // Only expiring break-glass tokens (local admin command) work here.
            let t = authenticate_legacy(conn, raw_token, now)?;
            if db::token_expiry(conn, t.id)?.is_none() {
                return Err(AuthError::InvalidToken);
            }
            rate_limit_check(conn, t.id, now, limit, need == Need::Poll)?;
            return Ok(t);
        }
        let t = authenticate_legacy(conn, raw_token, now)?;
        rate_limit_check(conn, t.id, now, limit, need == Need::Poll)?;
        return Ok(t);
    }
    let verifier = settings.oidc.as_ref().ok_or(AuthError::InvalidToken)?;
    let id = match verifier.verify(raw_token) {
        Ok(id) => id,
        Err(OidcError::Invalid(r)) => return Err(AuthError::Oidc(r)),
        Err(OidcError::NoRole) => return Err(AuthError::Forbidden("token carries no KOVAL role")),
    };
    if need == Need::Build && !id.roles.build {
        return Err(AuthError::Forbidden("role koval-build is required"));
    }
    let hash = format!("oidc${}", sha256_hex(&id.sub));
    let name = format!("oidc:{}", id.preferred_username.as_deref().unwrap_or(&id.sub));
    let token = db::upsert_oidc_principal(conn, &id.sub, &hash, &name, &crate::clock::stored(now), id.roles.admin)?;
    if !token.is_active {
        return Err(AuthError::InactiveToken);
    }
    rate_limit_check(conn, token.id, now, limit, need == Need::Poll)?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;

    fn setup_test_db() -> Connection {
        init_db(":memory:").unwrap()
    }

    #[test]
    fn test_auth_verify_and_rate_limit() {
        let conn = setup_test_db();
        let raw_token = "koval_test_token_123";
        let hashed = hash_token(raw_token).unwrap();
        let created_at = crate::clock::now_stored();

        let token_id = db::insert_token(&conn, &hashed, "Dev Token", &created_at).unwrap();
        assert!(token_id > 0);

        let now = crate::clock::now();

        // 1. Valid token verifies
        let auth_res = authenticate_and_rate_limit(&conn, raw_token, now, 3);
        assert!(auth_res.is_ok());
        let token = auth_res.unwrap();
        assert_eq!(token.id, token_id);
        assert_eq!(token.name, "Dev Token");

        // 2. Invalid token rejects
        let invalid_res = authenticate_and_rate_limit(&conn, "wrong_token", now, 3);
        assert_eq!(invalid_res, Err(AuthError::InvalidToken));

        // 3. Rate limit triggers at threshold
        // We already made 1 request. Let's make 2 more (total 3, limit is 3)
        let res2 = authenticate_and_rate_limit(&conn, raw_token, now + std::time::Duration::from_millis(10), 3);
        assert!(res2.is_ok());
        let res3 = authenticate_and_rate_limit(&conn, raw_token, now + std::time::Duration::from_millis(20), 3);
        assert!(res3.is_ok());

        // 4th request should exceed rate limit
        let res4 = authenticate_and_rate_limit(&conn, raw_token, now + std::time::Duration::from_millis(30), 3);
        assert_eq!(res4, Err(AuthError::RateLimitExceeded));

        // 4. Rate limit resets after window (60 seconds later)
        let later = now + crate::clock::secs(61);
        let res_reset = authenticate_and_rate_limit(&conn, raw_token, later, 3);
        assert!(res_reset.is_ok());
    }

    #[test]
    fn test_bcrypt_cost_env_var() {
        std::env::remove_var("KOVAL_BCRYPT_COST");
        let h1 = hash_token("test").unwrap();
        let cost1 = h1.split('$').nth(2).unwrap().parse::<u32>().unwrap();
        assert_eq!(cost1, 4);

        std::env::set_var("KOVAL_BCRYPT_COST", "5");
        let h2 = hash_token("test").unwrap();
        let cost2 = h2.split('$').nth(2).unwrap().parse::<u32>().unwrap();
        assert_eq!(cost2, 5);

        std::env::set_var("KOVAL_BCRYPT_COST", "3");
        let h3 = hash_token("test").unwrap();
        let cost3 = h3.split('$').nth(2).unwrap().parse::<u32>().unwrap();
        assert_eq!(cost3, 4);

        std::env::set_var("KOVAL_BCRYPT_COST", "abc");
        let h4 = hash_token("test").unwrap();
        let cost4 = h4.split('$').nth(2).unwrap().parse::<u32>().unwrap();
        assert_eq!(cost4, 4);

        std::env::remove_var("KOVAL_BCRYPT_COST");
    }

    #[test]
    fn issued_token_has_lookup_prefix_and_authenticates() {
        let conn = setup_test_db();
        let (id, plaintext) = create_token(&conn, "Dev", &crate::clock::now_stored(), false).unwrap();
        assert!(plaintext.starts_with("koval_"));
        let t = authenticate_and_rate_limit(&conn, &plaintext, crate::clock::now(), 100).unwrap();
        assert_eq!(t.id, id);

        // Same prefix, wrong secret must not authenticate.
        let mut forged = plaintext.clone();
        forged.pop();
        forged.push(if plaintext.ends_with('0') { '1' } else { '0' });
        assert_eq!(
            authenticate_and_rate_limit(&conn, &forged, crate::clock::now(), 100),
            Err(AuthError::InvalidToken)
        );

        // Revoked tokens fail.
        db::revoke_token(&conn, id).unwrap();
        assert_eq!(
            authenticate_and_rate_limit(&conn, &plaintext, crate::clock::now(), 100),
            Err(AuthError::InvalidToken)
        );
    }

    #[test]
    fn auth_invalid_token_cost_bounded() {
        let conn = setup_test_db();
        for i in 0..20 {
            create_token(&conn, &format!("t{}", i), &crate::clock::now_stored(), false).unwrap();
        }
        // Even with a high bcrypt cost configured, these invalid tokens must not trigger bcrypt.
        std::env::set_var("KOVAL_BCRYPT_COST", "12");
        let start = std::time::Instant::now();
        for i in 0..50 {
            let r = authenticate_and_rate_limit(&conn, &format!("koval_nope_{}", i), crate::clock::now(), 1000);
            assert_eq!(r, Err(AuthError::InvalidToken));
        }
        std::env::remove_var("KOVAL_BCRYPT_COST");
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "invalid-token auth too slow: {:?}", start.elapsed());
    }

    #[test]
    fn legacy_bcrypt_token_still_authenticates_and_is_migrated() {
        let conn = setup_test_db();
        let raw = "0b1c2d3e-aaaa-bbbb-cccc-1234567890ab";
        let id = db::insert_token(&conn, &hash_token(raw).unwrap(), "Old", &crate::clock::now_stored()).unwrap();
        let t1 = authenticate_and_rate_limit(&conn, raw, crate::clock::now(), 100).unwrap();
        assert_eq!(t1.id, id);
        // Second call goes through the prefix lookup path.
        let t2 = authenticate_and_rate_limit(&conn, raw, crate::clock::now(), 100).unwrap();
        assert_eq!(t2.id, id);
        assert!(db::get_active_legacy_tokens(&conn).unwrap().is_empty());
    }
}
