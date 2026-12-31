//! Root's way through the engine: the same acts, and what it leaves behind.

use super::*;
use crate::acts::root::{self, NotDone, Order, Origin};

fn order(act: &str, object: &str) -> Order {
    Order { act: act.into(), object: object.into(), values: json!({}) }
}

fn sudo(name: &str) -> Origin {
    Origin { sudo: Some(name.into()), release: None }
}

impl World {
    fn root_shows(&self, o: &Order) -> root::Shown {
        self.engine.root_show(&locked(&self.conn), o).unwrap()
    }
    fn root_does(&self, o: &Order, digest: &str, origin: &Origin) -> Result<(), NotDone> {
        self.engine.root_do(&self.conn, o, digest, origin, &self.log)
    }
    fn told(&self) -> Vec<root::Told> {
        root::list(&locked(&self.conn), None).unwrap()
    }
}

/// Every dangerous action of the table: root's command does it, or it stands
/// here why not. A new one makes this test fail.
#[test]
fn every_dangerous_act_is_roots_too_or_says_why_not() {
    let factors: Arc<dyn Factors> = Arc::new(StandIn);
    let dir = std::env::temp_dir().join(format!("koval_acts_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(crate::plugins::store::Store::open(&dir).unwrap());
    let engine = Engine::with_factors("https://koval.example", factors).with_acts(plugins::all(&store));
    let not = [
        // Nobody has built them as acts; root's own commands or nothing.
        ("factor.enrol", "server admin factor code"),
        ("key.revoke", "server admin provenance-keys revoke"),
        ("data.purge", "not built"),
    ];
    let conn = crate::db::init_db(":memory:").unwrap();
    for a in crate::rolemap::ACTIONS.iter().filter(|a| a.dangerous) {
        let known = engine.find(a.name).is_some();
        assert_eq!(known, !not.iter().any(|n| n.0 == a.name), "{}", a.name);
        // Known ones are reached: what is wrong is the form, not the act.
        let answer = engine.root_show(&conn, &order(a.name, "?"));
        assert_eq!(matches!(answer, Err(No::Form(_))), known, "{}", a.name);
        assert_eq!(matches!(answer, Err(No::UnknownAct)), !known, "{}", a.name);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn root_does_it_without_a_factor_and_it_is_written_down() {
    let w = World::new();
    let (ada, eva, user) = (w.admin("ada"), w.admin("eva"), w.blocked("bob"));
    let o = order("rights.grant", &user.to_string());
    let shown = w.root_shows(&o);
    // The text is the one a person approves, but for who asked.
    let n = w.wish(ada, "rights.grant", &user.to_string());
    let theirs = w.text(ada, &n).text;
    assert!(theirs.en.starts_with(&shown.text.en) && theirs.pl.starts_with(&shown.text.pl), "{theirs:?} {shown:?}");
    assert_eq!(shown.name, format!("account {user}"));
    assert!(!w.active(user) && w.told().is_empty() && w.lines("act.begun").is_empty(), "looking changes nothing");

    w.root_does(&o, &shown.digest, &sudo("sla\u{202e}wek\n")).unwrap();
    assert!(w.active(user));
    let begun = &w.lines("act.begun")[0];
    assert_eq!((begun.by.as_deref(), begun.person, begun.factor.as_deref(), begun.target), (Some("root"), None, Some("root"), Some(user as u64)));
    assert_eq!(begun.foreign.as_ref().unwrap()["sudo"], "slawek", "a claim stands with the words of strangers");
    let done = &w.lines("act.done")[0];
    assert_eq!((done.by.as_deref(), done.of.as_deref()), (Some("root"), Some(begun.id.as_str())));
    let by: String = locked(&w.conn).query_row("SELECT restored_by FROM tokens WHERE id = ?1", [user], |r| r.get(0)).unwrap();
    assert_eq!(by, "root");

    // Each administrator is shown it until just this person has seen it.
    let told = w.told();
    assert_eq!((told.len(), told[0].act.as_str(), told[0].sudo.as_deref(), &told[0].text), (1, "rights.grant", Some("slawek"), &shown.text));
    assert_eq!(locked(&w.conn).query_row("SELECT COUNT(*) FROM notice_inbox WHERE kind = 'root'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    let c = locked(&w.conn);
    let counts = || (root::count_unseen(&c, ada).unwrap(), root::count_unseen(&c, eva).unwrap());
    assert_eq!(counts(), (1, 1));
    root::seen(&c, ada, &[told[0].id, 999]).unwrap();
    root::seen(&c, ada, &[told[0].id]).unwrap();
    assert_eq!(counts(), (0, 1));
    assert!(root::unseen(&c, ada).unwrap().0.is_empty() && root::unseen(&c, eva).unwrap() == (told, 1));
    drop(c);

    // Not twice: it is another state now.
    assert!(matches!(w.root_does(&o, &shown.digest, &sudo("x")), Err(NotDone::No(No::Impossible(_)))));
    assert_eq!(w.told().len(), 1);
    clean(w);
}

#[test]
fn what_changed_since_it_was_shown_is_not_done() {
    let w = World::new();
    let o = order("policy.write", "new");
    let shown = w.root_shows(&o);
    // What changes by itself is no difference.
    locked(&w.conn).execute("INSERT INTO act_stops VALUES (1, 'x', 9)", []).unwrap();
    assert_eq!(w.root_shows(&o).digest, shown.digest);
    // Another object with this digest, and another state.
    assert!(matches!(w.root_does(&order("policy.write", "other"), &shown.digest, &sudo("x")), Err(NotDone::Changed(_))));
    locked(&w.conn).execute("UPDATE t_policy SET value = 'meanwhile'", []).unwrap();
    let Err(NotDone::Changed(now)) = w.root_does(&o, &shown.digest, &sudo("x")) else { panic!("done") };
    assert!(now.text.en.contains("meanwhile") && now.digest != shown.digest);
    for bad in ["", "sha384:00"] {
        assert!(matches!(w.root_does(&o, bad, &sudo("x")), Err(NotDone::Changed(_))));
    }
    assert_eq!((w.policy().as_str(), w.told().len(), w.lines("act.begun").len()), ("meanwhile", 0, 0));
    w.root_does(&o, &now.digest, &sudo("x")).unwrap();
    assert_eq!(w.policy(), "new");
    clean(w);
}

/// Two at once: one is done, the other one is told that something changed.
#[test]
fn two_roots_at_once_are_done_once() {
    let w = World::new();
    let o = order("policy.write", "new");
    let shown = w.root_shows(&o);
    let start = Barrier::new(2);
    let one = || {
        start.wait();
        w.root_does(&o, &shown.digest, &sudo("x"))
    };
    let (a, b) = std::thread::scope(|s| {
        let (a, b) = (s.spawn(one), s.spawn(one));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!(a.is_ok() != b.is_ok() && w.told().len() == 1 && w.lines("act.done").len() == 1);
    clean(w);
}

#[test]
fn no_log_or_a_failure_means_no_change_and_no_record() {
    let w = World::at(
        {
            let dir = std::env::temp_dir().join(format!("koval_acts_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        },
        true,
    );
    let o = order("policy.write", "new");
    let shown = w.root_shows(&o);
    assert!(matches!(w.root_does(&o, &shown.digest, &sudo("x")), Err(NotDone::No(No::Log))));
    assert_eq!((w.policy().as_str(), w.told().len()), ("old", 0));
    let w = w.restart_with(false);
    for bad in ["fails", "panics", "commit"] {
        let o = order("policy.write", bad);
        let shown = w.root_shows(&o);
        assert!(matches!(w.root_does(&o, &shown.digest, &sudo("x")), Err(NotDone::No(No::Undone))), "{bad}");
        assert_eq!((w.policy().as_str(), w.told().len()), ("old", 0), "{bad}");
    }
    assert_eq!((w.lines("act.not_done").len(), w.lines("act.done").len()), (3, 0));
    clean(w);
}

#[test]
fn killed_in_between_root_reads_the_truth_after_the_start() {
    for (cut, done) in [(Cut::AfterBegun, false), (Cut::AfterChange, false), (Cut::AfterCommit, true), (Cut::AfterDone, true)] {
        let w = World::new();
        let o = order("policy.write", "new");
        let shown = w.root_shows(&o);
        *locked(&w.engine.cut) = Some(cut);
        assert!(w.root_does(&o, &shown.digest, &sudo("x")).is_err());
        let w = w.restart();
        assert_eq!((w.policy() == "new", w.told().len() == 1), (done, done), "{cut:?}");
        assert_eq!((w.lines("act.done").len() == 1, w.lines("act.not_done").len() == 1), (done, !done), "{cut:?}");
        clean(w);
    }
}

/// What is left for persons: the last administrator, one without a factor, an
/// ordinary account.
#[test]
fn root_blocks_every_account() {
    let w = World::new();
    let (last, bare, plain) = (w.admin("last"), w.person("bare"), w.person("plain"));
    note_person(&locked(&w.conn), bare, true, "").unwrap();
    for (id, admin, remain) in [(last, true, false), (bare, true, false), (plain, false, false)] {
        let o = order("admin.lock", &id.to_string());
        let s = w.root_shows(&o);
        assert_eq!((s.text.en.contains("ADMINISTRATOR is blocked"), s.text.en.contains("NO ADMINISTRATOR REMAINS")), (admin, !remain), "{}", s.text.en);
        w.root_does(&o, &s.digest, &sudo("x")).unwrap();
        assert!(!w.active(id));
        assert!(matches!(w.engine.root_show(&locked(&w.conn), &o), Err(No::Impossible(_))));
    }
    // A person still blocks neither the last one nor somebody without a factor.
    let (ada, eva) = (w.admin("ada"), w.person("eva"));
    for id in [ada, eva] {
        let n = w.wish(ada, "admin.lock", &id.to_string());
        no!(w.show(&koval(ada), &n, Some(&w.code(ada))), No::Impossible(_));
    }
    clean(w);
}

#[test]
fn an_act_by_the_release_list_is_called_so() {
    let w = World::new();
    let o = order("policy.write", "new");
    let shown = w.root_shows(&o);
    w.root_does(&o, &shown.digest, &Origin { sudo: None, release: Some("0.1.0".into()) }).unwrap();
    let begun = &w.lines("act.begun")[0];
    assert_eq!((begun.by.as_deref(), begun.factor.as_deref()), (Some("root"), Some("release-list")));
    assert_eq!(w.told()[0].release.as_deref(), Some("0.1.0"));
    clean(w);
}
