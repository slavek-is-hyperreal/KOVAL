mod common;
use common::*;
use koval_log::check::{check, Problem, Report};
use koval_log::event::*;
use koval_log::read::{query, shown, Filter};
use koval_log::Class;
use std::path::Path;

/// Three files of `ordinary` (two finished and recorded), two of `refused`,
/// a `still.here` near the end.
fn example() -> (Log, Vec<(String, Vec<String>)>) {
    let mut log = Log::default();
    let e = entry();
    let mut files = Vec::new();
    for part in 0..3 {
        for _ in 0..4 {
            log.add(&e, &Event::JobCreated {});
        }
        for _ in 0..2 {
            log.add(&e, &Event::Refused { why: Why::Rate, permission: None });
        }
        let from = part * 4;
        let l = log.lines[Class::Ordinary.index()][from..from + 4].to_vec();
        if part < 2 {
            log.add(
                &e,
                &Event::FileClosed {
                    of_class: Class::Ordinary,
                    file: id(&format!("o{part}.jsonl")),
                    first: from as u64 + 1,
                    last: from as u64 + 4,
                    last_digest: Digest::parse(&koval_log::digest(l[3].as_bytes())).unwrap(),
                },
            );
        }
        files.push((format!("o{part}.jsonl"), l));
    }
    let refused = log.lines[Class::Refused.index()].clone();
    files.push(("r0.jsonl".into(), refused[..3].to_vec()));
    files.push(("r1.jsonl".into(), refused[3..].to_vec()));
    files.push(("l0.jsonl".into(), log.lines[Class::Lasting.index()].clone()));
    (log, files)
}

fn run(dir: &Path, files: &[(String, Vec<String>)]) -> Report {
    write(dir, files);
    check(dir, &[]).unwrap()
}

#[test]
fn a_whole_log_is_whole_however_it_is_cut() {
    let (log, files) = example();
    let dir = folder("whole");
    let r = run(&dir, &files);
    assert!(r.is_whole(), "{:?}", r.broken);
    assert_eq!(r.chains[Class::Ordinary.index()].lines, 12);
    assert_eq!(r.chains[Class::Ordinary.index()].anchored, 8);
    // everything in one file, classes mixed
    let all: Vec<String> = log.lines.concat();
    assert!(run(&dir, &[("copy.jsonl".into(), all.clone())]).is_whole());
    // one line in each file, names in no order
    let each: Vec<_> = all.iter().enumerate().map(|(i, l)| (format!("{}.jsonl", (i * 7919) % 1000), vec![l.clone()])).collect();
    let r = run(&dir, &each);
    assert!(r.is_whole(), "{:?}", r.broken);
}

/// Each changed, removed, doubled or moved line is found, except what a chain
/// cannot show: the last line of a class that nothing anchors.
#[test]
fn every_single_damage_is_found() {
    let (log, files) = example();
    let dir = folder("damage");
    let mut blind = 0;
    for f in 0..files.len() {
        for n in 0..files[f].1.len() {
            let line = files[f].1[n].clone();
            let class = Class::of_name(&koval_log::read::record(line.as_bytes()).unwrap().class).unwrap();
            let seq = koval_log::read::record(line.as_bytes()).unwrap().seq;
            let last = seq == log.head(class).seq;
            // changed: every few bytes
            for at in (0..line.len()).step_by(7) {
                let mut bytes = line.clone().into_bytes();
                bytes[at] = if bytes[at] == b'1' { b'2' } else { b'1' };
                let mut d = files.clone();
                d[f].1[n] = String::from_utf8(bytes).unwrap();
                let r = run(&dir, &d);
                if r.is_whole() {
                    assert!(last, "{class:?} seq {seq} changed at {at}: not found");
                    assert!(r.chains[class.index()].anchored < seq, "the report says it is not anchored");
                    blind += 1;
                }
            }
            // removed
            let mut d = files.clone();
            d[f].1.remove(n);
            assert_eq!(run(&dir, &d).is_whole(), last, "{class:?} seq {seq} removed");
            // doubled, in place and at the end of another file
            for (to, at) in [(f, n), ((f + 1) % files.len(), 0)] {
                let mut d = files.clone();
                d[to].1.insert(at, line.clone());
                assert!(!run(&dir, &d).is_whole(), "{class:?} seq {seq} doubled");
            }
            // moved: swapped with its neighbour
            if n + 1 < files[f].1.len() {
                let mut d = files.clone();
                d[f].1.swap(n, n + 1);
                assert!(!run(&dir, &d).is_whole(), "{class:?} seq {seq} moved");
            }
        }
    }
    assert!(blind > 0, "the blind spot is real and stated");
}

#[test]
fn the_first_broken_place_is_named_and_an_anchor_closes_the_end() {
    let (log, files) = example();
    let dir = folder("named");
    let mut d = files.clone();
    d[1].1.remove(1);
    let r = run(&dir, &d);
    assert_eq!(r.broken.len(), 1, "{:?}", r.broken);
    let b = &r.broken[0];
    assert_eq!((b.class, b.problem, b.seq, b.line), (Some(Class::Ordinary), Problem::Missing, 6, 2));
    assert_eq!(b.file.as_deref(), Some(dir.join("o1.jsonl").as_path()));
    // the end cut off: seen only with a head from elsewhere
    let mut d = files.clone();
    d[2].1.pop();
    write(&dir, &d);
    assert!(check(&dir, &[]).unwrap().is_whole());
    let r = check(&dir, &[(Class::Ordinary, log.head(Class::Ordinary))]).unwrap();
    assert_eq!(r.broken[0].problem, Problem::CutOff);
    // ... or a still.here line
    let mut log2 = log.clone();
    let heads = std::collections::BTreeMap::from([("refused".to_string(), log2.head(Class::Refused))]);
    let still = log2.add(&entry(), &Event::StillHere { heads });
    let mut d = files.clone();
    d[2].1.push(still);
    d[4].1.pop();
    assert_eq!(run(&dir, &d).broken[0].problem, Problem::CutOff);
}

#[test]
fn a_deleted_old_file_needs_its_record() {
    let (mut log, files) = example();
    let dir = folder("deleted");
    let mut d = files.clone();
    d.remove(0);
    assert_eq!(run(&dir, &d).broken[0].problem, Problem::StartUnrecorded);
    let gone = &files[0].1;
    log.add(
        &entry(),
        &Event::FileDeleted {
            of_class: Class::Ordinary,
            file: id("o0.jsonl"),
            first: 1,
            last: 4,
            last_digest: Digest::parse(&koval_log::digest(gone[3].as_bytes())).unwrap(),
        },
    );
    d.pop();
    d.push(("l0.jsonl".into(), log.lines[Class::Lasting.index()].clone()));
    let r = run(&dir, &d);
    assert!(r.is_whole(), "{:?}", r.broken);
    assert_eq!(r.chains[Class::Ordinary.index()].first, Some(5));
}

#[test]
fn half_a_line_and_endless_lines_stay_small() {
    let (_, files) = example();
    let dir = folder("long");
    write(&dir, &files);
    let p = dir.join("o2.jsonl");
    let mut bytes = std::fs::read(&p).unwrap();
    bytes.extend_from_slice(b"{\"v\":1,\"cla");
    std::fs::write(&p, &bytes).unwrap();
    let r = check(&dir, &[]).unwrap();
    assert!(r.is_whole() && r.unfinished == [p.clone()], "{:?}", r.broken);
    bytes.extend(std::iter::repeat_n(b'x', 4 * koval_log::MAX_LINE));
    bytes.push(b'\n');
    std::fs::write(&p, &bytes).unwrap();
    assert_eq!(check(&dir, &[]).unwrap().broken[0].problem, Problem::TooLong);
    let longest = koval_log::read::Lines::open(&p).unwrap().map(|l| l.unwrap().bytes.len()).max().unwrap();
    assert!(longest <= koval_log::MAX_LINE + 1);
}

#[test]
fn reading_back_by_job_person_time_and_kind() {
    let mut log = Log::default();
    let mut other = entry();
    other.job = Some(uid("job-2"));
    other.by = By::Person(8);
    log.add(&entry(), &Event::JobCreated {});
    log.add(&other, &Event::JobCreated {});
    log.add(&entry(), &Event::Refused { why: Why::Rate, permission: None });
    log.add(&other, &Event::AccountBlock { target: 7 });
    log.add(&entry(), &Event::JobStarted {});
    let dir = folder("query");
    write(&dir, &[("all.jsonl".into(), log.lines.concat())]);
    let ask = |f: Filter| {
        let mut got = Vec::new();
        query(&dir, &f, |r, _| {
            got.push(r.event.clone());
            true
        })
        .unwrap();
        got
    };
    assert_eq!(ask(Filter { job: Some(uid("job-1").as_str().into()), ..Filter::default() }), ["job.created", "refused", "job.started"]);
    assert_eq!(ask(Filter { person: Some(7), ..Filter::default() }), ["job.created", "refused", "account.block", "job.started"]);
    assert_eq!(ask(Filter { event: Some("job.created".into()), ..Filter::default() }).len(), 2);
    assert_eq!(ask(Filter { result: Some("refused".into()), ..Filter::default() }), ["refused"]);
    // the clock starts at 2027-01-15T08:00:00Z and steps a second per line
    let between = Filter { since: Some("2027-01-15T08:00:02".into()), until: Some("2027-01-15T08:00:03".into()), ..Filter::default() };
    assert_eq!(ask(between), ["job.created", "refused"]);
    assert_eq!(ask(Filter { since: Some("2028".into()), ..Filter::default() }), Vec::<String>::new());

    let line = log.lines[Class::Ordinary.index()][0].as_bytes();
    let plain = shown(line, false).unwrap();
    assert!(plain.get("foreign").is_none() && plain["foreign_left_out"] == 2);
    assert_eq!(shown(line, true).unwrap()["foreign"]["project"], "acme/tool");
}

/// Five lines of `lasting`, one of `address`, and the head of `lasting`.
fn with_known() -> (Log, [(Class, koval_log::record::Head); 1]) {
    let mut log = Log::default();
    for _ in 0..5 {
        log.add(&entry(), &Event::PluginAuthorize {});
    }
    log.add(&entry(), &Event::Address { of: line_id(), address: "192.0.2.1".parse().unwrap() });
    let known = [(Class::Lasting, log.head(Class::Lasting))];
    (log, known)
}

#[test]
fn only_lasting_says_what_was_deleted_and_never_of_itself() {
    for gone in [4, 5] {
        let (mut log, known) = with_known();
        let l = log.lines[Class::Lasting.index()].clone();
        let record = Event::FileDeleted {
            of_class: Class::Lasting,
            file: id("l.jsonl"),
            first: 1,
            last: gone as u64,
            last_digest: Digest::parse(&koval_log::digest(l[gone - 1].as_bytes())).unwrap(),
        };
        // written as a line of another class
        let mut forged = log.add(&entry(), &record);
        log.lines[Class::Lasting.index()].pop();
        forged = forged.replacen("\"class\":\"lasting\"", "\"class\":\"address\"", 1).replacen("\"seq\":6", "\"seq\":2", 1);
        let prev = koval_log::digest(log.lines[Class::Address.index()][0].as_bytes());
        let at = forged.find("\"prev\":\"").unwrap() + 8;
        forged.replace_range(at..at + prev.len(), &prev);
        log.lines[Class::Address.index()].push(forged);
        let dir = folder("forged");
        let mut lasting = l[gone..].to_vec();
        lasting.retain(|x| !x.is_empty());
        write(&dir, &[("l.jsonl".into(), lasting), ("a.jsonl".into(), log.lines[Class::Address.index()].clone())]);
        let r = check(&dir, &known).unwrap();
        assert!(!r.is_whole(), "{gone} lines of lasting gone and the check says whole");
    }
}

#[test]
fn a_deletion_that_skips_lines_does_not_excuse_them() {
    let (mut log, _) = with_known();
    for _ in 0..6 {
        log.add(&entry(), &Event::JobCreated {});
    }
    let o = log.lines[Class::Ordinary.index()].clone();
    // says lines 4 and 5 were deleted; nothing says where 1 to 3 went
    log.add(
        &entry(),
        &Event::FileDeleted { of_class: Class::Ordinary, file: id("o.jsonl"), first: 4, last: 5, last_digest: Digest::parse(&koval_log::digest(o[4].as_bytes())).unwrap() },
    );
    let dir = folder("gap");
    write(&dir, &[("o.jsonl".into(), o[5..].to_vec()), ("l.jsonl".into(), log.lines[Class::Lasting.index()].clone())]);
    assert_eq!(check(&dir, &[]).unwrap().broken[0].problem, Problem::StartUnrecorded);
}

#[test]
fn two_digests_for_one_number_are_a_break() {
    let (log, mut known) = with_known();
    let mut other = log.clone();
    other.add(&entry(), &Event::PluginBlock {});
    known[0].1 = koval_log::record::Head { seq: 3, digest: koval_log::digest(b"something else") };
    let dir = folder("twice");
    let mut l = other.lines[Class::Lasting.index()].clone();
    l.truncate(2);
    write(&dir, &[("l.jsonl".into(), l)]);
    // line 3 is not there, but two records disagree about it
    let close = Event::FileClosed { of_class: Class::Ordinary, file: id("o.jsonl"), first: 1, last: 1, last_digest: Digest::of(b"a") };
    let mut log = Log::default();
    log.add(&entry(), &close);
    let close2 = Event::FileClosed { of_class: Class::Ordinary, file: id("o.jsonl"), first: 1, last: 1, last_digest: Digest::of(b"b") };
    log.add(&entry(), &close2);
    write(&dir, &[("l.jsonl".into(), log.lines[Class::Lasting.index()].clone())]);
    let r = check(&dir, &[]).unwrap();
    assert!(r.broken.iter().any(|b| b.class == Some(Class::Ordinary) && b.problem == Problem::Changed), "{:?}", r.broken);
}

#[test]
fn a_link_in_the_folder_is_named_not_followed() {
    let (_, files) = example();
    let dir = folder("link");
    write(&dir, &files);
    std::os::unix::fs::symlink("/dev/null", dir.join("x.jsonl")).unwrap();
    assert!(!check(&dir, &[]).unwrap().is_whole());
}

#[test]
fn a_recorded_deletion_in_the_middle_does_not_excuse_a_cut_end() {
    let (mut log, _) = with_known();
    for _ in 0..10 {
        log.add(&entry(), &Event::JobCreated {});
    }
    let known = [(Class::Ordinary, log.head(Class::Ordinary))];
    let o = log.lines[Class::Ordinary.index()].clone();
    log.add(
        &entry(),
        &Event::FileDeleted { of_class: Class::Ordinary, file: id("o.jsonl"), first: 5, last: 10, last_digest: Digest::parse(&koval_log::digest(o[9].as_bytes())).unwrap() },
    );
    let dir = folder("cut");
    write(&dir, &[("o.jsonl".into(), o[..4].to_vec()), ("l.jsonl".into(), log.lines[Class::Lasting.index()].clone())]);
    assert_eq!(check(&dir, &known).unwrap().broken[0].problem, Problem::CutOff);
    // and none left at all
    write(&dir, &[("l.jsonl".into(), log.lines[Class::Lasting.index()].clone())]);
    assert_eq!(check(&dir, &known).unwrap().broken[0].problem, Problem::CutOff);
}
