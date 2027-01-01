use rusqlite::{params, Connection, OptionalExtension};
use schema::{HardwareProfile, JobStatus, Token};
use std::path::Path;

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, rusqlite::Error> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Adds columns that older databases lack. Safe to run repeatedly.
pub fn migrate_tokens_table(conn: &Connection) -> Result<(), rusqlite::Error> {
    // Older databases have no admin flag on tokens.
    if !column_exists(conn, "tokens", "is_admin")? {
        conn.execute(
            "ALTER TABLE tokens ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0;",
            [],
        )?;
        // The token created by the bootstrap step was the intended administrator.
        conn.execute(
            "UPDATE tokens SET is_admin = 1 WHERE name = 'Default Admin Token';",
            [],
        )?;
    }
    // Lookup key so that authentication finds one row instead of scanning all tokens.
    if !column_exists(conn, "tokens", "token_prefix")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN token_prefix TEXT;", [])?;
    }
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_tokens_prefix ON tokens(token_prefix);",
        [],
    )?;
    // OIDC principals: one row per Keycloak `sub`, so jobs, webhooks and rate
    // limits keep their integer owner key. `oidc_admin` is refreshed from the
    // token's roles on every request and is separate from `is_admin` so a
    // Keycloak admin never counts as a bootstrap (legacy) admin.
    if !column_exists(conn, "tokens", "subject")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN subject TEXT;", [])?;
    }
    // Whether the newest token seen of a principal carried the build role.
    if !column_exists(conn, "tokens", "can_build")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN can_build INTEGER NOT NULL DEFAULT 1;", [])?;
    }
    if !column_exists(conn, "tokens", "oidc_admin")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN oidc_admin INTEGER NOT NULL DEFAULT 0;", [])?;
    }
    // Break-glass tokens (local admin command) carry an expiry.
    if !column_exists(conn, "tokens", "expires_at")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN expires_at TEXT;", [])?;
    }
    // Audit of `POST /admin/tokens/:id/restore` (who unblocked a principal, and when).
    if !column_exists(conn, "tokens", "restored_by")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN restored_by TEXT;", [])?;
    }
    if !column_exists(conn, "tokens", "restored_at")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN restored_at TEXT;", [])?;
    }
    // Who a row is: its written kind, and for a person or service of the
    // identity provider the pair issuer and subject.
    if !column_exists(conn, "tokens", "issuer")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN issuer TEXT;", [])?;
    }
    if !column_exists(conn, "tokens", "kind")? {
        // Only here, once, is a kind concluded from the other columns.
        let tx = conn.unchecked_transaction()?;
        tx.execute("ALTER TABLE tokens ADD COLUMN kind TEXT;", [])?;
        tx.execute(
            "UPDATE tokens SET kind = CASE WHEN subject IS NOT NULL THEN ?1 WHEN expires_at IS NOT NULL THEN ?2 ELSE ?3 END",
            params![KIND_PERSON, KIND_BREAK_GLASS, KIND_API_TOKEN],
        )?;
        // Earlier versions kept a lost role to build in `can_build`, which
        // nothing reads any more: what such a person had open ends now.
        let grants: bool = tx.query_row("SELECT COUNT(*) > 0 FROM sqlite_master WHERE name = 'install_grants'", [], |r| r.get(0))?;
        if grants {
            tx.execute(
                "UPDATE install_grants SET ended_at = CAST(strftime('%s','now') AS INTEGER), note = 'the role to build was taken away'
                 WHERE ended_at IS NULL AND token_id IN (SELECT id FROM tokens WHERE can_build = 0)",
                [],
            )?;
        }
        tx.commit()?;
    }
    // When the newest token with, and the newest one without the role to build
    // was issued (`iat`): an older token does not bring a lost role back.
    if !column_exists(conn, "tokens", "build_iat")? {
        conn.execute("ALTER TABLE tokens ADD COLUMN build_iat INTEGER;", [])?;
    }
    if !column_exists(conn, "tokens", "no_build_iat")? {
        let tx = conn.unchecked_transaction()?;
        tx.execute("ALTER TABLE tokens ADD COLUMN no_build_iat INTEGER;", [])?;
        // What an earlier version knew: only a token issued from now on shows
        // that the role was given back.
        tx.execute("UPDATE tokens SET no_build_iat = CAST(strftime('%s','now') AS INTEGER) WHERE can_build = 0 AND subject IS NOT NULL", [])?;
        tx.commit()?;
    }
    // The same for the right to invite people (`access_request`).
    for column in ["invite_iat", "no_invite_iat"] {
        if !column_exists(conn, "tokens", column)? {
            conn.execute(&format!("ALTER TABLE tokens ADD COLUMN {column} INTEGER;"), [])?;
        }
    }
    // When the newest token seen of a person was issued, and what it brought
    // (`Decision::brought`): an older one gets no more than that.
    if !column_exists(conn, "tokens", "newest_iat")? {
        let tx = conn.unchecked_transaction()?;
        tx.execute("ALTER TABLE tokens ADD COLUMN newest_iat INTEGER;", [])?;
        tx.execute("ALTER TABLE tokens ADD COLUMN newest_rights TEXT;", [])?;
        tx.execute("UPDATE tokens SET newest_iat = no_build_iat, newest_rights = '' WHERE no_build_iat >= IFNULL(build_iat, 0)", [])?;
        tx.commit()?;
    }
    // One row per issuer and subject: the same `sub` of another provider is another person.
    conn.execute("DROP INDEX IF EXISTS idx_tokens_subject;", [])?;
    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_tokens_person ON tokens(issuer, subject) WHERE subject IS NOT NULL;",
        [],
    )?;
    Ok(())
}

/// The kinds of rows. A service's row says so from its first sign-in.
pub const KIND_PERSON: &str = "person";
pub const KIND_SERVICE: &str = "service";
pub const KIND_BREAK_GLASS: &str = "break_glass";
/// An API token of an earlier version: it never signs in.
pub const KIND_API_TOKEN: &str = "api_token";
/// Tests only: a user that signs in with a chosen string.
#[cfg(test)]
pub const KIND_TEST: &str = "test";

/// The unique `token_hash` of a row of the identity provider. No secret: the
/// row can never be presented as a token.
fn person_hash(issuer: &str, subject: &str) -> String {
    format!("oidc${}", crate::auth::sha256_hex(&format!("{}:{issuer}{subject}", issuer.len())))
}

/// Binds the rows of earlier versions, which hold a subject alone, to the
/// configured issuer. Once: a bound row is never bound again. Call before the
/// server answers anything.
pub fn bind_issuer(conn: &Connection, issuer: &str) -> Result<usize, rusqlite::Error> {
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT id, subject FROM tokens WHERE issuer IS NULL AND subject IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let tx = conn.unchecked_transaction()?;
    let mut bound = 0;
    for (id, subject) in rows {
        bound += tx.execute(
            "UPDATE OR IGNORE tokens SET issuer = ?2, token_hash = ?3 WHERE id = ?1 AND issuer IS NULL",
            params![id, issuer, person_hash(issuer, &subject)],
        )?;
    }
    tx.commit()?;
    Ok(bound)
}

/// Job statuses. `cancelled` is final, like `done` and `failed`.
pub const JOB_STATUSES: &[&str] = &["queued", "building", "done", "failed", "cancelled"];

/// Final statuses: the job will not change any more.
pub fn is_final_status(s: &str) -> bool {
    matches!(s, "done" | "failed" | "cancelled")
}

/// Databases created before `cancelled` existed have a CHECK constraint
/// without it. SQLite cannot change a CHECK, so the table is rebuilt (the
/// documented 12-step procedure: foreign keys off, copy, drop, rename,
/// foreign key check, all in one transaction).
fn migrate_jobs_status_check(conn: &Connection) -> Result<(), rusqlite::Error> {
    let sql: String = conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'jobs'", [], |r| r.get(0))?;
    if sql.contains("'cancelled'") {
        return Ok(());
    }
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let r = conn.execute_batch(
        "BEGIN;
         CREATE TABLE jobs_new (
            id TEXT PRIMARY KEY,
            token_id INTEGER NOT NULL,
            project TEXT NOT NULL,
            git_ref TEXT NOT NULL,
            hardware_json TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('queued', 'building', 'done', 'failed', 'cancelled')),
            queued_at TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT,
            error_msg TEXT,
            job_type TEXT NOT NULL CHECK (job_type IN ('standard', 'pgo_instrument', 'pgo_optimize')) DEFAULT 'standard',
            pgo_source_job_id TEXT,
            cmake_args_json TEXT,
            build_metadata_json TEXT,
            FOREIGN KEY(token_id) REFERENCES tokens(id),
            FOREIGN KEY(pgo_source_job_id) REFERENCES jobs(id)
         );
         INSERT INTO jobs_new (id, token_id, project, git_ref, hardware_json, status, queued_at, started_at, finished_at,
                               error_msg, job_type, pgo_source_job_id, cmake_args_json, build_metadata_json)
            SELECT id, token_id, project, git_ref, hardware_json, status, queued_at, started_at, finished_at,
                   error_msg, job_type, pgo_source_job_id, cmake_args_json, build_metadata_json FROM jobs;
         DROP TABLE jobs;
         ALTER TABLE jobs_new RENAME TO jobs;",
    );
    let r = r.and_then(|_| {
        let bad: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
        if bad > 0 {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                Some(format!("jobs migration: {bad} foreign key violations")),
            ));
        }
        conn.execute_batch("COMMIT;")
    });
    if r.is_err() {
        conn.execute_batch("ROLLBACK;").ok();
    }
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    r
}

pub fn init_db<P: AsRef<Path>>(path: P) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open(path)?;
    // What the file itself brings (a view, a trigger) calls no function with
    // effects, and no statement reaches into SQLite's own tables.
    conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    // First of all: it refuses a database of a newer server.
    crate::plugins::tables::migrate(&conn)?;
    
    // Enable foreign keys
    conn.execute("PRAGMA foreign_keys = ON;", [])?;

    // Create tables
    conn.execute(
        "CREATE TABLE IF NOT EXISTS tokens (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            token_hash TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            created_at TEXT NOT NULL,
            is_active INTEGER NOT NULL CHECK (is_active IN (0, 1))
        );",
        [],
    )?;
    migrate_tokens_table(&conn)?;
    crate::passes::migrate(&conn)?;
    crate::access_request::migrate(&conn)?;
    crate::mail::migrate(&conn)?;
    crate::acts::migrate(&conn)?;
    crate::factors::migrate(&conn)?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS jobs (
            id TEXT PRIMARY KEY,
            token_id INTEGER NOT NULL,
            project TEXT NOT NULL,
            git_ref TEXT NOT NULL,
            hardware_json TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('queued', 'building', 'done', 'failed', 'cancelled')),
            queued_at TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT,
            error_msg TEXT,
            job_type TEXT NOT NULL CHECK (job_type IN ('standard', 'pgo_instrument', 'pgo_optimize')) DEFAULT 'standard',
            pgo_source_job_id TEXT,
            FOREIGN KEY(token_id) REFERENCES tokens(id),
            FOREIGN KEY(pgo_source_job_id) REFERENCES jobs(id)
        );",
        [],
    )?;

    // Run dynamic alterations for older database instances if columns are missing
    let has_job_type = {
        let mut stmt = conn.prepare("PRAGMA table_info(jobs)")?;
        let mut rows = stmt.query([])?;
        let mut exists = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "job_type" {
                exists = true;
                break;
            }
        }
        exists
    };

    if !has_job_type {
        conn.execute(
            "ALTER TABLE jobs ADD COLUMN job_type TEXT NOT NULL CHECK (job_type IN ('standard', 'pgo_instrument', 'pgo_optimize')) DEFAULT 'standard';",
            [],
        )?;
    }

    let has_pgo_source_job_id = {
        let mut stmt = conn.prepare("PRAGMA table_info(jobs)")?;
        let mut rows = stmt.query([])?;
        let mut exists = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "pgo_source_job_id" {
                exists = true;
                break;
            }
        }
        exists
    };

    if !has_pgo_source_job_id {
        conn.execute(
            "ALTER TABLE jobs ADD COLUMN pgo_source_job_id TEXT REFERENCES jobs(id);",
            [],
        )?;
    }

    // Extra CMake arguments of the request, as a JSON array (NULL: none).
    let has_cmake_args_json = {
        let mut stmt = conn.prepare("PRAGMA table_info(jobs)")?;
        let mut rows = stmt.query([])?;
        let mut exists = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "cmake_args_json" {
                exists = true;
                break;
            }
        }
        exists
    };

    if !has_cmake_args_json {
        conn.execute("ALTER TABLE jobs ADD COLUMN cmake_args_json TEXT;", [])?;
    }

    // Build metadata of a finished job (JSON document, NULL: none), e.g. what
    // SWARog lowered and the host-side ISA scan.
    let has_build_metadata = {
        let mut stmt = conn.prepare("PRAGMA table_info(jobs)")?;
        let mut rows = stmt.query([])?;
        let mut exists = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "build_metadata_json" {
                exists = true;
                break;
            }
        }
        exists
    };
    if !has_build_metadata {
        conn.execute("ALTER TABLE jobs ADD COLUMN build_metadata_json TEXT;", [])?;
    }
    migrate_jobs_status_check(&conn)?;

    // Build options of the request (`schema::BuildOptions`), as a JSON object
    // (NULL: none). Added after the rebuild above, which copies named columns.
    let has_options: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name = 'options_json'", [], |r| r.get(0))?;
    if has_options == 0 {
        conn.execute("ALTER TABLE jobs ADD COLUMN options_json TEXT;", [])?;
    }

    // The rest of the request (`StoredRequest`), written last: NULL means the
    // server cannot rebuild the job from its row (see `recovery`).
    let has_request: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name = 'request_json'", [], |r| r.get(0))?;
    if has_request == 0 {
        conn.execute("ALTER TABLE jobs ADD COLUMN request_json TEXT;", [])?;
    }

    // The commit the worker built (NULL: not recorded). The optimized build of a
    // PGO job takes it, so that a branch which moved is not built instead.
    let has_commit: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name = 'resolved_commit'", [], |r| r.get(0))?;
    if has_commit == 0 {
        conn.execute("ALTER TABLE jobs ADD COLUMN resolved_commit TEXT;", [])?;
    }

    // The error of a failed job in both languages (`acts::act::Line`; NULL: the
    // English of `error_msg` is all there is).
    let has_text: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name = 'error_text_json'", [], |r| r.get(0))?;
    if has_text == 0 {
        conn.execute("ALTER TABLE jobs ADD COLUMN error_text_json TEXT;", [])?;
    }

    crate::guard::store::migrate(&conn)?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS pgo_profiles (
            instrument_job_id TEXT PRIMARY KEY,
            profiles_dir TEXT NOT NULL,
            merged_path TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY(instrument_job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );",
        [],
    )?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS artifacts (
            job_id TEXT PRIMARY KEY,
            file_path TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            sha256 TEXT NOT NULL,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );",
        [],
    )?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS rate_limit (
            token_id INTEGER NOT NULL,
            window_start TEXT NOT NULL,
            request_count INTEGER NOT NULL,
            PRIMARY KEY (token_id, window_start),
            FOREIGN KEY(token_id) REFERENCES tokens(id) ON DELETE CASCADE
        );",
        [],
    )?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS webhooks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            token_id INTEGER NOT NULL,
            url TEXT NOT NULL,
            secret TEXT NOT NULL,
            created_at TEXT NOT NULL,
            is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)),
            FOREIGN KEY(token_id) REFERENCES tokens(id)
        );",
        [],
    )?;

    // Transparency log of signed build statements (docs/provenance.md):
    // append-only, dense indices from 0; leaf_hash is the RFC 6962 leaf hash
    // (SHA-512, hex). Rows are never updated or deleted.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS transparency_log (
            idx INTEGER PRIMARY KEY,
            leaf_hash TEXT NOT NULL,
            job_id TEXT NOT NULL,
            created_at TEXT NOT NULL
        );",
        [],
    )?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS log_checkpoints (
            tree_size INTEGER PRIMARY KEY,
            envelope TEXT NOT NULL,
            created_at TEXT NOT NULL
        );",
        [],
    )?;

    // Every user (row of `tokens`) has an own cache: the owner is part of the
    // primary key, so one user's entry never replaces or answers another's.
    // The `build_cache` table of older databases, shared by all users, is left
    // in place and not read.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS user_cache (
            token_id INTEGER NOT NULL,
            cache_key TEXT NOT NULL,
            job_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (token_id, cache_key),
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );",
        [],
    )?;

    // Last: its triggers name tables of the others.
    crate::notices::migrate(&conn)?;
    Ok(conn)
}

// TOKEN QUERIES

#[cfg(test)]
pub fn insert_token(conn: &Connection, token_hash: &str, name: &str, created_at: &str) -> Result<i64, rusqlite::Error> {
    conn.execute(
        "INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES (?1, ?2, ?3, 1)",
        params![token_hash, name, created_at],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Inserts a token with an optional lookup prefix and admin flag.
#[cfg(test)]
pub fn insert_token_ex(
    conn: &Connection,
    token_hash: &str,
    name: &str,
    created_at: &str,
    token_prefix: Option<&str>,
    is_admin: bool,
) -> Result<i64, rusqlite::Error> {
    conn.execute(
        "INSERT INTO tokens (token_hash, name, created_at, is_active, is_admin, token_prefix) VALUES (?1, ?2, ?3, 1, ?4, ?5)",
        params![token_hash, name, created_at, is_admin as i64, token_prefix],
    )?;
    Ok(conn.last_insert_rowid())
}

fn token_from_row(row: &rusqlite::Row) -> Result<Token, rusqlite::Error> {
    Ok(Token {
        id: row.get(0)?,
        token_hash: row.get(1)?,
        name: row.get(2)?,
        created_at: row.get(3)?,
        is_active: true,
    })
}

/// Active tokens with the given lookup prefix (normally zero or one row).
pub fn get_active_tokens_by_prefix(conn: &Connection, prefix: &str) -> Result<Vec<Token>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, token_hash, name, created_at FROM tokens WHERE is_active = 1 AND token_prefix = ?1",
    )?;
    let rows = stmt.query_map(params![prefix], token_from_row)?;
    rows.collect()
}

/// Switches off what earlier versions let in: API tokens, the rows that are
/// neither a principal of the identity provider nor have an end (break-glass).
/// Their waiting jobs end and their webhooks stop, as with a revocation; the
/// rows, jobs, caches and provenance stay. Returns how many were switched off.
pub fn deactivate_api_tokens(conn: &Connection) -> Result<usize, rusqlite::Error> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM tokens WHERE is_active = 1 AND subject IS NULL AND IFNULL(kind, ?1) = ?1")?
        .query_map([KIND_API_TOKEN], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in &ids {
        revoke_token(conn, *id)?;
    }
    Ok(ids.len())
}

/// Tests only: the admin columns of a row. They are no source of rights: what
/// a request may do is computed from the request itself (`rights`).
#[cfg(test)]
pub fn is_token_admin(conn: &Connection, id: i64) -> Result<bool, rusqlite::Error> {
    let v: Option<i64> = conn
        .query_row(
            "SELECT (is_admin = 1 OR oidc_admin = 1) FROM tokens WHERE id = ?1 AND is_active = 1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(v == Some(1))
}

/// Marker prefix of OIDC principal rows. `lookup_prefix` never yields it, so
/// these rows can never be matched by a presented legacy token.
pub const OIDC_ROW_PREFIX: &str = "oidc";

/// Finds or creates the row of `subject` at `issuer` and refreshes its display
/// name and written kind. Returns the row as a `Token` (`is_active` reflects an
/// administrator having revoked the principal). The row gives no rights.
///
/// A blocked account keeps the name it had.
pub fn upsert_principal(
    conn: &Connection,
    issuer: &str,
    subject: &str,
    kind: &str,
    name: &str,
    created_at: &str,
) -> Result<(Token, Newest), rusqlite::Error> {
    conn.execute(
        "INSERT OR IGNORE INTO tokens (token_hash, name, created_at, is_active, is_admin, token_prefix, issuer, subject, kind)
         VALUES (?1, ?2, ?3, 1, 0, ?4, ?5, ?6, ?7)",
        params![person_hash(issuer, subject), name, created_at, OIDC_ROW_PREFIX, issuer, subject, kind],
    )?;
    conn.execute(
        "UPDATE tokens SET name = ?3, kind = ?4 WHERE issuer = ?1 AND subject = ?2 AND is_active = 1",
        params![issuer, subject, name, kind],
    )?;
    conn.query_row(
        "SELECT id, token_hash, name, created_at, is_active, newest_iat, newest_rights FROM tokens WHERE issuer = ?1 AND subject = ?2",
        params![issuer, subject],
        |r| {
            let token = Token { id: r.get(0)?, token_hash: r.get(1)?, name: r.get(2)?, created_at: r.get(3)?, is_active: r.get(4)? };
            Ok((token, Newest { iat: r.get(5)?, rights: r.get(6)? }))
        },
    )
}

/// The newest token seen of a person: when it was issued and what it brought.
#[derive(Debug, Default)]
pub struct Newest {
    pub iat: Option<i64>,
    pub rights: Option<String>,
}

pub fn set_newest(conn: &Connection, id: i64, iat: i64, rights: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE tokens SET newest_iat = ?2, newest_rights = ?3 WHERE id = ?1", params![id, iat, rights]).map(drop)
}

/// The row of `subject` at `issuer`, if they ever signed in with a role.
pub fn principal_row(conn: &Connection, issuer: &str, subject: &str) -> Result<Option<(i64, Newest)>, rusqlite::Error> {
    conn.query_row("SELECT id, newest_iat, newest_rights FROM tokens WHERE issuer = ?1 AND subject = ?2", params![issuer, subject], |r| {
        Ok((r.get(0)?, Newest { iat: r.get(1)?, rights: r.get(2)? }))
    })
    .optional()
}

/// Tests only: a person's row without a sign-in.
#[cfg(test)]
pub fn upsert_oidc_principal(conn: &Connection, sub: &str, _hash: &str, name: &str, created_at: &str, _admin: bool) -> Result<Token, rusqlite::Error> {
    upsert_principal(conn, "", sub, KIND_PERSON, name, created_at).map(|p| p.0)
}

/// The written kind of a row.
pub fn token_kind(conn: &Connection, id: i64) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT kind FROM tokens WHERE id = ?1", params![id], |r| r.get(0))
}

/// Name of break-glass token rows.
pub const BREAK_GLASS_NAME: &str = "break-glass";

/// Inserts a break-glass token: admin (through `oidc_admin`, so it never
/// counts as a bootstrap admin) and expiring. Earlier break-glass tokens are
/// revoked, so at most one exists.
pub fn insert_break_glass(conn: &Connection, hash: &str, prefix: &str, created_at: &str, expires_at: &str) -> Result<i64, rusqlite::Error> {
    conn.execute("UPDATE tokens SET is_active = 0 WHERE name = ?1", params![BREAK_GLASS_NAME])?;
    conn.execute(
        "INSERT INTO tokens (token_hash, name, created_at, is_active, is_admin, token_prefix, oidc_admin, expires_at, kind)
         VALUES (?1, ?2, ?3, 1, 0, ?4, 1, ?5, ?6)",
        params![hash, BREAK_GLASS_NAME, created_at, prefix, expires_at, KIND_BREAK_GLASS],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Expiry (RFC 3339) of a token row, if it has one.
pub fn token_expiry(conn: &Connection, id: i64) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT expires_at FROM tokens WHERE id = ?1", params![id], |r| r.get(0))
}

/// Stable principal identity: the Keycloak `sub`, or `legacy:<id>` for tokens.
pub fn principal_subject(conn: &Connection, id: i64) -> Result<String, rusqlite::Error> {
    let s: Option<String> = conn.query_row("SELECT subject FROM tokens WHERE id = ?1", params![id], |r| r.get(0))?;
    Ok(s.unwrap_or_else(|| format!("legacy:{id}")))
}

#[cfg(test)]
pub fn get_token_by_hash(conn: &Connection, token_hash: &str) -> Result<Option<Token>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, token_hash, name, created_at, is_active FROM tokens WHERE token_hash = ?1",
        params![token_hash],
        |row| {
            let active: i64 = row.get(4)?;
            Ok(Token { id: row.get(0)?, token_hash: row.get(1)?, name: row.get(2)?, created_at: row.get(3)?, is_active: active == 1 })
        },
    )
    .optional()
}

pub fn token_exists(conn: &Connection, id: i64) -> Result<bool, rusqlite::Error> {
    conn.query_row("SELECT 1 FROM tokens WHERE id = ?1", params![id], |_| Ok(())).optional().map(|v| v.is_some())
}

/// Revokes a principal in one step with its work: its waiting jobs end
/// `cancelled` and its webhooks are deactivated. Returns the ids of its
/// running jobs, which the caller asks to stop.
pub fn revoke_token(conn: &Connection, id: i64) -> Result<Vec<String>, rusqlite::Error> {
    let tx = conn.unchecked_transaction()?;
    let running = revoke_in(&tx, id)?;
    tx.commit()?;
    Ok(running)
}

/// [`revoke_token`] inside the caller's transaction.
pub fn revoke_in(tx: &Connection, id: i64) -> Result<Vec<String>, rusqlite::Error> {
    tx.execute("UPDATE tokens SET is_active = 0 WHERE id = ?1", params![id])?;
    end_work_of(tx, id)?;
    // The reason is stored now, so that it is known also after a restart.
    tx.execute("UPDATE jobs SET error_msg = ?2 WHERE token_id = ?1 AND status = 'building'", params![id, crate::worker::OWNER_REVOKED_MSG])?;
    let mut stmt = tx.prepare("SELECT id FROM jobs WHERE token_id = ?1 AND status = 'building'")?;
    let ids = stmt.query_map(params![id], |r| r.get(0))?;
    ids.collect()
}

/// Ends the waiting jobs and deactivates the webhooks of one principal.
fn end_work_of(conn: &Connection, id: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE jobs SET status = 'cancelled', finished_at = ?2, error_msg = ?3 WHERE token_id = ?1 AND status = 'queued'",
        params![id, crate::clock::now_stored(), crate::worker::OWNER_REVOKED_MSG],
    )?;
    conn.execute("UPDATE webhooks SET is_active = 0 WHERE token_id = ?1", params![id])?;
    crate::passes::end_all_of(conn, id, crate::clock::unix_now())?;
    crate::access_request::end_all_of(conn, id, crate::clock::unix_now())?;
    crate::guard::exceptions::follow_right(conn, id, Default::default(), crate::guard::exceptions::ACCOUNT_BLOCKED)?;
    conn.execute("UPDATE acts SET status = 'expired', ended_at = ?2, values_json = '{}' WHERE person = ?1 AND status = 'waiting'", params![id, crate::clock::unix_now()])?;
    Ok(())
}

// JOB QUERIES

#[derive(Debug, PartialEq, Clone)]
pub struct PgoProfileRow {
    pub instrument_job_id: String,
    pub profiles_dir: String,
    pub merged_path: Option<String>,
    pub created_at: String,
}

pub fn insert_pgo_profile(
    conn: &Connection,
    instrument_job_id: &str,
    profiles_dir: &str,
    created_at: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO pgo_profiles (instrument_job_id, profiles_dir, merged_path, created_at)
         VALUES (?1, ?2, NULL, ?3)",
        params![instrument_job_id, profiles_dir, created_at],
    )?;
    Ok(())
}

pub fn get_pgo_profile(
    conn: &Connection,
    instrument_job_id: &str,
) -> Result<Option<PgoProfileRow>, rusqlite::Error> {
    conn.query_row(
        "SELECT instrument_job_id, profiles_dir, merged_path, created_at FROM pgo_profiles WHERE instrument_job_id = ?1",
        params![instrument_job_id],
        |row| {
            Ok(PgoProfileRow {
                instrument_job_id: row.get(0)?,
                profiles_dir: row.get(1)?,
                merged_path: row.get(2)?,
                created_at: row.get(3)?,
            })
        },
    )
    .optional()
}

pub fn update_pgo_merged_path(
    conn: &Connection,
    instrument_job_id: &str,
    merged_path: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE pgo_profiles SET merged_path = ?1 WHERE instrument_job_id = ?2",
        params![merged_path, instrument_job_id],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn insert_job(
    conn: &Connection,
    id: &str,
    token_id: i64,
    project: &str,
    git_ref: &str,
    hardware: &HardwareProfile,
    queued_at: &str,
    job_type: &str,
    pgo_source_job_id: Option<&str>,
) -> Result<(), rusqlite::Error> {
    let hardware_json = serde_json::to_string(hardware).unwrap_or_default();
    conn.execute(
        "INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at, job_type, pgo_source_job_id)
         VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7, ?8)",
        params![id, token_id, project, git_ref, hardware_json, queued_at, job_type, pgo_source_job_id],
    )?;
    Ok(())
}

/// Stores the build metadata document of a job.
pub fn set_job_build_metadata(conn: &Connection, id: &str, json: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE jobs SET build_metadata_json = ?2 WHERE id = ?1", params![id, json])?;
    Ok(())
}

/// The build metadata document of a job, `None` when it has none.
pub fn get_job_build_metadata(conn: &Connection, id: &str) -> Result<Option<String>, rusqlite::Error> {
    Ok(conn
        .query_row("SELECT build_metadata_json FROM jobs WHERE id = ?1", params![id], |row| row.get(0))
        .optional()?
        .flatten())
}

/// Stores the extra CMake arguments of a job (call after `insert_job`).
pub fn set_job_cmake_args(conn: &Connection, id: &str, args: &[String]) -> Result<(), rusqlite::Error> {
    let json = serde_json::to_string(args).unwrap_or_else(|_| "[]".to_string());
    conn.execute("UPDATE jobs SET cmake_args_json = ?2 WHERE id = ?1", params![id, json])?;
    Ok(())
}

/// The extra CMake arguments stored for a job, `None` when it has none.
pub fn get_job_cmake_args(conn: &Connection, id: &str) -> Result<Option<Vec<String>>, rusqlite::Error> {
    let json: Option<String> = conn
        .query_row("SELECT cmake_args_json FROM jobs WHERE id = ?1", params![id], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(json.and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok()).filter(|v| !v.is_empty()))
}

/// What a request names besides the columns, `cmake_args_json` and
/// `options_json`.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StoredRequest {
    pub binary: Option<String>,
    pub package: Option<String>,
    pub target: Option<String>,
}

/// Stores [`StoredRequest`]. Call it after everything else about the request is
/// stored: it says that the row is complete.
pub fn set_job_request(conn: &Connection, job: &crate::queue::Job) -> Result<(), rusqlite::Error> {
    let request = StoredRequest { binary: job.binary.clone(), package: job.package.clone(), target: job.target.clone() };
    let json = serde_json::to_string(&request).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute("UPDATE jobs SET request_json = ?2 WHERE id = ?1", params![job.id, json])?;
    Ok(())
}

/// The [`StoredRequest`] of a job, `None` when it has none.
pub fn get_job_request(conn: &Connection, id: &str) -> Result<Option<StoredRequest>, rusqlite::Error> {
    let json: Option<String> = conn
        .query_row("SELECT request_json FROM jobs WHERE id = ?1", params![id], |row| row.get(0))
        .optional()?
        .flatten();
    json.map(|j| serde_json::from_str(&j).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))))
        .transpose()
}

/// Stores the commit a job builds.
pub fn set_job_resolved_commit(conn: &Connection, id: &str, commit: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE jobs SET resolved_commit = ?2 WHERE id = ?1", params![id, commit])?;
    Ok(())
}

/// The commit a job built, `None` when it was not recorded.
pub fn get_job_resolved_commit(conn: &Connection, id: &str) -> Result<Option<String>, rusqlite::Error> {
    Ok(conn
        .query_row("SELECT resolved_commit FROM jobs WHERE id = ?1", params![id], |row| row.get(0))
        .optional()?
        .flatten())
}

/// Stores the build options of a job (call after `insert_job`).
pub fn set_job_options(conn: &Connection, id: &str, options: &schema::BuildOptions) -> Result<(), rusqlite::Error> {
    if options.is_empty() {
        return Ok(());
    }
    let json = serde_json::to_string(options).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute("UPDATE jobs SET options_json = ?2 WHERE id = ?1", params![id, json])?;
    Ok(())
}

/// The build options stored for a job; the default when it has none.
pub fn get_job_options(conn: &Connection, id: &str) -> Result<schema::BuildOptions, rusqlite::Error> {
    let json: Option<String> = conn
        .query_row("SELECT options_json FROM jobs WHERE id = ?1", params![id], |row| row.get(0))
        .optional()?
        .flatten();
    match json {
        None => Ok(Default::default()),
        Some(j) => serde_json::from_str(&j).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))),
    }
}

pub fn get_job_status(conn: &Connection, id: &str) -> Result<Option<JobStatus>, rusqlite::Error> {
    let position = get_job_position(conn, id)?;
    
    conn.query_row(
        "SELECT status, queued_at, started_at, finished_at, error_msg, job_type FROM jobs WHERE id = ?1",
        params![id],
        |row| {
            Ok(JobStatus {
                status: row.get(0)?,
                queued_at: row.get(1)?,
                started_at: row.get(2)?,
                finished_at: row.get(3)?,
                error_msg: row.get(4)?,
                position,
                job_type: row.get(5)?,
            })
        },
    )
    .optional()
}

pub struct JobDetails {
    pub id: String,
    pub token_id: i64,
    pub project: String,
    pub git_ref: String,
    pub hardware: HardwareProfile,
    pub status: String,
    pub job_type: String,
}

pub fn get_job_details(conn: &Connection, id: &str) -> Result<Option<JobDetails>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, token_id, project, git_ref, hardware_json, status, job_type FROM jobs WHERE id = ?1",
        params![id],
        |row| {
            let hw_json: String = row.get(4)?;
            let hardware: HardwareProfile = serde_json::from_str(&hw_json).unwrap_or_default();
            Ok(JobDetails {
                id: row.get(0)?,
                token_id: row.get(1)?,
                project: row.get(2)?,
                git_ref: row.get(3)?,
                hardware,
                status: row.get(5)?,
                job_type: row.get(6)?,
            })
        },
    )
    .optional()
}

/// True if the job exists and the caller owns it, or the request reaches the
/// jobs of others (`others`). A missing job and a foreign job are
/// indistinguishable to the caller.
pub fn job_accessible_to(conn: &Connection, job_id: &str, token_id: i64, others: bool) -> Result<bool, rusqlite::Error> {
    let owner: Option<i64> = conn
        .query_row("SELECT token_id FROM jobs WHERE id = ?1", params![job_id], |row| row.get(0))
        .optional()?;
    match owner {
        None => Ok(false),
        Some(o) if o == token_id => Ok(true),
        Some(_) => Ok(others),
    }
}

pub fn get_job_hardware(conn: &Connection, id: &str) -> Result<Option<HardwareProfile>, rusqlite::Error> {
    let json: Option<String> = conn
        .query_row(
            "SELECT hardware_json FROM jobs WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;

    if let Some(json_str) = json {
        if let Ok(profile) = serde_json::from_str(&json_str) {
            return Ok(Some(profile));
        }
    }
    Ok(None)
}

pub fn get_job_position(conn: &Connection, id: &str) -> Result<Option<usize>, rusqlite::Error> {
    // Check if the job is indeed queued
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM jobs WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;

    match status {
        Some(s) if s == "queued" => {
            // Find how many jobs were queued BEFORE this job
            let queued_at: String = conn.query_row(
                "SELECT queued_at FROM jobs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            
            let count: usize = conn.query_row(
                "SELECT COUNT(*) FROM jobs WHERE status = 'queued' AND queued_at < ?1",
                params![queued_at],
                |row| row.get(0),
            )?;
            
            Ok(Some(count + 1))
        }
        _ => Ok(None),
    }
}

pub fn update_job_status(
    conn: &Connection,
    id: &str,
    status: &str,
    started_at: Option<&str>,
    finished_at: Option<&str>,
    error_msg: Option<&str>,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE jobs SET status = ?2, started_at = COALESCE(?3, started_at), finished_at = ?4, error_msg = ?5 WHERE id = ?1",
        params![id, status, started_at, finished_at, error_msg],
    )?;
    Ok(())
}

/// `queued` -> `building`, only if the job is still queued (a cancel may
/// have come first). Returns whether the job was started.
pub fn start_job(conn: &Connection, id: &str, started_at: &str) -> Result<bool, rusqlite::Error> {
    let n = conn.execute(
        "UPDATE jobs SET status = 'building', started_at = ?2 WHERE id = ?1 AND status = 'queued'",
        params![id, started_at],
    )?;
    Ok(n == 1)
}

/// Final status of a running job (`done`, `failed` or `cancelled`), only
/// from `building`, so a final status is never overwritten.
pub fn finish_job(conn: &Connection, id: &str, status: &str, finished_at: &str, error_msg: Option<&str>) -> Result<bool, rusqlite::Error> {
    let n = conn.execute(
        "UPDATE jobs SET status = ?2, finished_at = ?3, error_msg = ?4 WHERE id = ?1 AND status = 'building'",
        params![id, status, finished_at, error_msg],
    )?;
    Ok(n == 1)
}

/// The error of a failed job in both languages, for a person; nothing when it
/// has no Polish.
pub fn set_job_error_text(conn: &Connection, id: &str, text: Option<&crate::acts::act::Line>) -> Result<(), rusqlite::Error> {
    let json = text.map(|t| serde_json::json!(t).to_string());
    conn.execute("UPDATE jobs SET error_text_json = ?2 WHERE id = ?1", params![id, json])?;
    Ok(())
}

pub fn get_job_error_text(conn: &Connection, id: &str) -> Result<Option<crate::acts::act::Line>, rusqlite::Error> {
    let json: Option<String> = conn.query_row("SELECT error_text_json FROM jobs WHERE id = ?1", params![id], |r| r.get(0)).optional()?.flatten();
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

/// `queued` -> `cancelled`. Returns whether the job was cancelled here.
pub fn cancel_queued_job(conn: &Connection, id: &str, finished_at: &str, msg: &str) -> Result<bool, rusqlite::Error> {
    let n = conn.execute(
        "UPDATE jobs SET status = 'cancelled', finished_at = ?2, error_msg = ?3 WHERE id = ?1 AND status = 'queued'",
        params![id, finished_at, msg],
    )?;
    Ok(n == 1)
}

/// Whether a principal row is active and not expired.
pub fn principal_is_active(conn: &Connection, id: i64, now: crate::clock::Timestamp) -> Result<bool, rusqlite::Error> {
    let active: Option<bool> = conn.query_row("SELECT is_active FROM tokens WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
    let expired = match token_expiry(conn, id)? {
        Some(e) => crate::clock::parse_stored(&e).map(|e| now >= e).unwrap_or(true),
        None => false,
    };
    Ok(active == Some(true) && !expired)
}

/// Owner and project of a job (for webhooks), `None` when it does not exist.
pub fn job_owner_and_project(conn: &Connection, id: &str) -> Result<Option<(i64, String)>, rusqlite::Error> {
    conn.query_row("SELECT token_id, project FROM jobs WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
}

// ARTIFACT QUERIES

pub fn insert_artifact(
    conn: &Connection,
    job_id: &str,
    file_path: &str,
    file_size: u64,
    sha256: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO artifacts (job_id, file_path, file_size, sha256) VALUES (?1, ?2, ?3, ?4)",
        params![job_id, file_path, file_size as i64, sha256],
    )?;
    Ok(())
}

pub fn get_artifact(conn: &Connection, job_id: &str) -> Result<Option<(String, u64, String)>, rusqlite::Error> {
    conn.query_row(
        "SELECT file_path, file_size, sha256 FROM artifacts WHERE job_id = ?1",
        params![job_id],
        |row| {
            let size_i64: i64 = row.get(1)?;
            Ok((row.get(0)?, size_i64 as u64, row.get(2)?))
        },
    )
    .optional()
}

// RATE LIMIT QUERIES

pub fn get_rate_limit(conn: &Connection, token_id: i64, window_start: &str) -> Result<usize, rusqlite::Error> {
    let count: Option<usize> = conn
        .query_row(
            "SELECT request_count FROM rate_limit WHERE token_id = ?1 AND window_start = ?2",
            params![token_id, window_start],
            |row| row.get(0),
        )
        .optional()?;
    Ok(count.unwrap_or(0))
}

pub fn increment_rate_limit(conn: &Connection, token_id: i64, window_start: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO rate_limit (token_id, window_start, request_count) VALUES (?1, ?2, 1)
         ON CONFLICT(token_id, window_start) DO UPDATE SET request_count = request_count + 1",
        params![token_id, window_start],
    )?;
    Ok(())
}

pub fn prune_rate_limits(conn: &Connection, before_window: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "DELETE FROM rate_limit WHERE window_start < ?1",
        params![before_window],
    )?;
    Ok(())
}

/// Marks `rate_limit.window_start` values of the status-poll bucket. A value
/// is a time of 24 characters (`clock::millis_z`) and then its bucket.
pub const POLL_BUCKET: &str = "~poll";

pub fn get_sliding_window_count(conn: &Connection, token_id: i64, since_time: &str, bucket: &str) -> Result<usize, rusqlite::Error> {
    let count: usize = conn.query_row(
        "SELECT COALESCE(SUM(request_count), 0) FROM rate_limit
         WHERE token_id = ?1 AND window_start >= ?2 AND substr(window_start, 25) = ?3",
        params![token_id, since_time, bucket],
        |row| row.get(0),
    )?;
    Ok(count)
}

// WEBHOOK QUERIES

pub fn insert_webhook(
    conn: &Connection,
    token_id: i64,
    url: &str,
    secret: &str,
    created_at: &str,
) -> Result<i64, rusqlite::Error> {
    conn.execute(
        "INSERT INTO webhooks (token_id, url, secret, created_at, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
        params![token_id, url, secret, created_at],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn get_webhooks_for_token(
    conn: &Connection,
    token_id: i64,
) -> Result<Vec<schema::WebhookRecord>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, url, created_at, is_active FROM webhooks WHERE token_id = ?1 AND is_active = 1"
    )?;
    let iter = stmt.query_map(params![token_id], |row| {
        let is_active_int: i32 = row.get(3)?;
        Ok(schema::WebhookRecord {
            id: row.get(0)?,
            url: row.get(1)?,
            created_at: row.get(2)?,
            is_active: is_active_int == 1,
        })
    })?;
    let mut list = Vec::new();
    for item in iter {
        list.push(item?);
    }
    Ok(list)
}

pub fn deactivate_webhook(
    conn: &Connection,
    id: i64,
    token_id: i64,
) -> Result<(), rusqlite::Error> {
    let rows_affected = conn.execute(
        "UPDATE webhooks SET is_active = 0 WHERE id = ?1 AND token_id = ?2",
        params![id, token_id],
    )?;
    if rows_affected == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

pub fn get_webhooks_delivery_info(
    conn: &Connection,
    token_id: i64,
) -> Result<Vec<(String, String)>, rusqlite::Error> {
    // Nothing is sent for a principal that is revoked or has expired.
    if !principal_is_active(conn, token_id, crate::clock::now())? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT url, secret FROM webhooks WHERE token_id = ?1 AND is_active = 1"
    )?;
    let iter = stmt.query_map(params![token_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut list = Vec::new();
    for item in iter {
        list.push(item?);
    }
    Ok(list)
}

// ADDITIONAL TOKEN ADMIN QUERIES

/// Rows for `GET /admin/tokens`: every principal of the identity provider, blocked
/// ones included, and break-glass rows that still work at `now`.
pub fn get_principal_records(conn: &Connection, now: crate::clock::Timestamp) -> Result<Vec<schema::TokenRecord>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, name, created_at, subject IS NOT NULL, is_active FROM tokens
         WHERE subject IS NOT NULL OR (is_active = 1 AND expires_at IS NOT NULL) ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], |row| {
            let oidc: i64 = row.get(3)?;
            let active: i64 = row.get(4)?;
            let mut name: String = row.get(1)?;
            if oidc == 1 {
                // Rows of earlier versions hold what the provider sent.
                name = format!("oidc:{}", crate::passes::clean_name(&name));
            }
            Ok(schema::TokenRecord { id: row.get(0)?, name, created_at: row.get(2)?, oidc: oidc == 1, active: active == 1 })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut list = Vec::new();
    for r in rows {
        if r.oidc || principal_is_active(conn, r.id, now)? {
            list.push(r);
        }
    }
    Ok(list)
}

/// Test helper: row id of a principal.
#[cfg(test)]
pub fn principal_id_for_test(conn: &Connection, sub: &str) -> i64 {
    conn.query_row("SELECT id FROM tokens WHERE subject = ?1", params![sub], |r| r.get(0)).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    Restored,
    /// Principal row that was not blocked; nothing changed.
    AlreadyActive,
    /// Legacy or break-glass token: revoked ones stay revoked.
    NotAPrincipal,
    NotFound,
}

/// Re-activates a blocked Keycloak principal row and records who did it. It
/// starts with no waiting jobs and no webhooks.
pub fn restore_principal(conn: &Connection, id: i64, by: &str, at: &str) -> Result<RestoreOutcome, rusqlite::Error> {
    let tx = conn.unchecked_transaction()?;
    let outcome = restore_in(&tx, id, by, at)?;
    tx.commit()?;
    Ok(outcome)
}

/// [`restore_principal`] inside the caller's transaction.
pub fn restore_in(tx: &Connection, id: i64, by: &str, at: &str) -> Result<RestoreOutcome, rusqlite::Error> {
    let row: Option<(Option<String>, i64)> = tx
        .query_row("SELECT subject, is_active FROM tokens WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    match row {
        None => Ok(RestoreOutcome::NotFound),
        Some((None, _)) => Ok(RestoreOutcome::NotAPrincipal),
        Some((Some(_), 1)) => Ok(RestoreOutcome::AlreadyActive),
        Some((Some(_), _)) => {
            end_work_of(tx, id)?;
            tx.execute(
                "UPDATE tokens SET is_active = 1, restored_by = ?1, restored_at = ?2 WHERE id = ?3 AND subject IS NOT NULL",
                params![by, at, id],
            )?;
            Ok(RestoreOutcome::Restored)
        }
    }
}

// RECENT JOBS QUERY

pub fn get_recent_jobs(
    conn: &Connection,
    token_id: i64,
    limit: usize,
) -> Result<Vec<schema::JobSummary>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, project, git_ref, status, queued_at, started_at, finished_at 
         FROM jobs 
         WHERE token_id = ?1 
         ORDER BY queued_at DESC 
         LIMIT ?2"
    )?;
    let iter = stmt.query_map(params![token_id, limit as i64], |row| {
        Ok(schema::JobSummary {
            id: row.get(0)?,
            project: row.get(1)?,
            git_ref: row.get(2)?,
            status: row.get(3)?,
            queued_at: row.get(4)?,
            started_at: row.get(5)?,
            finished_at: row.get(6)?,
            guard: None,
        })
    })?;
    let mut list = Vec::new();
    for item in iter {
        list.push(item?);
    }
    Ok(list)
}

/// Newest jobs of every token (administrators only; the route checks).
pub fn get_recent_jobs_all(
    conn: &Connection,
    limit: usize,
) -> Result<Vec<schema::JobSummary>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, project, git_ref, status, queued_at, started_at, finished_at 
         FROM jobs 
         ORDER BY queued_at DESC 
         LIMIT ?1"
    )?;
    let iter = stmt.query_map(params![limit as i64], |row| {
        Ok(schema::JobSummary {
            id: row.get(0)?,
            project: row.get(1)?,
            git_ref: row.get(2)?,
            status: row.get(3)?,
            queued_at: row.get(4)?,
            started_at: row.get(5)?,
            finished_at: row.get(6)?,
            guard: None,
        })
    })?;
    let mut list = Vec::new();
    for item in iter {
        list.push(item?);
    }
    Ok(list)
}

// BUILD_CACHE QUERIES

/// The job stored under `cache_key` in the cache of `owner`, unless a plugin
/// that took part in it is not enabled now.
pub fn get_cache_entry(conn: &Connection, owner: i64, cache_key: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT job_id FROM user_cache WHERE token_id = ?1 AND cache_key = ?2",
        params![owner, cache_key],
        |row| row.get(0),
    )
    .optional()?
    .map_or(Ok(None), |job: String| Ok(crate::plugins::run::cache_may_serve(conn, &job)?.then_some(job)))
}

/// Stores a job's result in the cache of the job's owner, taken from the job
/// row; an unknown job is an error.
pub fn insert_cache_entry(
    conn: &Connection,
    cache_key: &str,
    job_id: &str,
    created_at: &str,
) -> Result<(), rusqlite::Error> {
    let rows = conn.execute(
        "INSERT OR REPLACE INTO user_cache (token_id, cache_key, job_id, created_at)
         SELECT token_id, ?1, id, ?3 FROM jobs WHERE id = ?2",
        params![cache_key, job_id, created_at],
    )?;
    if rows == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::{CpuProfile, GpuProfile, MemoryProfile, StorageProfile};

    fn setup_mem_db() -> Connection {
        
        init_db(":memory:").expect("Failed to create in-memory database")
    }

    #[test]
    fn test_db_token_management() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$somehashforadmin".to_string();
        let created_at = "2026-05-17T16:53:00Z";

        // Insert token
        let token_id = insert_token(&conn, &token_hash, "Admin Token", created_at).unwrap();
        assert!(token_id > 0);

        // Fetch token and verify
        let token = get_token_by_hash(&conn, &token_hash).unwrap().expect("Token should exist");
        assert_eq!(token.id, token_id);
        assert_eq!(token.name, "Admin Token");
        assert!(token.is_active);

        // Revoke token
        revoke_token(&conn, token_id).unwrap();

        // Verify token is inactive
        let token_after = get_token_by_hash(&conn, &token_hash).unwrap().expect("Token should exist");
        assert!(!token_after.is_active);
    }

    #[test]
    fn test_db_admin_flag() {
        let conn = setup_mem_db();
        let plain = insert_token(&conn, "$2b$12$plain", "Plain", "2026-05-17T16:53:00Z").unwrap();
        assert!(!is_token_admin(&conn, plain).unwrap());
        let admin = insert_token_ex(&conn, "$2b$12$admin", "Admin", "2026-05-17T16:53:00Z", None, true).unwrap();
        assert!(is_token_admin(&conn, admin).unwrap());
        revoke_token(&conn, admin).unwrap();
        assert!(!is_token_admin(&conn, admin).unwrap());
    }

    #[test]
    fn test_migration_adds_admin_flag_to_old_tokens_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, created_at TEXT NOT NULL, is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)));",
            [],
        ).unwrap();
        conn.execute("INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES ('h1', 'Default Admin Token', 'x', 1)", []).unwrap();
        conn.execute("INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES ('h2', 'Dev', 'x', 1)", []).unwrap();
        migrate_tokens_table(&conn).unwrap();
        migrate_tokens_table(&conn).unwrap(); // idempotent
        assert!(is_token_admin(&conn, 1).unwrap());
        assert!(!is_token_admin(&conn, 2).unwrap());
    }

    #[test]
    fn test_db_job_state_transitions() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$somehash".to_string();
        let token_id = insert_token(&conn, &token_hash, "Developer", "2026-05-17T16:53:00Z").unwrap();

        let hardware = HardwareProfile {
            cpu: CpuProfile {
                flags: vec!["avx2".to_string()],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8192,
                available_bytes: 4096,
                bandwidth_mbs: 1000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 100.0,
                write_speed_mbs: 100.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        let job_id = "job-uuid-1234";

        // Insert Job
        insert_job(&conn, job_id, token_id, "https://github.com/test/repo", "main", &hardware, "2026-05-17T16:53:00Z", "standard", None).unwrap();

        // Verify status and position
        let status = get_job_status(&conn, job_id).unwrap().expect("Job should exist");
        assert_eq!(status.status, "queued");
        assert_eq!(status.position, Some(1));
        assert!(status.started_at.is_none());

        // Update to building
        update_job_status(&conn, job_id, "building", Some("2026-05-17T16:54:00Z"), None, None).unwrap();
        let status_building = get_job_status(&conn, job_id).unwrap().expect("Job should exist");
        assert_eq!(status_building.status, "building");
        assert_eq!(status_building.position, None); // building jobs have no queue position
        assert_eq!(status_building.started_at, Some("2026-05-17T16:54:00Z".to_string()));

        // Update to done
        update_job_status(&conn, job_id, "done", None, Some("2026-05-17T16:55:00Z"), None).unwrap();
        let status_done = get_job_status(&conn, job_id).unwrap().expect("Job should exist");
        assert_eq!(status_done.status, "done");
        assert_eq!(status_done.finished_at, Some("2026-05-17T16:55:00Z".to_string()));
    }

    #[test]
    fn test_db_webhooks_and_recent_jobs() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$webhookstoken".to_string();
        let token_id = insert_token(&conn, &token_hash, "Webhook Tester", "2026-05-17T16:53:00Z").unwrap();

        // 1. Insert and list webhooks
        let wh_id = insert_webhook(&conn, token_id, "https://example.com/webhook", "super_secret", "2026-05-17T16:53:00Z").unwrap();
        assert!(wh_id > 0);

        let list = get_webhooks_for_token(&conn, token_id).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, wh_id);
        assert_eq!(list[0].url, "https://example.com/webhook");
        assert!(list[0].is_active);

        // Check delivery info (url, secret)
        let delivery = get_webhooks_delivery_info(&conn, token_id).unwrap();
        assert_eq!(delivery.len(), 1);
        assert_eq!(delivery[0].0, "https://example.com/webhook");
        assert_eq!(delivery[0].1, "super_secret");

        // 2. Deactivate webhook
        deactivate_webhook(&conn, wh_id, token_id).unwrap();
        let list_after = get_webhooks_for_token(&conn, token_id).unwrap();
        assert_eq!(list_after.len(), 0);

        // 3. Test recent jobs list
        let hardware = HardwareProfile {
            cpu: CpuProfile { flags: vec![], cache_topology: "".to_string(), core_count: 1, ..Default::default() },
            memory: MemoryProfile { total_bytes: 1024, available_bytes: 512, bandwidth_mbs: 100.0, ..Default::default() },
            storage: StorageProfile { io_uring: false, o_direct: false, read_speed_mbs: 10.0, write_speed_mbs: 10.0 },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };
        insert_job(&conn, "job-1", token_id, "project1", "ref1", &hardware, "2026-05-17T16:53:00Z", "standard", None).unwrap();
        insert_job(&conn, "job-2", token_id, "project2", "ref2", &hardware, "2026-05-17T16:54:00Z", "standard", None).unwrap();

        let recent = get_recent_jobs(&conn, token_id, 5).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, "job-2"); // ordered descending by queued_at
        assert_eq!(recent[1].id, "job-1");
    }

    #[test]
    fn test_db_build_cache() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$cachetoken".to_string();
        let token_id = insert_token(&conn, &token_hash, "Cache Client", "2026-05-17T16:53:00Z").unwrap();

        let hardware = HardwareProfile {
            cpu: CpuProfile { flags: vec![], cache_topology: "".to_string(), core_count: 1, ..Default::default() },
            memory: MemoryProfile { total_bytes: 1024, available_bytes: 512, bandwidth_mbs: 100.0, ..Default::default() },
            storage: StorageProfile { io_uring: false, o_direct: false, read_speed_mbs: 10.0, write_speed_mbs: 10.0 },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };
        let job_id = "job-uuid-cache";
        insert_job(&conn, job_id, token_id, "project", "ref", &hardware, "2026-05-17T16:53:00Z", "standard", None).unwrap();

        let cache_key = "my-awesome-cache-key-123";
        let created_at = "2026-05-17T16:53:00Z";

        let missing = get_cache_entry(&conn, token_id, cache_key).unwrap();
        assert!(missing.is_none());

        insert_cache_entry(&conn, cache_key, job_id, created_at).unwrap();

        let found = get_cache_entry(&conn, token_id, cache_key).unwrap().expect("Cache entry should exist");
        assert_eq!(found, job_id);
        assert!(get_cache_entry(&conn, token_id + 1, cache_key).unwrap().is_none(), "another user's cache");
        assert!(insert_cache_entry(&conn, cache_key, "no-such-job", created_at).is_err());
    }

    #[test]
    fn test_db_pgo_profiles() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$pgotoken".to_string();
        let token_id = insert_token(&conn, &token_hash, "PGO Tester", "2026-05-17T16:53:00Z").unwrap();

        let hardware = HardwareProfile::default();
        let instrument_job_id = "inst-job-1";

        // Insert instrument job first
        insert_job(&conn, instrument_job_id, token_id, "project", "ref", &hardware, "2026-05-17T16:53:00Z", "pgo_instrument", None).unwrap();

        // 7. insert_pgo_profile then get_pgo_profile
        let profiles_dir = "/artifacts/pgo/inst-job-1";
        insert_pgo_profile(&conn, instrument_job_id, profiles_dir, "2026-05-17T16:53:00Z").unwrap();

        let profile = get_pgo_profile(&conn, instrument_job_id).unwrap().expect("Profile should exist");
        assert_eq!(profile.instrument_job_id, instrument_job_id);
        assert_eq!(profile.profiles_dir, profiles_dir);
        assert!(profile.merged_path.is_none());

        // 8. update_pgo_merged_path
        let merged_path = "/artifacts/pgo/inst-job-1/merged.profdata";
        update_pgo_merged_path(&conn, instrument_job_id, merged_path).unwrap();

        let profile_updated = get_pgo_profile(&conn, instrument_job_id).unwrap().expect("Profile should exist");
        assert_eq!(profile_updated.merged_path, Some(merged_path.to_string()));
    }

    #[test]
    fn test_db_jobs_job_type_constraints() {
        let conn = setup_mem_db();
        let token_hash = "$2b$12$pgotoken2".to_string();
        let token_id = insert_token(&conn, &token_hash, "PGO Tester 2", "2026-05-17T16:53:00Z").unwrap();
        let hardware = HardwareProfile::default();

        // 9. insert_job with job_type = "pgo_instrument"
        insert_job(&conn, "job-pgo", token_id, "project", "ref", &hardware, "2026-05-17T16:53:00Z", "pgo_instrument", None).unwrap();
        let status = get_job_status(&conn, "job-pgo").unwrap().expect("Job should exist");
        assert_eq!(status.job_type, "pgo_instrument");

        // 10. insert_job with invalid job_type value -> constraint violation error
        let err = insert_job(&conn, "job-invalid", token_id, "project", "ref", &hardware, "2026-05-17T16:53:00Z", "invalid_type", None);
        assert!(err.is_err());
    }

    #[test]
    fn test_job_options_roundtrip() {
        let conn = setup_mem_db();
        let t = insert_token(&conn, "$2b$12$op", "OP", "2026-05-17T16:53:00Z").unwrap();
        insert_job(&conn, "j1", t, "p", "r", &HardwareProfile::default(), "2026-05-17T16:53:00Z", "standard", None).unwrap();
        assert!(get_job_options(&conn, "j1").unwrap().is_empty());
        let options = schema::BuildOptions { make_args: vec!["A=1".into()], submodules: Some(false), ..Default::default() };
        set_job_options(&conn, "j1", &options).unwrap();
        assert_eq!(get_job_options(&conn, "j1").unwrap(), options);
    }

    #[test]
    fn test_job_cmake_args_roundtrip_and_migration() {
        let conn = setup_mem_db();
        let t = insert_token(&conn, "$2b$12$cm", "CM", "2026-05-17T16:53:00Z").unwrap();
        let hw = HardwareProfile::default();
        insert_job(&conn, "j1", t, "p", "r", &hw, "2026-05-17T16:53:00Z", "standard", None).unwrap();
        assert_eq!(get_job_cmake_args(&conn, "j1").unwrap(), None);
        assert_eq!(get_job_cmake_args(&conn, "missing").unwrap(), None);
        let args = vec!["-DA=1".to_string(), "-DB:BOOL=OFF".to_string()];
        set_job_cmake_args(&conn, "j1", &args).unwrap();
        assert_eq!(get_job_cmake_args(&conn, "j1").unwrap(), Some(args));

        // A database from before the column existed gains it on init.
        let dir = std::env::temp_dir().join(format!("koval_db_mig_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            let old = Connection::open(&path).unwrap();
            old.execute("CREATE TABLE tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, created_at TEXT NOT NULL, is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)));", []).unwrap();
            old.execute("CREATE TABLE jobs (id TEXT PRIMARY KEY, token_id INTEGER NOT NULL, project TEXT NOT NULL, git_ref TEXT NOT NULL, hardware_json TEXT NOT NULL, status TEXT NOT NULL, queued_at TEXT NOT NULL, started_at TEXT, finished_at TEXT, error_msg TEXT);", []).unwrap();
        }
        let migrated = init_db(&path).unwrap();
        assert_eq!(get_job_cmake_args(&migrated, "none").unwrap(), None);
        assert!(get_job_options(&migrated, "none").unwrap().is_empty());
        drop(migrated);
        std::fs::remove_dir_all(&dir).ok();
    }
}
