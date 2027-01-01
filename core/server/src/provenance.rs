//! Signed build provenance on the server (`docs/provenance.md`): signing
//! keys, the transparency log and the bundle stored next to each artifact.
//!
//! Keys are created only by `server admin provenance-keys generate`; the
//! server never creates them on its own. They live in a directory with mode
//! 0700 (default `provenance-keys/` next to the database), one file per
//! secret key with mode 0600 and `keys.json` with the public keys. The
//! directory is read at every signing, so a rotation needs no restart.
//! Secret key bytes are never printed or logged.

use koval_provenance::bundle::{self, Bundle};
use koval_provenance::digest::{self, DigestSet};
use koval_provenance::keys::{Algorithm, KeyList, KeyState, PublicKey, SecretKey, Signer};
use koval_provenance::merkle;
use koval_provenance::statement::BuildFacts;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Public key list inside the key directory.
pub const KEY_LIST_FILE: &str = "keys.json";
/// Suffix of a stored bundle: `<job>.provenance.json` next to `<job>.tar.gz`.
pub const BUNDLE_SUFFIX: &str = ".provenance.json";

/// Key directory: `KOVAL_PROVENANCE_KEYS_DIR`, else `provenance-keys/`
/// next to the database (`KOVAL_DB`).
pub fn keys_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KOVAL_PROVENANCE_KEYS_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    let db = std::env::var("KOVAL_DB").unwrap_or_else(|_| "koval.db".to_string());
    Path::new(&db).parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")).join("provenance-keys")
}

/// Builder id written into statements and checkpoints (`KOVAL_BUILDER_ID`).
pub fn builder_id() -> String {
    std::env::var("KOVAL_BUILDER_ID").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "urn:koval:builder:koval-server".to_string())
}

/// Whether a build must fail when it cannot be signed
/// (`KOVAL_PROVENANCE_REQUIRED=1`). Default: finish unsigned and say so.
pub fn required() -> bool {
    matches!(std::env::var("KOVAL_PROVENANCE_REQUIRED").as_deref(), Ok("1") | Ok("true") | Ok("yes"))
}

fn secret_file_name(k: &PublicKey) -> String {
    // keyid = koval:<alg>:sha384:<hex>; the file name keeps the algorithm and
    // 32 hex digits, enough to tell keys of one server apart.
    let hash = k.keyid.rsplit(':').next().unwrap_or("");
    format!("{}-{}.key", k.algorithm().map_or("unknown", Algorithm::short), &hash[..hash.len().min(32)])
}

pub fn read_key_list(dir: &Path) -> Result<KeyList, String> {
    let p = dir.join(KEY_LIST_FILE);
    match std::fs::read(&p) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(KeyList::default()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

fn write_key_list(dir: &Path, list: &KeyList) -> Result<(), String> {
    let tmp = dir.join(format!("{KEY_LIST_FILE}.tmp"));
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text + "\n").map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dir.join(KEY_LIST_FILE)).map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_p: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// Writes a new secret key file, readable by the owner only; never
/// overwrites an existing file.
fn write_secret(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Creates one active key per algorithm. Without `rotate` it refuses when
/// active keys exist; with `rotate` the old keys become `retired` (still
/// published for verification, never used to sign). Returns the new keys.
pub fn generate_keys(dir: &Path, rotate: bool, now: &str) -> Result<Vec<PublicKey>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    set_mode(dir, 0o700).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut list = read_key_list(dir)?;
    if !rotate && list.keys.iter().any(|k| list.state(&k.keyid) == Some(KeyState::Active)) {
        return Err(format!("active provenance keys already exist in {}; use `rotate` to replace them", dir.display()));
    }
    let mut new = Vec::new();
    for alg in Algorithm::ALL {
        let sk = SecretKey::generate(alg)?;
        let pk = sk.public_key("active", Some(now.to_string()));
        write_secret(&dir.join(secret_file_name(&pk)), sk.secret_bytes())?;
        new.push(pk);
    }
    for k in list.keys.iter_mut() {
        if k.status == "active" {
            k.status = "retired".to_string();
        }
    }
    list.keys.extend(new.iter().cloned());
    write_key_list(dir, &list)?;
    Ok(new)
}

/// Marks the named keys `revoked` in the key list: verifiers refuse their
/// signatures and the server does not sign with them. All ids must be listed,
/// else nothing changes. Returns the entries as they were before.
pub fn revoke_keys(dir: &Path, ids: &[String]) -> Result<Vec<PublicKey>, String> {
    let mut list = read_key_list(dir)?;
    if let Some(id) = ids.iter().find(|id| list.state(id).is_none()) {
        return Err(format!("{} lists no key {id}; `list` prints the ids", dir.join(KEY_LIST_FILE).display()));
    }
    let mut before = Vec::new();
    for k in list.keys.iter_mut().filter(|k| ids.contains(&k.keyid)) {
        before.push(k.clone());
        k.status = "revoked".to_string();
    }
    write_key_list(dir, &list)?;
    Ok(before)
}

/// The active ML-DSA-87 and SLH-DSA keys.
pub struct ActiveKeys {
    pub ml_dsa: SecretKey,
    pub slh_dsa: SecretKey,
}

impl ActiveKeys {
    pub fn signers(&self) -> [&dyn Signer; 2] {
        [&self.ml_dsa, &self.slh_dsa]
    }
}

fn load_secret(dir: &Path, k: &PublicKey) -> Result<SecretKey, String> {
    let p = dir.join(secret_file_name(k));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!("{}: secret key file is accessible to group or others (mode {:o}); it must be 0600", p.display(), mode & 0o777));
        }
    }
    let bytes = zeroize::Zeroizing::new(std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?);
    let alg = k.algorithm().ok_or_else(|| format!("{}: unknown algorithm {:?}", p.display(), k.alg))?;
    let sk = SecretKey::from_secret(alg, &bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    if sk.keyid() != k.keyid {
        return Err(format!("{}: the secret key does not match key id {}", p.display(), k.keyid));
    }
    Ok(sk)
}

/// Loads the active keys; `Ok(None)` when no keys were generated.
pub fn load_active(dir: &Path) -> Result<Option<ActiveKeys>, String> {
    let list = read_key_list(dir)?;
    let active = |alg: Algorithm| -> Result<Option<&PublicKey>, String> {
        let v: Vec<&PublicKey> = list.keys.iter().filter(|k| k.algorithm() == Some(alg) && list.state(&k.keyid) == Some(KeyState::Active)).collect();
        match v.as_slice() {
            [] => Ok(None),
            [k] => Ok(Some(*k)),
            _ => Err(format!("{} lists {} active {alg} keys, expected one", dir.join(KEY_LIST_FILE).display(), v.len())),
        }
    };
    match (active(Algorithm::MlDsa87)?, active(Algorithm::SlhDsaSha2_256s)?) {
        (None, None) => Ok(None),
        (Some(m), Some(s)) => Ok(Some(ActiveKeys { ml_dsa: load_secret(dir, m)?, slh_dsa: load_secret(dir, s)? })),
        _ => Err("only one of the two provenance keys is active; run `server admin provenance-keys rotate`".to_string()),
    }
}

/// Appends a statement's leaf to the log; returns its index and the whole
/// log (leaf hashes) at that size. Appends are serialised by the caller's
/// database lock and a transaction, so indices are dense.
pub fn log_append(conn: &Connection, leaf: &merkle::Hash, job_id: &str, now: &str) -> Result<(usize, Vec<merkle::Hash>), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let idx: i64 = tx.query_row("SELECT COUNT(*) FROM transparency_log", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO transparency_log (idx, leaf_hash, job_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![idx, koval_provenance::hex(leaf), job_id, now],
    )
    .map_err(|e| e.to_string())?;
    let leaves = log_leaves(&tx)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((idx as usize, leaves))
}

fn log_leaves(conn: &Connection) -> Result<Vec<merkle::Hash>, String> {
    let mut st = conn.prepare("SELECT leaf_hash FROM transparency_log ORDER BY idx").map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        let h = r.map_err(|e| e.to_string())?;
        out.push(koval_provenance::unhex(&h).and_then(|b| b.try_into().ok()).ok_or("corrupt leaf hash in transparency_log")?);
    }
    Ok(out)
}

/// The newest signed checkpoint (DSSE envelope JSON), if any.
pub fn latest_checkpoint(conn: &Connection) -> Result<Option<String>, String> {
    conn.query_row("SELECT envelope FROM log_checkpoints ORDER BY tree_size DESC LIMIT 1", [], |r| r.get(0)).optional().map_err(|e| e.to_string())
}

/// Path of a job's bundle.
pub fn bundle_path(artifacts_dir: &Path, job_id: &str) -> PathBuf {
    artifacts_dir.join(format!("{job_id}{BUNDLE_SUFFIX}"))
}

/// Signs the statement for `facts`, appends it to the log, signs the new
/// checkpoint and writes the bundle next to the artifact. `Ok(None)` when
/// the server has no keys.
pub fn sign_and_store(conn: &Arc<Mutex<Connection>>, artifacts_dir: &Path, keys_dir: &Path, facts: &BuildFacts) -> Result<Option<PathBuf>, String> {
    let Some(keys) = load_active(keys_dir)? else {
        return Ok(None);
    };
    let signers = keys.signers();
    let env = bundle::sign_statement(facts, &signers)?;
    let payload = env.payload_bytes()?;
    let leaf = merkle::leaf_hash(&merkle::statement_leaf_data(&payload));
    let now = crate::clock::now_stored();
    let (idx, leaves) = {
        let c = conn.lock().unwrap();
        log_append(&c, &leaf, &facts.job_id, &now)?
    };
    let cp = bundle::sign_checkpoint(&builder_id(), &leaves, &signers)?;
    {
        let c = conn.lock().unwrap();
        let text = serde_json::to_string(&cp).map_err(|e| e.to_string())?;
        // One commit for the checkpoint and the event log's note.
        let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute("INSERT OR IGNORE INTO log_checkpoints (tree_size, envelope, created_at) VALUES (?1, ?2, ?3)", params![leaves.len() as i64, text, now])
            .map_err(|e| e.to_string())?;
        // The key id shortened: 32 digits of its hash.
        let key = env.signatures.first().and_then(|s| s.keyid.rsplit(':').next()).map(|h| format!("sha384:{}", h.get(..32).unwrap_or(h)));
        let digest = koval_log::event::Digest::of(&payload);
        crate::logbook::note(&tx, "sign", Some(&facts.job_id), key.as_deref(), Some(digest.as_str()));
        tx.commit().map_err(|e| e.to_string())?;
    }
    let proof = bundle::log_proof(&leaves, idx, cp).ok_or("log index out of range")?;
    let b = Bundle::new(env, proof);
    let path = bundle_path(artifacts_dir, &facts.job_id);
    let text = serde_json::to_vec_pretty(&b).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path))
}

/// Image digests from the sandbox's identity string
/// (`firecracker-vm kernel=<sha256> rootfs=<sha256>`); `None` for host builds.
/// A plugin in place of `rootfs` (`plugin:c=sha384:<hex>`) is no image: the
/// statement names it by itself.
pub fn image_digests(tool_versions: &str) -> Option<Vec<(String, DigestSet)>> {
    let rest = tool_versions.strip_prefix("firecracker-vm ")?;
    let mut out = Vec::new();
    for part in rest.split_whitespace() {
        let (name, d) = part.split_once('=')?;
        if name.starts_with("plugin:") {
            continue;
        }
        let mut set = DigestSet::new();
        set.insert("sha256".to_string(), d.to_string());
        out.push((name.to_string(), set));
    }
    Some(out)
}

/// Digest set of the normalised hardware profile, as the server serialises it.
pub fn hardware_digest(profile: &schema::HardwareProfile) -> DigestSet {
    let bytes = serde_json::to_vec(&crate::cache::normalize_hardware(profile)).unwrap_or_default();
    digest::digest_reader(&bytes[..]).unwrap_or_default()
}

/// Shows the red frame before a revocation; the key ids on the command line
/// are the exact yes where no person sits. Then goes on as the user the
/// folder belongs to, so that the server can read what is written.
fn confirmed(dir: &Path, ids: &[String]) -> Result<(), String> {
    use koval_lang::text;
    let show = |t: koval_lang::Text| t.show(koval_lang::current());
    if let Ok(dir) = std::fs::canonicalize(dir) {
        crate::admin::as_the_service(&dir).map_err(show)?;
    }
    // Enough to compare, and short enough to type.
    let short: String = ids[0].rsplit(':').next().unwrap_or_default().chars().take(8).collect();
    let said = crate::emergency::ask_first("key.revoke", &format!("revoke {short}"), "", &text!("Keys: {keys}", keys = ids.join(", ")));
    if said.map_err(show)? { Ok(()) } else { Err(show(text!("nothing was done"))) }
}

/// Tells every administrator, where this is the key folder of the server whose
/// database is found. A revocation never waits for it, or fails because of it.
#[expect(clippy::print_stderr, reason = "the answer of a command")]
fn noted(dir: &Path, ids: &[String]) {
    use koval_lang::text;
    let tell = || -> Result<bool, Box<dyn std::error::Error>> {
        let db = crate::admin::database().map_err(|t| t.english())?;
        if !db.exists() {
            return Ok(false);
        }
        let conn = crate::admin::open_existing(&db.to_string_lossy())?;
        let key_file: String = conn.query_row("SELECT value FROM server_facts WHERE name = 'key_file'", [], |r| r.get(0))?;
        if Path::new(&key_file).parent().and_then(|p| std::fs::canonicalize(p).ok()) != Some(std::fs::canonicalize(dir)?) {
            return Ok(false);
        }
        crate::emergency::note(&conn, "key.revoke", "provenance-keys", text!("Signing keys were revoked: {keys}", keys = ids.join(", ")))?;
        Ok(true)
    };
    if !tell().unwrap_or(false) {
        eprintln!("The administrators could not be told of it: tell them yourself.");
    }
}

/// Admin command `server admin provenance-keys <generate|rotate|list|revoke>`.
/// Prints key ids and the directory, never secret material.
#[expect(clippy::print_stdout, clippy::print_stderr, reason = "the answer of a command")]
pub fn admin(args: &[String]) -> i32 {
    let mut dir = keys_dir();
    let mut it = args.iter().skip(1);
    let revoke = args.first().is_some_and(|c| c == "revoke");
    let mut ids = Vec::new();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dir" => match it.next() {
                Some(d) => dir = PathBuf::from(d),
                None => {
                    eprintln!("--dir needs a value");
                    return 2;
                }
            },
            id if revoke && !id.starts_with('-') => ids.push(id.to_string()),
            other => {
                eprintln!("unknown option '{other}'");
                return 2;
            }
        }
    }
    let now = crate::clock::now_stored();
    match args.first().map(|s| s.as_str()) {
        Some(cmd @ ("generate" | "rotate")) => match generate_keys(&dir, cmd == "rotate", &now) {
            Ok(keys) => {
                println!("Provenance keys {} in {} (directory 0700, secret files 0600):", if cmd == "rotate" { "rotated" } else { "generated" }, dir.display());
                for k in keys {
                    println!("  {}  {}", k.alg, k.keyid);
                }
                0
            }
            Err(e) => {
                eprintln!("provenance-keys {cmd} failed: {e}");
                1
            }
        },
        Some("list") => match read_key_list(&dir) {
            Ok(list) => {
                for k in list.keys {
                    println!("{:8} {:18} {}", k.status, k.alg, k.keyid);
                }
                0
            }
            Err(e) => {
                eprintln!("provenance-keys list failed: {e}");
                1
            }
        },
        Some("revoke") if !ids.is_empty() => match confirmed(&dir, &ids).and_then(|()| revoke_keys(&dir, &ids)) {
            Ok(before) => {
                for k in &before {
                    println!("Revoked: {}  {}", k.alg, k.keyid);
                }
                noted(&dir, &ids);
                println!("Verifiers now refuse every signature of these keys, also on builds made before today.");
                println!("Give users the new key list (GET /keys): a saved key file does not change by itself.");
                if before.iter().any(|k| k.state() == KeyState::Active) {
                    println!("An active key was revoked: builds are unsigned (or fail) until `server admin provenance-keys rotate`.");
                }
                0
            }
            Err(e) => {
                eprintln!("provenance-keys revoke failed: {e}");
                1
            }
        },
        _ => {
            eprintln!("usage: server admin provenance-keys <generate|rotate|list|revoke <keyid>...> [--dir <directory>]");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("koval-prov-{}-{}-{}", name, std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn generate_rotate_load_and_permissions() {
        let dir = scratch("keys").join("k");
        assert!(load_active(&dir).unwrap().is_none());
        let first = generate_keys(&dir, false, "t0").unwrap();
        assert_eq!(first.len(), 2);
        assert!(generate_keys(&dir, false, "t1").is_err(), "a second generate must refuse");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
            for k in &first {
                assert_eq!(std::fs::metadata(dir.join(secret_file_name(k))).unwrap().permissions().mode() & 0o777, 0o600);
            }
        }
        let a = load_active(&dir).unwrap().unwrap();
        assert_eq!(a.ml_dsa.keyid(), first[0].keyid);
        // keys.json holds only public material.
        let text = std::fs::read_to_string(dir.join(KEY_LIST_FILE)).unwrap();
        assert!(!text.contains(&koval_provenance::hex(a.slh_dsa.secret_bytes())));
        let second = generate_keys(&dir, true, "t2").unwrap();
        let list = read_key_list(&dir).unwrap();
        assert_eq!(list.keys.len(), 4);
        assert_eq!(list.keys.iter().filter(|k| k.status == "retired").count(), 2);
        assert_eq!(load_active(&dir).unwrap().unwrap().slh_dsa.keyid(), second[1].keyid);
        // A secret readable by others is refused.
        #[cfg(unix)]
        {
            set_mode(&dir.join(secret_file_name(&second[0])), 0o644).unwrap();
            assert!(load_active(&dir).err().unwrap().contains("0600"));
        }
        assert_eq!(admin(&["bogus".into()]), 2);
    }

    /// Revoking stops signing, survives a rotation, and entries this version
    /// does not know are kept when the list is written again.
    #[test]
    fn revoke_stops_signing_and_survives_rotation() {
        let dir = scratch("revoke").join("k");
        let first = generate_keys(&dir, false, "t0").unwrap();
        let mut list = read_key_list(&dir).unwrap();
        let later: PublicKey = serde_json::from_value(serde_json::json!({ "keyid": "koval:lms:sha384:00", "alg": "LMS", "publicKey": "AAAA", "status": "later" })).unwrap();
        list.keys.push(later.clone());
        write_key_list(&dir, &list).unwrap();
        let unchanged = std::fs::read(dir.join(KEY_LIST_FILE)).unwrap();
        assert!(revoke_keys(&dir, &[first[0].keyid.clone(), "koval:no-such-key".into()]).is_err());
        assert_eq!(std::fs::read(dir.join(KEY_LIST_FILE)).unwrap(), unchanged);
        assert_eq!(admin(&["revoke".into(), "--dir".into(), dir.display().to_string(), first[0].keyid.clone()]), 0);
        assert!(load_active(&dir).err().unwrap().contains("rotate"), "one active key of two");
        generate_keys(&dir, true, "t1").unwrap();
        let list = read_key_list(&dir).unwrap();
        assert_eq!(list.state(&first[0].keyid), Some(KeyState::Revoked));
        assert_eq!(list.state(&first[1].keyid), Some(KeyState::Retired));
        assert!(list.keys.contains(&later), "{:?}", list.keys);
        assert!(load_active(&dir).unwrap().is_some());
        let both: Vec<String> = list.keys.iter().filter(|k| k.status == "active").map(|k| k.keyid.clone()).collect();
        revoke_keys(&dir, &both).unwrap();
        assert!(load_active(&dir).unwrap().is_none(), "no active key");
    }

    #[test]
    fn log_indices_are_dense_and_proofs_verify() {
        let conn = crate::db::init_db(":memory:").unwrap();
        let mut roots = Vec::new();
        for i in 0..5 {
            let leaf = merkle::leaf_hash(format!("s{i}").as_bytes());
            let (idx, leaves) = log_append(&conn, &leaf, &format!("j{i}"), "t").unwrap();
            assert_eq!(idx, i);
            assert_eq!(leaves.len(), i + 1);
            let p = merkle::inclusion_proof(&leaves, idx).unwrap();
            assert!(merkle::verify_inclusion(&leaf, idx as u64, leaves.len() as u64, &p, &merkle::root(&leaves)));
            roots.push(merkle::root(&leaves));
        }
        assert_eq!(roots.len(), 5);
    }

    /// End to end on the server side: keys from the admin command, a signed
    /// bundle next to the artifact, and `koval verify`'s checks pass with the
    /// published keys.
    #[test]
    fn sign_and_store_writes_a_verifiable_bundle() {
        use koval_provenance::verify::{verify_bundle, Policy, TrustedKeys};
        let base = scratch("store");
        let keys = base.join("keys");
        let conn = Arc::new(Mutex::new(crate::db::init_db(":memory:").unwrap()));
        let artifact = base.join("job-9.tar.gz");
        std::fs::write(&artifact, b"artifact bytes").unwrap();
        let facts = BuildFacts {
            artifact_name: "job-9.tar.gz".into(),
            artifact_digests: digest::digest_file(&artifact).unwrap(),
            job_id: "job-9".into(),
            cache_key: ("sha256".into(), "00".into()),
            cache_status: "built".into(),
            ..Default::default()
        };
        assert_eq!(sign_and_store(&conn, &base, &keys, &facts).unwrap(), None, "no keys: unsigned");
        generate_keys(&keys, false, "t").unwrap();
        let path = sign_and_store(&conn, &base, &keys, &facts).unwrap().unwrap();
        assert_eq!(path, bundle_path(&base, "job-9"));
        let b: Bundle = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let trusted = TrustedKeys::from_list(&read_key_list(&keys).unwrap()).0;
        let r = verify_bundle(&b, &digest::digest_file(&artifact).unwrap(), &trusted, &Policy::default());
        assert!(r.verified, "{:#?}", r.checks);
        assert!(latest_checkpoint(&conn.lock().unwrap()).unwrap().is_some());
    }

    #[test]
    fn image_digests_parse_the_sandbox_identity() {
        let d = image_digests("firecracker-vm kernel=aa rootfs=bb").unwrap();
        assert_eq!(d[0].0, "kernel");
        assert_eq!(d[1].1["sha256"], "bb");
        assert!(image_digests("rustc 1.80").is_none());
        let d = image_digests("firecracker-vm kernel=aa plugin:c=sha384:bb").unwrap();
        assert_eq!(d.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["kernel"]);
    }
}
