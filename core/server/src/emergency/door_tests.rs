//! Both ends of the socket, with hostile and broken ones on the other side.
//! Who is "root" is a parameter here: the user of the test, or somebody else.

use super::*;
use crate::acts::root::{Order, Origin};
use crate::acts::{self, Engine};
use crate::logbook::Logbook;
use crate::plugins::store::Store;
use serde_json::json;
use std::sync::Mutex;

struct World {
    dir: PathBuf,
    served: Served,
    user: i64,
}

fn me() -> u32 {
    // SAFETY: cannot fail.
    unsafe { libc::geteuid() }
}

const SHORT: Patience = Patience { question: Duration::from_millis(1500), line: Duration::from_millis(300) };

impl World {
    /// A database with a blocked account.
    fn new() -> World {
        World::below("")
    }

    fn below(sub: &str) -> World {
        let dir = std::env::temp_dir().join(format!("koval_door_{}", uuid::Uuid::new_v4())).join(sub);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::init_db(dir.join("koval.db")).unwrap();
        let mut c = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
        (c.reserve, c.free_floor, c.dir) = (4096, 0, dir.join("log"));
        let log = Logbook::open(c, &conn).unwrap();
        let user = crate::db::upsert_oidc_principal(&conn, "bob", "oidc$bob", "oidc:bob", "2026-12-31T00:00:00Z", false).unwrap().id;
        crate::db::revoke_token(&conn, user).unwrap();
        let store = Arc::new(Store::open(&dir.join("plugins")).unwrap());
        let engine = Engine::without_factor("https://koval.example").with_acts(acts::plugins::all(&store));
        World { dir, served: Served { conn: Arc::new(Mutex::new(conn)), engine: Arc::new(engine), store, log }, user }
    }

    fn db(&self) -> PathBuf {
        self.dir.join("koval.db")
    }

    fn open(&self, root: u32, patience: Patience) {
        open(&self.db(), self.served.clone(), root, patience).unwrap();
    }

    fn talk(&self) -> Result<Talk, Text> {
        match knock(&self.db(), me())? {
            Found::Server(s) => Talk::begin(s, Duration::from_secs(5)),
            Found::Nobody => panic!("nobody listens"),
        }
    }

    fn order(&self) -> Order {
        Order { act: "rights.grant".into(), object: self.user.to_string(), values: json!({}) }
    }

    fn active(&self) -> bool {
        self.served.conn.lock().unwrap().query_row("SELECT is_active FROM tokens WHERE id = ?1", [self.user], |r| r.get(0)).unwrap()
    }

    /// The whole line of the order that gives the account its rights back.
    fn line(&self) -> Vec<u8> {
        let Answer::Shown { shown } = self.served.answer(&Request::Show { order: self.order() }) else { panic!() };
        let mut line = serde_json::to_vec(&Request::Do { order: self.order(), digest: shown.digest, origin: Origin::default() }).unwrap();
        line.push(b'\n');
        line
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[test]
fn root_asks_and_the_server_does_it() {
    let w = World::new();
    w.open(me(), Patience::default());
    let mut t = w.talk().unwrap();
    assert!(t.greeting.root && t.greeting.import.ends_with("plugins/import"));
    let Answer::Shown { shown } = t.ask(&Request::Show { order: w.order() }).unwrap() else { panic!() };
    assert!(shown.text.en.contains("\"bob\"") && !w.active());
    // The same connection, however long the person has read.
    assert_eq!(t.ask(&Request::Do { order: w.order(), digest: shown.digest, origin: Origin::default() }).unwrap(), Answer::Done {});
    assert!(w.active());
    let Answer::Record { acts } = w.talk().unwrap().ask(&Request::Record { before: None }).unwrap() else { panic!() };
    assert_eq!((acts.len(), acts[0].act.as_str()), (1, "rights.grant"));
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(std::fs::metadata(beside(&w.db())).unwrap().permissions().mode() & 0o777, 0o600);
}

/// Anybody else is told so, and what they send is not even read.
#[test]
fn nobody_but_root_gives_orders() {
    let w = World::new();
    w.open(me() + 1, Patience::default());
    let why = w.talk().err().unwrap().english();
    assert!(why.contains("only from root") && why.contains("nothing was done"), "{why}");
    let mut s = UnixStream::connect(beside(&w.db())).unwrap();
    let _ = s.write_all(&w.line());
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut said = String::new();
    // Closed with something unread: the greeting may be all, or a reset.
    let _ = s.read_to_string(&mut said);
    assert!(!said.contains("answer") && !said.contains("import\":\"/"), "{said}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!w.active());
}

/// Every beginning of an order, up to the last byte before its end.
#[test]
fn an_order_cut_in_the_middle_does_nothing() {
    let w = World::new();
    w.open(me(), SHORT);
    let line = w.line();
    for n in [0, 1, line.len() / 2, line.len() - 2, line.len() - 1] {
        let mut s = UnixStream::connect(beside(&w.db())).unwrap();
        s.write_all(&line[..n]).unwrap();
        drop(s);
        // And one that just stays: the server does not wait for ever.
        let mut s = UnixStream::connect(beside(&w.db())).unwrap();
        s.write_all(&line[..n]).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut said = Vec::new();
        s.read_to_end(&mut said).unwrap();
        assert_eq!(said.iter().filter(|b| **b == b'\n').count(), 1, "only the greeting");
        assert!(!w.active(), "{n} bytes");
    }
    // Two orders at once, no JSON, an unknown field, too much.
    let mut unknown: serde_json::Value = serde_json::from_slice(&line).unwrap();
    unknown["and"] = json!(1);
    for bad in [[&line[..], &line[..]].concat(), b"{}\n".to_vec(), b"\n".to_vec(), format!("{unknown}\n").into_bytes(), vec![b'x'; MAX_LINE + 100_000]] {
        let mut s = UnixStream::connect(beside(&w.db())).unwrap();
        let _ = s.write_all(&bad);
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let _ = s.read_to_end(&mut Vec::new());
        assert!(!w.active());
    }
    // It goes on for others.
    let mut s = UnixStream::connect(beside(&w.db())).unwrap();
    s.write_all(&line).unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    s.read_to_end(&mut Vec::new()).unwrap();
    assert!(w.active(), "a whole order is done, also when nobody asks further");
}

#[test]
fn silent_connections_do_not_keep_root_out_for_ever() {
    let w = World::new();
    w.open(me(), SHORT);
    let held: Vec<_> = (0..MOST).map(|_| w.talk().unwrap()).collect();
    let mut one_more = w.talk().unwrap();
    assert!(one_more.ask(&Request::Record { before: None }).is_err(), "all places are taken");
    std::thread::sleep(SHORT.question + Duration::from_millis(500));
    assert!(w.talk().unwrap().ask(&Request::Record { before: None }).is_ok());
    drop(held);
}

/// What somebody else has put in the place of the socket.
#[test]
fn a_strange_socket_is_not_talked_to() {
    let w = World::new();
    let path = beside(&w.db());
    let knocked = || knock(&w.db(), me());
    assert!(matches!(knocked(), Ok(Found::Nobody)));
    // Of a server that is gone.
    drop(UnixListener::bind(&path).unwrap());
    assert!(matches!(knocked(), Ok(Found::Nobody)));
    std::fs::remove_file(&path).unwrap();
    // A file, a folder, a pipe, and links to a real socket and to nothing.
    let other = w.dir.join("other.sock");
    let listener = UnixListener::bind(&other).unwrap();
    std::fs::write(&path, "").unwrap();
    assert!(knocked().is_err());
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(knocked().is_err());
    std::fs::remove_dir(&path).unwrap();
    for to in [&other, &w.dir.join("nothing")] {
        std::os::unix::fs::symlink(to, &path).unwrap();
        assert!(knocked().is_err(), "{to:?}");
        std::fs::remove_file(&path).unwrap();
    }
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "nobody was connected through a link");
    // A real one, but its owner is not the owner of the database.
    let _listener = UnixListener::bind(&path).unwrap();
    assert!(matches!(knocked(), Ok(Found::Server(_))));
    let why = knock(&w.db(), me() + 1).err().unwrap().english();
    assert!(why.contains(&me().to_string()) && why.contains("Nothing was done"), "{why}");
    // What is no socket is not deleted by a server that starts.
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, "mine").unwrap();
    assert!(open(&w.db(), w.served.clone(), me(), SHORT).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
}

/// A server of another version, one that hangs, one that dies.
#[test]
fn a_server_that_does_not_answer_right_is_told_as_it_is() {
    let w = World::new();
    let order = || Request::Do { order: w.order(), digest: "d".into(), origin: Origin::default() };
    // What it says first, what it says to an order, and what the command knows then.
    let good = serde_json::to_string(&Greeting { koval_admin: PROTOCOL, version: "9".into(), root: true, import: String::new() }).unwrap() + "\n";
    for (first, second, known) in [("", None, None), ("SSH-2.0-x\n", None, None), ("{\"koval_admin\":2,\"version\":\"9\\u001b[2J\",\"root\":true}\n", None, None), (&good, Some(""), Some(false)), (&good, Some("{\"answer\":\"done\"}"), Some(false)), (&good, Some("{\"answer\":\"shrug\"}\n"), Some(false))] {
        let path = beside(&w.db());
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let (first, second) = (first.to_string(), second.map(str::to_string));
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.write_all(first.as_bytes()).unwrap();
            if let Some(second) = second {
                let _ = s.read(&mut [0u8; 4096]);
                s.write_all(second.as_bytes()).unwrap();
            }
        });
        let Ok(Found::Server(s)) = knock(&w.db(), me()) else { panic!() };
        match (Talk::begin(s, Duration::from_secs(2)), known) {
            (Err(why), None) => assert!(why.english().contains("nothing was done") && !why.english().contains('\u{1b}'), "{why:?}"),
            (Ok(mut t), Some(known)) => {
                let (is, why) = t.ask(&order()).unwrap_err();
                assert!(is == known && why.english().contains("NOT KNOWN"), "{why:?}");
            }
            (other, _) => panic!("{:?}", other.map(|_| ())),
        }
        server.join().unwrap();
    }
    // A question that changes nothing has a certain end.
    let path = beside(&w.db());
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.write_all(good.as_bytes()).unwrap();
        let _ = s.read(&mut [0u8; 4096]);
    });
    let mut t = w.talk().unwrap();
    assert!(t.ask(&Request::Record { before: None }).unwrap_err().0);
    server.join().unwrap();
}

/// The name of a socket has room for 107 bytes.
#[test]
fn a_long_path_is_no_hindrance() {
    let w = World::below(&["a-folder-with-a-long-name"; 6].join("/"));
    assert!(beside(&w.db()).as_os_str().len() > 150);
    w.open(me(), Patience::default());
    assert!(w.talk().unwrap().ask(&Request::Record { before: None }).is_ok());
    // A second start finds the old one and takes its place.
    w.open(me(), Patience::default());
    assert!(w.talk().unwrap().ask(&Request::Record { before: None }).is_ok());
}

#[test]
fn a_lock_is_seen_without_making_or_following_anything() {
    let w = World::new();
    let lock = w.dir.join("koval.db.lock");
    assert!(!is_locked(&w.db()) && !lock.exists());
    let held = crate::recovery::lock_database(&w.db()).unwrap();
    assert!(is_locked(&w.db()));
    drop(held);
    assert!(!is_locked(&w.db()));
    std::fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink("/dev/zero", &lock).unwrap();
    assert!(!is_locked(&w.db()));
}

#[test]
fn a_release_list_names_plugins_and_publishers_only() {
    let w = World::new();
    let Answer::Shown { shown } = w.served.answer(&Request::Show { order: w.order() }) else { panic!() };
    let origin = Origin { sudo: None, release: Some("0.1.0".into()) };
    let refused = |order: Order| matches!(w.served.answer(&Request::Do { order, digest: shown.digest.clone(), origin: origin.clone() }), Answer::No { word, .. } if word == "release");
    assert!(refused(w.order()));
    // Nor does it change the keys of a publisher who is known.
    for (what, refuses) in [("replace_publisher", true), ("renew_publisher", true), ("add_publisher", false), ("plugin", false)] {
        assert_eq!(refused(Order { act: "plugin.authorize".into(), object: "x".into(), values: json!({"do": what}) }), refuses, "{what}");
    }
    assert!(!w.active());
}
