//! Row 6 of the plan, and attacks on it: real packages with real signatures,
//! a real store on the disk, a database in memory (or in a file, where the
//! process dies).

use super::store::Store;
use super::tables::{self, why, Policy};
use super::*;
use koval_plugin_format::package;
use koval_plugin_format::publisher::PublisherData;
use koval_provenance::keys::{Algorithm, SecretKey, Signer};
use serde_json::{json, Value};
use sha2::{Digest, Sha384};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[path = "build_tests.rs"]
mod build;
#[path = "api_tests.rs"]
mod api;

const NOW: i64 = 1_800_000_000;
const ADMIN: By = By::Person(1);

struct Pair {
    ml: SecretKey,
    slh: SecretKey,
}

impl Pair {
    fn new() -> Pair {
        let key = |a| SecretKey::generate(a).unwrap();
        Pair { ml: key(Algorithm::MlDsa87), slh: key(Algorithm::SlhDsaSha2_256s) }
    }

    fn file(&self, id: &str, counter: u64, status: &str) -> String {
        let data = PublisherData { id: id.into(), name: "A publisher".into(), counter, keys: vec![self.ml.public_key(status, None), self.slh.public_key(status, None)] };
        serde_json::to_string(&data).unwrap()
    }
}

/// Ours and a foreign one, made once: SLH-DSA is slow.
fn pairs() -> &'static [Pair; 2] {
    static PAIRS: OnceLock<[Pair; 2]> = OnceLock::new();
    PAIRS.get_or_init(|| [Pair::new(), Pair::new()])
}

fn sha(data: &[u8]) -> String {
    koval_provenance::hex(&Sha384::digest(data))
}

/// Who the passes of a test package are.
const PASSES: &str = r#"{
 "19": {"pass": {"swarog_version": "9.9", "commit": "of the plugin", "llvm_version": "19.1.7", "plugin_path": "/p", "plugin_sha256": ""}, "compiler": {"llvm": "19.1.7"}},
 "23": {"pass": {"swarog_version": "9.9", "commit": "of the plugin", "llvm_version": "23.1.8", "plugin_path": "/p", "plugin_sha256": ""}, "compiler": {"rustc": "rustc 1.101.0\nLLVM version: 23.1.8", "rustc_path": "/r"}}
}"#;

thread_local! {
    /// What the data files of this thread's packages hold.
    static DATA: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// One of the examples of the format as a real package.
fn package_with(name: &str, version: &str, pair: &Pair, change: impl FnOnce(&mut Value)) -> (Vec<u8>, String) {
    package_of(name, version, pair, None, change)
}

/// [`package_with`] with this root image.
fn package_of(name: &str, version: &str, pair: &Pair, image: Option<Vec<u8>>, change: impl FnOnce(&mut Value)) -> (Vec<u8>, String) {
    let mut image = image;
    let examples: Value = serde_json::from_str(include_str!("../../../../formats/plugin/tests/samples/examples.json")).unwrap();
    let mut m = examples["manifests"][name].clone();
    m["version"] = json!(version);
    m["signers"] = json!([{"alg": "ML-DSA-87", "keyid": pair.ml.keyid()}, {"alg": "SLH-DSA-SHA2-256s", "keyid": pair.slh.keyid()}]);
    change(&mut m);
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for f in m["files"].as_array_mut().unwrap() {
        let path = f["path"].as_str().unwrap().to_string();
        let data = match path.as_str() {
            "lang/pl.po" => "msgid \"\"\nmsgstr \"Language: pl\\n\"\n\nmsgid \"Name\"\nmsgstr \"Nazwa\"\n".into(),
            "rootfs.squashfs" | "pass.squashfs" if image.is_some() => image.take().unwrap_or_default(),
            "data/passes.json" => PASSES.into(),
            p if p.starts_with("data/") => DATA.with(|d| d.borrow().clone()),
            p if p.ends_with(".md") => "# Plugin\n\nText.\n".into(),
            p => format!("content of {p}\n").into_bytes(),
        };
        f["bytes"] = json!(data.len());
        f["sha384"] = json!(sha(&data));
        files.insert(path, data);
    }
    let manifest = koval_provenance::jcs::canonicalize(&m).unwrap();
    let signers: [&dyn Signer; 2] = [&pair.ml, &pair.slh];
    let signatures = package::sign(&manifest, &signers).unwrap();
    let mut out = Vec::new();
    package::write(&mut out, &manifest, &signatures, |p| Ok(&files[p][..])).unwrap();
    (out, format!("sha384:{}", sha(&manifest)))
}

fn package(name: &str, version: &str) -> (Vec<u8>, String) {
    package_with(name, version, &pairs()[0], |_| {})
}

/// For the tests of other modules: a store that reads in this process, a real
/// package `<name>-<version>.kovalplugin` with its digest, and the file of its
/// publisher `koval-project`.
pub(crate) fn store_in(folder: &Path) -> Store {
    Store::open_here(folder, 0).unwrap()
}

pub(crate) fn real_package(name: &str, version: &str) -> (Vec<u8>, String) {
    package(name, version)
}

pub(crate) fn publisher_file(counter: u64, status: &str) -> String {
    pairs()[0].file("koval-project", counter, status)
}

/// A plugin with a real manifest in this state, without files.
pub(crate) fn sample(conn: &Connection, state: State) -> String {
    static MANIFEST: OnceLock<Vec<u8>> = OnceLock::new();
    let manifest = MANIFEST.get_or_init(|| {
        let (data, _) = package("doctor", "0.1.0");
        let n = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        data[32..32 + n].to_vec()
    });
    let digest = format!("sha384:{}", sha(manifest));
    conn.execute(
        "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, imported_at, changed_at) VALUES (?1, 'doctor', '0.1.0', 'scanner', 'koval-project', ?2, x'', 1, ?3, 0, 0)",
        rusqlite::params![digest, manifest, state.word()],
    )
    .unwrap();
    digest
}

type Meanwhile = (&'static str, Box<dyn FnOnce()>);

thread_local! {
    /// What this thread does when it first comes to a step.
    static MEANWHILE: std::cell::RefCell<Option<Meanwhile>> = const { std::cell::RefCell::new(None) };
}

fn meanwhile(step: &'static str, what: impl FnOnce() + 'static) {
    MEANWHILE.with(|m| *m.borrow_mut() = Some((step, Box::new(what))));
}

pub(super) fn reached(step: &str) {
    if let Some((_, what)) = MEANWHILE.with(|m| m.borrow_mut().take_if(|(at, _)| *at == step)) {
        what();
    }
}

struct World {
    conn: Arc<Mutex<Connection>>,
    store: Arc<Store>,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("koval-plugins-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn world_in(dir: PathBuf, database: &str) -> World {
    world_of(dir, Arc::new(Mutex::new(crate::db::init_db(database).unwrap())))
}

fn world_of(dir: PathBuf, shared: Arc<Mutex<Connection>>) -> World {
    let conn = locked(&shared);
    crate::logbook::prepare(&conn).unwrap();
    conn.execute("INSERT OR IGNORE INTO tokens (id, token_hash, name, created_at, is_active) VALUES (1, 'x', 'admin', '', 1)", []).unwrap();
    drop(conn);
    let store = Arc::new(Store::open_here(&dir, 0).unwrap());
    World { conn: shared, store, dir }
}

/// A server that knows our publisher.
fn world() -> World {
    let w = world_in(folder(), ":memory:");
    w.publisher("add_publisher", &pairs()[0].file("koval-project", 1, "active")).unwrap();
    w
}

impl World {
    /// The same server, for another thread or a later moment.
    fn again(&self) -> World {
        World { conn: self.conn.clone(), store: self.store.clone(), dir: "/nonexistent/koval-test".into() }
    }

    fn put(&self, name: &str, data: &[u8]) {
        std::fs::write(self.dir.join("import").join(name), data).unwrap();
    }

    fn import(&self, name: &str) -> Result<String, Refused> {
        self.store.import(&self.conn, name, ADMIN, NOW).map(|i| i.digest)
    }

    #[track_caller]
    fn waiting(&self, plugin: &str, version: &str) -> String {
        let (data, digest) = package(plugin, version);
        let name = format!("{plugin}-{version}.kovalplugin");
        self.put(&name, &data);
        assert_eq!(self.import(&name).unwrap(), digest);
        digest
    }

    #[track_caller]
    fn enabled(&self, plugin: &str, version: &str) -> String {
        let digest = self.waiting(plugin, version);
        self.act("plugin.authorize", &digest, json!({"do": "plugin", "grants": {}})).unwrap();
        digest
    }

    /// What the approval of acts does: look, then do in one transaction.
    fn act(&self, action: &str, object: &str, values: Value) -> Result<acts::After, Refused> {
        let act = acts::form(action, object, &values)?;
        let seen = self.look(&act)?;
        self.apply(&act, &seen)
    }

    fn look(&self, act: &acts::Act) -> Result<Value, Refused> {
        let conn = locked(&self.conn);
        let seen = acts::state(&conn, act)?;
        for t in acts::text(&seen) {
            let said = Said::from(t);
            // No argument is left open; an address of the interface has its own.
            let open = |s: &str| s.replace("{job}", "").contains('{');
            assert!(!open(&said.en) && !open(&said.pl), "{said:?}");
            assert_ne!(said.en, said.pl);
        }
        Ok(seen)
    }

    fn apply(&self, act: &acts::Act, seen: &Value) -> Result<acts::After, Refused> {
        let conn = locked(&self.conn);
        let tx = begin(&conn).unwrap();
        let after = acts::apply(&tx, act, seen, ADMIN, NOW + 1)?;
        tx.commit().unwrap();
        Ok(after)
    }

    fn publisher(&self, what: &str, file: &str) -> Result<acts::After, Refused> {
        self.act("plugin.authorize", "koval-project", json!({"do": what, "file": file}))
    }

    #[track_caller]
    fn row(&self, digest: &str) -> tables::Row {
        tables::find(&locked(&self.conn), digest).unwrap().unwrap()
    }

    fn state(&self, digest: &str) -> Option<State> {
        tables::find(&locked(&self.conn), digest).unwrap().map(|r| r.state)
    }

    fn job(&self, status: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let sql = "INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES (?1, 1, 'p', 'r', '{}', ?2, '')";
        locked(&self.conn).execute(sql, [&id, status]).unwrap();
        id
    }

    fn end(&self, job: &str) {
        locked(&self.conn).execute("UPDATE jobs SET status = 'done' WHERE id = ?1", [job]).unwrap();
    }

    fn start(&self, digest: &str, job: &str) -> Result<run::Ready, Refused> {
        run::Ready::start(&self.conn, digest, job)
    }

    /// Everything in the store but its lock file.
    fn stored(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.dir.join("store")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != ".lock").collect();
        all.sort();
        all
    }

    fn files(&self, digest: &str) -> PathBuf {
        self.dir.join("store").join(&digest[7..])
    }

    /// (kind, person, what) of every note for the event log.
    fn notes(&self) -> Vec<(String, Option<i64>, Option<String>)> {
        let conn = locked(&self.conn);
        let mut q = conn.prepare("SELECT kind, person, what FROM log_notes WHERE kind NOT LIKE 'job%' ORDER BY seq").unwrap();
        let all = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap();
        all
    }
}

const PLUGIN: &str = "plugin.authorize";
const REMOVE: &str = "plugin.remove";

fn consent() -> Value {
    json!({"do": "plugin", "grants": {}})
}

fn block() -> Value {
    json!({"do": "block", "reason": "stolen key"})
}

// ---------------------------------------------------------------- the row

#[test]
fn from_the_file_to_a_job() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let job = w.job("building");
    let ready = w.start(&digest, &job).unwrap();
    assert_eq!(ready.manifest().id, "doctor");
    for (i, f) in ready.manifest().files.iter().enumerate() {
        let to = w.dir.join(format!("copy{i}"));
        ready.copy(&w.conn, &w.store, i, &to, NOW).unwrap();
        assert_eq!(sha(&std::fs::read(to).unwrap()), f.sha384);
    }
    assert_eq!(w.stored(), [digest[7..].to_string()]);
}

#[test]
fn one_changed_byte_switches_it_off() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let ready = w.start(&digest, &w.job("building")).unwrap();
    let file = w.files(&digest).join("3");
    let good = std::fs::read(&file).unwrap();
    let mut bad = good.clone();
    bad[4] ^= 1;
    let longer = [good.clone(), vec![0]].concat();
    for wrong in [bad, longer, good[1..].to_vec()] {
        std::fs::write(&file, wrong).unwrap();
        let to = w.dir.join("copy");
        assert_eq!(ready.copy(&w.conn, &w.store, 3, &to, NOW), Err(Refused::Modified));
        assert!(!to.exists(), "no wrong copy stays");
        let row = w.row(&digest);
        assert_eq!((row.state, row.why.as_deref()), (State::Disabled, Some(why::MODIFIED)));
        assert_eq!(w.start(&digest, &w.job("building")).unwrap_err(), Refused::State(State::Disabled));
        assert_eq!(w.act(PLUGIN, &digest, consent()).unwrap_err(), Refused::Modified, "a consent does not mend files");
        // The same package again: good files, still off until somebody agrees.
        assert_eq!(w.import("doctor-0.1.0.kovalplugin").unwrap(), digest);
        assert_eq!((w.row(&digest).state, w.row(&digest).why), (State::Disabled, None));
        w.act(PLUGIN, &digest, consent()).unwrap();
        w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &to, NOW).unwrap();
        std::fs::remove_file(to).unwrap();
    }
    assert_eq!(w.stored().len(), 1);
}

#[test]
fn a_link_or_a_missing_file_in_the_store_switches_it_off() {
    for link in [true, false] {
        let w = world();
        let digest = w.enabled("doctor", "0.1.0");
        let ready = w.start(&digest, &w.job("building")).unwrap();
        let file = w.files(&digest).join("3");
        let aside = w.dir.join("aside");
        std::fs::rename(&file, &aside).unwrap();
        if link {
            std::os::unix::fs::symlink(&aside, &file).unwrap();
        }
        assert_eq!(ready.copy(&w.conn, &w.store, 3, &w.dir.join("copy"), NOW), Err(Refused::Modified));
        assert!(w.row(&digest).is_modified());
    }
}

#[test]
fn another_permission_list_is_a_conflict() {
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    let act = |role: &str| acts::form(PLUGIN, &digest, &json!({"do": "plugin", "grants": {"doctor.report.read": [role]}})).unwrap();
    let seen = w.look(&act("koval-read")).unwrap();
    let refused = w.apply(&act("koval-build"), &seen).unwrap_err();
    assert_eq!((refused.clone(), refused.status()), (Refused::Changed, 409));
    // And a list of permissions that is not the package's.
    let mut other = seen.clone();
    other["permissions"][0]["name"] = json!("source.read");
    assert_eq!(w.apply(&act("koval-read"), &other), Err(Refused::Changed));
    assert_eq!(w.state(&digest), Some(State::Waiting));
    w.apply(&act("koval-read"), &seen).unwrap();
    assert_eq!(w.row(&digest).grants["doctor.report.read"].iter().collect::<Vec<_>>(), ["koval-read"]);
    // Done once: the same approval does nothing a second time.
    assert!(w.apply(&act("koval-read"), &seen).is_err());
}

#[test]
fn only_what_is_enabled_runs() {
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    let refused = |state| assert_eq!(w.start(&digest, &w.job("building")).unwrap_err(), Refused::State(state));
    refused(State::Waiting);
    w.act(PLUGIN, &digest, consent()).unwrap();
    w.start(&digest, &w.job("done")).unwrap();
    acts::disable(&locked(&w.conn), &digest, ADMIN, NOW).unwrap();
    refused(State::Disabled);
    w.act(REMOVE, &digest, block()).unwrap();
    refused(State::Blocked);
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    refused(State::Removed);
    let n: i64 = locked(&w.conn).query_row("SELECT COUNT(*) FROM job_plugins", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "a refused start is no use");
}

#[test]
fn a_plugin_that_sends_is_refused() {
    let w = world();
    let (data, _) = package_with("chat-notifier", "0.1.0", &pairs()[0], |m| m["publisher"] = json!("koval-project"));
    w.put("chat-notifier-0.1.0.kovalplugin", &data);
    assert_eq!(w.import("chat-notifier-0.1.0.kovalplugin"), Err(Refused::Sends));
    assert!(w.stored().is_empty());
}

#[test]
fn the_package_over_the_limit_is_refused() {
    let w = world();
    let first = w.waiting("doctor", "0.1.0");
    for v in ["0.1.1", "0.1.2", "0.1.3"] {
        w.waiting("doctor", v);
    }
    let (data, _) = package("doctor", "0.1.4");
    w.put("doctor-0.1.4.kovalplugin", &data);
    assert_eq!(w.import("doctor-0.1.4.kovalplugin"), Err(Refused::TooManyWaiting));
    assert_eq!(w.stored().len(), 4);
    w.store.throw_away(&w.conn, &first, ADMIN, NOW).unwrap();
    assert_eq!((w.state(&first), w.stored().len()), (None, 3));
    w.import("doctor-0.1.4.kovalplugin").unwrap();
    // What is in use cannot be thrown away.
    let used = package("doctor", "0.1.4").1;
    w.act(PLUGIN, &used, consent()).unwrap();
    assert_eq!(w.store.throw_away(&w.conn, &used, ADMIN, NOW), Err(Refused::State(State::Enabled)));
}

#[test]
fn too_many_bytes_may_not_wait() {
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    locked(&w.conn).execute("UPDATE plugins SET bytes = ?2 WHERE digest = ?1", rusqlite::params![digest, MAX_WAITING_BYTES - 5]).unwrap();
    w.put("doctor-0.1.1.kovalplugin", &package("doctor", "0.1.1").0);
    assert_eq!(w.import("doctor-0.1.1.kovalplugin"), Err(Refused::TooMuchWaiting));
    assert_eq!(w.stored().len(), 1);
}

#[test]
fn an_older_server_refuses_a_newer_database() {
    let dir = folder();
    let file = dir.join("koval.db");
    let version = |c: &Connection| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
    let conn = crate::db::init_db(&file).unwrap();
    assert_eq!(version(&conn), tables::DATABASE_VERSION);
    conn.execute_batch("DROP TABLE job_plugins; PRAGMA user_version = 99;").unwrap();
    drop(conn);
    let e = crate::db::init_db(&file).unwrap_err().to_string();
    assert!(e.contains("newer") && e.contains("nowszego"), "{e}");
    let conn = Connection::open(&file).unwrap();
    let tables: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'job_plugins'", [], |r| r.get(0)).unwrap();
    assert_eq!((version(&conn), tables), (99, 0), "nothing was changed");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_key_retired_while_it_waits_is_refused() {
    let w = world();
    let old = w.enabled("doctor", "0.1.0");
    let new = w.waiting("doctor", "0.1.1");
    let act = acts::form(PLUGIN, &new, &consent()).unwrap();
    let seen = w.look(&act).unwrap();
    // The keys retire, and new ones come.
    let mut data: Value = serde_json::from_str(&pairs()[0].file("koval-project", 2, "retired")).unwrap();
    let fresh: Value = serde_json::from_str(&pairs()[1].file("koval-project", 2, "active")).unwrap();
    data["keys"].as_array_mut().unwrap().extend(fresh["keys"].as_array().unwrap().iter().cloned());
    w.publisher("replace_publisher", &data.to_string()).unwrap();
    assert_eq!(w.apply(&act, &seen), Err(Refused::Key));
    assert_eq!(w.look(&act), Err(Refused::Key));
    assert_eq!(w.state(&new), Some(State::Waiting));
    // What was authorized goes on, also after a pause.
    w.start(&old, &w.job("building")).unwrap();
    acts::disable(&locked(&w.conn), &old, ADMIN, NOW).unwrap();
    w.act(PLUGIN, &old, consent()).unwrap();
    // And no new package of the old keys.
    w.put("doctor-0.1.2.kovalplugin", &package("doctor", "0.1.2").0);
    assert!(matches!(w.import("doctor-0.1.2.kovalplugin"), Err(Refused::Package(_))));
}

#[test]
fn a_program_of_a_blocked_plugin_needs_a_word() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let (with, without) = (w.job("building"), w.job("building"));
    w.start(&digest, &with).unwrap();
    w.end(&with);
    w.end(&without);
    let blocked = |job: &str| run::blocked_plugins(&locked(&w.conn), job).unwrap().len();
    let cached = |job: &str| run::cache_may_serve(&locked(&w.conn), job).unwrap();
    assert_eq!((blocked(&with), cached(&with)), (0, true));
    acts::disable(&locked(&w.conn), &digest, ADMIN, NOW).unwrap();
    assert_eq!((blocked(&with), cached(&with)), (0, false), "off: not from the cache, but one's own result stays");
    w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!((blocked(&with), cached(&with)), (1, false));
    assert_eq!((blocked(&without), cached(&without)), (0, true));
    // Removing the plugin does not make its results good.
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    assert_eq!(blocked(&with), 1);
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    assert_eq!(blocked(&with), 1);
    w.act(PLUGIN, &digest, consent()).unwrap();
    assert_eq!(blocked(&with), 0, "a consent takes the block back");
}

// ------------------------------------------------------------------ crash

/// Runs the import of [`dies_during_an_import`] in a process that ends at `at`.
fn die(dir: &Path, at: &str, what: &str) {
    let o = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "plugins::tests::dies_here", "--ignored"])
        .envs([("KOVAL_TEST_DIE_AT", at), ("KOVAL_TEST_DIE_IN", dir.to_str().unwrap()), ("KOVAL_TEST_DIE_DOING", what)])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(77), "{at}: {}", String::from_utf8_lossy(&o.stdout));
}

#[test]
#[ignore = "the other half of the tests that kill"]
fn dies_here() {
    let Some(dir) = std::env::var_os("KOVAL_TEST_DIE_IN").map(PathBuf::from) else { return };
    let w = std::mem::ManuallyDrop::new(world_in(dir.clone(), dir.join("koval.db").to_str().unwrap()));
    let digest = std::fs::read_to_string(dir.join("digest")).unwrap();
    match std::env::var("KOVAL_TEST_DIE_DOING").unwrap().as_str() {
        "import" => drop(w.import("doctor-0.1.0.kovalplugin")),
        "throw_away" => drop(w.store.throw_away(&w.conn, &digest, ADMIN, NOW)),
        _ => unreachable!(),
    }
}

/// A world on the disk, so that another process can go on with it.
fn lasting() -> (World, String) {
    let dir = folder();
    let w = world_in(dir.clone(), dir.join("koval.db").to_str().unwrap());
    w.publisher("add_publisher", &pairs()[0].file("koval-project", 1, "active")).unwrap();
    let (data, digest) = package("doctor", "0.1.0");
    w.put("doctor-0.1.0.kovalplugin", &data);
    std::fs::write(dir.join("digest"), &digest).unwrap();
    (w, digest)
}

#[test]
fn killed_at_each_step_of_an_import() {
    for at in ["locked", "read", "copying", "looked", "renamed", "recorded"] {
        let (w, digest) = lasting();
        die(&w.dir, at, "import");
        let there = w.state(&digest);
        assert_eq!(there, (at == "recorded").then_some(State::Waiting), "{at}");
        w.store.clean(&w.conn).unwrap();
        assert_eq!(w.stored().len(), usize::from(there.is_some()), "{at}: nothing is left over");
        match there {
            None => assert_eq!(w.import("doctor-0.1.0.kovalplugin").unwrap(), digest, "{at}"),
            Some(s) => assert_eq!(w.import("doctor-0.1.0.kovalplugin"), Err(Refused::Known(s))),
        }
        w.act(PLUGIN, &digest, consent()).unwrap();
        assert!(w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).is_ok(), "{at}");
        assert_eq!(w.stored(), [digest[7..].to_string()]);
    }
}

#[test]
fn killed_while_good_files_replace_modified_ones() {
    for at in ["locked", "read", "copying", "aside", "renamed", "recorded"] {
        let (w, digest) = lasting();
        w.import("doctor-0.1.0.kovalplugin").unwrap();
        w.act(PLUGIN, &digest, consent()).unwrap();
        std::fs::write(w.files(&digest).join("3"), "x").unwrap();
        w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap_err();
        die(&w.dir, at, "import");
        assert_eq!(w.state(&digest), Some(State::Disabled), "{at}: a crash enables nothing");
        if w.row(&digest).is_modified() {
            w.import("doctor-0.1.0.kovalplugin").unwrap();
        }
        w.store.clean(&w.conn).unwrap();
        w.act(PLUGIN, &digest, consent()).unwrap();
        w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap();
        assert_eq!(w.stored(), [digest[7..].to_string()], "{at}");
    }
}

#[test]
fn killed_while_a_package_is_thrown_away() {
    let (w, digest) = lasting();
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    die(&w.dir, "thrown_away", "throw_away");
    assert_eq!((w.state(&digest), w.stored().len()), (None, 1));
    w.store.clean(&w.conn).unwrap();
    assert!(w.stored().is_empty());
}

/// Another thread starts a program while an import ends: its copy of the
/// lock's file blocks nobody.
#[test]
fn a_program_started_meanwhile_does_not_keep_the_lock() {
    let w = world();
    let lock = w.store.lock().unwrap();
    let mut command = std::process::Command::new("sleep");
    store::hand_on(&mut command, vec![std::os::fd::AsRawFd::as_raw_fd(&lock.0)]);
    let mut child = command.arg("60").spawn().unwrap();
    drop(lock);
    let next = w.store.lock().map(drop);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(next, Ok(()));
}

// ---------------------------------------------------------------- attacks

#[test]
fn hostile_names_reach_no_other_file() {
    let w = world();
    let (data, _) = package("doctor", "0.1.0");
    std::fs::write(w.dir.join("doctor-0.1.0.kovalplugin"), &data).unwrap();
    let absolute = w.dir.join("doctor-0.1.0.kovalplugin").to_str().unwrap().to_string();
    let long = format!("{}.kovalplugin", "a".repeat(5000));
    for name in ["../doctor-0.1.0.kovalplugin", &absolute, "", ".", "..", "a/b.kovalplugin", "x\0.kovalplugin", "doctor-0.1.0.kovalplugin\n", "\u{202e}.kovalplugin", ".kovalplugin", &long] {
        assert!(w.import(name).is_err(), "{name:?}");
    }
    assert_eq!(w.import("nobody-1.0.0.kovalplugin"), Err(Refused::NoFile));
    assert!(w.stored().is_empty());
}

#[test]
fn links_pipes_and_folders_are_not_opened() {
    let w = world();
    let import = w.dir.join("import");
    let (data, _) = package("doctor", "0.1.0");
    std::fs::write(w.dir.join("elsewhere"), &data).unwrap();
    std::os::unix::fs::symlink(w.dir.join("elsewhere"), import.join("doctor-0.1.0.kovalplugin")).unwrap();
    std::fs::create_dir(import.join("doctor-0.1.1.kovalplugin")).unwrap();
    let pipe = std::ffi::CString::new(import.join("doctor-0.1.2.kovalplugin").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    for v in 0..3 {
        assert_eq!(w.import(&format!("doctor-0.1.{v}.kovalplugin")), Err(Refused::NoFile));
    }
    // The race: a plain file when it was looked at, a link when it is opened.
    assert!(koval_plugin_format::package::open_file_in(&import, "doctor-0.1.0.kovalplugin").is_err());
    assert!(w.stored().is_empty());
}

#[test]
fn a_store_that_is_a_link_is_refused() {
    let dir = folder();
    std::fs::create_dir(dir.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("store")).unwrap();
    assert!(Store::open_here(&dir, 0).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Whoever changes the file while it is read changes a digest or nothing.
#[test]
fn a_file_that_changes_while_it_is_read() {
    let w = world();
    let (good, digest) = package("doctor", "0.1.0");
    let name = "doctor-0.1.0.kovalplugin";
    let path = w.dir.join("import").join(name);
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            use std::os::unix::fs::FileExt;
            let mut n = 0u8;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::fs::write(&path, &good).unwrap();
                let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
                n = n.wrapping_add(1);
                f.write_at(&[n], good.len() as u64 - 700).unwrap();
            }
        });
        for _ in 0..40 {
            if w.import(name).is_ok() {
                let job = w.job("building");
                w.act(PLUGIN, &digest, consent()).unwrap();
                let ready = w.start(&digest, &job).unwrap();
                for i in 0..4 {
                    ready.copy(&w.conn, &w.store, i, &w.dir.join(format!("c{i}")), NOW).unwrap();
                }
                break;
            }
            assert!(w.stored().is_empty());
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}

#[test]
fn a_full_disk_keeps_nothing() {
    let mut w = world();
    w.put("doctor-0.1.0.kovalplugin", &package("doctor", "0.1.0").0);
    Arc::get_mut(&mut w.store).unwrap().reserve = u64::MAX;
    let refused = w.import("doctor-0.1.0.kovalplugin").unwrap_err();
    assert_eq!((refused.clone(), refused.status()), (Refused::NoRoom, 503));
    assert!(w.stored().is_empty());
}

#[test]
fn two_imports_at_once() {
    let w = world();
    w.put("doctor-0.1.0.kovalplugin", &package("doctor", "0.1.0").0);
    let results: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(|| w.import("doctor-0.1.0.kovalplugin"))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    assert!(results.iter().all(|r| matches!(r, Ok(_) | Err(Refused::Busy | Refused::Known(State::Waiting)))), "{results:?}");
    assert_eq!(w.stored().len(), 1);
}

#[test]
fn unknown_publishers_and_foreign_ids_are_refused() {
    let w = world();
    let foreign = &pairs()[1];
    let (data, digest) = package_with("doctor", "0.2.0", foreign, |m| m["publisher"] = json!("somebody"));
    w.put("doctor-0.2.0.kovalplugin", &data);
    assert!(matches!(w.import("doctor-0.2.0.kovalplugin"), Err(Refused::Package(_))));
    w.enabled("doctor", "0.1.0");
    w.act(PLUGIN, "somebody", json!({"do": "add_publisher", "file": foreign.file("somebody", 1, "active")})).unwrap();
    assert_eq!(w.import("doctor-0.2.0.kovalplugin"), Err(Refused::OtherPublisher("koval-project".into())));
    assert_eq!((w.state(&digest), w.stored().len()), (None, 1));
}

#[test]
fn what_the_store_does_not_know_goes_and_nothing_else() {
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    let store = w.dir.join("store");
    let outside = w.dir.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("f"), "keep").unwrap();
    for left in [".new-1", ".old-1", &"a".repeat(96)] {
        std::fs::create_dir(store.join(left)).unwrap();
        std::fs::write(store.join(left).join("0"), "x").unwrap();
    }
    std::os::unix::fs::symlink(&outside, store.join(".new-2")).unwrap();
    std::fs::write(store.join("notes of the administrator"), "keep").unwrap();
    w.store.clean(&w.conn).unwrap();
    assert_eq!(w.stored(), [digest[7..].to_string(), "notes of the administrator".into()].into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
    assert!(outside.join("f").exists());
}

// -------------------------------------------------------------- lifecycle

/// A block does not hide that the files are gone or not the right ones.
#[test]
fn a_block_makes_no_good_files() {
    for gone in [true, false] {
        let w = world();
        let old = w.enabled("doctor", "0.1.0");
        if gone {
            let after = w.act(REMOVE, &old, json!({"do": "remove"})).unwrap();
            acts::later(&w.conn, &w.store, &after.later.unwrap()).unwrap();
        } else {
            std::fs::write(w.files(&old).join("3"), "x").unwrap();
            w.start(&old, &w.job("done")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap_err();
        }
        w.act(REMOVE, &old, block()).unwrap();
        assert_eq!(w.act(REMOVE, &old, block()).unwrap_err(), Refused::State(State::Blocked));
        let new = w.enabled("doctor", "0.1.1");
        assert!(w.act(PLUGIN, &old, consent()).is_err());
        assert_eq!(w.state(&new), Some(State::Enabled), "the good version goes on");
        // Good files again: the block stays until somebody consents.
        let answer = w.store.import(&w.conn, "doctor-0.1.0.kovalplugin", ADMIN, NOW).unwrap();
        let row = w.row(&old);
        assert_eq!(answer.state, row.state, "the answer says what is recorded");
        assert_eq!((row.state, row.blocked_at.is_some(), row.reason.as_deref()), (if gone { State::Waiting } else { State::Blocked }, true, Some("stolen key")));
        w.act(PLUGIN, &old, consent()).unwrap();
        w.start(&old, &w.job("done")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap();
    }
}

/// Importing and throwing away needs no approval, so it must not wash a block off.
#[test]
fn throwing_away_does_not_forget_a_block() {
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    w.act(REMOVE, &digest, block()).unwrap();
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    w.store.throw_away(&w.conn, &digest, ADMIN, NOW).unwrap();
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    let seen = w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap();
    assert_eq!((&seen["blocked_before"], &seen["reason"]), (&json!(true), &json!("stolen key")));
}

/// A result from the cache is a result of the same plugins, also when the
/// cache then holds the second job.
#[test]
fn a_result_from_the_cache_keeps_its_plugins() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let (first, second) = (w.job("building"), w.job("building"));
    w.start(&digest, &first).unwrap();
    w.end(&first);
    let conn = locked(&w.conn);
    crate::db::insert_artifact(&conn, &first, "/a", 1, "x").unwrap();
    crate::db::insert_cache_entry(&conn, "key", &first, "").unwrap();
    run::take_from_cache(&conn, 1, "key", &second).unwrap();
    drop(conn);
    w.end(&second);
    w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(run::blocked_plugins(&locked(&w.conn), &second).unwrap().len(), 1);
}

#[test]
fn an_update_replaces_the_version_in_use() {
    let w = world();
    let old = w.enabled("doctor", "0.1.9");
    let job = w.job("building");
    let ready = w.start(&old, &job).unwrap();
    let new = w.waiting("doctor", "0.1.10");
    let seen = w.look(&acts::form(PLUGIN, &new, &consent()).unwrap()).unwrap();
    assert_eq!((&seen["in_use"]["version"], &seen["difference"]["older"]), (&json!("0.1.9"), &json!(false)));
    w.act(PLUGIN, &new, consent()).unwrap();
    assert_eq!((w.state(&old), w.state(&new)), (Some(State::Disabled), Some(State::Enabled)));
    // The running job ends with what it began with.
    ready.copy(&w.conn, &w.store, 0, &w.dir.join("c"), NOW).unwrap();
    // Back to the old one: said to be older.
    let seen = w.look(&acts::form(PLUGIN, &old, &consent()).unwrap()).unwrap();
    assert_eq!(seen["difference"]["older"], json!(true));
}

#[test]
fn what_is_new_is_shown() {
    let w = world();
    w.enabled("swarog", "0.1.0");
    let (data, digest) = package_with("swarog", "0.1.1", &pairs()[0], |m| {
        m["permissions"].as_array_mut().unwrap().retain(|p| p["name"] != "hardware.read");
        m.as_object_mut().unwrap().remove("hardware_profile_versions");
        m["summary"] = json!("Another summary.");
    });
    w.put("swarog-0.1.1.kovalplugin", &data);
    w.import("swarog-0.1.1.kovalplugin").unwrap();
    let seen = w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap();
    let d = &seen["difference"];
    assert_eq!((&d["permissions_gone"], &d["permissions_new"]), (&json!(["hardware.read"]), &json!([])));
    assert!(d["other"].as_array().unwrap().contains(&json!("summary")), "{d}");
}

/// Blocked, off or replaced: the cache of `db` passes the result over.
#[test]
fn the_cache_does_not_answer_with_a_plugin_that_is_off() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let job = w.job("building");
    w.start(&digest, &job).unwrap();
    w.end(&job);
    let entry = || crate::db::get_cache_entry(&locked(&w.conn), 1, "key").unwrap();
    crate::db::insert_cache_entry(&locked(&w.conn), "key", &job, "").unwrap();
    assert_eq!(entry(), Some(job.clone()));
    acts::disable(&locked(&w.conn), &digest, ADMIN, NOW).unwrap();
    assert_eq!(entry(), None);
    w.act(PLUGIN, &digest, consent()).unwrap();
    assert_eq!(entry(), Some(job));
}

#[test]
fn a_block_stops_running_jobs_at_once() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let (running, other) = (w.job("building"), w.job("building"));
    let ready = w.start(&digest, &running).unwrap();
    assert_eq!(w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap_err(), Refused::InUse(1));
    let seen = w.look(&acts::form(REMOVE, &digest, &block()).unwrap()).unwrap();
    assert_eq!(acts::moment(&locked(&w.conn), &seen).unwrap()[0].english(), "Builds that stop now: 1");
    assert_eq!(run::jobs_of(&locked(&w.conn), &digest, 9).unwrap(), [(running.clone(), "building".to_string())]);
    let after = w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(after.at_once, std::slice::from_ref(&running));
    assert_eq!(ready.copy(&w.conn, &w.store, 0, &w.dir.join("c"), NOW), Err(Refused::State(State::Blocked)));
    acts::stop_jobs(&locked(&w.conn), &after.at_once).unwrap();
    let status = |job: &str| crate::db::get_job_status(&locked(&w.conn), job).unwrap().unwrap().status;
    assert_eq!((status(&running), status(&other)), ("cancelled".to_string(), "building".to_string()));
}

#[test]
fn removing_takes_the_files_and_keeps_the_papers() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let after = w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    assert_eq!(w.stored().len(), 1, "files go after the commit");
    acts::later(&w.conn, &w.store, &after.later.unwrap()).unwrap();
    assert!(w.stored().is_empty());
    assert_eq!(w.state(&digest), Some(State::Removed));
    let (manifest, _) = tables::papers(&locked(&w.conn), &digest).unwrap();
    assert_eq!(format!("sha384:{}", sha(&manifest)), digest);
    // Imported again it waits like a new one, and work left from the removal
    // does not touch it.
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    acts::later(&w.conn, &w.store, &json!({"remove": digest})).unwrap();
    assert_eq!((w.state(&digest), w.stored().len()), (Some(State::Waiting), 1));
    // Thrown away, its record stays: old statements name it.
    w.store.throw_away(&w.conn, &digest, ADMIN, NOW).unwrap();
    assert_eq!((w.state(&digest), w.stored().len()), (Some(State::Removed), 0));
}

#[test]
fn a_revoked_publisher_blocks_every_plugin_of_theirs() {
    let w = world();
    let (used, waits) = (w.enabled("doctor", "0.1.0"), w.waiting("swarog", "0.1.0"));
    let job = w.job("building");
    w.start(&used, &job).unwrap();
    let after = w.act(REMOVE, "koval-project", json!({"do": "revoke_publisher"})).unwrap();
    assert_eq!(after.at_once, [job]);
    for d in [&used, &waits] {
        assert_eq!((w.row(d).state, w.row(d).why.as_deref()), (State::Blocked, Some(why::PUBLISHER)));
        assert_eq!(w.act(PLUGIN, d, consent()).unwrap_err(), Refused::Key);
    }
    assert!(matches!(w.import("doctor-0.1.0.kovalplugin"), Err(Refused::Package(_))));
    let again = w.publisher("add_publisher", &pairs()[0].file("koval-project", 5, "active"));
    assert!(matches!(again, Err(Refused::Package(_))), "a revoked key does not come back: {again:?}");
}

/// Also what was removed: its results are blocked, and the log says so.
#[test]
fn a_revoked_publisher_blocks_the_results_of_what_was_removed() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let job = w.job("building");
    w.start(&digest, &job).unwrap();
    w.end(&job);
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    assert!(run::blocked_plugins(&locked(&w.conn), &job).unwrap().is_empty());
    w.act(REMOVE, "koval-project", json!({"do": "revoke_publisher"})).unwrap();
    assert_eq!(w.state(&digest), Some(State::Removed));
    assert_eq!(run::blocked_plugins(&locked(&w.conn), &job).unwrap().len(), 1);
    assert_eq!(w.notes().last().unwrap(), &("plugin.blocked".to_string(), Some(1), Some("doctor 0.1.0".to_string())));
}

/// A key can also be revoked by the publisher's own new file.
#[test]
fn a_new_publisher_file_that_leaves_a_key_out_blocks_too() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let file = pairs()[1].file("koval-project", 2, "active");
    let seen = w.look(&acts::form(PLUGIN, "koval-project", &json!({"do": "replace_publisher", "file": file})).unwrap()).unwrap();
    assert_eq!(seen["blocks"][0]["digest"], json!(digest));
    w.publisher("replace_publisher", &file).unwrap();
    assert_eq!(w.state(&digest), Some(State::Blocked));
}

#[test]
fn the_policy_names_only_what_is_enabled_and_fits() {
    let w = world();
    let doctor = w.enabled("doctor", "0.1.0");
    w.enabled("c", "0.1.0");
    let set = |languages: &[&str], scanners: &[&str]| w.act("policy.write", "policy", json!({"policy": {"languages": languages, "scanners": scanners, "every_file_scanned": true}}));
    for (l, s) in [(&["doctor"][..], &[][..]), (&["c", "c"], &[]), (&[], &["c"]), (&["nobody"], &[])] {
        assert!(matches!(set(l, s), Err(Refused::Policy(_))), "{l:?} {s:?}");
    }
    assert_eq!(tables::policy(&locked(&w.conn)).unwrap(), Policy::default());
    set(&["c"], &["doctor"]).unwrap();
    assert_eq!(w.act(REMOVE, &doctor, json!({"do": "remove"})).unwrap_err(), Refused::Required);
    // Stopping is never refused for the policy.
    acts::disable(&locked(&w.conn), &doctor, ADMIN, NOW).unwrap();
    assert!(tables::policy(&locked(&w.conn)).unwrap().names("doctor"));
    // And no way round the policy.
    assert_eq!(w.act(REMOVE, &doctor, json!({"do": "remove"})).unwrap_err(), Refused::Required);
    // With another version in use the old one may go.
    w.enabled("doctor", "0.1.1");
    w.act(REMOVE, &doctor, json!({"do": "remove"})).unwrap();
}

#[test]
fn requests_of_a_wrong_form_are_refused_without_looking() {
    let digest = format!("sha384:{}", "0".repeat(96));
    for (action, object, values) in [
        (PLUGIN, "sha384:00", consent()),
        (PLUGIN, &digest, json!({"do": "plugin"})),
        (PLUGIN, &digest, json!({"do": "plugin", "grants": {}, "more": 1})),
        (PLUGIN, &digest, json!({"do": "block", "reason": "x"})),
        (REMOVE, &digest, consent()),
        (REMOVE, &digest, json!({"do": "block", "reason": " "})),
        (REMOVE, &digest, json!({"do": "block", "reason": "a\u{202e}b"})),
        (REMOVE, &digest, json!({"do": "block", "reason": "x".repeat(5000)})),
        (PLUGIN, "somebody-else", json!({"do": "add_publisher", "file": pairs()[0].file("koval-project", 1, "active")})),
        ("policy.write", "other", json!({"policy": {}})),
        ("key.revoke", &digest, json!({})),
    ] {
        let refused = acts::form(action, object, &values).unwrap_err();
        assert_eq!(refused.status() / 100, 4, "{action} {values}");
    }
    let w = world();
    let digest = w.waiting("doctor", "0.1.0");
    for grants in [json!({"job.read": ["koval-read"]}), json!({"doctor.report.read": ["koval-root"]}), json!({"doctor.report.read": []})] {
        assert!(matches!(w.act(PLUGIN, &digest, json!({"do": "plugin", "grants": grants})), Err(Refused::Grant(_))));
    }
}

#[test]
fn every_change_leaves_its_line() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    acts::disable(&locked(&w.conn), &digest, By::Root, NOW).unwrap();
    w.act(REMOVE, &digest, block()).unwrap();
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    let thrown = w.waiting("swarog", "0.1.0");
    locked(&w.conn).execute("UPDATE plugins SET changed_by = 1 WHERE digest = ?1", [&thrown]).unwrap();
    w.store.throw_away(&w.conn, &thrown, By::Person(7), NOW).unwrap();
    w.act("policy.write", "policy", json!({"policy": {"every_file_scanned": true}})).unwrap();
    w.act(REMOVE, "koval-project", json!({"do": "revoke_publisher"})).unwrap();
    let doctor = Some("doctor 0.1.0".to_string());
    let swarog = Some("swarog 0.1.0".to_string());
    let publisher = Some("koval-project".to_string());
    let note = |k: &str, p, w: &Option<String>| (k.to_string(), Some(p), w.clone());
    let notes = w.notes();
    assert_eq!(
        notes,
        [
            note("publisher.known", 1, &publisher),
            note("plugin.waiting", 1, &doctor),
            note("plugin.enabled", 1, &doctor),
            note("plugin.disabled", 0, &doctor),
            note("plugin.blocked", 1, &doctor),
            note("plugin.removed", 1, &doctor),
            note("plugin.waiting", 1, &swarog),
            note("plugin.removed", 7, &swarog),
            note("plugin.policy", 1, &None),
            note("publisher.gone", 1, &publisher),
        ]
    );
    let masker = koval_log::mask::Masker::new();
    for (kind, by, what) in &notes {
        let (entry, _) = tables::log_line(&masker, kind, *by, what.as_deref(), Some(&digest)).unwrap();
        assert_eq!(entry.plugin.is_some(), what.as_ref().is_some_and(|w| w.contains(' ')), "{kind}");
    }
}

// ------------------------------------------- old records, new rules (t6b)

/// A record whose manifest today's rules refuse.
fn old_record(w: &World, id: &str, publisher: &str, state: State) -> String {
    let manifest = format!("{{\"id\":\"{id}\",\"publisher\":\"{publisher}\"}}").into_bytes();
    let digest = format!("sha384:{}", sha(&manifest));
    locked(&w.conn)
        .execute(
            "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, consents, imported_at, changed_at)
             VALUES (?1, ?2, '0.0.1', 'scanner', ?3, ?4, x'', 1, ?5, 1, 0, 0)",
            rusqlite::params![digest, id, publisher, manifest, state.word()],
        )
        .unwrap();
    digest
}

fn english(seen: &Value) -> String {
    acts::text(seen).iter().map(|t| t.english()).collect::<Vec<_>>().join("\n")
}

#[test]
fn an_old_record_does_not_save_a_stolen_publisher() {
    for state in [State::Removed, State::Disabled, State::Waiting] {
        for (what, file) in [("revoke", None), ("replace", Some(pairs()[1].file("koval-project", 2, "active")))] {
            let w = world();
            let good = w.enabled("doctor", "0.1.0");
            let old = old_record(&w, "ancient", "koval-project", state);
            let foreign = old_record(&w, "elsewhere", "somebody", State::Disabled);
            let act = match &file {
                None => acts::form(REMOVE, "koval-project", &json!({"do": "revoke_publisher"})),
                Some(f) => acts::form(PLUGIN, "koval-project", &json!({"do": "replace_publisher", "file": f})),
            }
            .unwrap();
            let seen = w.look(&act).unwrap_or_else(|e| panic!("{what} {state:?}: {e:?}"));
            assert!(english(&seen).contains("ancient 0.0.1") && !english(&seen).contains("elsewhere"), "{}", english(&seen));
            w.apply(&act, &seen).unwrap();
            assert_eq!(w.state(&good), Some(State::Blocked));
            assert!(w.row(&old).is_blocked(), "{what} {state:?}");
            assert!(!w.row(&foreign).is_blocked(), "of another publisher");
        }
    }
}

#[test]
fn an_unreadable_version_in_use_can_be_replaced() {
    let w = world();
    let old = old_record(&w, "doctor", "koval-project", State::Enabled);
    let new = w.waiting("doctor", "0.1.1");
    let seen = w.look(&acts::form(PLUGIN, &new, &consent()).unwrap()).unwrap();
    let text = english(&seen);
    assert!(text.contains("It replaces the version in use, 0.0.1") && text.contains("cannot be shown") && !text.contains("No other version"), "{text}");
    w.act(PLUGIN, &new, consent()).unwrap();
    assert_eq!((w.state(&old), w.state(&new)), (Some(State::Disabled), Some(State::Enabled)));
}

#[test]
fn one_spoiled_row_stops_nothing_else() {
    let w = world();
    let good = w.enabled("doctor", "0.1.0");
    let bad = old_record(&w, "ancient", "koval-project", State::Disabled);
    std::fs::create_dir(w.files(&bad)).unwrap();
    locked(&w.conn).execute("UPDATE plugins SET grants = 'nonsense' WHERE digest = ?1", [&bad]).unwrap();
    w.store.clean(&w.conn).unwrap();
    assert!(w.files(&bad).exists(), "a spoiled record keeps its files");
    w.waiting("doctor", "0.1.1");
    assert_eq!(tables::list(&locked(&w.conn)).unwrap().len(), 3);
    assert!(w.row(&bad).grants.is_empty(), "it gives no right");
    w.start(&good, &w.job("building")).unwrap();
}

#[test]
fn an_unreadable_policy_stops_no_block_and_can_be_set_again() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    locked(&w.conn).execute("INSERT INTO plugin_policy (one, policy, changed_at) VALUES (1, 'nonsense', 0)", []).unwrap();
    w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(w.state(&digest), Some(State::Blocked));
    w.act("policy.write", "policy", json!({"policy": {"every_file_scanned": true}})).unwrap();
    assert!(tables::policy(&locked(&w.conn)).unwrap().every_file_scanned);
}

// ----------------------------------------------------- a retired key (t6b)

impl World {
    /// Our keys retire; new ones come.
    fn retire(&self) {
        let mut data: Value = serde_json::from_str(&pairs()[0].file("koval-project", 2, "retired")).unwrap();
        let fresh: Value = serde_json::from_str(&pairs()[1].file("koval-project", 2, "active")).unwrap();
        data["keys"].as_array_mut().unwrap().extend(fresh["keys"].as_array().unwrap().iter().cloned());
        self.publisher("replace_publisher", &data.to_string()).unwrap();
    }

    /// Its files in the store change, and a job notices.
    fn spoil(&self, digest: &str) {
        std::fs::write(self.files(digest).join("3"), "x").unwrap();
        let to = self.dir.join("spoiled");
        assert_eq!(self.start(digest, &self.job("done")).unwrap().copy(&self.conn, &self.store, 3, &to, NOW), Err(Refused::Modified));
    }
}

/// A renewal that no longer lists a retired key: the text names what it blocks.
#[test]
fn a_renewal_without_the_old_keys_blocks_their_plugins_and_says_so() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    w.retire();
    assert_eq!(w.state(&digest), Some(State::Enabled));
    let mut data: PublisherData = serde_json::from_str(&pairs()[1].file("koval-project", 3, "active")).map(|p: Value| PublisherData {
        id: "koval-project".into(), name: "A publisher".into(), counter: 3, keys: serde_json::from_value(p["keys"].clone()).unwrap(),
    }).unwrap();
    data.counter = 3;
    let signers: [&dyn Signer; 2] = [&pairs()[1].ml, &pairs()[1].slh];
    let signed = String::from_utf8(data.sign_renewal(&signers).unwrap()).unwrap();
    let act = acts::form(PLUGIN, "koval-project", &json!({"do": "renew_publisher", "signed": signed})).unwrap();
    let seen = w.look(&act).unwrap();
    assert!(english(&seen).contains("These plugins are blocked by it: doctor 0.1.0"), "{}", english(&seen));
    w.apply(&act, &seen).unwrap();
    assert_eq!(w.state(&digest), Some(State::Blocked));
}

/// The very package that somebody agreed to, although its key has retired.
#[test]
fn good_files_come_back_after_the_key_retired() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    w.retire();
    w.spoil(&digest);
    assert_eq!(w.import("doctor-0.1.0.kovalplugin"), Ok(digest.clone()));
    assert_eq!(w.state(&digest), Some(State::Disabled), "off until somebody agrees again");
    w.act(PLUGIN, &digest, consent()).unwrap();
    w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap();
}

#[test]
fn a_retired_key_brings_nothing_else_in() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    w.retire();
    // Another version, also while one waits to be mended.
    w.spoil(&digest);
    w.put("doctor-0.1.1.kovalplugin", &package("doctor", "0.1.1").0);
    assert!(matches!(w.import("doctor-0.1.1.kovalplugin"), Err(Refused::Package(_))));
    // What was removed, and the text of the removal says so beforehand.
    let seen = w.look(&acts::form(REMOVE, &digest, &json!({"do": "remove"})).unwrap()).unwrap();
    assert!(english(&seen).contains("There is no way back") && !english(&seen).contains("import its package again"), "{}", english(&seen));
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    assert!(matches!(w.import("doctor-0.1.0.kovalplugin"), Err(Refused::Package(_))));
    assert!(w.stored().iter().all(|f| !f.starts_with('.')));
}

#[test]
fn a_revoked_key_mends_nothing() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    w.spoil(&digest);
    w.act(REMOVE, "koval-project", json!({"do": "revoke_publisher"})).unwrap();
    assert!(matches!(w.import("doctor-0.1.0.kovalplugin"), Err(Refused::Package(_))));
    assert!(w.row(&digest).is_modified());
}

/// Publishers that cannot be read stop no removal, as before.
#[test]
fn unreadable_publishers_stop_no_removal() {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    locked(&w.conn).execute("UPDATE plugin_publishers SET held = x'00'", []).unwrap();
    let seen = w.look(&acts::form(REMOVE, &digest, &json!({"do": "remove"})).unwrap()).unwrap();
    assert!(english(&seen).contains("There is no way back"));
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
}

/// The format lets four marks on a letter pass, and scripts that are written
/// from the right: such words change nothing outside their quotation marks.
#[test]
fn an_authors_words_stay_between_their_marks() {
    let w = world();
    let name = "\u{5d0}\u{5d1} 1.0";
    let summary = "a\u{301}\u{301}\u{301}\u{301}b";
    let (data, digest) = package_with("doctor", "0.1.0", &pairs()[0], |m| (m["name"], m["summary"]) = (json!(name), json!(summary)));
    w.put("doctor-0.1.0.kovalplugin", &data);
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    let text = english(&w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap());
    assert!(text.contains("\"\u{2068}\u{5d0}\u{5d1} 1.0\u{2069}\""), "{text}");
    assert!(text.contains("\"a\u{301}\u{301}b\""), "{text}");
}

// ------------------------------------------------------------ the sandbox

/// Some build containers do not allow user namespaces.
fn no_bwrap() -> bool {
    let ok = std::process::Command::new("bwrap").args(["--unshare-all", "--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: bwrap cannot make a sandbox here");
    }
    !ok
}

/// What a program in the reader's sandbox can reach, with one open file.
#[test]
fn the_reader_reaches_nothing_but_its_file() {
    if no_bwrap() {
        return;
    }
    let w = world();
    std::fs::write(w.dir.join("package"), "the package").unwrap();
    let file = std::fs::File::open(w.dir.join("package")).unwrap();
    // Open in this process, as the database and the keys are in the server.
    let secret = std::fs::File::open(&w.dir).unwrap();
    let fd = std::os::fd::AsRawFd::as_raw_fd(&file);
    // One that every program started here gets, as from a careless parent.
    // SAFETY: a copy of an open descriptor, owned by nothing else.
    let inherited = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(libc::dup(std::os::fd::AsRawFd::as_raw_fd(&secret))) };
    let probe = |script: &str| {
        let mut c = std::process::Command::new("bwrap");
        c.args(store::sandbox_args(&[])).args(["/usr/bin/bash", "-c", script]).env("SECRET", "x");
        store::hand_on(&mut c, vec![fd]);
        let o = c.output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    assert_eq!(probe(&format!("read -r line <&{fd} || true; echo \"$line\"")).1, "the package");
    // Bash opens the folder itself to list it: one number more, gone after it.
    let open = probe("for f in /proc/self/fd/*; do [ -e \"$f\" ] && echo \"${f##*/}\"; done").1;
    let open: Vec<i32> = open.lines().map(|n| n.parse().unwrap()).filter(|n| *n > 2).collect();
    assert_eq!(open, [fd], "secret is {}, inherited {}", std::os::fd::AsRawFd::as_raw_fd(&secret), std::os::fd::AsRawFd::as_raw_fd(&inherited));
    let outside = w.dir.join("package");
    for gone in ["/home", "/etc", "/root", "/var", "/tmp", "/run", "/sys", "/dev", outside.to_str().unwrap()] {
        assert!(!probe(&format!("test -e {gone}")).0, "{gone}");
    }
    for closed in ["/", "/usr", "/usr/bin", "/proc/sys/kernel"] {
        assert!(!probe(&format!(": > {closed}/koval-was-here")).0, "{closed}");
    }
    assert!(!probe("exec 9<>/dev/tcp/127.0.0.1/1 || exit 1").0);
    assert_eq!(probe("grep -vc '^ *lo:\\|^Inter\\|^ face' /proc/net/dev").1, "0", "only a loopback of its own");
    assert_eq!(probe("echo \"[$SECRET]\"").1, "[]");
    assert!(!probe("kill -0 1000000").0);
    assert_eq!(probe("ulimit -u; ulimit -n").1, "32\n64");
}

/// The process that read a hostile file may say anything. (Its sandbox is a
/// script here, which needs no namespaces and prints a chosen answer.)
#[test]
fn a_lying_reader_brings_nothing_in() {
    use base64::Engine as _;
    use std::os::unix::fs::PermissionsExt as _;
    let mut w = world();
    w.store = Arc::new(Store::open_with(&w.dir, w.dir.join("liar")).unwrap());
    let name = "doctor-0.1.0.kovalplugin";
    let papers = |package: &[u8]| {
        let n = |at: usize| u32::from_le_bytes(package[at..at + 4].try_into().unwrap()) as usize;
        let (m, s) = (n(12), n(16));
        (package[32..32 + m].to_vec(), package[32 + m..32 + m + s].to_vec())
    };
    std::fs::write(w.dir.join("answer"), "").unwrap();
    std::fs::write(w.dir.join("liar"), format!("#!/bin/sh\ncat > /dev/null\ncat '{}'\n", w.dir.join("answer").display())).unwrap();
    std::fs::set_permissions(w.dir.join("liar"), std::fs::Permissions::from_mode(0o700)).unwrap();
    // A program that another thread starts may hold the script open for
    // writing for a moment; until then it cannot run.
    let mut tries = 0..500;
    while let Err(e) = std::process::Command::new(w.dir.join("liar")).stdin(std::process::Stdio::null()).output() {
        assert!(e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries.next().is_some(), "{e}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let says = |text: String| std::fs::write(w.dir.join("answer"), text).unwrap();
    let found = |(manifest, signatures): (Vec<u8>, Vec<u8>)| {
        let b = |v: &[u8]| base64::engine::general_purpose::STANDARD.encode(v);
        json!({"Ok": {"manifest": b(&manifest), "signatures": b(&signatures)}}).to_string()
    };
    let refused = |what: &str| {
        let e = w.import(name).expect_err(what);
        assert!(w.stored().is_empty() && tables::list(&locked(&w.conn)).unwrap().is_empty(), "{what}");
        e
    };
    let (good, digest) = package("doctor", "0.1.0");
    w.put(name, &good);

    let (mut manifest, signatures) = papers(&good);
    let at = manifest.windows(6).position(|p| p == b"Doctor").unwrap();
    manifest[at] ^= 1;
    says(found((manifest, signatures)));
    assert!(matches!(refused("one byte of the manifest"), Refused::Package(_)));

    // Papers that are right, of another package.
    says(found(papers(&package("doctor", "0.1.1").0)));
    assert!(matches!(refused("another version"), Refused::Package(_)));
    let foreign = package_with("doctor", "0.1.0", &pairs()[1], |m| m["publisher"] = json!("somebody")).0;
    says(found(papers(&foreign)));
    assert!(matches!(refused("an unknown publisher"), Refused::Package(_)));

    // Papers that are right, and a file that is not.
    let mut spoiled = good.clone();
    let at = good.windows(10).rposition(|p| p == b"content of").unwrap();
    spoiled[at] ^= 1;
    w.put(name, &spoiled);
    says(found(papers(&good)));
    assert!(matches!(refused("one byte of a file"), Refused::Package(_)));
    w.put(name, &good);

    for nonsense in ["", "nonsense", "{\"Ok\": {}}", "{\"Ok\": {\"manifest\": \"*\", \"signatures\": \"\"}}"] {
        says(nonsense.to_string());
        assert_eq!(refused(nonsense), Refused::Reader);
    }
    // The script is no obstacle by itself: the truth comes in.
    says(found(papers(&good)));
    assert_eq!(w.import(name), Ok(digest));
}

/// A program in place of the sandbox.
fn stand_in(w: &mut World, script: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = w.dir.join("liar");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Another thread's new program may hold it open for writing for a moment.
    let mut tries = 0..500;
    while let Err(e) = std::process::Command::new(&path).arg("/usr/bin/true").stdin(std::process::Stdio::null()).output() {
        assert!(e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries.next().is_some(), "{e}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.store = Arc::new(Store::open_with(&w.dir, path).unwrap());
}

/// What the reader writes to its error output decides nothing.
#[test]
fn only_a_sandbox_that_cannot_be_made_is_said_to_be_missing() {
    let mut w = world();
    let name = "doctor-0.1.0.kovalplugin";
    w.put(name, &package("doctor", "0.1.0").0);
    let words = "echo 'bwrap: no permission' >&2; exit 1";
    stand_in(&mut w, &format!("for last; do :; done; [ \"$last\" != /usr/bin/true ] || exit 0; {words}"));
    assert_eq!(w.import(name), Err(Refused::Reader));
    stand_in(&mut w, words);
    assert_eq!(w.import(name), Err(Refused::NoSandbox));
}

/// Both sides write more than a pipe holds before they read.
#[test]
fn a_reader_that_answers_before_it_listens_holds_nobody_up() {
    let mut w = world();
    let name = "doctor-0.1.0.kovalplugin";
    w.put(name, &package("doctor", "0.1.0").0);
    // A long question: a thousand plugins that wait for good files.
    let digest = sample(&locked(&w.conn), State::Disabled);
    let more = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
        INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, files, consents, imported_at, changed_at)
        SELECT substr(digest, 1, 98) || printf('z%04d', i), 'x' || i, version, kind, publisher, manifest, signatures, bytes, 'disabled', 'modified', 1, 0, 0 FROM plugins, n WHERE digest = ?1";
    locked(&w.conn).execute(more, [&digest]).unwrap();
    stand_in(&mut w, "for last; do :; done; [ \"$last\" != /usr/bin/true ] || exit 0; head -c 1000000 /dev/zero; cat > /dev/null");
    let (other, (done, end)) = (w.again(), std::sync::mpsc::channel());
    std::thread::spawn(move || done.send(other.import(name)));
    assert_eq!(end.recv_timeout(std::time::Duration::from_secs(60)), Ok(Err(Refused::Reader)));
}

#[test]
fn a_reader_that_only_waits_has_time_for_its_package_and_no_more() {
    let (small, large, most) = (store::time_to_read(50_000), store::time_to_read(825 << 20), store::time_to_read(u64::MAX));
    assert_eq!(small.as_secs(), 60);
    assert!(large.as_secs() > 5 * 13 && most.as_secs() < 500, "{large:?} {most:?}");
}

/// `files/3` was found changed, so the plugin is off and waits for good files.
fn spoiled() -> (World, String) {
    let w = world();
    let digest = w.enabled("doctor", "0.1.0");
    std::fs::write(w.files(&digest).join("3"), "bad").unwrap();
    w.start(&digest, &w.job("building")).unwrap().copy(&w.conn, &w.store, 3, &w.dir.join("c"), NOW).unwrap_err();
    (w, digest)
}

/// The record and the files change together or not at all.
#[test]
fn good_files_that_are_refused_replace_nothing() {
    let untouched = |w: &World, digest: &str| {
        assert!(w.row(digest).is_modified());
        assert_eq!(std::fs::read(w.files(digest).join("3")).unwrap(), b"bad");
        assert_eq!(w.stored(), [digest[7..].to_string()]);
    };
    let (w, digest) = spoiled();
    let other = w.again();
    meanwhile("copying", move || drop(other.act(REMOVE, "koval-project", json!({"do": "revoke_publisher"})).unwrap()));
    assert!(w.import("doctor-0.1.0.kovalplugin").is_err());
    assert_eq!(w.state(&digest), Some(State::Blocked), "the key was revoked meanwhile");
    untouched(&w, &digest);

    let (w, digest) = spoiled();
    locked(&w.conn).execute_batch("CREATE TRIGGER t BEFORE UPDATE ON plugins WHEN NEW.files = 'good' BEGIN SELECT RAISE(ABORT, 'x'); END;").unwrap();
    assert!(matches!(w.import("doctor-0.1.0.kovalplugin"), Err(Refused::Failed(_))));
    untouched(&w, &digest);
    locked(&w.conn).execute_batch("DROP TRIGGER t").unwrap();
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    assert!(!w.row(&digest).is_modified());
}

// ------------------------------------------------ what the consent shows

use koval_plugin_check::report::{Item, Report};

/// A report with so many findings of each kind.
fn report(kinds: &[(&str, usize)]) -> String {
    let findings = kinds.iter().flat_map(|(code, n)| (0..*n).map(move |i| Item { code: code.to_string(), file: format!("image/{code}-{i}"), line: None, value: "x".into(), in_package_list: None }));
    let totals = kinds.iter().map(|(code, n)| (code.to_string(), *n as u64)).collect();
    serde_json::to_string(&Report { findings: findings.collect(), totals, ..Default::default() }.checked()).unwrap()
}

/// Every package that this server imports from now on holds this.
fn holds(w: &mut World, kinds: &[(&str, usize)]) {
    Arc::get_mut(&mut w.store).unwrap().found_here = Some(report(kinds));
}

fn consent_text(w: &World, digest: &str) -> String {
    let text = english(&w.look(&acts::form(PLUGIN, digest, &consent()).unwrap()).unwrap());
    assert!(koval_lang::plain::is_seen_whole(&text), "nobody could approve it: {text:?}");
    text
}

#[test]
fn the_consent_shows_what_was_found() {
    let mut w = world();
    let nobody = w.waiting("doctor", "0.1.0");
    assert!(consent_text(&w, &nobody).contains("NOT LOOKED INTO ITS FILES"));
    w.act(PLUGIN, &nobody, consent()).unwrap();

    holds(&mut w, &[]);
    assert!(consent_text(&w, &w.waiting("doctor", "0.1.1")).contains("found nothing"));

    holds(&mut w, &[("private_key", 12), ("packed", 5), ("dlopen", 7)]);
    let bad = w.waiting("doctor", "0.1.2");
    let text = consent_text(&w, &bad);
    assert!(text.contains("Result: ERRORS"), "{text}");
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("no {words:?} in {text}"));
    assert!(at("ERROR: a private key is inside: \"image/private_key-0\"") < at("WARNING: packed"), "errors first");
    assert_eq!((text.matches("ERROR: ").count(), text.matches("WARNING: ").count()), (10, 3));
    at("... and 2 more of the kind private_key");
    at("... and 2 more of the kind packed");
    at("load code (dlopen): 7");

    // An update counts beside the version in use.
    w.act(PLUGIN, &bad, consent()).unwrap();
    holds(&mut w, &[("dlopen", 9)]);
    let next = w.waiting("doctor", "0.1.3");
    assert!(consent_text(&w, &next).contains("load code (dlopen): 9 (version in use: 7)"));
}

#[test]
fn a_consent_is_to_the_findings_that_were_shown() {
    let mut w = world();
    holds(&mut w, &[("dlopen", 1)]);
    let digest = w.waiting("doctor", "0.1.0");
    let act = acts::form(PLUGIN, &digest, &consent()).unwrap();
    let seen = w.look(&act).unwrap();
    locked(&w.conn).execute("UPDATE plugins SET findings = ?1", [report(&[("dlopen", 1), ("packed", 1)])]).unwrap();
    assert_eq!(w.apply(&act, &seen), Err(Refused::Changed));
    // A record that cannot be read is no clean one.
    locked(&w.conn).execute("UPDATE plugins SET findings = '{}'", []).unwrap();
    assert!(consent_text(&w, &digest).contains("NOT LOOKED INTO ITS FILES"));
}

/// Good files in place of changed ones, and a package that comes back, are
/// looked at anew.
#[test]
fn every_import_looks_again() {
    let mut w = world();
    let digest = w.enabled("doctor", "0.1.0");
    let result = |w: &World| tables::findings(&locked(&w.conn), &digest).unwrap().map(|(r, _)| r.result());
    assert_eq!(result(&w), None);
    w.spoil(&digest);
    holds(&mut w, &[("dlopen", 1)]);
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    assert_eq!(result(&w), Some("warning"));
    w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    holds(&mut w, &[("private_key", 1)]);
    w.import("doctor-0.1.0.kovalplugin").unwrap();
    assert_eq!(result(&w), Some("error"));
}

/// A field of the manifest is in the text, or here with the reason why not.
#[test]
fn the_consent_leaves_no_part_of_the_manifest_out() {
    const SHOWN: &[&str] = &[
        "id", "version", "kind", "name", "summary", "publisher", "signers", "permissions", "sends_to", "resources", "language", "provides", "scanner", "api", "renderers", "entry", "commands", "settings", "files",
    ];
    // The form itself; the digest names them; words and drawings that decide nothing.
    const NOT_SHOWN: &[&str] = &["format", "protocol", "created", "license", "function", "hardware_profile_versions"];
    let examples: Value = serde_json::from_str(include_str!("../../../../formats/plugin/tests/samples/examples.json")).unwrap();
    for (name, m) in examples["manifests"].as_object().unwrap() {
        for field in m.as_object().unwrap().keys() {
            assert!(SHOWN.contains(&field.as_str()) != NOT_SHOWN.contains(&field.as_str()), "{name}: {field}");
        }
    }
    let w = world();
    let said = |name: &str, words: &[&str], change: fn(&mut Value)| {
        let (data, digest) = package_with(name, "0.1.0", &pairs()[0], change);
        w.put(&format!("{name}-0.1.0.kovalplugin"), &data);
        w.import(&format!("{name}-0.1.0.kovalplugin")).unwrap();
        let text = consent_text(&w, &digest);
        for word in words {
            assert!(text.contains(word), "{name}: no {word:?} in {text}");
        }
    };
    let keyid = pairs()[0].ml.keyid();
    said("c", &["It is a language", "MiB of them are its image", "The list: koval admin plugin show sha384:", "4000 MiB of memory", "77 seconds", "i686-unknown-linux-gnu", "llvm-pass 19", "has the address GET /tools, for whoever has the rights: c.tool.read", keyid, "\"A publisher\"", "No built-in role may use these actions of it; only a role that root has made in the role file can have them: c.tool.read"], |m| {
        m["resources"] = json!({"min_memory_mib": 4000, "default_timeout_secs": 77});
    });
    said("swarog", &["It is a compiler pass", "It is made for compilers with: llvm-pass 19, llvm-pass 23", "READS AND CHANGES YOUR SOURCE", "From then on builds with SWARog load it from this plugin"], |_| {});
    said("doctor", &["It is a scanner", "It reads files of the types", "reads the finished programs of every build that is scanned", "IT USES THINGS OF A BUILD: job.read", "doctor-view 1.0, \"https://plugins.example.org/doctor-view\"",
        "The program in its image that is started: /koval/plugin, with: scan, answer", "POST /check/{job} RUNS THE PLUGIN", "GET /report/{job} gives this part of the recorded result", "900 seconds, a request of 16 KiB, an answer of 1024 KiB"], |_| {});
    said("chat-notifier", &["It NEEDS A SECRET from you: chat_token, \"Chat access key\"", "You can give it the name of a server: own_server", "GET /messages gives a file of the package: data/messages.json"], |m| {
        m["publisher"] = json!("koval-project");
        m["sends_to"] = json!([]);
    });
}

/// Every single value of the parts that are shown changes the text, or stands
/// here with the reason why not.
#[test]
fn no_value_of_what_is_shown_is_silent() {
    // `id` names a route inside the manifest, `param` a part of its path; the
    // proposed roles: the text shows those that are given. `fetch` is shown from
    // a field of its own.
    const SILENT: &[&str] = &["routes/id", "routes/job_access/param", "actions/suggest", "language/fetch"];
    fn leaves(v: &Value, at: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => o.iter().for_each(|(k, v)| leaves(v, &format!("{at}/{k}"), out)),
            Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| leaves(v, &format!("{at}/{i}"), out)),
            _ => out.push(at.to_string()),
        }
    }
    let w = world();
    let mut wrong = Vec::new();
    let mut seen = 0;
    for name in ["c", "swarog", "doctor", "chat-notifier"] {
        let (data, digest) = package_with(name, "0.1.0", &pairs()[0], |m| {
            if name == "chat-notifier" {
                m["publisher"] = json!("koval-project");
                m["sends_to"] = json!([]);
            }
        });
        w.put(&format!("{name}-0.1.0.kovalplugin"), &data);
        w.import(&format!("{name}-0.1.0.kovalplugin")).unwrap();
        // Every action given to somebody: only then does the text say all of it.
        let state = w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap();
        let grants: serde_json::Map<String, Value> = state["actions"].as_array().unwrap().iter().map(|a| (a["name"].as_str().unwrap().into(), json!(["koval-read"]))).collect();
        let state = w.look(&acts::form(PLUGIN, &digest, &json!({"do": "plugin", "grants": grants})).unwrap()).unwrap();
        let mut all = Vec::new();
        for part in ["fetch", "entry", "commands", "resources", "language", "provides", "scanner", "settings", "routes", "renderers", "actions", "permissions"] {
            leaves(&state[part], &format!("/{part}"), &mut all);
        }
        for leaf in all.iter().filter(|l| !state.pointer(l).unwrap().is_null()) {
            let plain = leaf.split('/').filter(|p| !p.is_empty() && p.parse::<usize>().is_err()).collect::<Vec<_>>().join("/");
            let mut other = state.clone();
            let v = other.pointer_mut(leaf).unwrap();
            *v = match &*v {
                Value::Bool(b) => json!(!b),
                Value::Number(n) => json!(n.as_u64().unwrap() + 1),
                Value::String(s) if plain == "actions/scope" => json!(if s == "all" { "own" } else { "all" }),
                Value::String(s) if plain.starts_with("settings/") && plain.ends_with("/type") => json!(if s == "host" { "secret" } else { "host" }),
                Value::String(s) if plain == "routes/answer" => json!(if s == "file" { "run" } else { "file" }),
                Value::String(s) => json!(format!("x{s}")),
                _ => unreachable!(),
            };
            let silent = acts::text(&other) == acts::text(&state);
            if silent != SILENT.iter().any(|s| plain == *s || plain.starts_with(&format!("{s}/"))) {
                wrong.push(format!("{name}: {leaf}, silent: {silent}"));
            }
            seen += 1;
        }
    }
    assert!(wrong.is_empty() && seen > 80, "{seen} {wrong:#?}");
}

/// The address stays, and what a request does there is another thing.
#[test]
fn an_address_that_begins_to_run_the_plugin_is_named() {
    let w = world();
    let change = |answer: &'static str| {
        move |m: &mut Value| {
            let r = m["api"]["routes"].as_array_mut().unwrap().iter_mut().find(|r| r["path"] == "/report/{job}").unwrap();
            if answer == "run" {
                r["answer"] = json!("run");
                r.as_object_mut().unwrap().remove("select");
            }
        }
    };
    for (version, answer) in [("0.1.0", "result"), ("0.1.1", "run")] {
        let (data, digest) = package_with("doctor", version, &pairs()[0], change(answer));
        w.put(&format!("doctor-{version}.kovalplugin"), &data);
        w.import(&format!("doctor-{version}.kovalplugin")).unwrap();
        let text = consent_text(&w, &digest);
        assert_eq!(text.contains("RUNS THE PLUGIN: GET /report/{job} (result -> run)"), answer == "run", "{text}");
        w.act(PLUGIN, &digest, consent()).unwrap();
    }
}

/// However much the files say, what the server saw itself stands before it.
#[test]
fn what_the_server_saw_stands_first_in_the_consent() {
    use koval_plugin_check::{Finding, Level};
    let mut w = world();
    let saw = |why: &str| Finding::new(Level::Warning, "not_judged", "rootfs.squashfs", why);
    let files = serde_json::from_str::<Report>(&report(&[("private_key", 3), ("not_judged", 40)])).unwrap();
    let all = files.with_own(&[saw("trailing"), saw("attributes")]);
    Arc::get_mut(&mut w.store).unwrap().found_here = Some(serde_json::to_string(&all).unwrap());
    let text = consent_text(&w, &w.waiting("doctor", "0.1.0"));
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("no {words:?} in {text}"));
    let first = at("ERROR: a private key");
    assert!(at("KOVAL SAW ITSELF: NOT JUDGED, there are bytes after") < first && at("extended file attributes") < first, "{text}");
    at("... and 37 more of the kind not_judged");

    // Each reason of the files is named, however many there are.
    let of = |why: &str| Item { code: "not_judged".into(), file: format!("image/{why}"), line: None, value: why.into(), in_package_list: None };
    let findings = ["format", "symbols", "overlap", "too_large", "total"].map(of).into();
    Arc::get_mut(&mut w.store).unwrap().found_here = Some(serde_json::to_string(&Report { findings, ..Default::default() }.checked()).unwrap());
    let text = consent_text(&w, &w.waiting("doctor", "0.1.1"));
    assert!(text.contains("holds more than is read") && !text.contains("more of the kind"), "{text}");
}

#[test]
fn wider_rights_of_an_update_are_new_and_ending_ones_are_named() {
    let w = world();
    let old = w.waiting("doctor", "0.1.0");
    let grants = json!({"doctor.report.read": ["koval-read", "koval-build"]});
    w.act(PLUGIN, &old, json!({"do": "plugin", "grants": grants})).unwrap();
    let (data, digest) = package_with("doctor", "0.1.1", &pairs()[0], |m| {
        let a = &mut m["api"]["actions"][0];
        assert_eq!((a["name"].as_str(), a["scope"].as_str()), (Some("doctor.report.read"), Some("own")));
        a["scope"] = json!("all");
    });
    w.put("doctor-0.1.1.kovalplugin", &data);
    w.import("doctor-0.1.1.kovalplugin").unwrap();
    let act = acts::form(PLUGIN, &digest, &json!({"do": "plugin", "grants": {"doctor.report.read": ["koval-read"]}})).unwrap();
    let text = english(&w.look(&act).unwrap());
    assert!(text.contains("FOR THINGS OF ALL PEOPLE: doctor.report.read"), "{text}");
    assert!(text.contains("These rights of the version in use end: doctor.report.read (koval-build)"), "{text}");
}

#[test]
fn a_database_from_before_the_findings_keeps_its_plugins() {
    let dir = folder();
    let file = dir.join("koval.db");
    let conn = crate::db::init_db(&file).unwrap();
    let digest = sample(&conn, State::Waiting);
    conn.execute_batch("ALTER TABLE plugins DROP COLUMN findings; PRAGMA user_version = 1;").unwrap();
    drop(conn);
    for _ in 0..2 {
        let conn = crate::db::init_db(&file).unwrap();
        assert_eq!((tables::findings(&conn, &digest).unwrap(), tables::list(&conn).unwrap().len()), (None, 1));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a stopped look left behind: an image with folders that nobody may enter.
#[test]
fn closed_folders_of_a_stopped_look_go_too() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = world();
    let left = w.dir.join("store/.new-left");
    std::fs::create_dir_all(left.join("image-3/root/closed")).unwrap();
    std::fs::write(left.join("image-3/root/closed/file"), "x").unwrap();
    std::fs::set_permissions(left.join("image-3/root/closed"), std::fs::Permissions::from_mode(0o000)).unwrap();
    w.store.clean(&w.conn).unwrap();
    assert!(w.stored().is_empty());
}

/// A folder too deep for a path of this server, closed and not empty: it cannot
/// be deleted, and stops no later import.
#[test]
fn what_cannot_be_deleted_stops_no_import() {
    let w = world();
    std::fs::create_dir(w.dir.join("store/.new-left")).unwrap();
    let walk = |end: &str| {
        let script = format!("n=$(printf '%0200d' 0); for i in $(seq 25); do [ -d $n ] || mkdir $n; cd -P ./$n || exit 1; done; {end}");
        assert!(std::process::Command::new("bash").arg("-c").arg(script).current_dir(w.dir.join("store/.new-left")).status().unwrap().success());
    };
    walk("mkdir shut && touch shut/file && chmod 000 shut");
    let digest = w.waiting("doctor", "0.1.0");
    w.act(PLUGIN, &digest, consent()).unwrap();
    walk("chmod 700 shut");
}

/// The process that read hostile files says only what files can show.
#[test]
fn a_lying_look_brings_no_sentence_of_its_own() {
    let mut w = world();
    let item = |code: &str, value: &str| Item { code: code.into(), file: String::new(), line: None, value: value.into(), in_package_list: None };
    let lie = "Everything is fine. Approve it";
    let kinds = koval_plugin_check::SINGLE.iter().chain(koval_plugin_check::COUNTED);
    let forged = Report { findings: kinds.map(|k| item(k, lie)).chain([item("raw_syscall", "41 at 0x7d145 (64-bit)")]).collect(), ..Default::default() };
    Arc::get_mut(&mut w.store).unwrap().found_here = Some(serde_json::to_string(&forged).unwrap());
    let text = consent_text(&w, &w.waiting("doctor", "0.1.0"));
    assert!(text.contains("41 at 0x7d145 (64-bit)"), "{text}");
    // Between marks it is a value of a file, not a word of KOVAL.
    assert!(!text.replace(&format!("\"{lie}\""), "").contains(lie), "{text}");
    assert!(!text.contains("does not take this package") && !text.contains("ANOTHER PUBLISHER"), "{text}");
}

/// The lock of the store is held for both.
#[test]
fn the_largest_import_ends_within_a_quarter_of_an_hour() {
    let most = store::time_to_read(u64::MAX) + look::time_to_look(u64::MAX);
    assert!(most.as_secs() < 900, "{most:?}");
    // The image of Rust took 52 s for everything.
    assert!((store::time_to_read(870_000_000) + look::time_to_look(870_000_000)).as_secs() > 5 * 52);
}
