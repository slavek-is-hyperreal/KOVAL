//! The engine with a real database file and a real log folder. The factor is a
//! stand-in that exists only here.

use super::*;
use koval_log::record::Record;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::Barrier;
use zeroize::Zeroizing;

/// Phone codes are `<person>-<anything>`, each good once; wrong ones are
/// counted. A computer's proof names what it is for. Kept in the database, so
/// that what is rolled back is seen.
struct StandIn;

const TABLES: &str = "CREATE TABLE IF NOT EXISTS t_factors (person INTEGER PRIMARY KEY, wrong INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS t_used (proof TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS t_policy (one INTEGER PRIMARY KEY, value TEXT NOT NULL);
    INSERT OR IGNORE INTO t_policy VALUES (1, 'old');";

fn signed(person: i64, wish: &str, digest: &str, en: &str, pl: &str, n: u32) -> String {
    format!("key {person} {wish} {digest} {} {n}", hex(&sha384(format!("{en}\0{pl}").as_bytes())))
}

impl Factors for StandIn {
    fn confirm(&self, tx: &Connection, what: &Confirm, proof: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        assert!(!what.issuer.is_empty() && !what.subject.is_empty() && !what.wish.is_empty());
        if !self.works(tx, what.person)? {
            return Ok(Err(NoProof::NoFactor));
        }
        let (factor, id, right) = match proof {
            Proof::Phone(code) => (Factor::Phone, code.to_string(), code.starts_with(&format!("{}-", what.person))),
            Proof::Computer(text) => {
                let right = match what.purpose {
                    Purpose::Approve { digest, en, pl } if !digest.is_empty() => {
                        text.starts_with(signed(what.person, what.wish, digest, en, pl, 0).trim_end_matches('0'))
                    }
                    Purpose::Approve { .. } => false,
                    _ => text.starts_with(&format!("open {} {} ", what.person, what.wish)),
                };
                (Factor::Computer, text.clone(), right)
            }
        };
        if !right || tx.execute("INSERT OR IGNORE INTO t_used VALUES (?1)", [&id])? == 0 {
            tx.execute("UPDATE t_factors SET wrong = wrong + 1 WHERE person = ?1", [what.person])?;
            return Ok(Err(NoProof::Wrong));
        }
        Ok(Ok(Used { factor, id }))
    }

    fn works(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error> {
        conn.query_row("SELECT COUNT(*) > 0 FROM t_factors WHERE person = ?1", [person], |r| r.get(0))
    }
}

/// `policy.write`: a value, with everything that can go wrong in between.
struct Policy;

impl DangerousAct for Policy {
    fn action(&self) -> &'static str {
        "policy.write"
    }
    fn sentence(&self) -> Text {
        Text::verbatim("policy")
    }
    fn form(&self, _: &str, _: &Value) -> Result<(), Line> {
        Ok(())
    }
    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let before: String = tx.query_row("SELECT value FROM t_policy", [], |r| r.get(0))?;
        let line = Line { en: format!("from {before} to {}", asked.object), pl: format!("z {before} na {}", asked.object) };
        let jobs: i64 = tx.query_row("SELECT COUNT(*) FROM act_stops", [], |r| r.get(0))?;
        let moment = vec![Line { en: format!("{jobs} now"), pl: format!("{jobs} teraz") }];
        Ok(Snapshot { facts: json!({"before": before}), name: "policy".into(), lines: vec![line], moment, named: Default::default() })
    }
    fn apply(&self, tx: &Connection, a: &Approval) -> Result<act::After, String> {
        tx.execute("UPDATE t_policy SET value = ?1", [&a.asked.object]).unwrap();
        match a.asked.object.as_str() {
            "fails" => return Err("on purpose".into()),
            "panics" => panic!("on purpose"),
            // Seen only by COMMIT.
            "commit" => tx
                .execute_batch("PRAGMA defer_foreign_keys = ON; INSERT INTO webhooks (token_id, url, secret, created_at, is_active) VALUES (987654, '', '', '', 1);")
                .unwrap(),
            _ => {}
        }
        Ok(act::After::default())
    }
}

/// `data.purge`: files that go after the commit; only with a computer's key.
struct Purge;

impl DangerousAct for Purge {
    fn action(&self) -> &'static str {
        "data.purge"
    }
    fn by_phone(&self) -> bool {
        false
    }
    fn sentence(&self) -> Text {
        Text::verbatim("purge")
    }
    fn form(&self, _: &str, _: &Value) -> Result<(), Line> {
        Ok(())
    }
    fn look(&self, _: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let named = act::Named { count: Some(1), object: koval_log::event::Ident::new("results"), ..Default::default() };
        Ok(Snapshot { facts: json!({"file": asked.object}), name: "purge".into(), lines: Vec::new(), moment: Vec::new(), named })
    }
    fn apply(&self, _: &Connection, a: &Approval) -> Result<act::After, String> {
        Ok(act::After { at_once: None, later: Some(a.facts.clone()) })
    }
    fn later(&self, conn: &Mutex<Connection>, work: &Value) -> Result<(), String> {
        assert!(conn.try_lock().is_ok(), "files are moved without the lock");
        match std::fs::remove_file(work["file"].as_str().unwrap()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

struct World {
    dir: PathBuf,
    conn: Mutex<Connection>,
    log: Logbook,
    engine: Engine,
    steady: Arc<AtomicI64>,
    wall: Arc<AtomicI64>,
    codes: AtomicI64,
}

fn open(dir: &Path, broken_log: bool) -> (Connection, Logbook) {
    let conn = crate::db::init_db(dir.join("koval.db")).unwrap();
    conn.execute_batch(TABLES).unwrap();
    let mut c = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
    (c.reserve, c.free_floor) = (4096, 0);
    c.dir = dir.join("log");
    if broken_log {
        // A file where the folder should be.
        c.dir = dir.join("koval.db");
    }
    let log = Logbook::open(c, &conn).unwrap();
    (conn, log)
}

fn engine(steady: &Arc<AtomicI64>, wall: &Arc<AtomicI64>) -> Engine {
    let factors: Arc<dyn Factors> = Arc::new(StandIn);
    let mut acts = accounts::all(factors.clone());
    acts.push(Box::new(Policy));
    acts.push(Box::new(Purge));
    let (s, w) = (steady.clone(), wall.clone());
    Engine::new("https://koval.example", factors, acts).with_clock(Clock { steady: Arc::new(move || s.load(SeqCst)), wall: Arc::new(move || w.load(SeqCst)) })
}

const KOVAL: Standing = Standing { place: true, part_open: false };
const PANEL_OPEN: Standing = Standing { place: true, part_open: true };
const BARE: Standing = Standing { place: false, part_open: false };

fn who(id: i64, client: &str, standing: Standing) -> Who<'_> {
    Who { id, client, standing }
}

fn koval(id: i64) -> Who<'static> {
    who(id, "koval-cli", KOVAL)
}

fn everything(_: &dyn DangerousAct) -> bool {
    true
}

impl World {
    fn new() -> World {
        let dir = std::env::temp_dir().join(format!("koval_acts_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        World::at(dir, false)
    }

    fn at(dir: PathBuf, broken_log: bool) -> World {
        let (conn, log) = open(&dir, broken_log);
        let (steady, wall) = (Arc::new(AtomicI64::new(5_000_000)), Arc::new(AtomicI64::new(crate::clock::unix_now())));
        let engine = engine(&steady, &wall);
        let w = World { dir, conn: Mutex::new(conn), log, engine, steady, wall, codes: AtomicI64::new(1000) };
        w.engine.start(&w.conn).unwrap();
        w
    }

    /// The process is gone, another one starts on the same files.
    fn restart(self) -> World {
        self.restart_with(false)
    }

    fn restart_with(self, broken_log: bool) -> World {
        let (dir, codes, wall) = (self.dir.clone(), self.codes.load(SeqCst), self.wall.load(SeqCst));
        drop(self);
        let w = World::at(dir, broken_log);
        w.codes.store(codes + 1000, SeqCst);
        w.wall.store(wall, SeqCst);
        w
    }

    fn pass(&self, seconds: i64) {
        self.steady.fetch_add(seconds * 1000, SeqCst);
        self.wall.fetch_add(seconds, SeqCst);
    }

    fn person(&self, sub: &str) -> i64 {
        let conn = locked(&self.conn);
        crate::db::upsert_principal(&conn, "https://id.example", sub, "person", &format!("oidc:{sub}"), &crate::clock::now_stored()).unwrap().0.id
    }

    fn admin(&self, sub: &str) -> i64 {
        let id = self.person(sub);
        let conn = locked(&self.conn);
        note_person(&conn, id, true, "").unwrap();
        conn.execute("INSERT INTO t_factors (person) VALUES (?1)", [id]).unwrap();
        id
    }

    fn blocked(&self, sub: &str) -> i64 {
        let id = self.person(sub);
        crate::db::revoke_token(&locked(&self.conn), id).unwrap();
        id
    }

    fn active(&self, id: i64) -> bool {
        locked(&self.conn).query_row("SELECT is_active FROM tokens WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    fn policy(&self) -> String {
        locked(&self.conn).query_row("SELECT value FROM t_policy", [], |r| r.get(0)).unwrap()
    }

    fn wrong(&self, id: i64) -> i64 {
        locked(&self.conn).query_row("SELECT wrong FROM t_factors WHERE person = ?1", [id], |r| r.get(0)).unwrap()
    }

    fn code(&self, id: i64) -> Proof {
        Proof::Phone(Zeroizing::new(format!("{id}-{}", self.codes.fetch_add(1, SeqCst))))
    }

    fn ask(&self, w: &Who, act: &str, object: &str) -> Result<Answer, No> {
        self.engine.ask(&locked(&self.conn), w, act, object, &json!({}), "192.0.2.7")
    }

    /// A wish through the proven koval.
    fn wish(&self, id: i64, act: &str, object: &str) -> String {
        self.ask(&koval(id), act, object).unwrap().number
    }

    fn show(&self, w: &Who, number: &str, proof: Option<&Proof>) -> Result<Shown, No> {
        self.engine.show(&locked(&self.conn), w, number, proof, &everything)
    }

    fn text(&self, id: i64, number: &str) -> Shown {
        self.show(&koval(id), number, Some(&self.code(id))).unwrap()
    }

    fn approve(&self, w: &Who, number: &str, s: &Shown, proof: Proof) -> Result<(), No> {
        let sent = Sent { digest: s.digest.clone(), word: s.word.clone(), proof, secrets: BTreeMap::new() };
        self.engine.approve(&self.conn, w, number, &sent, &self.log, &everything)
    }

    fn yes(&self, id: i64, number: &str, s: &Shown) -> Result<(), No> {
        self.approve(&koval(id), number, s, self.code(id))
    }

    fn stored(&self, number: &str) -> Status {
        Status::of(&locked(&self.conn).query_row("SELECT status FROM acts WHERE number = ?1", [number], |r| r.get::<_, String>(0)).unwrap())
    }

    fn lines(&self, event: &str) -> Vec<Record> {
        let dir = self.dir.join("log");
        let report = koval_log::check::check(&dir, &[]).unwrap();
        assert!(report.is_whole(), "{:?}", report.broken);
        let mut all = Vec::new();
        for path in koval_log::read::files(&dir).unwrap() {
            for line in koval_log::read::Lines::open(&path).unwrap() {
                let text = String::from_utf8(line.unwrap().bytes).unwrap();
                koval_log::schema::strict(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
                all.push(serde_json::from_str::<Record>(&text).unwrap());
            }
        }
        all.retain(|r| r.event == event);
        all
    }
}

fn clean(w: World) {
    std::fs::remove_dir_all(&w.dir).ok();
}

macro_rules! no {
    ($what:expr, $why:pat) => {
        match $what {
            Err($why) => {}
            other => panic!("{:?}", other.map(|_| ())),
        }
    };
}

#[test]
fn nothing_happens_before_the_proof_and_then_once() {
    let w = World::new();
    let (admin, user) = (w.admin("anna"), w.blocked("bob"));
    let n = w.wish(admin, "rights.grant", &user.to_string());
    let shown = w.text(admin, &n);
    no!(w.approve(&koval(admin), &n, &shown, Proof::Phone(Zeroizing::new("guess".into()))), No::Proof(NoProof::Wrong));
    assert!(!w.active(user));
    assert!(w.lines("act.begun").is_empty());
    assert_eq!(w.stored(&n), Status::Waiting);
    // The wrong code is counted although nothing else was kept.
    assert_eq!(w.wrong(admin), 1);

    w.yes(admin, &n, &shown).unwrap();
    assert!(w.active(user));
    let begun = w.lines("act.begun");
    let r = &begun[0];
    assert_eq!((begun.len(), r.act.as_deref(), r.factor.as_deref(), r.target), (1, Some("rights.grant"), Some("phone"), Some(user as u64)));
    assert_eq!((r.sha384.as_deref(), r.person), (Some(shown.digest.as_str()), Some(admin as u64)));
    let done = w.lines("act.done");
    assert_eq!((done.len(), done[0].of.as_deref()), (1, Some(r.id.as_str())));

    // Used up: also with a new proof.
    crate::db::revoke_token(&locked(&w.conn), user).unwrap();
    no!(w.yes(admin, &n, &shown), No::Over(Status::Approved));
    assert!(!w.active(user));
    clean(w);
}

#[test]
fn a_proof_is_good_for_one_thing() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let code = || Proof::Phone(Zeroizing::new(format!("{admin}-1")));
    let shown = w.show(&koval(admin), &n, Some(&code())).unwrap();
    // What opened the text does not approve it.
    no!(w.approve(&koval(admin), &n, &shown, code()), No::Proof(NoProof::Wrong));
    // Nor does the open part.
    let sent = Sent { digest: shown.digest.clone(), word: shown.word.clone(), proof: Proof::Computer(String::new()), secrets: BTreeMap::new() };
    no!(w.engine.approve(&w.conn, &who(admin, "koval-panel", PANEL_OPEN), &n, &sent, &w.log, &everything), No::Proof(NoProof::Wrong));
    // A signature over another text, digest or wish.
    let sig = |n: &str, d: &str, en: &str| Proof::Computer(signed(admin, n, d, en, &shown.text.pl, 7));
    no!(w.approve(&koval(admin), &n, &shown, sig(&n, &shown.digest, "another text")), No::Proof(NoProof::Wrong));
    no!(w.approve(&koval(admin), &n, &shown, sig(&n, "sha384:00", &shown.text.en)), No::Proof(NoProof::Wrong));
    no!(w.approve(&koval(admin), &n, &shown, sig("000000", &shown.digest, &shown.text.en)), No::Proof(NoProof::Wrong));
    assert_eq!(w.policy(), "old");
    w.approve(&koval(admin), &n, &shown, sig(&n, &shown.digest, &shown.text.en)).unwrap();
    assert_eq!(w.policy(), "new");
    assert_eq!(w.lines("act.begun")[0].factor.as_deref(), Some("computer"));
    clean(w);
}

/// The engine's own list of used proofs, should a factor forget.
#[test]
fn a_forgetful_factor_does_not_let_a_proof_through_twice() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.show(&koval(admin), &n, Some(&Proof::Phone(Zeroizing::new(format!("{admin}-1"))))).unwrap();
    locked(&w.conn).execute("DELETE FROM t_used", []).unwrap();
    no!(w.approve(&koval(admin), &n, &shown, Proof::Phone(Zeroizing::new(format!("{admin}-1")))), No::Proof(NoProof::Wrong));
    assert_eq!(w.policy(), "old");
    clean(w);
}

#[test]
fn asking_learns_nothing() {
    let w = World::new();
    let (admin, blocked, active) = (w.admin("anna"), w.blocked("bob"), w.person("eva"));
    let mut answers = Vec::new();
    for object in [blocked, active, 999_999] {
        let bare = who(admin, "gui", BARE);
        let a = w.ask(&bare, "rights.grant", &object.to_string()).unwrap();
        assert_eq!(a.number.len(), 6);
        assert_eq!(w.engine.status(&locked(&w.conn), &bare, &a.number).unwrap(), ("rights.grant".into(), Status::Waiting));
        answers.push((a.sentence, a.until));
    }
    assert!(answers.iter().all(|a| *a == answers[0]));
    // Only the form is judged.
    for bad in ["", "0", "-1", "+5", "05", "1 ", "x", "9999999999999999999999"] {
        no!(w.ask(&who(admin, "gui2", BARE), "rights.grant", bad), No::Form(_));
    }
    clean(w);
}

#[test]
fn an_impossible_act_stays_waiting_and_only_the_person_reads_why() {
    let w = World::new();
    let (admin, active) = (w.admin("anna"), w.person("eva"));
    let bare = who(admin, "gui", BARE);
    let n = w.ask(&bare, "rights.grant", &active.to_string()).unwrap().number;
    no!(w.show(&koval(admin), &n, Some(&w.code(admin))), No::Impossible(_));
    no!(w.show(&koval(admin), &n, None), No::Proof(NoProof::NoFactor));
    assert_eq!(w.engine.status(&locked(&w.conn), &bare, &n).unwrap().1, Status::Waiting);
    // It became impossible after the text was shown.
    crate::db::revoke_token(&locked(&w.conn), active).unwrap();
    let shown = w.text(admin, &n);
    crate::db::restore_principal(&locked(&w.conn), active, "x", "y").unwrap();
    no!(w.yes(admin, &n, &shown), No::Impossible(_));
    assert_eq!(w.stored(&n), Status::Waiting);
    clean(w);
}

#[test]
fn only_the_person_who_asked() {
    let w = World::new();
    let (anna, eva, user) = (w.admin("anna"), w.admin("eva"), w.blocked("bob"));
    let n = w.wish(anna, "rights.grant", &user.to_string());
    let shown = w.text(anna, &n);
    no!(w.show(&koval(eva), &n, Some(&w.code(eva))), No::NotFound);
    no!(w.yes(eva, &n, &shown), No::NotFound);
    no!(w.engine.refuse(&w.conn, &koval(eva), &n, Some(&w.code(eva)), true, &w.log), No::NotFound);
    no!(w.engine.status(&locked(&w.conn), &koval(eva), &n), No::NotFound);
    assert!(w.engine.list(&locked(&w.conn), &koval(eva)).unwrap().is_empty());
    // Another person's proof.
    no!(w.approve(&koval(anna), &n, &shown, w.code(eva)), No::Proof(NoProof::Wrong));
    // Blocked in the meantime.
    crate::db::revoke_token(&locked(&w.conn), anna).unwrap();
    no!(w.yes(anna, &n, &shown), No::NotFound);
    assert!(!w.active(user));
    clean(w);
}

#[test]
fn any_difference_shows_the_new_text_and_does_nothing() {
    let w = World::new();
    let (admin, user) = (w.admin("anna"), w.blocked("bob"));
    let n = w.wish(admin, "rights.grant", &user.to_string());
    let mut shown = w.text(admin, &n);
    for change in [
        "INSERT INTO act_people (person, admin, rights) VALUES (?1, 0, 'job.read:own')",
        "UPDATE act_people SET rights = 'job.read:all' WHERE person = ?1",
        "UPDATE tokens SET name = 'oidc:somebody else' WHERE id = ?1",
        "UPDATE act_people SET admin = 1 WHERE person = ?1",
        "UPDATE tokens SET subject = 'other' WHERE id = ?1",
    ] {
        locked(&w.conn).execute(change, [user]).unwrap();
        let Err(No::Changed(new)) = w.yes(admin, &n, &shown) else { panic!("{change}") };
        assert!(new.digest != shown.digest && new.word != shown.word && new.text != shown.text, "{change}");
        assert!(!w.active(user), "{change}");
        assert_eq!(w.stored(&n), Status::Waiting);
        shown = *new;
    }
    assert!(w.lines("act.begun").is_empty());
    w.yes(admin, &n, &shown).unwrap();
    assert!(w.active(user));

    // What is only of the moment is no difference.
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.text(admin, &n);
    assert!(shown.text.en.contains("0 now"));
    locked(&w.conn).execute("INSERT INTO act_stops VALUES (1, 'x', 99999999999)", []).unwrap();
    w.yes(admin, &n, &shown).unwrap();
    assert_eq!(w.policy(), "new");
    clean(w);
}

#[test]
fn the_word_is_of_this_text_alone() {
    let w = World::new();
    let admin = w.admin("anna");
    let (a, b) = (w.wish(admin, "policy.write", "new"), w.wish(admin, "policy.write", "new"));
    let (one, two) = (w.text(admin, &a), w.text(admin, &b));
    assert_ne!((&one.word, &one.digest), (&two.word, &two.digest));
    assert!(one.word.starts_with("policy ") && one.word.len() == 11, "{}", one.word);
    for bad in ["", "policy", "yes", "y", &two.word] {
        no!(w.approve(&koval(admin), &a, &Shown { word: bad.into(), ..one.clone() }, w.code(admin)), No::Word);
    }
    // The digest of the other wish: a difference, not a yes.
    no!(w.yes(admin, &a, &two), No::Changed(_));
    assert_eq!(w.policy(), "old");
    // As people type.
    let one = w.text(admin, &a);
    let typed = format!("  {}  ", one.word.to_lowercase().replace(' ', "   "));
    w.approve(&koval(admin), &a, &Shown { word: typed, ..one }, w.code(admin)).unwrap();
    clean(w);
}

/// No answer to a request without a factor depends on the text, the digest or
/// the word.
#[test]
fn without_a_factor_nothing_is_learned_from_an_approval() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let shown = Shown { number: n.clone(), digest: "x".into(), word: "x".into(), text: Line { en: "".into(), pl: "".into() }, address: String::new(), until: 0 };
    no!(w.approve(&koval(admin), &n, &shown, Proof::Phone(Zeroizing::new("bad".into()))), No::Proof(NoProof::Wrong));
    let real = w.text(admin, &n);
    for s in [&shown, &real] {
        no!(w.approve(&koval(admin), &n, s, Proof::Phone(Zeroizing::new("bad".into()))), No::Proof(NoProof::Wrong));
    }
    clean(w);
}

#[test]
fn the_time_of_a_wish() {
    let w = World::new();
    let admin = w.admin("anna");
    // Ten minutes, when nobody looks. The status is only read.
    let n = w.wish(admin, "policy.write", "a");
    w.pass(599);
    w.engine.tick(&w.conn).unwrap();
    assert_eq!(w.stored(&n), Status::Waiting);
    w.pass(1);
    assert_eq!(w.engine.status(&locked(&w.conn), &koval(admin), &n).unwrap().1, Status::Waiting);
    no!(w.show(&koval(admin), &n, Some(&w.code(admin))), No::Over(Status::Expired));
    // Five after the last text, twenty at the latest.
    let n = w.wish(admin, "policy.write", "b");
    w.pass(590);
    let mut shown = w.text(admin, &n);
    w.pass(299);
    w.engine.tick(&w.conn).unwrap();
    assert_eq!(w.stored(&n), Status::Waiting);
    for _ in 0..2 {
        shown = w.text(admin, &n);
        w.pass(150);
    }
    assert_eq!(w.stored(&n), Status::Waiting);
    w.pass(11);
    no!(w.yes(admin, &n, &shown), No::Over(Status::Expired));
    assert_eq!(w.policy(), "old");
    // A text holds five minutes, also while the wish goes on.
    let n = w.wish(admin, "policy.write", "c");
    let shown = w.text(admin, &n);
    w.pass(300);
    let Err(No::Changed(again)) = w.yes(admin, &n, &shown) else { panic!() };
    assert_eq!((&again.digest, &again.word), (&shown.digest, &shown.word));
    // In the last moment, and then never `expired`.
    w.pass(299);
    w.yes(admin, &n, &again).unwrap();
    w.pass(5000);
    w.engine.tick(&w.conn).unwrap();
    assert_eq!((w.stored(&n), w.policy().as_str()), (Status::Approved, "c"));
    // Setting the clock changes nothing.
    let n = w.wish(admin, "policy.write", "d");
    w.wall.fetch_sub(86_400 * 30, SeqCst);
    w.pass(600);
    no!(w.show(&koval(admin), &n, Some(&w.code(admin))), No::Over(Status::Expired));
    clean(w);
}

#[test]
fn limits_and_a_flood_that_leaves_room() {
    let w = World::new();
    let admin = w.admin("anna");
    // Somebody who only calls itself koval.
    let (false_koval, gui) = (who(admin, "koval-cli", BARE), who(admin, "gui", BARE));
    // While its three wait, the proven one has its own three places.
    let other = w.admin("eva");
    for _ in 0..3 {
        w.ask(&who(other, "koval-cli", BARE), "policy.write", "x").unwrap();
    }
    no!(w.ask(&who(other, "koval-cli", BARE), "policy.write", "x"), No::TooManyWaiting);
    for _ in 0..3 {
        w.ask(&koval(other), "policy.write", "x").unwrap();
    }
    let mut asked = 0;
    for round in 0..7 {
        for _ in 0..3 {
            if asked < 20 {
                w.ask(&false_koval, "policy.write", "x").unwrap();
                asked += 1;
            }
        }
        if round < 6 {
            no!(w.ask(&false_koval, "policy.write", "x"), No::TooManyWaiting);
            w.pass(601);
        }
    }
    assert_eq!(asked, 20);
    w.pass(601);
    no!(w.ask(&false_koval, "policy.write", "x"), No::TooManyToday);
    // Room for the others, and for the real one without a daily limit.
    w.ask(&gui, "policy.write", "x").unwrap();
    for _ in 0..8 {
        for _ in 0..3 {
            w.ask(&koval(admin), "policy.write", "x").unwrap();
        }
        no!(w.ask(&koval(admin), "policy.write", "x"), No::TooManyWaiting);
        w.pass(601);
    }
    // The day is counted over a restart and with a clock that was set back.
    let w = w.restart();
    no!(w.ask(&false_koval, "policy.write", "x"), No::TooManyToday);
    w.wall.fetch_sub(40 * 86_400, SeqCst);
    no!(w.ask(&false_koval, "policy.write", "x"), No::TooManyToday);
    w.wall.fetch_add(40 * 86_400, SeqCst);
    w.pass(86_401);
    w.ask(&false_koval, "policy.write", "x").unwrap();
    clean(w);
}

#[test]
fn who_reads_a_status_and_how_often() {
    let w = World::new();
    let admin = w.admin("anna");
    let gui = who(admin, "gui", BARE);
    let n = w.ask(&gui, "policy.write", "new").unwrap().number;
    let status = |who: &Who| w.engine.status(&locked(&w.conn), who, &n);
    status(&gui).unwrap();
    no!(status(&gui), No::TooFast);
    // However fast, others see what they see for a number that never was.
    for _ in 0..3 {
        no!(status(&who(admin, "other", BARE)), No::NotFound);
        no!(status(&who(admin + 1, "gui", BARE)), No::NotFound);
    }
    w.pass(2);
    status(&gui).unwrap();
    let shown = w.text(admin, &n);
    w.yes(admin, &n, &shown).unwrap();
    w.pass(3599);
    assert_eq!(status(&gui).unwrap().1, Status::Approved);
    w.pass(2);
    no!(status(&gui), No::NotFound);
    clean(w);
}

#[test]
fn only_the_two_places_see_and_decide() {
    let w = World::new();
    let admin = w.admin("anna");
    let bare = who(admin, "koval-cli", Standing { place: false, part_open: true });
    let n = w.ask(&bare, "policy.write", "new").unwrap().number;
    let shown = w.text(admin, &n);
    no!(w.engine.list(&locked(&w.conn), &bare), No::Place);
    no!(w.show(&bare, &n, Some(&w.code(admin))), No::Place);
    no!(w.approve(&bare, &n, &shown, w.code(admin)), No::Place);
    no!(w.engine.refuse(&w.conn, &bare, &n, Some(&w.code(admin)), true, &w.log), No::Place);
    // Without the right to the act, neither text nor act.
    let never = |_: &dyn DangerousAct| false;
    no!(w.engine.show(&locked(&w.conn), &koval(admin), &n, Some(&w.code(admin)), &never), No::Right("policy.write"));
    let sent = Sent { digest: shown.digest.clone(), word: shown.word.clone(), proof: w.code(admin), secrets: BTreeMap::new() };
    no!(w.engine.approve(&w.conn, &koval(admin), &n, &sent, &w.log, &never), No::Right("policy.write"));
    assert_eq!(w.policy(), "old");
    clean(w);
}

#[test]
fn refusing_needs_a_factor_and_disowning_ends_one_program() {
    let w = World::new();
    let admin = w.admin("anna");
    let (gui, other) = (who(admin, "gui", BARE), who(admin, "other", BARE));
    let ask = |who: &Who| w.ask(who, "policy.write", "x").unwrap().number;
    let refuse = |n: &str, proof: Option<&Proof>, standing, disown| w.engine.refuse(&w.conn, &who(admin, "koval-panel", standing), n, proof, disown, &w.log);
    let n = ask(&gui);
    no!(refuse(&n, None, KOVAL, false), No::Proof(NoProof::NoFactor));
    no!(refuse(&n, None, KOVAL, true), No::Proof(NoProof::NoFactor));
    assert_eq!(w.stored(&n), Status::Waiting);
    assert_eq!(refuse(&n, None, PANEL_OPEN, false).unwrap(), Ended { wishes: 1, stopped: false });
    assert_eq!(w.stored(&n), Status::Refused);

    let (a, b, c, d) = (ask(&gui), ask(&gui), ask(&other), ask(&koval(admin)));
    assert_eq!(refuse(&a, Some(&w.code(admin)), KOVAL, true).unwrap(), Ended { wishes: 2, stopped: true });
    assert_eq!([&a, &b, &c, &d].map(|n| w.stored(n)), [Status::Refused, Status::Refused, Status::Waiting, Status::Waiting]);
    no!(w.ask(&gui, "policy.write", "x"), No::Stopped);
    ask(&other);
    let told: (i64, String) = locked(&w.conn).query_row("SELECT COUNT(*), MAX(what) FROM notice_inbox WHERE kind = 'disowned'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(told.0, 1, "one note, however many wishes ended: {told:?}");
    let l = w.lines("act.disowned");
    assert_eq!((l.len(), l[0].count), (1, Some(2)));
    // The proven koval is not stopped; who only uses its name is.
    assert_eq!(refuse(&d, None, PANEL_OPEN, true).unwrap(), Ended { wishes: 1, stopped: false });
    ask(&koval(admin));
    let false_koval = who(admin, "koval-cli", BARE);
    let e = ask(&false_koval);
    refuse(&e, None, PANEL_OPEN, true).unwrap();
    no!(w.ask(&false_koval, "policy.write", "x"), No::Stopped);
    ask(&koval(admin));
    // A clock that steps back does not end a stop, nor make it longer.
    w.wall.fetch_sub(10, SeqCst);
    no!(w.ask(&gui, "policy.write", "x"), No::Stopped);
    w.wall.fetch_sub(30 * 86_400, SeqCst);
    no!(w.ask(&gui, "policy.write", "x"), No::Stopped);
    w.engine.tick(&w.conn).unwrap();
    let until: i64 = locked(&w.conn).query_row("SELECT until FROM act_stops WHERE client = 'gui'", [], |r| r.get(0)).unwrap();
    assert_eq!(until, w.wall.load(SeqCst) + STOP_S);
    w.wall.fetch_add(30 * 86_400 + 10, SeqCst);
    locked(&w.conn).execute("UPDATE act_stops SET until = ?1", [w.wall.load(SeqCst) + STOP_S]).unwrap();
    // Over a restart, and a day long.
    let w = w.restart();
    no!(w.ask(&gui, "policy.write", "x"), No::Stopped);
    w.pass(86_401);
    w.ask(&gui, "policy.write", "x").unwrap();
    clean(w);
}

/// The server of today: every act is refused, whatever is sent.
#[test]
fn a_server_without_the_factor_refuses_every_act() {
    let w = World::new();
    let (admin, user) = (w.admin("anna"), w.blocked("bob"));
    let real = Engine::without_factor("https://koval.example");
    for (act, object) in [("rights.grant", user), ("admin.lock", admin)] {
        let n = real.ask(&locked(&w.conn), &koval(admin), act, &object.to_string(), &json!({}), "").unwrap().number;
        for proof in [w.code(admin), Proof::Computer("key".into())] {
            no!(real.show(&locked(&w.conn), &who(admin, "koval-panel", KOVAL), &n, Some(&proof), &everything), No::Proof(NoProof::NoFactor));
            let sent = Sent { digest: String::new(), word: String::new(), proof, secrets: BTreeMap::new() };
            no!(real.approve(&w.conn, &who(admin, "koval-panel", PANEL_OPEN), &n, &sent, &w.log, &everything), No::Proof(NoProof::NoFactor));
        }
        assert_eq!(w.stored(&n), Status::Waiting);
    }
    assert!(!w.active(user) && w.active(admin));
    clean(w);
}

#[test]
fn an_act_that_takes_no_phone_code() {
    let w = World::new();
    let admin = w.admin("anna");
    let file = w.dir.join("result");
    std::fs::write(&file, b"x").unwrap();
    let n = w.wish(admin, "data.purge", file.to_str().unwrap());
    let shown = w.text(admin, &n);
    no!(w.yes(admin, &n, &shown), No::Proof(NoProof::NeedsComputer));
    assert!(file.exists());
    let proof = Proof::Computer(signed(admin, &n, &shown.digest, &shown.text.en, &shown.text.pl, 1));
    w.approve(&koval(admin), &n, &shown, proof).unwrap();
    assert!(!file.exists());
    let begun = &w.lines("act.begun")[0];
    assert_eq!((begun.count, begun.what.as_deref()), (Some(1), Some("results")));
    clean(w);
}

#[test]
fn two_approvals_at_once_are_done_once() {
    let w = World::new();
    let (admin, user) = (w.admin("anna"), w.blocked("bob"));
    for round in 0..30 {
        let n = w.wish(admin, "rights.grant", &user.to_string());
        let shown = w.text(admin, &n);
        let start = Barrier::new(2);
        let results: Vec<_> = std::thread::scope(|s| {
            let both: Vec<_> = (0..2).map(|_| s.spawn(|| { start.wait(); w.yes(admin, &n, &shown).is_ok() })).collect();
            both.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(results.iter().filter(|ok| **ok).count(), 1, "round {round}");
        assert_eq!(w.lines("act.begun").len(), round + 1);
        crate::db::revoke_token(&locked(&w.conn), user).unwrap();
    }
    clean(w);
}

#[test]
fn the_last_two_administrators_lock_each_other_and_one_remains() {
    let w = World::new();
    let (a, b) = (w.admin("anna"), w.admin("eva"));
    for round in 0..30 {
        let (n, m) = (w.wish(a, "admin.lock", &b.to_string()), w.wish(b, "admin.lock", &a.to_string()));
        let (s, t) = (w.text(a, &n), w.text(b, &m));
        let start = Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| { start.wait(); let _ = w.yes(a, &n, &s); });
            scope.spawn(|| { start.wait(); let _ = w.yes(b, &m, &t); });
        });
        assert_eq!([a, b].iter().filter(|p| w.active(**p)).count(), 1, "round {round}");
        assert_eq!(w.lines("act.done").len(), round + 1);
        for p in [a, b] {
            crate::db::restore_principal(&locked(&w.conn), p, "test", "now").unwrap();
        }
        w.pass(601);
    }
    clean(w);
}

#[test]
fn who_counts_as_an_administrator() {
    let w = World::new();
    let (a, b) = (w.admin("anna"), w.admin("eva"));
    let look = |object: i64| {
        let n = w.wish(a, "admin.lock", &object.to_string());
        let r = w.show(&koval(a), &n, Some(&w.code(a)));
        w.pass(601);
        r
    };
    let shown = look(b).unwrap();
    assert!(shown.word.starts_with(&format!("account {b} ")), "{}", shown.word);
    assert!(look(a).unwrap().text.en.contains("YOUR OWN"));
    let run = |sql: &str, id: i64| locked(&w.conn).execute(sql, [id]).unwrap();
    // No role, no factor, blocked, or of another provider: does not count, so
    // the other one is the last.
    for (off, on) in [
        ("UPDATE act_people SET admin = 0 WHERE person = ?1", "UPDATE act_people SET admin = 1 WHERE person = ?1"),
        ("DELETE FROM t_factors WHERE person = ?1", "INSERT INTO t_factors (person) VALUES (?1)"),
        ("UPDATE tokens SET is_active = 0 WHERE id = ?1", "UPDATE tokens SET is_active = 1 WHERE id = ?1"),
        ("UPDATE tokens SET issuer = 'https://other' WHERE id = ?1", "UPDATE tokens SET issuer = 'https://id.example' WHERE id = ?1"),
        ("UPDATE tokens SET kind = 'service' WHERE id = ?1", "UPDATE tokens SET kind = 'person' WHERE id = ?1"),
    ] {
        run(off, b);
        no!(look(a), No::Impossible(_));
        run(on, b);
        look(a).unwrap();
    }
    // Somebody without a factor is blocked in the ordinary way.
    no!(look(w.person("bob")), No::Impossible(_));
    // The work of who is blocked ends.
    let job = uuid::Uuid::new_v4().to_string();
    crate::db::insert_job(&locked(&w.conn), &job, b, "https://example.invalid/p", "main", &Default::default(), "t", "standard", None).unwrap();
    run("UPDATE jobs SET status = 'building' WHERE token_id = ?1", b);
    let n = w.wish(a, "admin.lock", &b.to_string());
    let shown = w.text(a, &n);
    assert!(shown.text.en.contains("Jobs that end now: 1."));
    w.yes(a, &n, &shown).unwrap();
    let status: String = locked(&w.conn).query_row("SELECT status FROM jobs", [], |r| r.get(0)).unwrap();
    assert_eq!((w.active(b), status.as_str()), (false, "cancelled"));
    clean(w);
}

#[test]
fn a_log_that_cannot_be_written_means_no_change() {
    let w = World::new();
    let (a, b, user) = (w.admin("anna"), w.admin("eva"), w.blocked("bob"));
    let w = w.restart_with(true);
    for (act, object) in [("rights.grant", user), ("admin.lock", b)] {
        let n = w.wish(a, act, &object.to_string());
        let shown = w.text(a, &n);
        no!(w.yes(a, &n, &shown), No::Log);
        assert_eq!(w.stored(&n), Status::Waiting);
    }
    assert!(!w.active(user) && w.active(b));
    // No log at all is no better.
    let n = w.wish(a, "policy.write", "new");
    let shown = w.text(a, &n);
    let sent = Sent { digest: shown.digest.clone(), word: shown.word.clone(), proof: w.code(a), secrets: BTreeMap::new() };
    no!(w.engine.approve(&w.conn, &koval(a), &n, &sent, &Logbook::default(), &everything), No::Log);
    assert_eq!(w.policy(), "old");
    clean(w);
}

#[test]
fn killed_in_between_ends_right_after_the_start() {
    for (cut, done) in [(Cut::AfterBegun, false), (Cut::AfterChange, false), (Cut::AfterCommit, true), (Cut::AfterDone, true)] {
        let w = World::new();
        let admin = w.admin("anna");
        let file = w.dir.join("result");
        std::fs::write(&file, b"x").unwrap();
        let n = w.wish(admin, "policy.write", "new");
        let m = w.wish(admin, "data.purge", file.to_str().unwrap());
        let idle = w.wish(admin, "policy.write", "never");
        let (shown, purge) = (w.text(admin, &n), w.text(admin, &m));
        *locked(&w.engine.cut) = Some(cut);
        no!(w.yes(admin, &n, &shown), No::Failed(_));
        let proof = Proof::Computer(signed(admin, &m, &purge.digest, &purge.text.en, &purge.text.pl, 1));
        no!(w.approve(&koval(admin), &m, &purge, proof), No::Failed(_));
        assert_eq!(w.lines("act.begun").len(), 2, "{cut:?}");
        assert!(file.exists());

        let w = w.restart();
        let end = if done { Status::Approved } else { Status::Failed };
        assert_eq!((w.stored(&n), w.stored(&m), w.stored(&idle)), (end, end, Status::Expired), "{cut:?}");
        assert_eq!(w.policy(), if done { "new" } else { "old" }, "{cut:?}");
        assert_eq!((w.lines("act.done").len(), w.lines("act.not_done").len()), if done { (2, 0) } else { (0, 2) }, "{cut:?}");
        assert_eq!(file.exists(), !done, "{cut:?}");
        // Never tried again, and nothing is left for another start.
        no!(w.yes(admin, &n, &shown), No::Over(_));
        let w = w.restart();
        assert_eq!((w.policy().as_str(), w.lines("act.done").len() + w.lines("act.not_done").len()), (if done { "new" } else { "old" }, 2));
        clean(w);
    }
}

#[test]
fn files_that_cannot_go_now_go_at_a_later_start() {
    let w = World::new();
    let admin = w.admin("anna");
    // A folder is not removed as a file.
    let file = w.dir.join("result");
    std::fs::create_dir(&file).unwrap();
    let n = w.wish(admin, "data.purge", file.to_str().unwrap());
    let shown = w.text(admin, &n);
    let proof = Proof::Computer(signed(admin, &n, &shown.digest, &shown.text.en, &shown.text.pl, 1));
    w.approve(&koval(admin), &n, &shown, proof).unwrap();
    let w = w.restart();
    assert!(file.exists());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, b"x").unwrap();
    let w = w.restart();
    assert!(!file.exists());
    let left: i64 = locked(&w.conn).query_row("SELECT COUNT(*) FROM act_work", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
    clean(w);
}

#[test]
fn an_act_that_fails_changes_nothing_and_is_not_tried_again() {
    let w = World::new();
    let admin = w.admin("anna");
    for (i, how) in ["fails", "panics", "commit"].into_iter().enumerate() {
        let n = w.wish(admin, "policy.write", how);
        let shown = w.text(admin, &n);
        let code = format!("{admin}-last-{how}");
        no!(w.approve(&koval(admin), &n, &shown, Proof::Phone(Zeroizing::new(code.clone()))), No::Undone);
        assert_eq!((w.policy().as_str(), w.stored(&n)), ("old", Status::Failed), "{how}");
        no!(w.yes(admin, &n, &shown), No::Over(Status::Failed));
        assert_eq!((w.lines("act.not_done").len(), w.lines("act.done").len()), (i + 1, 0), "{how}");
        // The proof stays used, unless the database refused the whole.
        let used: bool = locked(&w.conn).query_row("SELECT COUNT(*) > 0 FROM t_used WHERE proof = ?1", [&code], |r| r.get(0)).unwrap();
        assert_eq!(used, how != "commit", "{how}");
    }
    let hooks: i64 = locked(&w.conn).query_row("SELECT COUNT(*) FROM webhooks", [], |r| r.get(0)).unwrap();
    assert_eq!(hooks, 0);
    clean(w);
}

#[test]
fn text_word_and_digest_are_the_same_on_both_surfaces_and_in_both_languages() {
    let w = World::new();
    let (admin, user) = (w.admin("anna"), w.person("bob"));
    note_person(&locked(&w.conn), user, false, "job.read:own").unwrap();
    locked(&w.conn).execute("UPDATE tokens SET name = ?1 WHERE id = ?2", rusqlite::params!["oidc:Bob\u{202e} \"approved\"\n", user]).unwrap();
    for act in ["rights.grant", "admin.lock"] {
        let object = if act == "rights.grant" { user } else { w.admin("eva") };
        if act == "rights.grant" {
            crate::db::revoke_token(&locked(&w.conn), user).unwrap();
        }
        let n = w.ask(&who(admin, "gui", BARE), act, &object.to_string()).unwrap().number;
        let in_koval = w.text(admin, &n);
        let in_panel = w.show(&who(admin, "koval-panel", PANEL_OPEN), &n, None).unwrap();
        assert_eq!(in_koval, in_panel);
        assert_eq!(in_koval.address, "192.0.2.7");
        let Line { en, pl } = &in_koval.text;
        assert_eq!(en.split("\n\n").count(), pl.split("\n\n").count());
        for (e, p) in en.split("\n\n").zip(pl.split("\n\n")) {
            assert_ne!(e, p, "not translated");
        }
        for t in [en, pl] {
            assert!(t.contains("https://koval.example") && t.contains(act) && t.contains("\"gui\"") && !t.contains("192.0.2.7"), "{t}");
            assert!(!t.contains('\u{202e}') && !t.contains('{'), "{t}");
        }
        assert!(en.contains("not proven") && pl.contains("niepotwierdzony"), "{pl}");
    }
    clean(w);
}

#[test]
fn the_list_says_only_what_a_stolen_sign_in_may_read() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.ask(&who(admin, "gui", BARE), "policy.write", "secret-object").unwrap().number;
    let list = w.engine.list(&locked(&w.conn), &koval(admin)).unwrap();
    let asked_at = w.wall.load(SeqCst);
    assert_eq!(list, [Waiting { number: n, act: "policy.write".into(), client: "gui".into(), proven: false, address: "192.0.2.7".into(), asked_at }]);
    clean(w);
}

#[test]
fn old_wishes_go_and_approved_ones_stay() {
    let w = World::new();
    let admin = w.admin("anna");
    let (n, m) = (w.wish(admin, "policy.write", "new"), w.wish(admin, "policy.write", "x"));
    let shown = w.text(admin, &n);
    w.yes(admin, &n, &shown).unwrap();
    w.pass(3 * 86_400);
    w.engine.tick(&w.conn).unwrap();
    w.engine.tick(&w.conn).unwrap();
    assert_eq!(w.stored(&n), Status::Approved);
    let left: i64 = locked(&w.conn).query_row("SELECT COUNT(*) FROM acts WHERE number = ?1", [&m], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
    clean(w);
}

/// Root's commands (task 6b) will write such lines without a wish: the mark
/// alone decides, not how the account looks.
#[test]
fn a_begun_line_without_a_wish_ends_by_its_mark() {
    let w = World::new();
    let active = w.person("eva");
    for mark in [true, false] {
        let begun = w.log.begun_with(&by(1), LogAct::RightsGrant, Factor::Root, &act::Named { target: Some(active as u64), ..Default::default() }, Digest::of(&[u8::from(mark)]));
        assert!(begun.is_some());
        if mark {
            crate::logbook::committed(&locked(&w.conn), &begun).unwrap();
        }
    }
    let w = w.restart();
    assert_eq!((w.lines("act.done").len(), w.lines("act.not_done").len()), (1, 1));
    clean(w);
}

/// Killed after `begun`, then a start at which the log cannot be opened, then
/// a good one: still `failed` or `approved`, with its ending.
#[test]
fn a_start_without_a_log_in_between_loses_no_ending() {
    for (cut, end) in [(Cut::AfterBegun, Status::Failed), (Cut::AfterCommit, Status::Approved)] {
        let w = World::new();
        let admin = w.admin("anna");
        let n = w.wish(admin, "policy.write", "new");
        let shown = w.text(admin, &n);
        *locked(&w.engine.cut) = Some(cut);
        no!(w.yes(admin, &n, &shown), No::Failed(_));
        let w = w.restart_with(true).restart();
        assert_eq!(w.stored(&n), end, "{cut:?}");
        let lines = (w.lines("act.done").len(), w.lines("act.not_done").len());
        assert_eq!(lines, if end == Status::Approved { (1, 0) } else { (0, 1) }, "{cut:?}");
        clean(w);
    }
}

/// Every column of the wish as one text.
fn whole_row(w: &World, number: &str) -> String {
    locked(&w.conn)
        .query_row("SELECT * FROM acts WHERE number = ?1", [number], |r| {
            (0..r.as_ref().column_count()).map(|i| r.get_ref(i).map(|v| format!("{v:?} {}\n", v.as_str().unwrap_or_default()))).collect::<Result<String, _>>()
        })
        .unwrap()
}

#[test]
fn an_address_is_kept_thirty_days_also_of_what_was_done() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.text(admin, &n);
    w.yes(admin, &n, &shown).unwrap();
    assert!(whole_row(&w, &n).contains("192.0.2.7"));
    w.pass(31 * 86_400);
    w.engine.tick(&w.conn).unwrap();
    assert_eq!(w.stored(&n), Status::Approved);
    let row = whole_row(&w, &n);
    assert!(!row.contains("192.0.2.7"), "{row}");
    clean(w);
}

/// Whoever is to be blocked signs in again and again, each time under another
/// name and with other roles beside.
#[test]
fn the_one_who_is_locked_cannot_put_it_off() {
    let w = World::new();
    let (admin, target, third) = (w.admin("anna"), w.admin("eva"), w.admin("ola"));
    let n = w.wish(admin, "admin.lock", &target.to_string());
    let shown = w.text(admin, &n);
    for text in [&shown.text.en, &shown.text.pl] {
        assert!(text.contains("eva") && text.contains("ola"), "the person reads the names: {text}");
    }
    {
        let conn = locked(&w.conn);
        for id in [target, third] {
            conn.execute("UPDATE tokens SET name = 'oidc:another' WHERE id = ?1", [id]).unwrap();
            note_person(&conn, id, true, "job.read:all").unwrap();
        }
    }
    w.yes(admin, &n, &shown).unwrap();
    assert!(!w.active(target));
    clean(w);
}

/// The signature of a computer stays as evidence; a phone code never does.
#[test]
fn a_signed_yes_is_kept() {
    let w = World::new();
    let admin = w.admin("anna");
    let kept = |n: &str| -> Option<String> { locked(&w.conn).query_row("SELECT proof FROM acts WHERE number = ?1", [n], |r| r.get(0)).unwrap() };
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.text(admin, &n);
    let signature = signed(admin, &n, &shown.digest, &shown.text.en, &shown.text.pl, 1);
    w.approve(&koval(admin), &n, &shown, Proof::Computer(signature.clone())).unwrap();
    assert_eq!(kept(&n), Some(signature));
    let m = w.wish(admin, "policy.write", "newer");
    let shown = w.text(admin, &m);
    w.approve(&koval(admin), &m, &shown, Proof::Phone(Zeroizing::new(format!("{admin}-778899")))).unwrap();
    assert_eq!(kept(&m), None);
    assert!(!whole_row(&w, &m).contains("778899"));
    clean(w);
}

/// Another process that reads the database for a moment (a backup, a command
/// of root) is waited for.
#[test]
fn a_reader_beside_the_server_does_not_undo_an_act() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.text(admin, &n);
    let other = Connection::open(w.dir.join("koval.db")).unwrap();
    other.execute_batch("BEGIN; SELECT COUNT(*) FROM tokens;").unwrap();
    std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            other.execute_batch("COMMIT").unwrap();
        });
        w.yes(admin, &n, &shown).unwrap();
    });
    assert_eq!((w.policy().as_str(), w.lines("act.not_done").len()), ("new", 0));
    clean(w);
}

/// When the database cannot say how an act ended, nothing is written about it;
/// the next start asks again.
#[test]
fn an_unreadable_mark_is_not_an_ending() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let shown = w.text(admin, &n);
    *locked(&w.engine.cut) = Some(Cut::AfterCommit);
    no!(w.yes(admin, &n, &shown), No::Failed(_));
    locked(&w.conn).execute_batch("DROP TRIGGER log_act_mark; ALTER TABLE log_marks RENAME COLUMN id TO other;").unwrap();
    let w = w.restart();
    assert_eq!((w.lines("act.done").len(), w.lines("act.not_done").len()), (0, 0));
    locked(&w.conn).execute_batch("ALTER TABLE log_marks RENAME COLUMN other TO id;").unwrap();
    let w = w.restart();
    assert_eq!((w.lines("act.done").len(), w.lines("act.not_done").len()), (1, 0));
    assert_eq!((w.stored(&n), w.policy().as_str()), (Status::Approved, "new"));
    clean(w);
}

/// Begun, and then nothing could be stored about it: it is over for everybody.
#[test]
fn a_wish_that_could_not_be_marked_is_over() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let id: i64 = locked(&w.conn).query_row("SELECT id FROM acts WHERE number = ?1", [&n], |r| r.get(0)).unwrap();
    locked(&w.engine.broken).insert(id);
    no!(w.show(&koval(admin), &n, Some(&w.code(admin))), No::Over(Status::Failed));
    no!(w.engine.refuse(&w.conn, &koval(admin), &n, Some(&w.code(admin)), true, &w.log), No::Over(_));
    assert!(w.lines("act.disowned").is_empty());
    clean(w);
}

/// How long a wish waits says nothing about whether the act is possible.
#[test]
fn a_look_at_an_impossible_act_counts_as_one() {
    let w = World::new();
    let (admin, blocked, active) = (w.admin("anna"), w.blocked("bob"), w.person("eva"));
    let gui = who(admin, "gui", BARE);
    let all: Vec<String> = [blocked, active, 999_999].iter().map(|o| w.ask(&gui, "rights.grant", &o.to_string()).unwrap().number).collect();
    w.pass(360);
    w.text(admin, &all[0]);
    for n in &all[1..] {
        no!(w.show(&koval(admin), n, Some(&w.code(admin))), No::Impossible(_));
    }
    for (seconds, want) in [(245, Status::Waiting), (60, Status::Expired)] {
        w.pass(seconds);
        w.engine.tick(&w.conn).unwrap();
        assert_eq!(all.iter().map(|n| w.stored(n)).collect::<Vec<_>>(), [want; 3]);
    }
    clean(w);
}

/// How a wish ended is told to who asked and to who shows a factor.
#[test]
fn the_end_of_a_wish_needs_a_factor() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.ask(&who(admin, "gui", BARE), "policy.write", "new").unwrap().number;
    let shown = w.text(admin, &n);
    w.yes(admin, &n, &shown).unwrap();
    let panel = who(admin, "koval-panel", KOVAL);
    let wrong = || Proof::Phone(Zeroizing::new("wrong".into()));
    no!(w.show(&panel, &n, None), No::Proof(NoProof::NoFactor));
    no!(w.engine.refuse(&w.conn, &panel, &n, None, false, &w.log), No::Proof(NoProof::NoFactor));
    no!(w.show(&panel, &n, Some(&wrong())), No::Proof(NoProof::Wrong));
    no!(w.approve(&panel, &n, &shown, wrong()), No::Proof(NoProof::Wrong));
    no!(w.show(&panel, &n, Some(&w.code(admin))), No::Over(Status::Approved));
    let signature = Proof::Computer(signed(admin, &n, &shown.digest, &shown.text.en, &shown.text.pl, 9));
    no!(w.approve(&koval(admin), &n, &shown, signature), No::Over(Status::Approved));
    clean(w);
}

/// Whoever only uses the name of a proven program neither reads nor slows its wishes.
#[test]
fn a_proven_wish_is_read_by_proven_requests() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    no!(w.engine.status(&locked(&w.conn), &who(admin, "koval-cli", BARE), &n), No::NotFound);
    assert_eq!(w.engine.status(&locked(&w.conn), &koval(admin), &n).unwrap().1, Status::Waiting);
    clean(w);
}

#[test]
fn a_program_without_a_person_is_called_one() {
    let w = World::new();
    let admin = w.admin("anna");
    let bot = w.person("bot");
    locked(&w.conn).execute("UPDATE tokens SET kind = 'service' WHERE id = ?1", [bot]).unwrap();
    note_person(&locked(&w.conn), bot, false, "account.block:all job.read:all").unwrap();
    crate::db::revoke_token(&locked(&w.conn), bot).unwrap();
    let n = w.wish(admin, "rights.grant", &bot.to_string());
    let shown = w.text(admin, &n);
    assert!(shown.text.en.contains("PROGRAM") && shown.text.pl.contains("PROGRAM"), "{}", shown.text.en);
    assert!(shown.text.en.contains("beyond building"), "{}", shown.text.en);
    // Another kind is another act.
    locked(&w.conn).execute("UPDATE tokens SET kind = 'person' WHERE id = ?1", [bot]).unwrap();
    no!(w.yes(admin, &n, &shown), No::Changed(_));
    clean(w);
}

#[test]
fn a_block_ends_the_wishes_of_the_account() {
    let w = World::new();
    let (admin, eva) = (w.admin("anna"), w.admin("eva"));
    let n = w.wish(eva, "policy.write", "new");
    crate::db::revoke_token(&locked(&w.conn), eva).unwrap();
    crate::db::restore_principal(&locked(&w.conn), eva, "x", "y").unwrap();
    assert_eq!(w.stored(&n), Status::Expired);
    // Also when somebody blocks themselves: that act is done, and says so.
    let (own, other) = (w.wish(admin, "admin.lock", &admin.to_string()), w.wish(admin, "policy.write", "x"));
    let shown = w.text(admin, &own);
    w.yes(admin, &own, &shown).unwrap();
    assert_eq!((w.active(admin), w.stored(&own), w.stored(&other)), (false, Status::Approved, Status::Expired));
    clean(w);
}

#[test]
fn the_list_holds_what_can_still_be_approved_and_looking_is_cheap() {
    let w = World::new();
    let admin = w.admin("anna");
    w.wish(admin, "policy.write", "new");
    w.pass(601);
    assert!(w.engine.list(&locked(&w.conn), &koval(admin)).unwrap().is_empty());
    let conn = locked(&w.conn);
    for sql in [
        "UPDATE acts SET status = 'expired' WHERE status = 'waiting' AND until_ms <= 1",
        "DELETE FROM acts WHERE status IN ('refused', 'expired') AND asked_at < 1",
        "UPDATE acts SET address = '' WHERE address <> '' AND asked_at < 1",
        "DELETE FROM act_proofs WHERE used_at < 1",
    ] {
        let plan: String = conn.query_row(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3)).unwrap();
        assert!(plan.contains("INDEX"), "{sql}: {plan}");
    }
    drop(conn);
    clean(w);
}

/// A stranger's words stay inside their quotation marks, on their line.
#[test]
fn quoted_words_do_not_reach_beyond_themselves() {
    let marks = format!("a{}b", "\u{301}".repeat(40));
    let shown = act::quoted(&marks);
    assert!(shown.chars().filter(|c| *c == '\u{301}').count() <= 2, "{shown:?}");
    assert_eq!(act::quoted("e\u{301}x"), "\"e\u{301}x\"", "an accent stays");
    assert_eq!(act::quoted("a\u{2800}b"), "\"ab\"");
    // Letters written from the right do not turn what stands around them.
    assert_eq!(act::quoted("\u{5d0}\u{5d1}"), "\"\u{2068}\u{5d0}\u{5d1}\u{2069}\"");
    let long = crate::passes::clean_name(&"x".repeat(70));
    assert!(long.chars().count() == 64 && long.ends_with('…'), "{long}");
    assert_eq!(crate::passes::clean_name(&"x".repeat(64)), "x".repeat(64));
}

/// A database that the version before has opened has the table without the
/// newer column.
#[test]
fn an_older_table_of_people_is_completed() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE tokens (id INTEGER PRIMARY KEY, is_active INTEGER NOT NULL);
         CREATE TABLE act_people (person INTEGER PRIMARY KEY, admin INTEGER NOT NULL CHECK (admin IN (0, 1)), rights TEXT NOT NULL);
         INSERT INTO tokens VALUES (7, 1);
         INSERT INTO act_people VALUES (7, 1, 'job.read:all');",
    )
    .unwrap();
    for _ in 0..2 {
        migrate(&conn).unwrap();
    }
    note_person_of(&conn, 7, true, true, "job.read:own").unwrap();
    let row: (bool, bool, String) = conn.query_row("SELECT admin, by_file, rights FROM act_people", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(row, (true, true, "job.read:own".into()));
}

/// After a COMMIT that failed only a clear answer of the database counts.
#[test]
fn what_the_database_does_not_say_is_not_known() {
    let w = World::new();
    let admin = w.admin("anna");
    let n = w.wish(admin, "policy.write", "new");
    let conn = locked(&w.conn);
    let wish = conn.query_row(&format!("SELECT {WISH} FROM acts WHERE number = ?1"), [&n], wish_of).unwrap();
    let proof = Proof::Computer(String::new());
    let record = super::Record::Wish { wish: &wish, proof: &proof, now: 0 };
    let kept = || Engine::kept(&conn, &record);
    assert_eq!(kept(), Kept::No);
    conn.execute_batch("BEGIN; UPDATE acts SET status = 'approved';").unwrap();
    assert_eq!(Engine::stored(&conn, &record), Kept::Unknown, "not committed");
    assert_eq!(kept(), Kept::No, "rolled back");
    conn.execute_batch("UPDATE acts SET status = 'approved';").unwrap();
    assert_eq!(kept(), Kept::Yes);
    conn.execute_batch("ALTER TABLE acts RENAME TO elsewhere;").unwrap();
    assert_eq!(kept(), Kept::Unknown);
    drop(conn);
    clean(w);
}

#[path = "root_tests.rs"]
mod root_tests;

/// Forty acts, one after the other within a minute: one letter to each
/// administrator that counts them, and forty lines in the event log.
#[test]
fn forty_acts_are_one_letter_and_forty_lines() {
    let w = World::new();
    let (ada, eva) = (w.admin("ada"), w.admin("eva"));
    for (id, name) in [(ada, "ada"), (eva, "eva")] {
        crate::notices::note_address(&locked(&w.conn), id, true, Some(&format!("{name}@example.org")), true).unwrap();
    }
    let (m, now) = (crate::notices::tests::mailer(), crate::clock::unix_now());
    let tick = |at: i64| crate::notices::tick(&w.conn, Some(&m), at).unwrap();
    for i in 0..40 {
        let n = w.wish(eva, "policy.write", &format!("p{i}"));
        let shown = w.text(eva, &n);
        w.yes(eva, &n, &shown).unwrap();
        tick(now + i);
    }
    let letters = || -> Vec<(String, String)> { locked(&w.conn).prepare("SELECT recipient, subject FROM mail_outbox ORDER BY recipient").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap() };
    assert!(letters().is_empty());
    for s in 40..=15 * 60 {
        tick(now + s);
    }
    let l = letters();
    assert_eq!(l.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["ada@example.org", "eva@example.org"]);
    assert!(l.iter().all(|l| l.1.ends_with("(40)")), "{l:?}");
    let done = w.lines("act.done");
    assert_eq!((done.len(), w.lines("act.begun").len()), (40, 40));
    assert!(done.iter().all(|r| r.person == Some(eva as u64)));
    clean(w);
}
