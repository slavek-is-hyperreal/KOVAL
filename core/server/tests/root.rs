//! Root, the service's user and a stranger at one server: the real program in a
//! user namespace that has all three. And a server that starts, stops, is full
//! or older.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_server");

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("koval_root_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Dir(dir)
    }

    fn settings(&self) -> Vec<(&'static str, String)> {
        let at = |sub: &str| self.0.join(sub).display().to_string();
        vec![
            ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()), ("KOVAL_LANG", "en".into()), ("TMPDIR", at("tmp")), ("KOVAL_DB", at("db/koval.db")), ("KOVAL_ARTIFACTS_DIR", at("artifacts")),
            ("KOVAL_FC_JOBS_DIR", at("jobs")), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval".into()), ("KOVAL_BIND", "127.0.0.1".into()), ("KOVAL_PORT", "0".into()),
        ]
    }

    fn server(&self, more: &[(&str, &str)]) -> Server {
        let mut c = Command::new(EXE);
        c.env_clear().envs(self.settings()).envs(more.iter().copied());
        Server::start(c)
    }

    /// With the database alone, as it is documented.
    fn admin(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = Command::new(EXE).env_clear().env("PATH", "/usr/bin:/bin").env("KOVAL_LANG", "en").env("KOVAL_DB", self.0.join("db/koval.db")).current_dir("/").arg("admin").args(args).output().unwrap();
        (out.status.code(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    fn blocked(&self) -> i64 {
        let c = rusqlite::Connection::open(self.0.join("db/koval.db")).unwrap();
        c.busy_timeout(Duration::from_secs(20)).unwrap();
        c.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active, issuer, subject, kind) VALUES (?1, 'oidc:bob', '2026-12-31T10:00:00+00:00', 0, 'http://127.0.0.1:1/realms/koval', ?1, 'person')",
            [uuid::Uuid::new_v4().to_string()],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn active(&self, id: i64) -> bool {
        rusqlite::Connection::open(self.0.join("db/koval.db")).unwrap().query_row("SELECT is_active FROM tokens WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Server(Child, String);

impl Server {
    fn start(mut c: Command) -> Server {
        let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (sender, lines) = mpsc::channel();
        for out in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let sender = sender.clone();
            std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(sender.send(l))));
        }
        drop(sender);
        let mut server = Server(child, String::new());
        while !server.1.contains("API listening") {
            let line = lines.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("it does not serve: {}", server.1));
            server.1 += &(line + "\n");
        }
        server
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn digest_in(said: &str) -> String {
    said.split_whitespace().rfind(|w| w.starts_with("sha384:")).unwrap_or_else(|| panic!("no digest: {said}")).to_string()
}

/// The digest that `--show` prints is what a script may say yes with.
fn unblock(d: &Dir, id: i64) -> (Option<i32>, String) {
    let id = id.to_string();
    let (exit, said) = d.admin(&["account", "unblock", &id, "--show"]);
    assert!(exit == Some(0) && said.contains("Nothing was done"), "{said}");
    d.admin(&["account", "unblock", &id, "--digest", &digest_in(&said)])
}

#[test]
fn a_stopped_server_is_worked_for_with_its_own_settings() {
    let d = Dir::new();
    let id = {
        let (log, plugins) = (d.0.join("log-elsewhere"), d.0.join("plugins-elsewhere"));
        let _server = d.server(&[("KOVAL_LOG_DIR", log.to_str().unwrap()), ("KOVAL_PLUGIN_DIR", plugins.to_str().unwrap())]);
        d.blocked()
    };
    let (exit, said) = unblock(&d, id);
    assert!(exit == Some(0) && d.active(id), "{said}");
    // One log and one store: the server's.
    assert!(!d.0.join("db/log").exists() && !d.0.join("db/plugin-store").exists());
    let lines: String = std::fs::read_dir(d.0.join("log-elsewhere")).unwrap().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap_or_default()).collect();
    assert!(lines.contains("\"act.done\"") && lines.matches("\"server.start\"").count() == 1, "{lines}");
    // The chain is whole for the server that comes after.
    drop(d.server(&[("KOVAL_LOG_DIR", d.0.join("log-elsewhere").to_str().unwrap())]));
    let out = Command::new(EXE).env_clear().args(["admin", "log", "check"]).arg(d.0.join("log-elsewhere")).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

/// A server that starts holds the lock and has no socket yet; one that is
/// older never has one. Both: nothing is done beside it.
#[test]
fn a_server_without_a_socket_is_waited_for_and_never_worked_around() {
    let d = Dir::new();
    drop(d.server(&[]));
    let id = d.blocked();
    let digest = digest_in(&d.admin(&["account", "unblock", &id.to_string(), "--show"]).1);
    let lock = std::fs::File::options().write(true).open(d.0.join("db/koval.db.lock")).unwrap();
    lock.lock().unwrap();
    let begun = Instant::now();
    let (exit, said) = d.admin(&["account", "unblock", &id.to_string(), "--digest", &digest]);
    assert!(exit == Some(1) && said.contains("older than this program") && said.contains("nothing was done"), "{said}");
    assert!(begun.elapsed() >= Duration::from_secs(9) && !d.active(id));
    // It comes while the command waits.
    let after = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            drop(lock);
        });
        d.admin(&["account", "unblock", &id.to_string(), "--digest", &digest])
    });
    assert!(after.0 == Some(0) && d.active(id), "{}", after.1);
}

/// A database that this version has not served yet says nothing about where the
/// log is: no second one is begun.
#[test]
fn a_database_of_an_older_server_is_not_touched() {
    let d = Dir::new();
    drop(d.server(&[]));
    let id = d.blocked();
    rusqlite::Connection::open(d.0.join("db/koval.db")).unwrap().execute("DELETE FROM server_facts WHERE name = 'root_settings'", []).unwrap();
    let (exit, said) = d.admin(&["account", "unblock", &id.to_string(), "--show"]);
    assert!(exit == Some(1) && said.contains("start it once"), "{said}");
    // And one that is none at all.
    let empty = Dir::new();
    assert_eq!(empty.admin(&["plugin", "list"]).0, Some(1));
    assert_eq!(std::fs::read_dir(empty.0.join("db")).unwrap().count(), 0, "nothing was made");
}

/// A disk with less room than the log keeps free: nothing that gives rights.
#[test]
fn a_full_disk_means_nothing_is_done() {
    let d = Dir::new();
    drop(d.server(&[("KOVAL_LOG_FREE_MIB", "1048576")]));
    let id = d.blocked();
    let (exit, said) = unblock(&d, id);
    assert!(exit == Some(1) && said.contains("event log cannot be written") && !d.active(id), "{said}");
    let (_, said) = d.admin(&["record"]);
    assert!(said.contains("Root has done nothing here"), "{said}");
    drop(d.server(&[]));
    assert_eq!(unblock(&d, id).0, Some(0));
}

/// Whatever stands in the names of the database, nobody is shown a part of it.
#[test]
fn a_text_with_hidden_signs_is_not_agreed_to() {
    let d = Dir::new();
    drop(d.server(&[]));
    let id = d.blocked();
    let c = rusqlite::Connection::open(d.0.join("db/koval.db")).unwrap();
    // The number at the provider goes through the same cleaning as every word
    // of a stranger; what it hides is then not in the frame, and nothing moves.
    c.execute("UPDATE tokens SET name = 'oidc:x' || char(27) || '[2J' || char(8238) || 'y', subject = 'a' || char(8203) || 'b' WHERE id = ?1", [id]).unwrap();
    let (_, said) = d.admin(&["account", "unblock", &id.to_string(), "--show"]);
    assert!(!said.contains(['\u{1b}', '\u{202e}', '\u{200b}']), "{said:?}");
}

/// Root, the service's user 5 and the stranger 7.
#[test]
#[ignore = "needs newuidmap and subordinate ids: a user namespace with more than one user"]
fn root_alone_gives_orders_and_leaves_no_file_of_its_own() {
    let d = Dir::new();
    let root = d.0.display();
    let env: String = d.settings().iter().map(|(k, v)| format!("{k}='{v}' ")).collect();
    // The server as user 5, as systemd starts it.
    let script = format!(
        r#"set -u; umask 077
chown -R 5:5 {root}; chmod 755 {root} {root}/db
as() {{ setpriv --reuid "$1" --regid "$1" --clear-groups env -i {env} "${{@:2}}"; }}
admin() {{ KOVAL_LANG=en SUDO_USER=ada KOVAL_DB={root}/db/koval.db {EXE} admin "$@" < /dev/null 2>&1; }}
start() {{ setpriv --reuid 5 --regid 5 --clear-groups env -i {env} {EXE} > {root}/said 2>&1 & SERVER=$!; for i in $(seq 600); do grep -q 'API listening' {root}/said && break; sleep 0.1; done; }}
stop() {{ kill $SERVER; wait $SERVER 2> /dev/null; }}
start
echo "socket $(stat -c '%u %a %F' {root}/db/koval.db.admin)"
echo "== root"; admin plugin list; echo "exit $?"
echo "== service"; as 5 {EXE} admin plugin list 2>&1; echo "exit $?"
chmod 666 {root}/db/koval.db.admin
echo "== stranger"; as 7 {EXE} admin plugin list 2>&1; echo "exit $?"
echo "== show"; admin policy --none --show; echo "exit $?"
# A stranger's socket in the place of the server's.
mv {root}/db/koval.db.admin {root}/db/away; chmod 777 {root}/db
setpriv --reuid 7 --regid 7 --clear-groups python3 -I -c 'import socket, sys, time
s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(); print("listens", flush=True); s.settimeout(20)
c = s.accept()[0]; print("GOT", len(c.recv(100)), flush=True)' {root}/db/koval.db.admin > {root}/fake & FAKE=$!
for i in $(seq 100); do grep -q listens {root}/fake && break; sleep 0.1; done
echo "== fake"; admin plugin list; echo "exit $?"
wait $FAKE; cat {root}/fake
rm {root}/db/koval.db.admin; mv {root}/db/away {root}/db/koval.db.admin; chmod 755 {root}/db
stop
echo "== stopped"; admin policy --none --show; echo "exit $?"
echo "files of others: $(find {root} ! -uid 5 ! -name said ! -name fake | wc -l)"
echo "readable by others: $(find {root}/db -type f -perm /007 ! -name fake | wc -l)"
start; echo "== again"; admin plugin list; echo "exit $?"; stop
chown -R 0:0 {root}
"#
    );
    let out = Command::new("unshare").args(["--map-auto", "--map-root-user", "bash", "-c", &script]).current_dir("/").env("LC_ALL", "C.UTF-8").output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let part = |name: &str| said.split(&format!("== {name}\n")).nth(1).unwrap_or_else(|| panic!("{said}")).split("== ").next().unwrap().to_string();
    assert!(said.contains("socket 5 600 socket"), "{said}");
    assert!(part("root").contains("no publisher") && part("root").contains("exit 0"), "{said}");
    for other in ["service", "stranger"] {
        assert!(part(other).contains("only from root") && part(other).contains("exit 1"), "{other}: {said}");
    }
    assert!(part("show").contains("DANGER") && part("show").contains("exit 0"), "{said}");
    assert!(part("fake").contains("answers user 7") && part("fake").contains("exit 1") && part("fake").contains("GOT 0"), "{said}");
    assert!(part("stopped").contains("exit 0") && said.contains("files of others: 0") && said.contains("readable by others: 0"), "{said}");
    assert!(part("again").contains("exit 0"), "{said}");
}

/// The panel's key: shown first, entered with its own digest, told to every
/// administrator, and taken away again. The same with and without a server.
#[test]
fn the_panels_key_is_entered_by_root() {
    let d = Dir::new();
    let file = d.0.join("panel-key.pub");
    let key = koval_provenance::proof::FactorKey::generate().unwrap();
    std::fs::write(&file, format!("koval-panel-key-v1.pub {}\n", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, key.public_key()))).unwrap();
    let file = file.to_str().unwrap();
    let kept = || -> i64 { rusqlite::Connection::open(d.0.join("db/koval.db")).unwrap().query_row("SELECT COUNT(*) FROM server_facts WHERE name = 'panel_key'", [], |r| r.get(0)).unwrap() };
    let server = d.server(&[]);
    drop(server);
    let (exit, said) = d.admin(&["panel", "key", file, "--show"]);
    assert!(exit == Some(0) && said.contains("DANGER") && said.contains("koval-panel") && kept() == 0, "{said}");
    // Nobody is there to ask, and the wrong digest is none.
    assert!(d.admin(&["panel", "key", file]).0 == Some(1) && d.admin(&["panel", "key", file, "--digest", "x"]).0 == Some(1) && kept() == 0);
    let (exit, said) = d.admin(&["panel", "key", file, "--digest", &key.id().to_string()]);
    assert!(exit == Some(0) && kept() == 1, "{said}");
    let (_, record) = d.admin(&["record"]);
    assert!(record.contains("panel.key") && record.contains(&key.id().to_string()), "{record}");
    let (exit, said) = d.admin(&["panel", "key", "--none"]);
    assert!(exit == Some(0) && kept() == 0, "{said}");
    assert_eq!(d.admin(&["panel", "key", "/dev/null", "--digest", "x"]).0, Some(1));
}
