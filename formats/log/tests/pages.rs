//! Pages of a folder that is being written.

mod common;
use common::*;
use koval_log::event::*;
use koval_log::mask::Masker;
use koval_log::pages::{from_the_beginning, moment, moment_or_ago, newest, page, At, Limits, Page, Query};
use koval_log::read::{self, Filter};
use koval_log::Class;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const START: i64 = 1_800_000_000_000;
const NO_LIMIT: Limits = Limits { lines: usize::MAX, bytes: usize::MAX, read: u64::MAX, until: None };

fn job(n: u64) -> Uid {
    Uid::parse(&format!("00000000-0000-0000-0000-{n:012}")).unwrap()
}

/// A folder as the server names its files: a new one after `per_file` lines or on a new day.
struct Folder {
    dir: PathBuf,
    per_file: u64,
    seq: [u64; 4],
    file: [(u64, String); 4],
}

impl Folder {
    fn new(name: &str, per_file: u64) -> Folder {
        Folder { dir: folder(name), per_file, seq: [0; 4], file: Default::default() }
    }

    fn add(&mut self, by: u64, of: u64, event: &Event, millis: i64) {
        let i = event.class().index();
        self.seq[i] += 1;
        let (seq, day) = (self.seq[i], stamp(millis)[..10].replace('-', ""));
        if self.file[i].1.is_empty() || seq - self.file[i].0 >= self.per_file || day > self.file[i].1 {
            self.file[i] = (seq, day.max(self.file[i].1.clone()));
        }
        let m = Masker::new();
        let entry = Entry { by: By::Person(by), job: Some(job(of)), foreign: Foreign::default().add(&m, ForeignKey::Project, "\"time\":\"1999\" \"job\":\"x\""), ..Entry::default() };
        let id = format!("{:032x}", seq * 4 + i as u64);
        let line = encode(&m, &entry, event, &Place { seq, id: &id, millis, prev: &koval_log::first_prev(), nonce: &id });
        self.raw(event.class(), &format!("{line}\n"));
    }

    fn path(&self, c: Class) -> PathBuf {
        let f = &self.file[c.index()];
        self.dir.join(format!("{}-{:016}-{}.jsonl", c.name(), f.0, f.1))
    }

    fn raw(&self, c: Class, text: &str) {
        std::fs::OpenOptions::new().append(true).create(true).open(self.path(c)).unwrap().write_all(text.as_bytes()).unwrap();
    }

    /// Lines of all kinds over three days.
    fn filled(name: &str, lines: i64, per_file: u64) -> Folder {
        let mut f = Folder::new(name, per_file);
        for n in 0..lines {
            let event = match n % 7 {
                0 => Event::JobCreated {},
                1 => Event::Sign { key: None, sha384: None },
                2 => Event::SignRefused { why: Why::Blocked },
                3 => Event::JobEnded { result: Outcome::Failed, ms: 5, bytes: None },
                4 => Event::Access { action: Action::JobRead, scope: Scope::Own, allowed: n % 2 == 0, role: None, what: None },
                _ => Event::SignIn { factor: Factor::None },
            };
            f.add(n as u64 % 5, n as u64 % 11, &event, START + n * (3 * 86_400_000 / lines));
        }
        f
    }
}

type Seen = Vec<(String, u64)>;
type Place_ = koval_log::pages::Place;

/// Every page until the end, and how many there were.
fn all(dir: &Path, filter: &Filter, mut place: Place_, limits: &Limits) -> (Seen, usize, bool) {
    let (mut out, mut pages, mut damaged) = (Vec::new(), 0, false);
    loop {
        let p = page(dir, &Query { filter, also: &|_| true, classes: &Class::ALL }, &place, limits).unwrap();
        assert!(p.lines.len() <= limits.lines);
        pages += 1;
        damaged |= p.damaged;
        out.extend(p.lines.into_iter().map(|(r, _)| (r.class, r.seq)));
        assert!(pages < 100_000, "the pages do not end");
        match p.next {
            Some(next) => {
                assert_ne!(next, place, "a page that does not move on");
                place = next;
            }
            None => return (out, pages, damaged),
        }
    }
}


fn by_query(dir: &Path, filter: &Filter) -> Seen {
    let mut out = Vec::new();
    read::query(dir, filter, |r, _| {
        out.push((r.class.clone(), r.seq));
        true
    })
    .unwrap();
    out
}

#[test]
fn pages_of_any_size_hold_what_the_whole_reading_finds() {
    let f = Folder::filled("sizes", 700, 60);
    let filters = [
        Filter::default(),
        Filter { job: Some(job(3).as_str().into()), ..Filter::default() },
        Filter { person: Some(2), event: Some("sign".into()), ..Filter::default() },
        Filter { result: Some("failed".into()), ..Filter::default() },
        Filter { since: Some("2027-01-16".into()), ..Filter::default() },
        Filter { until: Some("2027-01-16".into()), ..Filter::default() },
        Filter { since: Some("2027-01-15T20".into()), until: Some("2027-01-16T03:10:00.000Z".into()), ..Filter::default() },
        Filter { event: Some("nothing.such".into()), ..Filter::default() },
    ];
    for filter in &filters {
        let want = by_query(&f.dir, filter);
        let back: Seen = want.iter().rev().cloned().collect();
        for lines in [1, 7, 1000] {
            // One block for each page, and any number.
            for read in [1, u64::MAX] {
                let limits = Limits { lines, read, ..NO_LIMIT };
                let (got, ..) = all(&f.dir, filter, from_the_beginning(&f.dir).unwrap(), &limits);
                assert_eq!(got, want, "{filter:?} {lines} {read}");
                let (got, ..) = all(&f.dir, filter, newest(), &limits);
                assert_eq!(got, back, "back {filter:?} {lines} {read}");
            }
        }
    }
    assert!(by_query(&f.dir, &filters[6]).len() > 5);
    let (_, pages, _) = all(&f.dir, &filters[0], newest(), &Limits { bytes: 2000, ..NO_LIMIT });
    assert!(pages > 50, "the size of an answer is bounded: {pages}");
}

#[test]
fn a_page_reads_no_more_than_it_may() {
    // Files of about 2 MiB, larger than a block.
    let f = Folder::filled("budget", 12_000, 5_000);
    let none = Filter { event: Some("nothing.such".into()), ..Filter::default() };
    let q = |place: &Place_, limits: &Limits| page(&f.dir, &Query { filter: &none, also: &|_| true, classes: &Class::ALL }, place, limits).unwrap();
    let p = q(&newest(), &Limits { read: 1 << 20, ..NO_LIMIT });
    assert!(p.lines.is_empty() && p.next.is_some(), "not looked through, and it says so");
    assert!((1 << 20..(1 << 20) + (4 << 18)).contains(&p.read), "{}", p.read);
    let p = q(&newest(), &Limits { until: Some(Instant::now()), ..NO_LIMIT });
    assert!(p.next.is_some() && p.read <= 4 << 18);
    let (got, pages, _) = all(&f.dir, &none, newest(), &Limits { read: 1 << 20, ..NO_LIMIT });
    assert!(got.is_empty() && pages > 3);
    // The newest lines cost a block of each class and not the folder.
    let every = Filter::default();
    let p = page(&f.dir, &Query { filter: &every, also: &|_| true, classes: &Class::ALL }, &newest(), &Limits { lines: 50, ..NO_LIMIT }).unwrap();
    assert!(p.lines.len() == 50 && p.read <= 4 << 18, "{}", p.read);
    // A day that is not asked for is not read.
    let late = Filter { since: Some("2099-01-01".into()), ..Filter::default() };
    let p = page(&f.dir, &Query { filter: &late, also: &|_| true, classes: &Class::ALL }, &newest(), &NO_LIMIT).unwrap();
    assert!(p.read == 0 && p.next.is_none());
}

#[test]
fn writing_and_deleting_go_on_while_pages_are_read() {
    let mut f = Folder::filled("alive", 400, 50);
    let small = Limits { lines: 30, ..NO_LIMIT };
    let every = Filter::default();
    let ask = |dir: &Path, place: &Place_| page(dir, &Query { filter: &every, also: &|_| true, classes: &Class::ALL }, place, &small).unwrap();
    let before = by_query(&f.dir, &every);
    let (first, back) = (ask(&f.dir, &from_the_beginning(&f.dir).unwrap()), ask(&f.dir, &newest()));
    for n in 0..200 {
        f.add(1, 1, &Event::JobCreated {}, START + 4 * 86_400_000 + n);
    }
    let seen = |p: &Page| p.lines.iter().map(|(r, _)| (r.class.clone(), r.seq)).collect::<Seen>();
    // In order: what was there at the beginning, and nothing written since.
    let (rest, ..) = all(&f.dir, &every, first.next.clone().unwrap(), &small);
    assert_eq!([seen(&first), rest].concat(), before);
    let (rest, ..) = all(&f.dir, &every, back.next.clone().unwrap(), &small);
    assert_eq!([seen(&back), rest].concat(), before.iter().rev().cloned().collect::<Seen>());
    // The oldest file of a class goes.
    let oldest = read::files(&f.dir).unwrap().into_iter().find(|p| p.to_str().unwrap().contains("ordinary")).unwrap();
    std::fs::remove_file(oldest).unwrap();
    let left = by_query(&f.dir, &every);
    let (rest, _, damaged) = all(&f.dir, &every, first.next.unwrap(), &small);
    assert!(!damaged && rest.iter().all(|l| left.contains(l)) && rest.len() > 100);
    let (rest, _, damaged) = all(&f.dir, &every, back.next.unwrap(), &small);
    assert!(!damaged && rest.len() > 100);
}

#[test]
fn half_a_line_is_normal_and_rubbish_is_told() {
    let mut f = Folder::filled("rubbish", 100, 1000);
    let want = by_query(&f.dir, &Filter::default());
    f.raw(Class::Ordinary, "{\"v\":1,\"class\":\"ordinary\",\"seq\":99");
    for place in [newest(), from_the_beginning(&f.dir).unwrap()] {
        let (got, _, damaged) = all(&f.dir, &Filter::default(), place, &NO_LIMIT);
        assert!(!damaged && got.len() == want.len());
    }
    f.raw(Class::Ordinary, "\nnot a line\n");
    f.raw(Class::Ordinary, &format!("{{\"{}\n", "x".repeat(700_000)));
    f.add(1, 1, &Event::JobCreated {}, START + 3 * 86_400_000 - 1);
    for (read, lines) in [(1, 1), (1, 10), (u64::MAX, 1000)] {
        for place in [newest(), from_the_beginning(&f.dir).unwrap()] {
            let (got, _, damaged) = all(&f.dir, &Filter::default(), place, &Limits { read, lines, ..NO_LIMIT });
            assert!(damaged);
            assert_eq!(got.len(), want.len() + 1, "the other lines are all there");
        }
    }
    // A place that nobody was given leads to no half line.
    let odd = Place_::Back([At { file: 1, byte: 777 }; 4]);
    let (got, ..) = all(&f.dir, &Filter::default(), odd, &NO_LIMIT);
    assert!(got.iter().all(|l| want.contains(l)));
}

#[test]
fn moments_are_times_of_the_log_or_nothing() {
    for same in ["2026-12-25", "2026-12-25T10", "2026-12-25T10:07", "2026-12-25T10:07:30", "2026-12-25T10:07:30.123Z"] {
        assert_eq!(moment(same).as_deref(), Some(same));
    }
    assert_eq!(moment("2026-12-25T10:07:30Z").as_deref(), Some("2026-12-25T10:07:30.000Z"));
    assert_eq!(moment("2026-12-25T01:00:00+02:00").as_deref(), Some("2026-12-24T23:00:00.000Z"));
    for bad in ["", "yesterday", "2026", "2026-12", "2026-13-01", "2026-12-25T1", "2026-12-25T25", "99999-01-01", "2026-12-25 OR 1", "ą"] {
        assert_eq!(moment(bad), None, "{bad}");
    }
    let now = 1_798_200_000_000;
    assert_eq!(moment_or_ago("2h", now), Some(stamp(now - 7_200_000)));
    assert_eq!(moment_or_ago("7d", now), Some(stamp(now - 7 * 86_400_000)));
    for bad in ["h", "-1h", "1.5h", "ą", "3w", ""] {
        assert_eq!(moment_or_ago(bad, now), None, "{bad}");
    }
    assert_eq!(moment_or_ago("9223372036854775807d", now), Some(stamp(0)));
}

/// `KOVAL_LOG_MIB=1024` for the measurement (in release).
#[test]
fn what_a_query_costs() {
    let mib: u64 = std::env::var("KOVAL_LOG_MIB").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut f = Folder::new("cost", u64::MAX);
    let (m, mut n, mut bytes) = (Masker::new(), 0u64, 0u64);
    let mut out: Option<std::io::BufWriter<std::fs::File>> = None;
    while bytes < mib << 20 {
        if n % 150_000 == 0 {
            f.file[Class::Ordinary.index()] = (n + 1, "20270115".into());
            out = Some(std::io::BufWriter::new(std::fs::File::create(f.path(Class::Ordinary)).unwrap()));
        }
        n += 1;
        let entry = Entry { by: By::Person(n % 50), job: Some(job(n / 8)), foreign: Foreign::default().add(&m, ForeignKey::Project, "https://example.org/some/project.git"), ..Entry::default() };
        let line = encode(&m, &entry, &Event::JobCreated {}, &Place { seq: n, id: "0123456789abcdef0123456789abcdef", millis: START + n as i64, prev: &koval_log::first_prev(), nonce: "" });
        writeln!(out.as_mut().unwrap(), "{line}").unwrap();
        bytes += line.len() as u64 + 1;
    }
    out.unwrap().flush().unwrap();
    let tell = |what: &str, filter: Filter, place: Place_, lines: usize| {
        let begun = Instant::now();
        let p = page(&f.dir, &Query { filter: &filter, also: &|_| true, classes: &Class::ALL }, &place, &Limits { lines, ..NO_LIMIT }).unwrap();
        println!("measured: {mib} MiB, {n} lines, {what}: {} lines found, {} MiB read, {:?}", p.lines.len(), p.read >> 20, begun.elapsed());
    };
    tell("the newest 100", Filter::default(), newest(), 100);
    tell("one job", Filter { job: Some(job(n / 16).as_str().into()), ..Filter::default() }, from_the_beginning(&f.dir).unwrap(), 1000);
    tell("one job, back", Filter { job: Some(job(3).as_str().into()), ..Filter::default() }, newest(), 1000);
    tell("a result that is not there", Filter { result: Some("refused".into()), ..Filter::default() }, newest(), 100);
    tell("a person that is not there", Filter { person: Some(999), ..Filter::default() }, newest(), 100);
    let begun = Instant::now();
    let p = page(&f.dir, &Query { filter: &Filter { person: Some(999), ..Filter::default() }, also: &|_| true, classes: &Class::ALL }, &newest(), &Limits { until: Some(Instant::now() + Duration::from_secs(1)), read: 256 << 20, ..NO_LIMIT }).unwrap();
    println!("measured: one page of the server's size: {} MiB read, {:?}", p.read >> 20, begun.elapsed());
    std::fs::remove_dir_all(&f.dir).unwrap();
}
