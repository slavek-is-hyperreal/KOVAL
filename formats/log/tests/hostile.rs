//! Folders that somebody else made.

mod common;
use common::*;
use koval_log::check::{check, Problem};
use koval_log::pages::{newest, page, Limits, Query};
use koval_log::read::{Filter, Lines};
use koval_log::{digest, first_prev, Class};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// One line; the others of its class come from `prev`.
fn line(class: &str, seq: u64, prev: &str, event: &str, more: Value) -> String {
    let mut v = json!({"v": 1, "class": class, "seq": seq, "time": "2026-12-25T10:00:00.000Z", "event": event, "prev": prev});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v.to_string()
}

fn folder_of(name: &str, lines: &[String]) -> std::path::PathBuf {
    let dir = folder(name);
    write(&dir, &[("copy.jsonl".into(), lines.to_vec())]);
    dir
}

fn within<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(seconds)).expect("it did not end")
}

fn pipe(path: &Path) {
    assert!(std::process::Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[test]
fn only_an_ordinary_file_is_opened_as_one_of_the_log() {
    let dir = folder("kinds");
    let real = dir.join("elsewhere.txt");
    std::fs::write(&real, "{}\n").unwrap();
    assert!(Lines::open(&real).is_ok());
    let (link, fifo) = (dir.join("a.jsonl"), dir.join("b.jsonl"));
    std::os::unix::fs::symlink(&real, &link).unwrap();
    pipe(&fifo);
    for path in [link, fifo, dir.clone(), "/dev/zero".into()] {
        assert!(within(5, move || Lines::open(&path).is_err()));
    }
}

#[test]
fn a_page_says_that_a_name_of_the_log_is_no_file_and_reads_the_others() {
    let dir = folder("odd-page");
    let whole = line("ordinary", 1, &first_prev(), "server.start", json!({}));
    std::fs::write(dir.join("ordinary-0000000000000001-20261225.jsonl"), format!("{whole}\n")).unwrap();
    pipe(&dir.join("refused-0000000000000001-20261225.jsonl"));
    let p = within(5, move || {
        let (filter, limits) = (Filter::default(), Limits { lines: 9, bytes: 9999, read: 1 << 20, until: None });
        page(&dir, &Query { filter: &filter, also: &|_| true, classes: &Class::ALL }, &newest(), &limits).unwrap()
    });
    assert_eq!((p.lines.len(), p.damaged, p.next), (1, true, None));
}

#[test]
fn a_record_with_a_digest_that_is_none_is_no_line_of_the_log() {
    let long = "x".repeat(40_000);
    let first = line("ordinary", 1, &first_prev(), "server.start", json!({}));
    for (class, event, more) in [
        ("ordinary", "still.here", json!({"heads": {"refused": {"seq": 7, "digest": long}}})),
        ("lasting", "file.closed", json!({"of_class": "refused", "first": 1, "last": 7, "last_digest": long})),
        ("lasting", "file.deleted", json!({"of_class": "refused", "first": 1, "last": 7, "last_digest": "sha384:12"})),
    ] {
        let (seq, prev) = if class == "ordinary" { (2, digest(first.as_bytes())) } else { (1, first_prev()) };
        let dir = folder_of("digest", &[first.clone(), line(class, seq, &prev, event, more)]);
        let r = check(&dir, &[]).unwrap();
        assert!(r.broken.iter().any(|b| b.problem == Problem::Unreadable && b.line == 2), "{event}: {:?}", r.broken);
    }
}

#[test]
fn counting_ends_with_the_largest_number() {
    // Deletions that cover everything before the last number there is.
    let gone = digest(b"gone");
    let deleted = |last: u64, d: &str| line("lasting", 1, &first_prev(), "file.deleted", json!({"of_class": "ordinary", "first": 1, "last": last, "last_digest": d}));
    let one = line("ordinary", u64::MAX, &gone, "server.start", json!({}));
    let two = line("ordinary", u64::MAX, &digest(one.as_bytes()), "server.stop", json!({}));
    let r = check(&folder_of("max", &[deleted(u64::MAX - 1, &gone), one, two]), &[]).unwrap();
    assert!(r.broken.iter().any(|b| b.problem == Problem::Repeated), "{:?}", r.broken);
    // And one that says so of the last number itself.
    let next = line("ordinary", 5, &gone, "server.start", json!({}));
    let r = within(5, move || check(&folder_of("over", &[deleted(u64::MAX, &gone), next]), &[]).unwrap());
    assert!(!r.is_whole());
}
