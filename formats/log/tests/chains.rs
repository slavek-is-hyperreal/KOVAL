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
