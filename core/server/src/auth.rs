use crate::clock::Timestamp;
use rusqlite::Connection;
use schema::Token;
use crate::guard::exceptions;
use crate::db;
use crate::oidc::{self, OidcError, OidcVerifier, Verified};
use crate::rights::{Kind, Rights};
use crate::plugins::tables::plugin_actions;
use crate::rolemap::{self, Bundle, PluginActions, Scope};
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
    /// The same, with a text made from the table of actions.
    Refused(String),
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
            AuthError::Refused(r) => write!(f, "{}", r),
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
    let kind = if is_admin { db::KIND_BREAK_GLASS } else { db::KIND_TEST };
    conn.execute("UPDATE tokens SET expires_at = '9999-01-01T00:00:00+00:00', kind = ?2 WHERE id = ?1", rusqlite::params![id, kind])?;
    Ok(id)
}

/// Tests only: [`store_token`] with a generated string.
#[cfg(test)]
pub fn create_token(conn: &Connection, name: &str, created_at: &str, is_admin: bool) -> Result<(i64, String), rusqlite::Error> {
    let plaintext = generate_token();
    let id = store_token(conn, &plaintext, name, created_at, is_admin)?;
    Ok((id, plaintext))
}

/// Verifies a break-glass token: an active row of that kind, with an end that
/// has not come.
fn authenticate_break_glass(conn: &Connection, raw_token: &str, now: Timestamp) -> Result<(Token, Rights), AuthError> {
    let token = db::get_active_tokens_by_prefix(conn, &lookup_prefix(raw_token))?
        .into_iter()
        .find(|t| verify_fast(raw_token, &t.token_hash))
        .ok_or(AuthError::InvalidToken)?;
    let rights = match db::token_kind(conn, token.id)?.as_deref() {
        Some(db::KIND_BREAK_GLASS) => Rights::of_bundle_with(Bundle::Admin, &plugin_actions(conn)?),
        #[cfg(test)]
        Some(db::KIND_TEST) => Rights::of_bundle_with(Bundle::Build, &plugin_actions(conn)?),
        _ => return Err(AuthError::InvalidToken),
    };
    match db::token_expiry(conn, token.id)? {
        Some(exp) if crate::clock::parse_stored(&exp).is_some_and(|e| now < e) => Ok((token, rights)),
        _ => Err(AuthError::InvalidToken),
    }
}

/// Status polls (`Need::Poll`) are counted in their own bucket whose limit is
/// this many times `KOVAL_RATE_LIMIT`, so waiting for a job never starves the
/// token's other requests.
pub const POLL_LIMIT_FACTOR: usize = 6;

/// Sliding window rate limit (last 60 seconds) per principal row and `room`. `poll`
/// selects the separate bucket of cheap status polls.
pub(crate) fn rate_limit_check(conn: &Connection, token_id: i64, now: Timestamp, limit: usize, room: &str, poll: bool) -> Result<(), AuthError> {
    let limit = if poll { limit.saturating_mul(POLL_LIMIT_FACTOR) } else { limit };
    // In front: a program may be called anything.
    let bucket = format!("{}{room}", if poll { db::POLL_BUCKET } else { "" });
    let window_duration = crate::clock::secs(60);
    let since_time = now - window_duration;
    let since_str = crate::clock::stored(since_time);

    // Prune old rate limit entries to keep table clean
    db::prune_rate_limits(conn, &since_str)?;

    // Calculate current sliding count
    let current_requests = db::get_sliding_window_count(conn, token_id, &since_str, &bucket)?;

    if current_requests >= limit {
        return Err(AuthError::RateLimitExceeded);
    }

    // Increment count for current window (store with millisecond precision)
    db::increment_rate_limit(conn, token_id, &(crate::clock::millis_z(now) + &bucket))?;
    Ok(())
}

/// What the tests of this and older modules ask for; the routes ask for the
/// actions of their row in `routes::table`.
#[cfg(test)]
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
        // Somebody KOVAL knows: not counted with the callers it does not.
        AuthError::InactiveToken => {
            let mut response = crate::apierr::err(StatusCode::UNAUTHORIZED, "Token is inactive");
            response.extensions_mut().insert(crate::routes::KnownCaller);
            response
        }
        AuthError::Oidc(_) => crate::apierr::err(StatusCode::UNAUTHORIZED, e.to_string()),
        AuthError::RateLimitExceeded => crate::apierr::err_retry(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded", RETRY_AFTER_S),
        AuthError::Forbidden(_) | AuthError::Refused(_) => crate::apierr::err(StatusCode::FORBIDDEN, e.to_string()),
        AuthError::DatabaseError(m) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", m)),
    }
}

/// Who a request is, as far as signing in goes.
#[derive(Debug)]
pub struct SignedIn {
    pub token: Token,
    pub kind: Kind,
    /// The program's name in the role file; empty for break-glass.
    pub client: String,
    /// Of this request alone.
    pub rights: Rights,
    /// The `exp` of the provider's token; a break-glass row is looked up again instead.
    pub until: Option<u64>,
}

/// Single entry point for request authentication.
///
/// A JWT-shaped bearer is checked against the identity provider (and never
/// falls back to anything else); everything else can only be a break-glass
/// token.
///
/// The principal of a JWT is the row of its issuer and `sub`; ownership checks,
/// quotas and rate limits use its id. `poll` counts in the bucket of status
/// polls.
pub fn authenticate(settings: &AuthSettings, conn: &Connection, raw_token: &str, now: Timestamp, limit: usize, poll: bool) -> Result<SignedIn, AuthError> {
    authenticate_from(settings, conn, raw_token, now, limit, poll, Room::Client)
}

/// Each program of a person has room of its own in the rate limit, so that one
/// that floods does not take it from the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Client,
    /// The request was sent with the key of an added computer or of the panel.
    /// Whoever only uses the name of that program has other room.
    Proven,
    /// Addresses of plugins have room of their own, so that they do not use up
    /// what builds need; so has a request there that was sent with a key.
    Plugin { proven: bool },
    /// Not counted here: the route has a limit of its own, or costs no more
    /// than a refusal.
    Free,
}

fn room(client: &str, room: Room) -> String {
    match room {
        Room::Client => format!("~client:{client}"),
        Room::Proven => format!("~proven:{client}"),
        Room::Plugin { proven: false } => format!("~plugin:{client}"),
        Room::Plugin { proven: true } => format!("~plugin-proven:{client}"),
        Room::Free => String::new(),
    }
}

pub fn authenticate_from(settings: &AuthSettings, conn: &Connection, raw_token: &str, now: Timestamp, limit: usize, poll: bool, of: Room) -> Result<SignedIn, AuthError> {
    // An install pass is known only to the routes that say so.
    if raw_token.starts_with(crate::passes::PASS_PREFIX) {
        return Err(AuthError::Forbidden("an install pass reaches only the build it was made for"));
    }
    if !oidc::looks_like_jwt(raw_token) {
        let (token, rights) = authenticate_break_glass(conn, raw_token, now)?;
        rate_limit_check(conn, token.id, now, limit, if matches!(of, Room::Plugin { .. }) { "~plugin" } else { "" }, poll)?;
        return Ok(SignedIn { token, kind: Kind::BreakGlass, client: String::new(), rights, until: None });
    }
    let known = verified(settings, raw_token, &plugin_actions(conn)?)?;
    let decision = &known.decision;
    if !decision.has_any() {
        // Nobody gets a row for this. A person KOVAL knows may have lost every role.
        if let Some((row, newest)) = db::principal_row(conn, decision.issuer(), decision.subject())? {
            note_roles(conn, row, &known, &newest)?;
        }
        return Err(AuthError::Forbidden(if decision.koval_roles().is_empty() {
            "token carries no KOVAL role"
        } else {
            "none of your roles may do anything through this program"
        }));
    }
    let (kind, written) = match decision.kind() {
        rolemap::Kind::Person => (Kind::Person, db::KIND_PERSON),
        rolemap::Kind::Service => (Kind::Service, db::KIND_SERVICE),
    };
    let name = format!("oidc:{}", known.shown_name);
    let (token, newest) = db::upsert_principal(conn, decision.issuer(), decision.subject(), written, &name, &crate::clock::stored(now))?;
    let older = note_roles(conn, token.id, &known, &newest)?;
    // Whoever has a role does not wait for one any more.
    if crate::access_request::waiting_since(conn, decision.issuer(), decision.subject())?.is_some() {
        crate::access_request::settled(conn, decision.issuer(), decision.subject(), crate::clock::unix_now())?;
    }
    if !token.is_active {
        settings.signin.log.sign_refused(token.id);
        return Err(AuthError::InactiveToken);
    }
    if of != Room::Free {
        rate_limit_check(conn, token.id, now, limit, &room(decision.client(), of), poll)?;
    }
    Ok(SignedIn { token, kind, client: decision.client().to_string(), rights: Rights::of_decision(decision, older.then_some(newest.rights.as_deref().unwrap_or(""))), until: known.exp })
}

/// Person and program of a token, for finding the key of a signed request. It
/// admits nobody, counts nothing and writes nothing.
pub fn sender(settings: &AuthSettings, conn: &Connection, raw_token: &str) -> Option<(i64, String)> {
    if !oidc::looks_like_jwt(raw_token) {
        return None;
    }
    let known = verified(settings, raw_token, &PluginActions::new()).ok()?;
    let (row, _) = db::principal_row(conn, known.decision.issuer(), known.decision.subject()).ok()??;
    Some((row, known.decision.client().to_string()))
}

/// `plugins`: what was granted when plugins were authorized, as it is now.
fn verified(settings: &AuthSettings, raw_token: &str, plugins: &PluginActions) -> Result<Verified, AuthError> {
    settings.oidc.read_with(raw_token, plugins).map_err(|OidcError::Invalid(why)| AuthError::Oidc(why))
}

/// What a person loses with a role ends at once. Looked at before the ceiling
/// of the program: a program that may only read takes nothing away.
///
/// True when this token was issued before the `newest` one seen of the person,
/// or does not say when: then it has at most what that one brought. Both times
/// are the provider's.
fn note_roles(conn: &Connection, row: i64, known: &Verified, newest: &db::Newest) -> Result<bool, rusqlite::Error> {
    let (d, now) = (&known.decision, crate::clock::unix_now());
    let build = |gives: &dyn Fn(&str, Scope) -> bool| gives("pair.create", Scope::Own) && gives("job.create", Scope::Own);
    if build(&|a, s| d.file_gives(a, s)) {
        crate::passes::build_role_from_file(conn, row)?;
    } else {
        crate::passes::note_build_role(conn, row, build(&|a, s| d.roles_give(a, s)), known.iat, now)?;
    }
    if d.file_gives("invite.write", Scope::All) {
        crate::access_request::invite_role_from_file(conn, row)?;
    } else {
        crate::access_request::note_invite_role(conn, row, d.roles_give("invite.write", Scope::All), known.iat, now)?;
    }
    let iat = known.iat.map(|t| i64::try_from(t).unwrap_or(i64::MAX).min(now + crate::passes::IAT_AHEAD_S));
    // Without a time a token is as new as any, unless others of the person say when.
    let older = iat.is_none() && newest.iat.is_some() || iat.zip(newest.iat).is_some_and(|(i, n)| i < n);
    // One without a time proves nothing newer, and still takes away.
    if !older || iat.is_none() {
        let held = exceptions::Held { own: d.roles_give("guard.allow", Scope::Own), all: d.roles_give("guard.allow", Scope::All) };
        exceptions::follow_right(conn, row, held, exceptions::RIGHT_LOST)?;
    }
    if older {
        return Ok(true);
    }
    // Before the ceiling: whoever is an administrator is one in every program.
    let admin = d.kind() == rolemap::Kind::Person && d.koval_roles().iter().any(|r| r == Bundle::Admin.role());
    // The address for notices: only of the newest sign-in, and only when the
    // provider vouches for it.
    if d.kind() == rolemap::Kind::Person {
        crate::notices::note_address(conn, row, admin, known.email.as_deref(), known.email_verified)?;
    }
    crate::acts::note_person_of(conn, row, admin, admin && !d.admin_by_token(), &d.gives())?;
    let Some(iat) = iat else { return Ok(false) };
    // Written once per token, not at each request.
    let brought = d.brought();
    if newest.iat != Some(iat) || newest.rights.as_deref() != Some(brought.as_str()) {
        db::set_newest(conn, row, iat, &brought)?;
    }
    Ok(false)
}

/// Ends the open codes, passes and invitations of everybody of the identity
/// provider but the people of `issuer` (`None`: of everybody): they cannot sign
/// in as themselves any more, so no sign-in will show that a role is gone.
pub fn end_grants_of_others(conn: &Connection, issuer: Option<&str>) -> Result<(), rusqlite::Error> {
    let now = crate::clock::unix_now();
    let rows: Vec<i64> = conn
        .prepare("SELECT id FROM tokens WHERE subject IS NOT NULL AND (?1 IS NULL OR IFNULL(issuer, '') <> ?1)")?
        .query_map([issuer], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for row in rows {
        crate::passes::note_build_role(conn, row, false, None, now)?;
        crate::access_request::note_invite_role(conn, row, false, None, now)?;
        exceptions::follow_right(conn, row, Default::default(), exceptions::PROVIDER_CHANGED)?;
    }
    crate::factors::end_codes_of_others(conn, issuer)
}

/// A person the provider vouches for, also without any role here: for the one
/// route outside the gate (`routes::access`). No service, no pass, no
/// break-glass, nobody whose account an administrator blocked.
pub fn vouched_person(settings: &AuthSettings, conn: &Connection, raw_token: &str, now: Timestamp) -> Result<Verified, AuthError> {
    const PEOPLE: AuthError = AuthError::Forbidden("only a person signed in with their own account can do this");
    if raw_token.starts_with(crate::passes::PASS_PREFIX) {
        return Err(PEOPLE);
    }
    if !oidc::looks_like_jwt(raw_token) {
        authenticate_break_glass(conn, raw_token, now)?;
        return Err(PEOPLE);
    }
    // With the actions of plugins, because what the token brings is written down.
    let known = verified(settings, raw_token, &plugin_actions(conn)?)?;
    if known.decision.kind() != rolemap::Kind::Person {
        return Err(PEOPLE);
    }
    if let Some((row, newest)) = db::principal_row(conn, known.decision.issuer(), known.decision.subject())? {
        note_roles(conn, row, &known, &newest)?;
        if !db::principal_is_active(conn, row, now)? {
            settings.signin.log.sign_refused(row);
            return Err(AuthError::InactiveToken);
        }
    }
    Ok(known)
}

/// Tests only: [`authenticate`] and one bundle's check.
#[cfg(test)]
pub fn authenticate_request(settings: &AuthSettings, conn: &Connection, raw_token: &str, now: Timestamp, limit: usize, need: Need) -> Result<Token, AuthError> {
    let who = authenticate(settings, conn, raw_token, now, limit, need == Need::Poll)?;
    if need == Need::Build && !who.rights.allows("job.create", Scope::Own) {
        return Err(AuthError::Forbidden("role koval-build is required"));
    }
    Ok(who.token)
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

    /// The polls of one program are not the requests of another one, however
    /// the two are called.
    #[test]
    fn no_two_programs_share_a_room() {
        let conn = setup_test_db();
        let id = store_token(&conn, "koval_test_token_123", "x", &crate::clock::now_stored(), false).unwrap();
        let now = crate::clock::now();
        for _ in 0..POLL_LIMIT_FACTOR {
            rate_limit_check(&conn, id, now, 1, &room("app", Room::Client), true).unwrap();
        }
        rate_limit_check(&conn, id, now, 1, &room("app~poll", Room::Client), false).unwrap();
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
