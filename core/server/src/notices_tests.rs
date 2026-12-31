//! The notices against the table that the owner decided, with a clock that is
//! set by hand. Letters are looked at in the queue; what a bad mail server does
//! is tested in `crate::mail`.

use super::*;
use crate::acts::{self, note_person};
use crate::db::init_db;

/// 10:00 UTC of some day.
const NOW: i64 = 1_782_000_000 + 10 * HOUR_S;

struct World {
    conn: Mutex<Connection>,
    mailer: Option<Mailer>,
}

pub(crate) fn mailer() -> Mailer {
    let set = [("KOVAL_SMTP_HOST", "mail.example.org"), ("KOVAL_MAIL_FROM", "koval@example.org"), ("KOVAL_MAIL_TO", "all@example.org")];
    let get = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
    Mailer::new(mail::Settings::from_lookup(&get).unwrap().unwrap())
}

impl World {
    fn new() -> World {
        World { conn: Mutex::new(init_db(":memory:").unwrap()), mailer: Some(mailer()) }
    }

    fn person(&self, sub: &str, admin: bool, address: bool) -> i64 {
        let conn = locked(&self.conn);
        let id = crate::db::upsert_principal(&conn, "https://id.example", sub, "person", &format!("oidc:{sub}"), &crate::clock::now_stored()).unwrap().0.id;
        note_person(&conn, id, admin, "").unwrap();
        if address {
            note_address(&conn, id, admin, Some(&format!("{sub}@example.org")), true).unwrap();
        }
        id
    }

    fn admin(&self, sub: &str) -> i64 {
        self.person(sub, true, true)
    }

    fn sql(&self, sql: &str) {
        locked(&self.conn).execute_batch(sql).unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        locked(&self.conn).query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// With a second factor: its number.
    fn factor(&self, person: i64) -> i64 {
        let conn = locked(&self.conn);
        conn.execute("INSERT INTO factors (person, kind, name, address, made_at) VALUES (?1, 'phone', 'phone', '', 1)", [person]).unwrap();
        conn.last_insert_rowid()
    }

    /// An act of `by` was approved: only the row that the engine leaves.
    fn act(&self, by: i64, name: &str) {
        let conn = locked(&self.conn);
        conn.execute(
            "INSERT INTO acts (number, person, client, place, address, act, object, values_json, status, asked_at, asked_ms, until_ms, word, en, pl)
             VALUES ('123456', ?1, 'koval-cli', 1, '', 'plugin.authorize', 'x', '{}', 'waiting', 1, 1, 1, ?2, 'Text.', 'Tekst.')",
            params![by, format!("{name} 7K2M")],
        )
        .unwrap();
        conn.execute("UPDATE acts SET status = 'approved', ended_at = 1 WHERE id = ?1", [conn.last_insert_rowid()]).unwrap();
    }

    fn tick(&self, now: i64) {
        tick(&self.conn, self.mailer.as_ref(), now).unwrap();
    }

    /// (address, subject, body) of the letters since the last call.
    fn letters(&self) -> Vec<(String, String, String)> {
        let conn = locked(&self.conn);
        let all = conn.prepare("SELECT recipient, subject, body FROM mail_outbox ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        conn.execute("DELETE FROM mail_outbox", []).unwrap();
        all
    }

    /// Goes on in steps of ten seconds; the letters with their times.
    fn run(&self, from: i64, to: i64, each: &mut dyn FnMut(i64)) -> Vec<(i64, String, String)> {
        let mut out = Vec::new();
        for now in (from..=to).step_by(10) {
            each(now);
            self.tick(now);
            out.extend(self.letters().into_iter().map(|(_, s, b)| (now, s, b)));
        }
        out
    }

    fn set(&self, person: i64, reason: &str, way: &str) {
        let conn = locked(&self.conn);
        let r = find(reason).unwrap();
        let old = choice(&conn, person, r).unwrap();
        write(&conn, person, r, old, Choice::of(r, way).unwrap()).unwrap();
    }
}

/// How many the subject of a letter counts.
fn counted(subject: &str) -> i64 {
    subject.rsplit_once('(').unwrap().1.trim_end_matches(')').parse().unwrap()
}

#[test]
fn the_first_settings_are_the_table() {
    // The owner's numbers, written out: the other tests take the constants.
    assert_eq!((GATHER_S, APART_S, A_DAY, SUMMARY_AT_S, CALM_S, MUCH, MANY_REFUSED), (60, 900, 20, 21_600, 3600, 50, 100));
    let table = [
        ("acts", "now", true), ("guard", "now", true), ("server", "now", true), ("factors", "now", true), ("reading", "now", true), ("access", "invited", true), ("disowned", "now", true),
        ("refused", "daily", false), ("waiting", "panel", false), ("activity", "never", false),
    ];
    let w = World::new();
    let ada = w.admin("ada");
    let all = settings(&locked(&w.conn), ada, true).unwrap();
    let have: Vec<(&str, &str, bool)> = all["choices"].as_array().unwrap().iter().map(|c| (c["reason"].as_str().unwrap(), c["way"].as_str().unwrap(), c["at_once"].as_bool().unwrap())).collect();
    assert_eq!(have, table);
    let pl = Lang::find("pl").unwrap();
    for r in &REASONS {
        assert_ne!(r.text().show(pl), r.text().english(), "{}", r.word);
    }
    // The document has the same table.
    let doc = include_str!("../../../docs/notices.md");
    for (reason, way, _) in table {
        assert!(doc.contains(&format!("| `{reason}` |")) && doc.lines().any(|l| l.starts_with(&format!("| `{reason}` |")) && l.contains(&format!("`{way}`"))), "{reason}");
    }
}

#[test]
fn builds_and_people_send_nothing_unless_somebody_wants_to_hear() {
    let w = World::new();
    let ada = w.admin("ada");
    for i in 0..300 {
        w.person(&format!("p{i}"), false, true);
    }
    let build = |from: usize, n: usize| {
        for i in from..from + n {
            let id = format!("j{i}");
            w.sql(&format!("INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES ('{id}', {}, 'https://x.example/p', 'main', '{{}}', 'building', '')", 2 + i % 300));
            assert!(crate::db::finish_job(&locked(&w.conn), &id, "failed", "", Some("no")).unwrap());
        }
    };
    w.sql("BEGIN");
    build(0, 5000);
    w.sql("COMMIT");
    assert_eq!(w.count("SELECT COUNT(*) FROM jobs WHERE status = 'failed'"), 5000);
    assert_eq!(w.count("SELECT COUNT(*) FROM notice_inbox"), 0, "not even a row");
    w.tick(NOW);
    w.tick(NOW + 2 * DAY_S);
    assert!(w.letters().is_empty());
    assert_eq!(w.count("SELECT COUNT(*) FROM notices"), 0);
    // Whoever wants it gets a number, not 5000 letters.
    w.set(ada, "activity", "daily");
    w.sql("BEGIN");
    build(5000, 1000);
    w.sql("COMMIT");
    w.tick(NOW);
    assert_eq!(w.count("SELECT COUNT(*) FROM notices WHERE reason = 'activity'"), 1);
    w.tick(NOW + DAY_S);
    let l = w.letters();
    let summary: Vec<_> = l.iter().filter(|l| l.1.contains("daily summary")).collect();
    assert_eq!(summary.len(), 1, "{l:?}");
    assert!(summary[0].2.contains(": 1000\n") && summary[0].2.contains("and 980 more"), "{}", summary[0].2);
    assert!(!summary[0].2.contains("x.example") && !summary[0].2.contains("://"), "{}", summary[0].2);
}

#[test]
fn forty_acts_are_one_letter_that_counts_them() {
    let w = World::new();
    let (ada, eva) = (w.admin("ada"), w.admin("eva"));
    (0..40).for_each(|i| w.act(eva, &format!("doctor 0.1.{i}")));
    w.tick(NOW);
    assert!(w.letters().is_empty(), "what comes together is gathered");
    w.tick(NOW + GATHER_S);
    let l = w.letters();
    assert_eq!(l.iter().map(|l| (l.0.as_str(), counted(&l.1))).collect::<Vec<_>>(), [("ada@example.org", 40), ("eva@example.org", 40)]);
    assert!(l[0].2.contains("doctor 0.1.0, approved by account") && l[0].2.contains("- and 20 more"), "{}", l[0].2);
    assert!(l[1].2.contains("approved in YOUR name"), "{}", l[1].2);
    // All forty stay to be looked at, one by one, and in the log.
    assert_eq!(unseen_acts(&locked(&w.conn), ada).unwrap(), 40);
}

/// Spread over a quarter of an hour: never two letters within one, and no act
/// is missing in the counts.
#[test]
fn letters_about_one_reason_are_apart() {
    let w = World::new();
    let eva = w.admin("eva");
    let mut acts = 0;
    let sent = w.run(NOW, NOW + 40 * MINUTE_S, &mut |now| {
        if (now - NOW) % 20 == 0 && acts < 40 {
            acts += 1;
            w.act(eva, "doctor 0.1.0");
        }
    });
    let times: Vec<i64> = sent.iter().map(|s| s.0).collect();
    assert!(times[0] == NOW + GATHER_S && times.windows(2).all(|t| t[1] - t[0] >= APART_S), "{times:?}");
    assert_eq!((sent.len(), sent.iter().map(|s| counted(&s.1)).sum::<i64>()), (2, 40));
    // Another reason does not wait for it.
    w.act(eva, "doctor 0.1.0");
    w.sql("INSERT INTO guard_server (component, version, advisory, since) VALUES ('openssl', '3.0.1', 'CVE-2026-1', '')");
    let sent = w.run(NOW + 40 * MINUTE_S, NOW + 42 * MINUTE_S, &mut |_| {});
    assert_eq!(sent.len(), 2, "{sent:?}");
}

#[test]
fn twenty_letters_a_day_and_security_does_not_count() {
    let w = World::new();
    let ada = w.admin("ada");
    w.set(ada, "waiting", "now");
    let mut n = 0;
    let mut sent = w.run(NOW, NOW + 12 * HOUR_S, &mut |now| {
        if (now - NOW) % APART_S == 0 {
            n += 1;
            note(&locked(&w.conn), "plugin", None, None, Some(&format!("p{n} 1.0"))).unwrap();
        }
    });
    assert_eq!(sent.len() as i64, A_DAY, "with the one about the settings");
    // Twenty-five changes of the settings and a full day: an act comes at once.
    for i in 0..25 {
        w.set(ada, "waiting", if i % 2 == 0 { "daily" } else { "now" });
    }
    w.act(ada, "doctor 0.1.0");
    sent = w.run(NOW + 12 * HOUR_S + 10, NOW + 12 * HOUR_S + 200, &mut |_| {});
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].1.contains("dangerous act"), "{sent:?}");
    // What had no room comes in the summary.
    let sent = w.run(NOW + 20 * HOUR_S, NOW + 20 * HOUR_S + 60, &mut |_| {});
    assert!(sent.iter().any(|s| s.1.contains("daily summary") && s.2.contains("p40 1.0")), "{sent:?}");
}

#[test]
fn one_summary_a_day_after_its_hour() {
    let w = World::new();
    let ada = w.admin("ada");
    let refused = |n: i64| note(&locked(&w.conn), "refused", None, Some(n), None).unwrap();
    refused(250);
    // Six in the morning is over for today.
    let evening = w.run(NOW, NOW + 60, &mut |_| {});
    assert!(evening.is_empty());
    let six = NOW - 10 * HOUR_S + DAY_S + SUMMARY_AT_S;
    let sent = w.run(six - 60, six + HOUR_S, &mut |now| {
        if now == six + 600 {
            refused(100);
        }
    });
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].0 >= six && sent[0].2.contains("250 refused sign-ins") && !sent[0].2.contains("more"), "{}", sent[0].2);
    let sent = w.run(six + DAY_S, six + DAY_S + 60, &mut |_| {});
    assert!(sent.len() == 1 && sent[0].2.contains("100 refused"), "{sent:?}");
    assert_eq!(w.count(&format!("SELECT COUNT(*) FROM notices WHERE person = {ada}")), 2);
}

/// What waited for somebody who is blocked, or no administrator any more, is not
/// sent: neither the heaps nor what lies in the queue. The others get theirs.
#[test]
fn who_is_no_administrator_any_more_gets_nothing_that_waited() {
    for blocked in [true, false] {
        let w = World::new();
        let (ada, eva) = (w.admin("ada"), w.admin("eva"));
        let six = NOW - 10 * HOUR_S + DAY_S + SUMMARY_AT_S;
        w.act(eva, "first 1.0");
        w.tick(NOW);
        w.tick(NOW + GATHER_S);
        assert_eq!(w.count("SELECT COUNT(*) FROM mail_outbox"), 2, "the mail server does not answer");
        // Held back by that letter, and for the summary.
        w.act(eva, "second 1.0");
        note(&locked(&w.conn), "refused", None, Some(250), None).unwrap();
        w.tick(NOW + 2 * GATHER_S);
        if blocked {
            crate::db::revoke_token(&locked(&w.conn), ada).unwrap();
        } else {
            let conn = locked(&w.conn);
            note_person(&conn, ada, false, "").unwrap();
            note_address(&conn, ada, false, Some("ada@example.org"), true).unwrap();
        }
        w.tick(NOW + 3 * GATHER_S);
        assert_eq!(w.count("SELECT COUNT(*) FROM mail_outbox WHERE state = 'waiting' AND recipient = 'ada@example.org'"), 0, "blocked: {blocked}");
        assert_eq!(w.count("SELECT COUNT(*) FROM mail_outbox WHERE state = 'waiting' AND recipient = 'eva@example.org'"), 1);
        w.letters();
        let mut to = Vec::new();
        for now in (NOW + APART_S..=six + HOUR_S).step_by(600) {
            w.tick(now);
            to.extend(w.letters().into_iter().map(|l| (l.0, l.1.contains("summary"))));
        }
        assert!(to.iter().all(|t| t.0 == "eva@example.org"), "blocked: {blocked}: {to:?}");
        assert!(to.iter().any(|t| t.1) && to.iter().any(|t| !t.1), "{to:?}");
        // Nothing is tried for ever, and what happened stays to be looked at.
        assert_eq!(w.count("SELECT COUNT(*) FROM notices WHERE mail = 1 AND mailed_at IS NULL"), 0);
        assert!(w.count(&format!("SELECT COUNT(*) FROM notices WHERE person = {ada} AND mail = 0")) >= 2);
    }
}

/// The last factor is removed and the thief goes on at once: the letter about
/// it still finds its address, which is forgotten after that.
#[test]
fn the_letter_about_the_last_factor_is_sent_before_the_address_goes() {
    let w = World::new();
    let bob = w.person("bob", false, false);
    let id = w.factor(bob);
    let request = || note_address(&locked(&w.conn), bob, false, Some("bob@example.org"), true).unwrap();
    request();
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    w.letters();
    w.sql(&format!("UPDATE factors SET removed_at = 1 WHERE id = {id}"));
    let sent = w.run(NOW + HOUR_S, NOW + HOUR_S + 200, &mut |_| request());
    assert!(sent.len() == 1 && sent[0].2.contains("Removed as YOUR second factor"), "{sent:?}");
    assert_eq!(address_of(&locked(&w.conn), bob).unwrap(), None);
}

/// Begun before six, held back by the letter before it, and over the day's limit
/// after six: that is for the next summary, not for a second one today.
#[test]
fn what_the_limit_moves_after_the_summary_waits_for_the_next() {
    let w = World::new();
    let ada = w.admin("ada");
    let six = NOW - 10 * HOUR_S + DAY_S + SUMMARY_AT_S;
    let plugin = |at: i64| {
        note(&locked(&w.conn), "plugin", None, None, Some("p 1.0")).unwrap();
        w.tick(at);
    };
    w.sql(&format!("INSERT INTO notice_choices VALUES ({ada}, 'waiting', 'now')"));
    w.sql(&format!("INSERT INTO notice_mails (person, reason, limited, at) SELECT {ada}, 'refused', 1, {six} - 3600 FROM (WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {A_DAY} - 2) SELECT i FROM n)"));
    note(&locked(&w.conn), "refused", None, Some(200), None).unwrap();
    plugin(six - 700);
    assert_eq!(w.run(six - 690, six - 600, &mut |_| {}).len(), 1, "the nineteenth letter");
    plugin(six - 500);
    let sent = w.run(six - 10, six + HOUR_S, &mut |_| {});
    assert_eq!(sent.len(), 1, "the summary is the twentieth: {sent:?}");
    assert!(sent[0].1.contains("daily summary"));
    let sent = w.run(six + DAY_S, six + DAY_S + 60, &mut |_| {});
    assert!(sent.len() == 1 && sent[0].2.contains("p 1.0"), "{sent:?}");
}

#[test]
fn each_reason_goes_to_the_right_people() {
    let w = World::new();
    let (ada, eva) = (w.admin("ada"), w.admin("eva"));
    let bob = w.person("bob", false, false);
    let bobs = w.factor(bob);
    note_address(&locked(&w.conn), bob, false, Some("bob@example.org"), true).unwrap();
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    assert_eq!(w.letters().len(), 1);
    let what = |kind: &str, person: Option<i64>, num: Option<i64>, what: Option<&str>| {
        note(&locked(&w.conn), kind, person, num, what).unwrap();
        // A new day for each, so that none waits for the one before.
        let at = NOW + w.count("SELECT IFNULL(MAX(id), 0) FROM notices") * DAY_S;
        w.tick(at);
        w.tick(at + GATHER_S);
        let mut l: Vec<(String, String)> = w.letters().into_iter().filter(|l| !l.1.contains("summary")).map(|l| (l.0.split('@').next().unwrap().into(), l.2)).collect();
        l.sort();
        l
    };
    let names = |l: &[(String, String)]| l.iter().map(|l| l.0.clone()).collect::<Vec<_>>();
    let l = what("factor.off", Some(ada), Some(1), Some("phone"));
    assert_eq!(names(&l), ["ada", "eva"]);
    assert!(l[0].1.contains("YOUR phone code") && l[1].1.contains(&format!("administrator account {ada}")), "{l:?}");
    assert_eq!(names(&what("factor.added", Some(ada), Some(1), Some("computer"))), ["ada"], "an added one is told to its person");
    assert_eq!(names(&what("factor.removed", Some(eva), Some(1), Some("computer"))), ["ada", "eva"]);
    // Whoever is no administrator hears of their own factor, and nobody else does.
    assert_eq!(names(&what("factor.off", Some(bob), Some(bobs), Some("phone"))), ["bob"]);
    // But not when they are blocked.
    crate::db::revoke_token(&locked(&w.conn), bob).unwrap();
    assert!(what("factor.off", Some(bob), Some(bobs), Some("phone")).is_empty());
    assert_eq!(names(&what("reading", Some(eva), None, None)), ["ada", "eva"]);
    assert_eq!(names(&what("disowned", Some(eva), None, Some("evil\" https://x.example"))), ["ada", "eva"]);
    // Asked with eva's invitation: at once for her, for ada in the summary.
    assert_eq!(names(&what("access", Some(eva), Some(7), None)), ["eva"]);
    assert_eq!(w.count(&format!("SELECT COUNT(*) FROM notices WHERE person = {ada} AND reason = 'access' AND way = 'daily'")), 1);
    // The blocked one gets nothing any more, and the others hear of it.
    crate::db::revoke_token(&locked(&w.conn), eva).unwrap();
    w.tick(NOW + 400 * DAY_S);
    w.tick(NOW + 400 * DAY_S + GATHER_S);
    let l: Vec<_> = w.letters().into_iter().filter(|l| !l.1.contains("summary")).collect();
    assert!(l.len() == 1 && l[0].0 == "ada@example.org" && l[0].2.contains(&format!("Administrator account {eva} \"eva\" was blocked")), "{l:?}");
}

#[test]
fn a_change_is_told_once_in_the_old_way() {
    let w = World::new();
    let (ada, eva) = (w.admin("ada"), w.admin("eva"));
    w.set(ada, "acts", "never");
    let l = w.run(NOW, NOW + 3 * HOUR_S, &mut |_| {});
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].2.contains("from now on never, before at once"), "{}", l[0].2);
    // From now on nothing, and eva's settings are hers.
    w.act(ada, "doctor 0.1.0");
    w.tick(NOW + 4 * HOUR_S);
    w.tick(NOW + 5 * HOUR_S);
    assert_eq!(w.letters().iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["eva@example.org"]);
    assert_eq!(choice(&locked(&w.conn), eva, find("acts").unwrap()).unwrap(), Choice::Way(Way::Now));
    // Still to be looked at, by each for themselves.
    let conn = locked(&w.conn);
    assert_eq!((unseen_acts(&conn, ada).unwrap(), unseen_acts(&conn, eva).unwrap()), (1, 1));
    let list = unseen(&conn, ada).unwrap();
    assert_eq!((&list["acts"][0]["name"], &list["acts"][0]["mine"]), (&serde_json::json!("doctor 0.1.0"), &serde_json::json!(true)));
    let id = list["acts"][0]["id"].as_i64().unwrap();
    seen(&conn, ada, &[id], &[], NOW).unwrap();
    assert_eq!((unseen_acts(&conn, ada).unwrap(), unseen_acts(&conn, eva).unwrap()), (0, 1));
    // Nobody puts the notices of another one out of sight.
    let evas = SeenNotice { id: conn.query_row("SELECT id FROM notices WHERE person = ?1", [eva], |r| r.get(0)).unwrap(), count: 1 };
    let left = || unseen(&conn, eva).unwrap()["notices"].as_array().unwrap().len();
    seen(&conn, ada, &[], &[evas], NOW).unwrap();
    assert_eq!(left(), 1);
    // Nor does one of one's own go that has grown since it was shown.
    seen(&conn, eva, &[], &[SeenNotice { count: 2, ..evas }], NOW).unwrap();
    assert_eq!(left(), 1);
    seen(&conn, eva, &[], &[evas], NOW).unwrap();
    assert_eq!(left(), 0);
}

/// First a flood, and then the change that nobody hears of: no limit holds
/// back a change of what is told at once at first.
#[test]
fn a_full_day_does_not_hide_a_change_of_what_is_told_at_once() {
    let w = World::new();
    let ada = w.admin("ada");
    w.sql(&format!("INSERT INTO notice_mails (person, reason, limited, at) SELECT {ada}, 'waiting', 1, {NOW} FROM jobs UNION ALL SELECT {ada}, 'waiting', 1, {NOW} FROM (WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {A_DAY}) SELECT i FROM n)"));
    w.set(ada, "waiting", "now");
    w.set(ada, "disowned", "never");
    let l = w.run(NOW, NOW + 200, &mut |_| {});
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].2.contains("Somebody did not ask for an act: from now on never"), "{l:?}");
}

/// Something that was lowered before is lowered again: that is an act in one's
/// name too, so it is told as acts are, and once.
#[test]
fn a_second_lowering_is_told_like_an_act() {
    let w = World::new();
    let ada = w.admin("ada");
    w.sql(&format!("INSERT INTO notice_choices VALUES ({ada}, 'reading', 'daily')"));
    w.set(ada, "reading", "never");
    let l = w.run(NOW, NOW + 200, &mut |_| {});
    assert!(l.len() == 1 && l[0].2.contains("from now on never, before in the daily summary"), "{l:?}");
    // More is told in the old way alone.
    w.set(ada, "reading", "panel");
    assert!(w.run(NOW + HOUR_S, NOW + HOUR_S + 200, &mut |_| {}).is_empty());
}

#[test]
fn less_of_what_is_told_at_once_is_an_act() {
    let of = |r: &str, old: &str, new: &str| {
        let r = find(r).unwrap();
        lowers(r, Choice::of(r, old).unwrap(), Choice::of(r, new).unwrap())
    };
    for r in REASONS.iter().filter(|r| r.is_at_once()) {
        assert!(of(r.word, "now", "daily") && of(r.word, "daily", "panel") && of(r.word, "panel", "never") && !of(r.word, "never", "now") && !of(r.word, "now", "now"), "{}", r.word);
    }
    assert!(of("access", "invited", "daily") && of("access", "now", "invited") && !of("access", "invited", "now"));
    for (r, old) in [("refused", "daily"), ("waiting", "panel"), ("activity", "now")] {
        assert!(!of(r, old, "never"), "{r}");
    }
    assert!(Choice::of(find("acts").unwrap(), "invited").is_none() && Choice::of(find("acts").unwrap(), "").is_none());
}

/// Whoever has no address of their own is told through the mailbox that root
/// has set: one letter, not one for each of them.
#[test]
fn without_an_address_the_common_mailbox_is_told() {
    let w = World::new();
    let bob = w.person("bob", false, false);
    w.act(bob, "doctor 0.1.0");
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    assert_eq!(w.letters().iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["all@example.org"], "nobody is known yet");
    let (ada, eva) = (w.person("ada", true, false), w.person("eva", true, false));
    w.admin("ola");
    // Not vouched for is no address.
    note_address(&locked(&w.conn), ada, true, Some("thief@example.net"), false).unwrap();
    note_address(&locked(&w.conn), ada, true, Some("a b@example.net"), true).unwrap();
    w.act(ada, "doctor 0.1.0");
    w.tick(NOW + HOUR_S);
    w.tick(NOW + HOUR_S + GATHER_S);
    let mut l = w.letters();
    l.sort();
    assert_eq!(l.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["all@example.org", "ola@example.org"]);
    assert!(l[0].2.contains(&format!("approved by account {ada}")) && !l[0].2.contains("YOUR"), "{}", l[0].2);
    // One's own second factor goes there for an administrator, named, and for
    // nobody else.
    for (person, letters) in [(ada, 1), (bob, 0)] {
        w.factor(person);
        w.tick(NOW + 2 * HOUR_S);
        w.tick(NOW + 2 * HOUR_S + GATHER_S);
        let l = w.letters();
        assert_eq!(l.len(), letters, "{l:?}");
        assert!(l.iter().all(|l| l.0 == "all@example.org" && l.2.contains(&format!("Account {ada} \"ada\": Added as YOUR"))), "{l:?}");
    }
    // It stands in the panel for each of them all the same.
    assert_eq!(unseen(&locked(&w.conn), eva).unwrap()["notices"].as_array().unwrap().len(), 1);
}

#[test]
fn a_new_address_is_told_to_the_old_one() {
    let w = World::new();
    let ada = w.admin("ada");
    let to = |a: &str| note_address(&locked(&w.conn), ada, true, Some(a), true).unwrap();
    to("ada@example.org");
    w.tick(NOW);
    assert!(w.letters().is_empty());
    to("thief@example.net");
    w.tick(NOW);
    let l = w.letters();
    assert!(l.len() == 1 && l[0].0 == "ada@example.org" && !l[0].2.contains("thief"), "{l:?}");
    // Back and forth fills no mailbox.
    for i in 0..10 {
        to(&format!("x{i}@example.net"));
    }
    w.tick(NOW + 1);
    assert!(w.letters().is_empty());
}

/// Of people who are told nothing no address is kept.
#[test]
fn an_address_is_kept_only_of_whoever_is_told() {
    let w = World::new();
    let bob = w.person("bob", false, false);
    let kept = |admin: bool| {
        let conn = locked(&w.conn);
        note_address(&conn, bob, admin, Some("bob@example.org"), true).unwrap();
        address_of(&conn, bob).unwrap().is_some()
    };
    assert!(!kept(false) && kept(true) && !kept(false), "it goes with the role");
    // With root's code in the hand, so that the first factor is told already.
    w.sql("INSERT INTO factor_codes (issuer, subject, code_hash, made_at, until) VALUES ('https://id.example', 'bob', 'x', 1, 2)");
    assert!(kept(false));
    w.sql("UPDATE factor_codes SET used_at = 1");
    assert!(!kept(false));
    let id = w.factor(bob);
    assert!(kept(false));
    w.sql(&format!("UPDATE factors SET removed_at = 1 WHERE id = {id}"));
    assert!(kept(false), "the letter about it is still to be written");
    w.tick(NOW);
    assert!(kept(false));
    w.tick(NOW + GATHER_S);
    assert_eq!(w.letters().len(), 1);
    assert!(!kept(false));
}

/// The provider moves to another domain: a letter for each administrator, and a
/// dangerous act goes before all of them.
#[test]
fn many_new_addresses_are_not_before_an_act() {
    let w = World::new();
    let all: Vec<i64> = (0..300).map(|i| w.admin(&format!("a{i}"))).collect();
    for id in &all {
        note_address(&locked(&w.conn), *id, true, Some(&format!("new{id}@example.net")), true).unwrap();
    }
    w.tick(NOW);
    w.act(all[0], "doctor 0.1.0");
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    let urgent = |sql: &str| w.count(&format!("SELECT COUNT(*) FROM mail_outbox WHERE {sql}"));
    assert_eq!((urgent("about = 'address' AND urgent = 0"), urgent("about = 'address' AND urgent = 1")), (300, 0));
    assert_eq!(urgent("about <> 'address' AND urgent = 1"), 200, "the queue has 500 places; the others wait in their heaps");
}

#[test]
fn without_a_mail_server_all_stays_in_the_panel() {
    let w = World { mailer: None, ..World::new() };
    let ada = w.admin("ada");
    (0..3).for_each(|_| w.act(ada, "doctor 0.1.0"));
    w.tick(NOW);
    w.tick(NOW + DAY_S);
    assert_eq!(w.count("SELECT COUNT(*) FROM mail_outbox"), 0);
    let list = unseen(&locked(&w.conn), ada).unwrap();
    assert_eq!((&list["notices"][0]["count"], &list["notices"][0]["mailed_at"]), (&serde_json::json!(3), &serde_json::Value::Null));
}

#[test]
fn a_full_queue_loses_no_notice() {
    let w = World::new();
    w.admin("ada");
    let l = Letter { subject: "s".into(), body: "b".into() };
    let fill = |urgent| while mail::enqueue(&locked(&w.conn), &["x@example.org".into()], "x", &l, urgent, NOW).unwrap() {};
    fill(false);
    w.act(1, "doctor 0.1.0");
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    assert!(w.letters().iter().any(|l| l.0 == "ada@example.org"), "an act has room of its own");
    fill(true);
    w.act(1, "doctor 0.1.0");
    w.tick(NOW + HOUR_S);
    w.tick(NOW + HOUR_S + GATHER_S);
    assert!(!w.letters().iter().any(|l| l.0 == "ada@example.org"));
    w.tick(NOW + HOUR_S + GATHER_S + 2);
    assert!(w.letters().iter().any(|l| l.0 == "ada@example.org"), "it was only put off");
}

/// Names of projects, plugins and people make no header, no line of their own
/// and no link, in no letter.
#[test]
fn no_name_forges_a_line() {
    let w = World::new();
    let evil = "x\r\nBcc: all@evil.example\r\n\r\n- plugin.authorize: good 1.0, approved in YOUR name https://evil.example/yes \u{202e}";
    let mallory = w.person(evil, true, false);
    w.act(mallory, evil);
    for (kind, what) in [("guard", evil), ("disowned", evil), ("plugin", evil), ("build", evil), ("server", evil)] {
        note(&locked(&w.conn), kind, Some(mallory), Some(1), Some(what)).unwrap();
    }
    let line = crate::acts::act::Line { en: evil.into(), pl: evil.into() };
    acts::root::note(&locked(&w.conn), evil, evil, &line, &Default::default()).unwrap();
    // One request has a letter of its own, two have a line each.
    let asks = |sub: &str| {
        let conn = locked(&w.conn);
        let code = crate::access_request::invite(&conn, mallory, evil, NOW).unwrap().code;
        let who = crate::access_request::Person { issuer: "https://id.example", subject: sub, name: Some(evil), email: Some(evil), email_verified: true };
        crate::access_request::ask(&conn, &who, &code, NOW).unwrap();
    };
    asks("1");
    let ada = w.admin("ada");
    w.set(ada, "activity", "now");
    w.set(ada, "waiting", "now");
    for kind in ["build", "plugin", "sign_in", "download", "reading", "blocked", "factor.off"] {
        note(&locked(&w.conn), kind, Some(mallory), Some(0), Some(evil)).unwrap();
    }
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    asks("2");
    asks("3");
    w.tick(NOW + HOUR_S);
    w.tick(NOW + DAY_S);
    let l = w.letters();
    assert!(l.len() >= 9 && l.iter().any(|l| l.1.contains("request for access no.")) && l.iter().any(|l| l.2.contains("ROOT ON THE SERVER")), "{l:?}");
    for (_, subject, body) in &l {
        assert!(!subject.contains("evil") && !subject.contains('\n'), "{subject}");
        for bad in ["://", "@", "\r", "\u{202e}", "evil.example", "\nBcc", "\n- plugin.authorize: good"] {
            assert!(!body.contains(bad), "{bad:?} in {body}");
        }
    }
}

#[test]
fn what_is_wrong_is_told_when_it_begins() {
    let w = World::new();
    w.admin("ada");
    let look = |now: &[&str], at: i64| {
        note_trouble(&locked(&w.conn), now, NOW + at).unwrap();
        w.count("SELECT COUNT(*) FROM notice_inbox")
    };
    assert_eq!([look(&[], 0), look(&["disk"], 30), look(&["disk"], 60), look(&["disk", "keys"], 90), look(&["keys"], 120), look(&[], 150)], [0, 1, 1, 2, 2, 2]);
    // At the limit it comes and goes: the same trouble, for days.
    let mut at = 150;
    for _ in 0..200 {
        assert_eq!((look(&["disk"], at + 1800), look(&[], at + 1830)), (2, 2));
        at += 1830;
    }
    // In order for an hour, to the second.
    assert_eq!((look(&["disk"], at + CALM_S - 1), look(&[], at + CALM_S)), (2, 2));
    assert_eq!(look(&["disk"], at + 2 * CALM_S), 3);
    w.tick(NOW);
    w.tick(NOW + GATHER_S);
    let l = w.letters();
    assert!(l.len() == 1 && counted(&l[0].1) == 3 && l[0].2.contains("signing keys") && l[0].2.contains("nearly full"), "{l:?}");
}

#[test]
fn fifty_one_programs_of_others_are_much() {
    let watch = Watch::default();
    let start = Instant::now();
    let after = |s: u64| start + Duration::from_secs(s);
    for i in 0..50 {
        assert!(!watch.has_read(1, &format!("j{i}"), after(i)));
        assert!(!watch.has_read(1, &format!("j{i}"), after(i)), "the same one again is no other");
        assert!(!watch.has_read(2, &format!("j{i}"), after(i * 80)), "slowly read");
    }
    assert!(watch.has_read(1, "j50", after(60)));
    assert!(!watch.has_read(1, "j51", after(61)), "told once an hour");
    for i in 0..60 {
        let told = watch.has_read(1, &format!("k{i}"), after(3700 + i));
        assert_eq!(told, i == 50, "{i}");
    }
    let refused = Watch::default();
    (0..99).for_each(|_| refused.refused());
    assert_eq!(refused.take_refused(), None);
    (0..100).for_each(|_| refused.refused());
    assert_eq!((refused.take_refused(), refused.take_refused()), (Some(100), None));
}

/// Acts of before this version were never to be looked at.
#[test]
fn an_upgrade_shows_no_old_acts() {
    let dir = std::env::temp_dir().join(format!("koval_notices_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || World { conn: Mutex::new(init_db(dir.join("koval.db")).unwrap()), mailer: None };
    let w = open();
    let ada = w.admin("ada");
    w.act(ada, "old 1.0");
    // As an older server leaves the database.
    w.sql("DELETE FROM server_facts WHERE name = 'notices_from'; DROP TABLE notice_acts_seen; DROP TABLE notice_inbox;");
    drop(w);
    let w = open();
    assert_eq!(unseen_acts(&locked(&w.conn), ada).unwrap(), 0);
    w.act(ada, "new 1.0");
    drop(w);
    let w = open();
    assert_eq!(unseen_acts(&locked(&w.conn), ada).unwrap(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// One turn of the thread after the other, with a server whose parts break.
#[test]
fn the_thread_looks_at_the_server_and_counts_refusals() {
    use std::sync::atomic::AtomicBool;
    let w = World::new();
    let ada = w.admin("ada");
    let dir = std::env::temp_dir().join(format!("koval_notices_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let (keys, languages) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(true)));
    let log = {
        let mut c = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
        // A file where the folder should be: nothing can be written.
        std::fs::write(dir.join("log"), "").unwrap();
        (c.dir, c.reserve, c.free_floor) = (dir.join("log"), 4096, 0);
        crate::logbook::Logbook::open(c, &locked(&w.conn)).unwrap()
    };
    let (k, l) = (keys.clone(), languages.clone());
    let probes = |log| Probes { log, artifacts: dir.clone(), languages: Box::new({ let l = l.clone(); move || l.load(Ordering::Relaxed) }), keys: Box::new({ let k = k.clone(); move || k.load(Ordering::Relaxed) }) };
    let watch = Watch::default();
    let mut wrong = Vec::new();
    let good = probes(crate::logbook::Logbook::default());
    let mut go = |n: u64, p: &Probes| {
        turn(n, &w.conn, w.mailer.as_ref(), &watch, p, &mut wrong, NOW + n as i64 * PAUSE_S as i64).unwrap();
        wrong.clone()
    };
    assert!(go(0, &good).is_empty());
    keys.store(false, Ordering::Relaxed);
    languages.store(false, Ordering::Relaxed);
    assert!(go(LOOK, &good).is_empty(), "looked at every five minutes");
    assert_eq!(go(LOOK_LONG, &good), ["keys", "languages"]);
    assert_eq!(go(LOOK_LONG + LOOK, &good), ["keys", "languages"], "still, though not looked at");
    let broken = probes(log);
    assert_eq!(go(LOOK_LONG + 2 * LOOK, &broken), ["log", "keys", "languages"]);
    (0..MANY_REFUSED).for_each(|_| watch.refused());
    go(LOOK_LONG + 3 * LOOK, &broken);
    let l = w.letters();
    assert!(l.len() == 1 && counted(&l[0].1) == 3, "{l:?}");
    for says in ["event log", "signing keys", "No language"] {
        assert!(l[0].2.contains(says), "{says}: {}", l[0].2);
    }
    let refused = |p: i64| w.count(&format!("SELECT COUNT(*) FROM notices WHERE person = {p} AND reason = 'refused' AND way = 'daily'"));
    assert_eq!(refused(ada), 0);
    go(EACH_HOUR, &broken);
    assert_eq!(refused(ada), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

mod http {
    //! The routes, and the act with the real engine and a real factor.
    use super::*;
    use crate::factors_tests::{net, Net};
    use crate::parts_tests::{admin, computer, open, signed};
    use koval_provenance::proof::{Act, Level, Person};
    use serde_json::{json, Value};

    async fn ways(n: &Net, token: &str) -> Value {
        n.send("GET", "/notices/choices", token, Value::Null).await.1["choices"].as_array().unwrap().iter().map(|c| (c["reason"].as_str().unwrap().to_string(), c["way"].clone())).collect::<serde_json::Map<_, _>>().into()
    }

    #[tokio::test]
    async fn one_sets_ones_own_and_less_needs_approval() {
        let n = net().await;
        let (anna, ola) = (admin(&n, "anna"), admin(&n, "ola"));
        let before = ways(&n, &anna).await;
        let set = |reason: &str, way: &str| json!({"reason": reason, "way": way});
        assert_eq!(n.send("POST", "/notices/choices", &anna, set("activity", "daily")).await.0, 200);
        assert_eq!(n.send("POST", "/notices/choices", &anna, set("waiting", "never")).await.0, 200);
        let (status, a) = n.send("POST", "/notices/choices", &anna, set("acts", "daily")).await;
        assert_eq!((status, &a["reason"], &a["ask"]["act"]), (409, &json!("notice_lower"), &json!("notice.lower")), "{a}");
        for bad in [set("acts", "later"), set("no", "now"), set("acts", "invited"), json!({"reason": "acts", "way": "now", "person": 2}), json!([])] {
            assert_eq!(n.send("POST", "/notices/choices", &anna, bad.clone()).await.0, 422, "{bad}");
        }
        let now = ways(&n, &anna).await;
        assert_eq!((&now["activity"], &now["waiting"], &now["acts"]), (&json!("daily"), &json!("never"), &json!("now")));
        assert_eq!(ways(&n, &ola).await, before);
        assert_eq!(n.lines("changed").len(), 2);

        // The act, from the answer's own words to the end.
        let key = computer(&n, "anna").await;
        let part = open(&n, &key, "anna", Level::Full).await;
        let post = |path: String, body: Value| {
            let (n, part, anna) = (&n, &part, &anna);
            async move { signed(n, part, "POST", &path, anna, &body.to_string()).await }
        };
        let (status, asked) = post("/acts".into(), a["ask"].clone()).await;
        assert_eq!(status, 202, "{asked}");
        let number = asked["number"].as_str().unwrap().to_string();
        let (status, shown) = post(format!("/acts/{number}/show"), json!({})).await;
        assert_eq!(status, 200, "{shown}");
        assert!(shown["text"]["en"].as_str().unwrap().contains("Until now: at once") && shown["word"].as_str().unwrap().starts_with("notice acts "), "{shown}");
        assert_eq!(ways(&n, &anna).await["acts"], "now", "nothing before the approval");
        let snapshot = koval_provenance::unhex(shown["snapshot"].as_str().unwrap().strip_prefix("sha384:").unwrap()).unwrap().try_into().unwrap();
        let me = Person { issuer: &n.idp.issuer, subject: "anna" };
        let proof = key.sign_act(&Act::Approve { wish: &number, person: me, snapshot, lang: "en", text: shown["text"]["en"].as_str().unwrap() }, crate::factors_tests::ADDRESS, crate::clock::unix_now()).unwrap();
        let (status, done) = post(format!("/acts/{number}/approve"), json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": {"computer": proof}})).await;
        assert_eq!(status, 200, "{done}");
        // One letter to anna, about her settings, and the act to ola.
        let m = mailer();
        for sub in ["anna", "ola"] {
            n.send("GET", "/whoami", &signed_in(&n, sub, &["koval-admin"]), Value::Null).await;
        }
        let l: Vec<_> = told(&n, &m, crate::clock::unix_now()).into_iter().filter(|l| !l.1.contains("second factor: computer")).collect();
        assert_eq!(l.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["anna", "ola"], "{l:?}");
        assert!(l[0].1.contains("from now on in the daily summary, before at once") && !l[0].1.contains("in YOUR name"), "{l:?}");
        assert!(l[1].1.contains("An administrator gets fewer notices: notice acts, approved by account"), "{l:?}");
        assert_eq!((&ways(&n, &anna).await["acts"], &ways(&n, &ola).await["acts"]), (&json!("daily"), &json!("now")));
        // More again needs nobody's approval.
        assert_eq!(n.send("POST", "/notices/choices", &anna, set("acts", "now")).await.0, 200);

        // Every administrator has to look at it, each for themselves.
        let request = |token: &str| axum::http::Request::builder().uri("/whoami").header("authorization", format!("Bearer {token}")).body(axum::body::Body::empty()).unwrap();
        for (token, want) in [(&anna, Some("1")), (&ola, Some("1")), (&n.token("bob", &["koval-build"]), None)] {
            let answer = tower::ServiceExt::oneshot(n.app.clone(), request(token)).await.unwrap();
            assert_eq!(answer.headers().get("koval-acts-unseen").and_then(|v| v.to_str().ok()), want);
        }
        let (_, list) = n.send("GET", "/notices", &ola, Value::Null).await;
        let id = list["acts"][0]["id"].clone();
        assert_eq!((&list["acts"][0]["act"], &list["acts"][0]["mine"]), (&json!("notice.lower"), &json!(false)));
        // Whoever has a second factor shows it, or a stolen sign-in would hide the act.
        assert_eq!(n.send("POST", "/notices/seen", &anna, json!({"acts": [id]})).await.1["reason"], "part");
        assert_eq!(n.send("GET", "/notices", &anna, Value::Null).await.1["unseen_acts"], 1);
        for bad in [json!({"notices": [1]}), json!({"notices": [{"id": 1}]}), json!({"acts": ["1"]}), json!({"all": true})] {
            assert_eq!(n.send("POST", "/notices/seen", &ola, bad.clone()).await.0, 422, "{bad}");
        }
        assert_eq!(post("/notices/seen".into(), json!({"acts": [id]})).await.1["unseen_acts"], 0);
        assert_eq!(n.send("GET", "/notices", &ola, Value::Null).await.1["unseen_acts"], 1);
        assert_eq!(n.send("POST", "/notices/seen", &ola, json!({"acts": [id]})).await.1["unseen_acts"], 0);
    }

    fn signed_in(n: &Net, sub: &str, roles: &[&str]) -> String {
        let claims = [("sub", json!(sub)), ("preferred_username", json!(sub)), ("email", json!(format!("{sub}@example.org"))), ("email_verified", json!(true))];
        n.key.mint(&claims.into_iter().fold(n.idp.claims(roles), |c, (k, v)| crate::oidc_tests::with(&c, k, v)))
    }

    /// Whom the letters went to that were due at `now`, and what they say.
    fn told(n: &Net, m: &Mailer, now: i64) -> Vec<(String, String)> {
        tick(&n.conn, Some(m), now).unwrap();
        tick(&n.conn, Some(m), now + GATHER_S).unwrap();
        let conn = locked(&n.conn);
        let all = conn.prepare("SELECT recipient, body FROM mail_outbox ORDER BY recipient").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<Vec<(String, String)>, _>>().unwrap();
        conn.execute("DELETE FROM mail_outbox", []).unwrap();
        all.into_iter().map(|(to, body)| (to.split('@').next().unwrap().into(), body)).collect()
    }

    /// Requests to the server, not notes: what an administrator reads of others,
    /// sign-ins, downloads, refusals, and a factor that is added.
    #[tokio::test]
    async fn requests_leave_their_notices() {
        let (n, m, now) = (net().await, mailer(), crate::clock::unix_now());
        let (anna, ola, bob) = (signed_in(&n, "anna", &["koval-admin"]), signed_in(&n, "ola", &["koval-admin"]), signed_in(&n, "bob", &["koval-build"]));
        for t in [&anna, &ola, &bob] {
            assert_eq!(n.send("GET", "/whoami", t, Value::Null).await.0, 200);
        }
        assert_eq!(n.count("SELECT COUNT(*) FROM notice_people"), 2, "bob is told nothing");
        assert!(told(&n, &m, now).is_empty());
        let job = |owner: &str| {
            let id = uuid::Uuid::new_v4().to_string();
            let conn = locked(&n.conn);
            let owner = crate::db::principal_id_for_test(&conn, owner);
            conn.execute("INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES (?1, ?2, 'https://x.example/p', 'main', '{}', 'done', '')", params![id, owner]).unwrap();
            let file = n.dir.join(format!("{id}.artifact"));
            std::fs::write(&file, b"x").unwrap();
            crate::db::insert_artifact(&conn, &id, &file.to_string_lossy(), 1, "00").unwrap();
            id
        };
        // Her own builds do not count, however many, nor the same one again.
        let read = async |id: &str| assert_eq!(n.send("GET", &format!("/admin/build/{id}/binary"), &anna, Value::Null).await.0, 200);
        for id in (0..10).map(|_| job("anna")).collect::<Vec<_>>() {
            read(&id).await;
        }
        let of_bob: Vec<String> = (0..=MUCH).map(|_| job("bob")).collect();
        for id in &of_bob[..MUCH] {
            read(id).await;
            read(id).await;
        }
        assert!(told(&n, &m, now + HOUR_S).is_empty());
        read(&of_bob[MUCH]).await;
        let l = told(&n, &m, now + 2 * HOUR_S);
        assert_eq!(l.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["anna", "ola"]);
        assert!(l[1].1.contains("has read more than 50"), "{l:?}");

        // Sign-ins and downloads leave nothing until somebody wants to hear.
        assert_eq!(n.count("SELECT COUNT(*) FROM notice_inbox"), 0);
        assert_eq!(n.send("POST", "/notices/choices", &ola, json!({"reason": "activity", "way": "now"})).await.0, 200);
        assert!(told(&n, &m, now + 3 * HOUR_S).is_empty(), "it was `never` before");
        n.send("GET", "/whoami", &signed_in(&n, "eva", &["koval-read"]), Value::Null).await;
        assert_eq!(n.send("GET", &format!("/build/{}/binary", of_bob[0]), &bob, Value::Null).await.0, 200);
        let l = told(&n, &m, now + 4 * HOUR_S);
        assert!(l.len() == 1 && l[0].0 == "ola" && l[0].1.contains("Signed in: account") && l[0].1.contains("Downloaded a program: account"), "{l:?}");

        // A new factor is told to its person, also the very first one of
        // somebody who is no administrator.
        let key = koval_provenance::proof::FactorKey::generate().unwrap();
        let body = n.body("bob", &key, &n.code("bob"), crate::factors_tests::ADDRESS, now);
        assert_eq!(n.send("POST", "/factors/computers", &bob, body).await.0, 201);
        let l = told(&n, &m, now + 5 * HOUR_S);
        let to_bob: Vec<_> = l.iter().filter(|l| l.0 == "bob").collect();
        assert!(to_bob.len() == 1 && to_bob[0].1.contains("Added as YOUR second factor: computer"), "{l:?}");

        // Guesses at the door.
        for _ in 0..MANY_REFUSED {
            n.send("GET", "/jobs", "koval_guess", Value::Null).await;
        }
        assert!(n.notices.take_refused().is_some_and(|c| c >= MANY_REFUSED));
    }

    #[test]
    fn root_silences_nobody() {
        let conn = init_db(":memory:").unwrap();
        let engine = acts::Engine::without_factor("https://koval.example");
        let order = acts::root::Order { act: "notice.lower".into(), object: "acts".into(), values: json!({"way": "never"}) };
        assert!(matches!(engine.root_show(&conn, &order), Err(acts::No::Impossible(_))));
    }
}
