use crate::clock::Timestamp;
use rusqlite::Connection;
use schema::Token;
use crate::db;
use crate::oidc::{self, OidcError, OidcVerifier};
use crate::signin::SignIn;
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

const FAST_HASH_PREFIX: &str = "sha256$";

pub(crate) fn sha256_hex(input: &str) -> String {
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

/// Hash of a high-entropy secret (a break-glass token is 122+ random bits).
/// Not suitable for passwords.
pub fn hash_token_fast(raw_token: &str) -> String {
    format!("{}{}", FAST_HASH_PREFIX, sha256_hex(raw_token))
}

/// The comparison with a stored hash; false for any other kind of row.
pub fn verify_fast(raw_token: &str, stored: &str) -> bool {
    stored
        .strip_prefix(FAST_HASH_PREFIX)
        .is_some_and(|hex| constant_time_eq(sha256_hex(raw_token).as_bytes(), hex.as_bytes()))
}

/// Derives the database lookup key from a presented token. A generated token
/// (`koval_<16 hex>_<secret>`) carries its key; any other string maps to a key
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

/// Tests only: a principal that signs in with a chosen string, so that they
/// need no identity provider. It is a row of the break-glass kind (with an
/// end, far away), and goes through the same check as break-glass.
#[cfg(test)]
pub fn store_token(conn: &Connection, plaintext: &str, name: &str, created_at: &str, is_admin: bool) -> Result<i64, rusqlite::Error> {
    let id = db::insert_token_ex(conn, &hash_token_fast(plaintext), name, created_at, Some(&lookup_prefix(plaintext)), is_admin)?;
    conn.execute("UPDATE tokens SET expires_at = '9999-01-01T00:00:00+00:00' WHERE id = ?1", [id])?;
    Ok(id)
}

/// Tests only: [`store_token`] with a generated string.
#[cfg(test)]
pub fn create_token(conn: &Connection, name: &str, created_at: &str, is_admin: bool) -> Result<(i64, String), rusqlite::Error> {
    let plaintext = generate_token();
    let id = store_token(conn, &plaintext, name, created_at, is_admin)?;
    Ok((id, plaintext))
}

/// Verifies a break-glass token: active, with an end that has not come. A row
/// without an end is an API token of an earlier version and never signs in.
fn authenticate_break_glass(conn: &Connection, raw_token: &str, now: Timestamp) -> Result<Token, AuthError> {
    let token = db::get_active_tokens_by_prefix(conn, &lookup_prefix(raw_token))?
        .into_iter()
        .find(|t| verify_fast(raw_token, &t.token_hash))
        .ok_or(AuthError::InvalidToken)?;
    match db::token_expiry(conn, token.id)? {
        Some(exp) if crate::clock::parse_stored(&exp).is_some_and(|e| now < e) => Ok(token),
        _ => Err(AuthError::InvalidToken),
    }
}

/// Status polls (`Need::Poll`) are counted in their own bucket whose limit is
/// this many times `KOVAL_RATE_LIMIT`, so waiting for a job never starves the
/// token's other requests.
pub const POLL_LIMIT_FACTOR: usize = 6;

/// Sliding window rate limit (last 60 seconds) per principal row. `poll`
/// selects the separate bucket of cheap status polls.
pub(crate) fn rate_limit_check(conn: &Connection, token_id: i64, now: Timestamp, limit: usize, poll: bool) -> Result<(), AuthError> {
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

/// Which KOVAL permission a request needs (identity-provider tokens; a
/// break-glass token is an administrator's and may do everything).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Read,
    Build,
    /// Read access for cheap status polls; rate-limited in a separate bucket.
    Poll,
}

/// Authentication settings shared by all handlers. There is no state without
/// an identity provider.
#[derive(Clone)]
pub struct AuthSettings {
    pub oidc: Arc<OidcVerifier>,
    pub signin: Arc<SignIn>,
}

/// Tests only: a stand-in identity provider where nothing listens.
#[cfg(test)]
impl Default for AuthSettings {
    fn default() -> Self {
        let cfg = oidc::config_from_lookup(&|k| (k == "KOVAL_OIDC_ISSUER").then(|| "http://127.0.0.1:1/realms/koval".into())).unwrap();
        AuthSettings { oidc: Arc::new(OidcVerifier::new(cfg)), signin: Default::default() }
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
/// A JWT-shaped bearer is checked against the identity provider (and never
/// falls back to anything else); everything else can only be a break-glass
/// token.
///
/// The principal of a JWT is the row of its `sub`; ownership checks, quotas
/// and rate limits use its id.
pub fn authenticate_request(
    settings: &AuthSettings,
    conn: &Connection,
    raw_token: &str,
    now: Timestamp,
    limit: usize,
    need: Need,
) -> Result<Token, AuthError> {
    // An install pass is known only to the routes of `routes::passes`.
    if raw_token.starts_with(crate::passes::PASS_PREFIX) {
        return Err(AuthError::Forbidden("an install pass reaches only the build it was made for"));
    }
    if !oidc::looks_like_jwt(raw_token) {
        let t = authenticate_break_glass(conn, raw_token, now)?;
        rate_limit_check(conn, t.id, now, limit, need == Need::Poll)?;
        return Ok(t);
    }
    let id = match settings.oidc.verify(raw_token) {
        Ok(id) => id,
        Err(OidcError::Invalid(r)) => return Err(AuthError::Oidc(r)),
        Err(OidcError::NoRole) => return Err(AuthError::Forbidden("token carries no KOVAL role")),
    };
    // What a code or pass of this person may still do follows what was seen last.
    db::note_build_role(conn, &id.sub, id.roles.build)?;
    if need == Need::Build && !id.roles.build {
        return Err(AuthError::Forbidden("role koval-build is required"));
    }
    let hash = format!("oidc${}", sha256_hex(&id.sub));
    let name = format!("oidc:{}", id.preferred_username.as_deref().unwrap_or(&id.sub));
    let token = db::upsert_oidc_principal(conn, &id.sub, &hash, &name, &crate::clock::stored(now), id.roles.admin)?;
    db::note_build_role(conn, &id.sub, id.roles.build)?;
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

    fn sign_in(conn: &Connection, token: &str, now: Timestamp, limit: usize) -> Result<Token, AuthError> {
        authenticate_request(&AuthSettings::default(), conn, token, now, limit, Need::Read)
    }

    #[test]
    fn test_auth_verify_and_rate_limit() {
        let conn = setup_test_db();
        let raw_token = "koval_test_token_123";
        let token_id = store_token(&conn, raw_token, "Dev Token", &crate::clock::now_stored(), false).unwrap();
        let now = crate::clock::now();
        let token = sign_in(&conn, raw_token, now, 3).unwrap();
        assert_eq!((token.id, token.name.as_str()), (token_id, "Dev Token"));
        assert_eq!(sign_in(&conn, "wrong_token", now, 3), Err(AuthError::InvalidToken));
        for ms in [10, 20] {
            assert!(sign_in(&conn, raw_token, now + std::time::Duration::from_millis(ms), 3).is_ok());
        }
        assert_eq!(sign_in(&conn, raw_token, now + std::time::Duration::from_millis(30), 3), Err(AuthError::RateLimitExceeded));
        assert!(sign_in(&conn, raw_token, now + crate::clock::secs(61), 3).is_ok());
    }

    #[test]
    fn a_generated_token_carries_its_key_and_a_row_without_an_end_is_refused() {
        let conn = setup_test_db();
        let (id, plaintext) = create_token(&conn, "Dev", &crate::clock::now_stored(), false).unwrap();
        assert!(plaintext.starts_with("koval_"));
        assert_eq!(sign_in(&conn, &plaintext, crate::clock::now(), 100).unwrap().id, id);
        // Same prefix, wrong secret must not authenticate.
        let mut forged = plaintext.clone();
        forged.pop();
        forged.push(if plaintext.ends_with('0') { '1' } else { '0' });
        assert_eq!(sign_in(&conn, &forged, crate::clock::now(), 100), Err(AuthError::InvalidToken));
        // An API token of an earlier version: active, without an end.
        conn.execute("UPDATE tokens SET expires_at = NULL WHERE id = ?1", [id]).unwrap();
        assert_eq!(sign_in(&conn, &plaintext, crate::clock::now(), 100), Err(AuthError::InvalidToken));
    }
}
