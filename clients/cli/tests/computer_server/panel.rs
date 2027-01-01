//! The real `koval-panel` at the real server: every other test of the panel
//! meets a stand-in for KOVAL (clients/panel/src/tests.rs). Here the stand-ins
//! are OxiTerm, which sends what a page would send and nothing else, and the
//! identity provider.

use super::*;
use std::collections::{BTreeSet, HashMap};

const TOKEN: &str = "app-token-0123456789";
type Page = serde_json::Map<String, Value>;

/// The panel's program, always as the sources are now: `cargo test` builds the
/// program of another package only when that has tests like these.
fn panel_program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let program = Path::new(env!("CARGO_BIN_EXE_koval")).with_file_name("koval-panel");
        let target = program.parent().and_then(Path::parent).unwrap();
        let built = Command::new(env!("CARGO")).args(["build", "--locked", "-p", "koval-panel", "--target-dir"]).arg(target).status().unwrap();
        assert!(built.success() && program.exists(), "the panel cannot be built");
        program
    })
}

/// One answer over HTTP: the status and the body.
fn http(port: u16, path: &str, token: &str, body: &Value) -> (u16, String) {
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.to_string();
    write!(c, "POST {path} HTTP/1.1\r\nhost: 127.0.0.1\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut all = Vec::new();
    c.read_to_end(&mut all).unwrap();
    let all = String::from_utf8_lossy(&all).to_string();
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or_else(|| panic!("{path}: {all}"));
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), body.to_string())
}

/// The value of an attribute in one tag of the page.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.split_once(&format!(" {name}=\""))?.1.split('"').next()
}

struct AtPanel {
    _running: Running,
    port: u16,
    /// What stands on the pages, by session.
    pages: Arc<Mutex<HashMap<u64, Page>>>,
    /// Everything that the panel ever sent.
    sent: Arc<Mutex<String>>,
    page: String,
    /// What the page binds: OxiTerm sends the values of these with each press.
    bound: BTreeSet<String>,
}

impl Host {
    /// A new key of a panel, for its file and the server.
    fn panel_key(&self, name: &str) -> (PathBuf, String) {
        let file = self.dir.0.join(name);
        let out = Command::new(panel_program()).arg("new-key").arg(&file).env("KOVAL_LANG", "en").output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success(), "{out:?}");
        (file, said.lines().next().unwrap().to_string())
    }

    /// Root enters it. The server is stopped: at one that runs only root can,
    /// and a test is not root.
    fn enter(&self, file: &Path, id: &str) {
        let public = format!("{}.pub", file.display());
        let out = self.admin(&["panel", "key", &public, "--digest", id]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    /// A server that knows this key.
    fn start_with(&self, key: &(PathBuf, String)) -> Running {
        drop(self.start(&[]));
        self.enter(&key.0, &key.1);
        self.start(&[])
    }

    fn panel(&self, server: u16, key: Option<&Path>) -> AtPanel {
        let pages = Arc::<Mutex<HashMap<u64, Page>>>::default();
        let sent = Arc::<Mutex<String>>::default();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let oxiterm = l.local_addr().unwrap().port();
        let (into, all) = (pages.clone(), sent.clone());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let Some((what, body)) = request(&mut c) else { continue };
                let session = what.split('/').nth(2).and_then(|n| n.parse().ok()).unwrap();
                let patch: Page = serde_json::from_str(&body).unwrap();
                assert!(patch.len() <= 100 && body.len() <= 64 * 1024, "OxiTerm ignores a larger one");
                all.lock().unwrap().push_str(&body);
                into.lock().unwrap().entry(session).or_default().extend(patch);
                let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            }
        });
        // It listens at a number that is free now.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut c = Command::new(panel_program());
        c.arg("serve").env_clear().env("KOVAL_LANG", "en").env("OXITERM_APP_TOKEN", TOKEN).env("KOVAL_PANEL_LISTEN", format!("127.0.0.1:{port}"));
        c.env("KOVAL_URL", format!("http://127.0.0.1:{server}")).env("OXITERM_URL", format!("http://127.0.0.1:{oxiterm}")).env("KOVAL_OIDC_ISSUER", &self.provider.issuer);
        if let Some(key) = key {
            c.env("KOVAL_PANEL_KEY_FILE", key);
        }
        let running = Running { child: c.stderr(Stdio::inherit()).spawn().unwrap(), port };
        let end = std::time::Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(std::time::Instant::now() < end, "the panel does not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        let folder = self.dir.0.join("page");
        assert!(Command::new(panel_program()).arg("pages").arg(&folder).status().unwrap().success());
        let page = std::fs::read_to_string(folder.join("panel.thtml")).unwrap();
        let tags = || page.split('<');
        let bound = ["bind-state", "bind-value", "bind-show"].iter().flat_map(|a| tags().filter_map(|t| attribute(t, a))).map(|k| k.split('=').next().unwrap().to_string()).collect();
        AtPanel { _running: running, port, pages, sent, page, bound }
    }
}

impl AtPanel {
    fn now(&self, session: u64) -> Page {
        self.pages.lock().unwrap().get(&session).cloned().unwrap_or_default()
    }

    /// As OxiTerm writes a value into an event; the rows of a table are not sent.
    fn written(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Array(l) if l.iter().any(|x| x.is_object()) => None,
            Value::Array(l) => Some(format!("[{}]", l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))),
            other => Some(other.to_string()),
        }
    }

    /// The button or row is on the page now.
    fn is_there(&self, now: &Page, action: &str) -> bool {
        let shown = |tag: &str| match attribute(tag, "bind-show").map(|c| c.split_once('=').unwrap_or((c, ""))) {
            None => true,
            Some((key, "")) => !matches!(now.get(key), None | Some(Value::Null) | Some(Value::Bool(false))) && now[key] != "",
            Some((key, want)) => match now.get(key) {
                Some(Value::Array(l)) => l.iter().any(|x| x == want),
                Some(v) => AtPanel::written(v).as_deref() == Some(want),
                None => want == "false",
            },
        };
        self.page.split('<').any(|tag| {
            let button = attribute(tag, "event-htmx") == Some(action);
            let row = attribute(tag, "row-action").zip(action.split_once(':')).is_some_and(|(a, (name, id))| a == name && now.get(attribute(tag, "rows").unwrap()).and_then(Value::as_array).is_some_and(|rows| rows.iter().any(|r| r["id"] == id)));
            (button || row) && shown(tag)
        })
    }

    /// A press on something that is there, after typing. Gives the page after it.
    #[track_caller]
    fn press(&self, session: u64, action: &str, typed: &[(&str, &str)]) -> Page {
        // No person is faster, and the server counts requests by the minute.
        std::thread::sleep(Duration::from_secs(1));
        let mut now = self.now(session);
        assert!(self.is_there(&now, action), "{action} is not on the page: {}", filled(&now));
        for (field, text) in typed {
            assert!(self.page.contains(&format!("bind-value=\"{field}\"")), "{field}");
            now.insert(field.to_string(), json!(text));
        }
        self.pages.lock().unwrap().insert(session, now.clone());
        let state: HashMap<&String, String> = self.bound.iter().filter_map(|k| Some((k, AtPanel::written(now.get(k)?)?))).collect();
        self.event(session, action, &json!(state))
    }

    /// The same with what only a signed request does. Right after its start the
    /// server takes none for some seconds; the panel says so and the person waits.
    fn sign(&self, session: u64, action: &str, typed: &[(&str, &str)]) -> Page {
        let s = self.press(session, action, typed);
        let error = s["error"].as_str().unwrap_or("");
        let Some(seconds) = error.split_once("KOVAL has just started, and takes this in ").and_then(|(_, r)| r.split(' ').next()?.parse().ok()) else { return s };
        assert!(error.contains("no code was used"), "{error}");
        std::thread::sleep(Duration::from_secs(seconds));
        self.press(session, action, typed)
    }

    fn event(&self, session: u64, action: &str, state: &Value) -> Page {
        let (status, body) = http(self.port, "/events", TOKEN, &json!({"action": action, "state": state, "session_id": session, "username": "guest", "auth_method": "Guest"}));
        assert!(status == 200 || status == 204, "{action}: {status} {body}");
        if status == 200 {
            self.sent.lock().unwrap().push_str(&body);
            self.pages.lock().unwrap().entry(session).or_default().extend(serde_json::from_str::<Page>(&body).unwrap());
        }
        self.now(session)
    }

    fn until(&self, session: u64, what: &str, ok: impl Fn(&Page) -> bool) -> Page {
        let end = std::time::Instant::now() + Duration::from_secs(45);
        loop {
            let now = self.now(session);
            if ok(&now) {
                return now;
            }
            assert!(std::time::Instant::now() < end, "never seen: {what}: {}", filled(&now));
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn sign_in(&self, h: &Host, session: u64, person: &str) -> Page {
        *h.provider.at_the_door.lock().unwrap() = person.into();
        // Before the first state the page shows the sign-in.
        let s = self.event(session, "login", &json!({}));
        assert_eq!(s["stage"], "device", "{s:?}");
        let s = self.until(session, "the sign-in", |s| s.get("authed") == Some(&json!(true)));
        assert_eq!((&s["who"], &s["screen"]), (&json!(person), &json!("builds")));
        s
    }

    /// Somebody who has no role here signs in, and has one screen.
    fn knock(&self, h: &Host, session: u64, person: &str) -> Page {
        *h.provider.at_the_door.lock().unwrap() = person.into();
        self.event(session, "login", &json!({}));
        let s = self.until(session, "the screen for asking", |s| s.get("authed") == Some(&json!(true)));
        assert_eq!((&s["screen"], &s["who"], &s["x_view"]), (&json!("asking"), &json!(""), &json!("on")), "{}", filled(&s));
        says(&s, "x_text", &format!("Your number: {person}"));
        s
    }

    /// An administrator makes an invitation. Gives its password.
    fn invite(&self, session: u64, label: &str) -> String {
        self.press(session, "server", &[]);
        self.press(session, "x_pick:access", &[]);
        self.press(session, "x_invitations", &[]);
        self.press(session, "x_invite_new", &[]);
        let s = self.press(session, "x_make", &[("x_label", label)]);
        let password = s["x_big"].as_str().unwrap().to_string();
        assert_eq!(password.len(), 23, "{}", filled(&s));
        let s = self.press(session, "x_back", &[]);
        assert!(s["x_rows"].to_string().contains(label) && !filled(&s).contains(&password), "{}", filled(&s));
        password
    }

    /// Reads to the last page. Gives that one, with the text of all.
    fn read_on(&self, session: u64) -> Page {
        let mut s = self.now(session);
        let mut text = s["x_text"].as_str().unwrap().to_string();
        while can(&s, "next") {
            std::thread::sleep(Duration::from_secs(2));
            s = self.press(session, "x_next", &[]);
            text += s["x_text"].as_str().unwrap();
        }
        s.insert("x_text".into(), text.into());
        s
    }

    /// Sets up the phone of this person on the screen for it, after a mistake with each code.
    fn phone(&self, h: &Host, session: u64, person: &str) -> Phone {
        self.press(session, "server", &[]);
        self.press(session, "x_pick:computers", &[]);
        self.press(session, "x_phone", &[]);
        let no = self.sign(session, "x_phone_code", &[("x_once", "AAAA-AAAA")]);
        says(&no, "error", "not valid for you");
        let s = self.press(session, "x_phone_code", &[("x_once", &h.code(person).0)]);
        let phone = Phone { secret: s["x_big"].as_str().unwrap().replace(' ', ""), last: 0.into() };
        assert_eq!(phone.secret.len(), 32, "{s:?}");
        let no = self.press(session, "x_confirm", &[("x_code", "000000")]);
        says(&no, "error", "another code");
        let s = self.press(session, "x_confirm", &[("x_code", &phone.next())]);
        says(&s, "x_head", "Your phone code works");
        assert!(s["x_rows"].to_string().contains("phone code"), "{s:?}");
        phone
    }

    /// Opens the administrator's part on the screen of approvals. Gives the code that did it.
    fn open_part(&self, session: u64, phone: &Phone) -> String {
        self.press(session, "server", &[]);
        self.press(session, "x_pick:acts", &[]);
        let code = phone.next();
        let s = self.sign(session, "x_open", &[("x_code", &code)]);
        says(&s, "x_note", "part is open, until");
        assert!(!can(&s, "open"));
        code
    }

    /// Asks that every file has to be read: a policy that anybody may ask for.
    fn ask_for_policy(&self, session: u64) -> String {
        self.press(session, "server", &[]);
        self.press(session, "x_pick:plugins", &[]);
        self.press(session, "x_policy", &[]);
        let s = self.press(session, "x_ask", &[("x_langs", ""), ("x_scan", "")]);
        says(&s, "x_head", "NOTHING HAS HAPPENED YET");
        s["x_at"].as_str().unwrap().to_string()
    }
}

/// A phone that calculates codes. Each is good once.
struct Phone {
    secret: String,
    last: std::cell::Cell<u64>,
}

impl Phone {
    /// The next code, as soon as the server takes it: it takes that of the next
    /// 30 seconds too.
    fn next(&self) -> String {
        let step = step_now().max(self.last.get() + 1);
        while step_now() + 1 < step {
            std::thread::sleep(Duration::from_millis(200));
        }
        self.last.set(step);
        digits_at(&self.secret, step)
    }
}

/// What stands on a page, without its empty fields.
fn filled(s: &Page) -> String {
    s.iter().filter(|(_, v)| !matches!(v, Value::Bool(false)) && **v != "" && **v != json!([])).map(|(k, v)| format!("\n  {k}: {v}")).collect()
}

fn can(s: &Page, what: &str) -> bool {
    s["x_can"].as_array().is_some_and(|c| c.iter().any(|x| x == what))
}

#[track_caller]
fn says(s: &Page, field: &str, words: &str) {
    let said = s[field].as_str().unwrap_or_else(|| panic!("{field}: {}", filled(s))).replace('\n', "");
    assert!(said.contains(words), "{field}: {said}\n{}", filled(s));
}

/// With a second factor a sign-in alone puts nothing away: a phone code opens
/// the part on the same screen. More of a notice counts at once.
#[test]
fn what_root_did_is_put_away_with_a_phone_code() {
    let h = Host::new();
    let key = h.panel_key("panel-key");
    let server = h.start_with(&key);
    let p = h.panel(server.port, Some(&key.0));
    let s = p.sign_in(&h, 1, "ada");
    assert_eq!((&s["title"], &s["no_jobs"], &s["att_note"]), (&json!("builds"), &json!(true), &json!("")));
    // Root has entered the key of the panel, and each administrator is told.
    assert_eq!(s["att"][0]["id"], "root", "{s:?}");
    let ada = p.phone(&h, 1, "ada");

    p.press(1, "server", &[]);
    p.press(1, "x_pick:root", &[]);
    says(&p.read_on(1), "x_bad", "panel.key");
    let s = p.press(1, "x_seen", &[]);
    says(&s, "x_note", "NOT put away");
    let s = p.sign(1, "x_open", &[("x_code", &ada.next())]);
    says(&s, "x_note", "part is open, until");
    // The code for the phone came from root's command too.
    p.read_on(1);
    says(&p.press(1, "x_seen", &[]), "x_bad", "factor.code");
    p.read_on(1);
    says(&p.press(1, "x_seen", &[]), "x_head", "nothing here that you have not seen");

    p.press(1, "server", &[]);
    p.press(1, "x_pick:notices", &[]);
    let s = p.press(1, "x_ways", &[]);
    says(&s, "x_note", "NO MAIL");
    assert_eq!(s["x_rows"].as_array().unwrap().len(), 10, "{s:?}");
    p.press(1, "x_pick:waiting", &[]);
    says(&p.press(1, "x_set:waiting=daily", &[]), "x_head", "Changed: A plugin waits for consent: daily");
    p.press(1, "notices", &[]);
    p.press(1, "server", &[]);
    assert_eq!(p.press(1, "builds", &[])["att"], json!([]));
}

/// Less of what is told at once is asked for, read and approved in the panel;
/// another administrator hears of it.
#[test]
fn an_act_goes_through_the_panel_and_others_are_told() {
    let h = Host::new();
    let key = h.panel_key("panel-key");
    let server = h.start_with(&key);
    let p = h.panel(server.port, Some(&key.0));
    p.sign_in(&h, 1, "ada");
    let ada = p.phone(&h, 1, "ada");
    let opened = p.open_part(1, &ada);
    p.press(1, "server", &[]);
    p.press(1, "x_pick:notices", &[]);
    p.press(1, "x_ways", &[]);
    p.press(1, "x_pick:acts", &[]);
    let s = p.press(1, "x_set:acts=daily", &[]);
    says(&s, "x_head", "NOTHING HAS HAPPENED YET");
    says(&s, "x_text", "tell an administrator less, or later (notice.lower)");
    let number = s["x_at"].as_str().unwrap().to_string();
    // The part is open, so the text takes no code.
    p.press(1, "x_read", &[]);
    let s = p.read_on(1);
    says(&s, "x_text", "Until now: at once, by mail. From now on: in the daily summary.");
    let word = s["x_big"].as_str().unwrap().to_string();
    assert!(word.starts_with("notice acts "), "{word}");
    // What opened the part does not approve.
    says(&p.press(1, "x_approve", &[("x_word", &word), ("x_code", &opened)]), "error", "used already");
    let s = p.press(1, "x_approve", &[("x_word", &word), ("x_code", &ada.next())]);
    says(&s, "x_head", &format!("Act {number}: approved, and it is done"));
    p.press(1, "server", &[]);
    p.press(1, "x_pick:notices", &[]);
    let s = p.press(1, "x_ways", &[]);
    assert_eq!(s["x_rows"][0], json!({"id": "acts", "cells": [{"t": "daily", "c": "s-done"}, "A dangerous act was done"]}));

    // Bob is told at the top of his first screen, until he has read it.
    let s = p.sign_in(&h, 2, "bob");
    let first: Vec<&Value> = s["att"].as_array().unwrap().iter().map(|a| &a["id"]).collect();
    assert_eq!(first, ["root", "notices"], "{s:?}");
    let s = p.press(2, "att:notices", &[]);
    says(&s, "x_bad", "Dangerous acts among it: 1");
    says(&s, "x_text", "tell an administrator less, or later: notice acts");
    says(&s, "x_text", "with: phone code.");
    p.read_on(2);
    says(&p.press(2, "x_seen", &[]), "x_head", "nothing that you have not looked at");
    let s = p.press(2, "server", &[]);
    assert!(s["x_rows"].to_string().contains("notices"));
    let s = p.press(2, "builds", &[]);
    assert_eq!(s["att"].as_array().unwrap().len(), 1, "{s:?}");
    // It was his look and not hers.
    let s = p.press(1, "notices", &[]);
    says(&s, "x_text", "Approved in YOUR name with: phone code");
    p.read_on(1);
    says(&p.press(1, "x_seen", &[]), "x_head", "nothing that you have not looked at");

    // Neither a code, nor the secret of the phone, nor a token was sent to a page.
    let sent = p.sent.lock().unwrap();
    assert!(sent.matches(&ada.secret).count() <= 1, "only in the address for the phone, once");
    for no in [&opened, "eyJ"] {
        assert!(!sent.contains(no), "{no}");
    }
}

/// A no to an act of the panel, and "I did not ask for this" to one of another
/// program, which cannot ask again.
#[test]
fn an_act_is_refused_and_another_program_is_stopped() {
    let h = Host::new();
    let key = h.panel_key("panel-key");
    let server = h.start_with(&key);
    let p = h.panel(server.port, Some(&key.0));
    // The server tells the administrators that it knows by then.
    p.sign_in(&h, 2, "bob");
    p.sign_in(&h, 1, "ada");
    let ada = p.phone(&h, 1, "ada");
    p.open_part(1, &ada);
    p.ask_for_policy(1);
    p.press(1, "x_read", &[]);
    let s = p.press(1, "x_refuse", &[]);
    says(&s, "x_head", "refused");

    let wish = json!({"act": "policy.write", "object": "policy", "values": {"policy": {"languages": [], "scanners": [], "every_file_scanned": true}}});
    let ask = || http(server.port, "/acts", &h.provider.token("ada"), &wish);
    let (status, body) = ask();
    assert_eq!(status, 202, "{body}");
    let number = number_of(&serde_json::from_str(&body).unwrap());
    p.press(1, "acts", &[]);
    p.press(1, "server", &[]);
    p.press(1, "builds", &[]);
    p.until(1, "the wish of the other program", |s| s["att"].to_string().contains(&format!("{number} WAITS")));
    p.press(1, &format!("att:{number}"), &[]);
    says(&p.now(1), "x_text", "calls itself koval-cli (NOT PROVEN), from 127.0.0.1");
    p.press(1, "x_read", &[]);
    says(&p.press(1, "x_not_mine", &[]), "x_head", "refused");
    p.press(1, "acts", &[]);
    says(&p.now(1), "x_head", "1 acts of that program have ended, and it cannot ask you again for a day");
    let (status, body) = ask();
    assert!(status == 403 && body.contains("\"stopped\""), "{status} {body}");
    // Another administrator hears of it.
    p.press(2, "server", &[]);
    p.press(2, "x_pick:notices", &[]);
    for _ in 0..5 {
        if p.read_on(2)["x_text"].as_str().unwrap().contains("did not ask") {
            break;
        }
        // The server hands notices out every two seconds.
        std::thread::sleep(Duration::from_secs(4));
        p.press(2, "server", &[]);
        p.press(2, "x_pick:notices", &[]);
    }
    let s = p.now(2);
    let read = p.sent.lock().unwrap().contains("did not ask for an act that the program");
    assert!(read, "{}", filled(&s));
    // The panel is no stranger: it goes on asking.
    p.ask_for_policy(1);
}

/// The server is started anew under a panel that goes on, and beside it stands
/// one with a key that nobody has entered.
#[test]
fn a_restart_closes_the_part_and_a_wrong_key_opens_nothing() {
    let h = Host::new();
    let key = h.panel_key("panel-key");
    let server = h.start_with(&key);
    let port = server.port;
    let p = h.panel(port, Some(&key.0));
    p.sign_in(&h, 1, "ada");
    let ada = p.phone(&h, 1, "ada");
    p.open_part(1, &ada);
    let before = p.ask_for_policy(1);
    drop(server);
    let _server = h.start(&[("KOVAL_PORT", &port.to_string())]);
    // The panel took the part for open still.
    says(&p.press(1, "x_read", &[]), "error", "part has closed. Open it again");
    // For some seconds KOVAL takes no signature, and looks at no code.
    says(&p.press(1, "x_read", &[("x_code", "123456")]), "error", "KOVAL has just started, and takes this in ");
    // After them it sees by itself that the act of before is over.
    let s = p.until(1, "the end of the act", |s| s["x_head"].as_str().is_some_and(|t| t.contains("too late")));
    says(&s, "x_head", &before);
    // Codes of before the start are not taken.
    ada.last.set(ada.last.get().max(step_now()));
    p.press(1, "acts", &[]);
    p.press(1, "server", &[]);
    p.press(1, "x_pick:tokens", &[]);
    assert_eq!((&p.now(1)["tk_view"], &p.now(1)["error"]), (&json!("list"), &json!("")), "{:?}", p.now(1));
    p.press(1, "builds", &[]);
    p.open_part(1, &ada);
    p.ask_for_policy(1);
    p.press(1, "x_read", &[]);
    says(&p.press(1, "x_refuse", &[]), "x_head", "refused");

    // The other panel: signed requests are refused, so it goes on without a key.
    let other = h.panel(port, Some(&h.panel_key("other-key").0));
    let s = other.sign_in(&h, 1, "ada");
    says(&s, "att_note", "koval approve");
    other.press(1, "server", &[]);
    let s = other.press(1, "x_pick:acts", &[]);
    assert!(!can(&s, "open"), "{s:?}");
    other.press(1, "server", &[]);
    let s = other.press(1, "x_pick:computers", &[]);
    assert!(!can(&s, "phone") && s["x_rows"].to_string().contains("phone code"), "{s:?}");
    other.ask_for_policy(1);
    let s = other.now(1);
    assert!(!can(&s, "read") && s["x_big"].as_str().unwrap().starts_with("koval approve "), "{s:?}");
    // Nor does it put anything away.
    other.press(1, "acts", &[]);
    other.press(1, "server", &[]);
    says(&other.press(1, "x_pick:notices", &[]), "x_text", "Added as YOUR second factor: phone code");
    other.read_on(1);
    let s = other.press(1, "x_seen", &[]);
    says(&s, "x_note", "On your computer: koval unlock, then koval admin notices");
    assert!(!can(&s, "open"), "{s:?}");
}

/// From an invitation to somebody who works here: the panel, `koval`, and the
/// two ways in which a role is given, neither of them by KOVAL.
#[test]
fn somebody_without_a_role_asks_and_gets_in() {
    let (h, home) = (Host::new(), Dir::new());
    let server = h.start(&[]);
    let port = server.port;
    let p = h.panel(port, None);
    let s = p.sign_in(&h, 1, "ada");
    assert_eq!(s["att"], json!([]), "nobody asks");
    let password = p.invite(1, "for Eve");

    // One screen, and no other door: these are on no page of hers, and are sent all the same.
    p.knock(&h, 2, "new-eve");
    for action in ["builds", "webhooks", "computers", "guard", "mylog", "access", "att:acts"] {
        let s = p.event(2, action, &json!({}));
        assert_eq!((&s["screen"], &s["error"]), (&json!("asking"), &json!("")), "{action}");
    }
    let s = p.press(2, "x_send", &[("x_invite", "WRONG-WRONG-WRONG-WRONG")]);
    says(&s, "x_bad", "not valid");
    assert_eq!(s["x_invite"], "");
    // As people type it.
    let s = p.press(2, "x_send", &[("x_invite", &password.to_lowercase().replace('-', " "))]);
    says(&s, "x_note", "request is made");
    says(&s, "x_text", "waits for the administrators");
    assert!(!can(&s, "f_invite"));
    // Used up, also for somebody else.
    p.knock(&h, 3, "new-ivan");
    says(&p.press(3, "x_send", &[("x_invite", &password)]), "x_bad", "not valid");

    // The same in `koval`: the number, a role that is missing, and a request.
    let run = |person: &str, args: &[&str]| said(h.koval(&home, port, person, args));
    let (exit, v) = run("new-ivan", &["access", "--json"]);
    assert!(exit == Some(0) && v["number"] == "new-ivan" && v["has_role"] == false && v["waiting_since"].is_null(), "{v}");
    let (exit, v) = run("new-ivan", &["job", "list"]);
    assert!(exit == Some(6) && v.as_str().unwrap().contains("koval access"), "{v}");
    let (exit, v) = run("ada", &["admin", "access", "invite", "--label", "for Ivan", "--json"]);
    assert_eq!(exit, Some(0), "{v}");
    let second = v["password"].as_str().unwrap().to_string();
    let (exit, seen) = on_a_terminal(h.koval(&home, port, "new-ivan", &["access", "request"]), &[("Invitation password:", &second)]);
    assert!(exit == Some(0) && seen.contains("Your number here: new-ivan") && seen.contains("waits for the administrators"), "{seen}");
    // Before a password is typed.
    let (exit, seen) = on_a_terminal(h.koval(&home, port, "new-ivan", &["access", "request"]), &[]);
    assert!(exit != Some(0) && seen.contains("waits for the administrators already") && !seen.contains("Invitation password:"), "{seen}");

    // Ada sees both, and the line for the role file as it has to stand there.
    p.press(1, "server", &[]);
    let s = p.press(1, "x_pick:access", &[]);
    assert_eq!(s["x_rows"].as_array().unwrap().len(), 2, "{}", filled(&s));
    let row = s["x_rows"].as_array().unwrap().iter().find(|r| r.to_string().contains("new-eve")).unwrap();
    let s = p.press(1, &format!("x_pick:{}", row["id"].as_str().unwrap()), &[]);
    let text = s["x_text"].as_str().unwrap();
    says(&s, "x_text", "KOVAL gives no role by itself");
    let mut entry: Value = serde_json::from_str(&text[text.find('{').unwrap()..=text.find('}').unwrap()]).unwrap();
    assert_eq!((&entry["subject"], &entry["koval_roles"]), (&json!("new-eve"), &json!([])));
    // `koval` has the same line; the first screen says that somebody asks.
    let (_, v) = run("ada", &["admin", "access", "requests", "--json"]);
    let line = v["requests"].as_array().unwrap().iter().find(|r| r["subject"] == "new-eve").unwrap();
    assert_eq!(serde_json::from_str::<Value>(line["role_entry"].as_str().unwrap()).unwrap(), entry);
    assert!(line.get("name").is_none(), "{v}");
    let ivans = v["requests"].as_array().unwrap().iter().find(|r| r["subject"] == "new-ivan").unwrap()["id"].to_string();
    p.press(1, "x_back", &[]);
    p.press(1, "server", &[]);
    let s = p.press(1, "builds", &[]);
    assert!(s["att"].to_string().contains("ask for a role here: 2"), "{}", s["att"]);

    // The provider gives Ivan a role. It stands in his next token, and the panel fetches that.
    says(&p.press(3, "x_again", &[]), "x_text", "waits for the administrators");
    h.provider.given.lock().unwrap().push("new-ivan".into());
    let s = p.press(3, "x_again", &[]);
    assert_eq!((&s["screen"], &s["who"], &s["x_view"]), (&json!("builds"), &json!("new-ivan"), &json!("")), "{}", filled(&s));
    // His request has closed by itself.
    let (exit, v) = run("ada", &["admin", "access", "close", &ivans, "--json"]);
    assert_eq!(exit, Some(7), "{v}");

    // No password was sent to a page but the one time to her who made it, and none is kept.
    assert_eq!(p.sent.lock().unwrap().matches(&password).count(), 1);
    let kept = h.all_it_keeps();
    for secret in [&password, &password.replace('-', ""), &second] {
        assert!(!kept.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }

    if !may_be_root() {
        return eprintln!("skipped from the role file on: no user namespaces, and the file must be root's");
    }
    // Root writes a role into that very line, and loads the file.
    entry["koval_roles"] = json!(["koval-build"]);
    let place = json!({"ceiling": ["koval-admin"], "protected_place": true});
    let roles = json!({"schema": 1, "providers": [{"issuer": h.provider.issuer, "audience": "koval-api", "map": [{"provider_role": "koval-admin", "koval_roles": ["koval-admin"]}], "people": [entry], "clients": {"koval-cli": place, "koval-panel": place}}]});
    let file = h.dir.0.join("roles.json");
    std::fs::write(&file, roles.to_string()).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    drop(server);
    let _server = h.start_for_root(&[("KOVAL_PORT", &port.to_string()), ("KOVAL_ROLE_MAP", file.to_str().unwrap())]);
    let s = p.press(2, "x_again", &[]);
    assert_eq!((&s["screen"], &s["who"], &s["is_admin"]), (&json!("builds"), &json!("new-eve"), &json!(false)), "{}", filled(&s));
    p.press(2, "server", &[]);
    let s = p.press(2, "x_pick:mylog", &[]);
    assert_eq!((&s["screen"], &s["ev_mode"], &s["error"]), (&json!("events"), &json!("own"), &json!("")), "{}", filled(&s));
    p.press(2, "ev_leave", &[]);
    assert!(!p.now(2)["x_rows"].to_string().contains("\"access\""));
    p.press(1, "server", &[]);
    says(&p.press(1, "x_pick:access", &[]), "x_head", "Nobody asks for a role here now");
    assert_eq!(run("new-eve", &["job", "list", "--json"]).0, Some(0));
}

/// A host that takes every connection and never says a word: what is fetched
/// from there is "building" until somebody cancels it.
fn silent_host() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || l.incoming().flatten().collect::<Vec<_>>());
    port
}

/// The requests of `person`'s account, as the event log has them.
fn accesses(h: &Host, action: &str, job: &str) -> Vec<Value> {
    let all = h.all_it_keeps();
    let lines = all.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Value>(l).ok());
    lines.filter(|l| l["event"] == "access" && l["action"] == action && l["job"] == job && l["scope"] == "all").collect()
}

/// Builds of somebody else: whose they are comes from the real event log, a log
/// is read only when somebody presses, and cancelling asks twice.
#[test]
fn a_build_of_somebody_else_is_read_and_cancelled_on_purpose() {
    let h = Host::new();
    let key = h.panel_key("panel-key");
    drop(h.start(&[]));
    h.enter(&key.0, &key.1);
    let server = h.start(&[("KOVAL_SOURCE_ALLOW_HOSTS", "127.0.0.1")]);
    let p = h.panel(server.port, Some(&key.0));
    p.sign_in(&h, 1, "ada");
    let ada = p.phone(&h, 1, "ada");
    p.open_part(1, &ada);
    // Not earlier: git does not wait for ever for a host that says nothing.
    let wish = json!({"project": format!("https://127.0.0.1:{}/team/widget", silent_host()), "git_ref": "main", "hardware": schema::HardwareProfile::default()});
    let (status, body) = http(server.port, "/build", &h.provider.token("bob"), &wish);
    assert!(status == 200 || status == 202, "{status} {body}");
    let job = serde_json::from_str::<Value>(&body).unwrap()["id"].as_str().unwrap().to_string();

    p.press(1, "server", &[]);
    assert_eq!(p.press(1, "builds", &[])["builds"], json!([]), "her own list stays her own");
    p.press(1, "server", &[]);
    let s = p.press(1, "x_pick:others", &[]);
    says(&s, "x_bad", "things of OTHERS");
    assert_eq!((&s["x_rows"][0]["id"], &s["x_rows"][0]["cells"][1]), (&json!(job), &json!("\"bob\"")), "{}", filled(&s));
    let s = p.press(1, &format!("x_pick:{job}"), &[]);
    says(&s, "d_whose", "NOT YOURS: a build of \"bob\" (account ");
    assert_eq!((&s["d_st"], &s["log_note"]), (&json!("building"), &json!("unread")), "{}", filled(&s));
    // The page asks for the state again and again, and that is no reading.
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(p.now(1)["error"], "", "{}", filled(&p.now(1)));
    assert_eq!(accesses(&h, "job.read", &job).len(), 0);
    p.press(1, "ot_log", &[]);
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(accesses(&h, "job.read", &job).len(), 1, "one press, one line");

    says(&p.press(1, "ot_cancel", &[]), "d_sure", "Cancel the build of \"bob\" (account ");
    assert_eq!(accesses(&h, "job.cancel", &job).len(), 0);
    p.press(1, "ot_yes", &[]);
    let s = p.until(1, "the end", |s| s["d_st"] == "cancelled" && s["log_note"] != "loading");
    assert!(!p.is_there(&s, "ot_cancel") && accesses(&h, "job.cancel", &job).len() == 1, "{}", filled(&s));
    // No virtual machine ran here: the test lays down what one would have said.
    std::fs::write(h.dir.0.join(format!("artifacts/{job}.log")), "compiling \u{1b}[31mwidget\n").unwrap();
    p.press(1, "ot_log", &[]);
    p.until(1, "the stored log", |s| s["log_text"].as_str().is_some_and(|t| t.contains("compiling") && !t.contains('\u{1b}')));

    let s = p.press(1, "report", &[]);
    says(&s, "x_bad", "NOT YOURS");
    says(&s, "x_text", "cancelled");
    says(&p.press(1, "x_said", &[]), "x_note", "No plugin in use has anything about this build");
    p.press(1, "x_back", &[]);
    p.press(1, "x_build", &[]);
    let s = p.press(1, "ev_here", &[]);
    says(&s, "ev_whose", "NOT YOURS");
    assert!(s["ev_rows"].to_string().contains("cancel"), "{}", filled(&s));
    let s = p.press(1, "ev_leave", &[]);
    assert_eq!((&s["log_note"], &s["log_text"]), (&json!("unread"), &json!("")), "going back reads nothing");
    let s = p.press(1, "others", &[]);
    assert_eq!((&s["d_whose"], &s["error"]), (&json!(false), &json!("")), "{}", filled(&s));

    // Bob sees that an administrator was there, and not who.
    let s = p.sign_in(&h, 2, "bob");
    assert_eq!(s["builds"].as_array().unwrap().len(), 1);
    p.press(2, &format!("open_build:{job}"), &[]);
    let s = p.press(2, "ev_here", &[]);
    assert!(s["ev_rows"].to_string().contains("administrator") && !filled(&s).contains("ada"), "{}", filled(&s));
}
