use super::super::archive::{each, Bounds};
use super::super::inflate::inflate;
use super::*;
use std::cell::RefCell;

/// What `python3 -I -c 'import zlib;...'` makes of these texts: a stored, a
/// fixed and a dynamic block (raw DEFLATE).
const FIXED: &str = "cb48cdc9c95728cf2fca4951c8c0ce0600";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let p = std::env::temp_dir().join(format!("koval_guard_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BOUNDS: Bounds = Bounds { files: 100, file_bytes: 1000, total_bytes: 5000 };

/// A zip file as others write it, with the freedom to lie.
struct Zip {
    data: Vec<u8>,
    central: Vec<u8>,
    count: usize,
}

impl Zip {
    fn new() -> Zip {
        Zip { data: Vec::new(), central: Vec::new(), count: 0 }
    }

    /// `local`: the name in the local header; `size`: what the list claims.
    fn file(mut self, name: &str, local: &str, method: u16, packed: &[u8], plain: &[u8], size: usize) -> Zip {
        let mut crc = koval_plugin_format::zip::Crc32::default();
        crc.update(plain);
        let crc = crc.finish();
        let at = self.data.len() as u32;
        let mut common = Vec::new();
        for n in [20, 0, method, 0, 0x21] {
            common.extend_from_slice(&u16::to_le_bytes(n));
        }
        for n in [crc, packed.len() as u32, size as u32] {
            common.extend_from_slice(&n.to_le_bytes());
        }
        self.data.extend_from_slice(b"PK\x03\x04");
        self.data.extend_from_slice(&common);
        self.data.extend_from_slice(&(local.len() as u16).to_le_bytes());
        self.data.extend_from_slice(&[0, 0]);
        self.data.extend_from_slice(local.as_bytes());
        self.data.extend_from_slice(packed);
        self.central.extend_from_slice(b"PK\x01\x02\x14\x00");
        self.central.extend_from_slice(&common);
        self.central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        self.central.extend_from_slice(&[0; 8]);
        self.central.extend_from_slice(&0u32.to_le_bytes());
        self.central.extend_from_slice(&at.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        self.count += 1;
        self
    }

    fn stored(self, name: &str, plain: &[u8]) -> Zip {
        self.file(name, name, 0, plain, plain, plain.len())
    }

    fn end(self) -> Vec<u8> {
        let Zip { mut data, central, count } = self;
        let start = data.len() as u32;
        data.extend_from_slice(&central);
        data.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        for _ in 0..2 {
            data.extend_from_slice(&(count as u16).to_le_bytes());
        }
        data.extend_from_slice(&(central.len() as u32).to_le_bytes());
        data.extend_from_slice(&start.to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data
    }
}

fn read(zip: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    each(zip, &BOUNDS, |id, bytes| {
        out.push((id.to_string(), bytes));
        Ok(())
    })
    .map(|_| out)
}

#[test]
fn deflate_and_its_limits() {
    let text = b"hello world hello world hello world";
    let mut stored = vec![1, text.len() as u8, 0, !(text.len() as u8), 0xFF];
    stored.extend_from_slice(text);
    assert_eq!(inflate(&stored, 100).unwrap(), text);
    let fixed = hex(FIXED);
    assert_eq!(inflate(&fixed, 100).unwrap(), text);
    assert_eq!(inflate(&fixed, text.len() - 1), Err("more data than the limit"));
    // Every cut and every changed byte is an answer, never a panic or a loop.
    for n in 0..fixed.len() {
        assert!(inflate(&fixed[..n], 100).is_err() || n >= fixed.len() - 2, "{n}");
        for x in 0..=255u8 {
            let mut broken = fixed.clone();
            broken[n] = x;
            let _ = inflate(&broken, 1000);
        }
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..20_000 {
        let noise: Vec<u8> = (0..40)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        assert!(inflate(&noise, 1000).map_or(0, |o| o.len()) <= 1000);
    }
}

/// Little input must not make much work.
#[test]
fn empty_blocks_and_shared_bytes_have_a_limit() {
    // Ten bits each: not the last, fixed codes, the end sign; then a last one.
    let blocks = |n: usize| {
        let bits = (0..n).flat_map(|_| [0, 1, 0, 0, 0, 0, 0, 0, 0, 0]).chain([1, 1, 0, 0, 0, 0, 0, 0, 0, 0]).collect::<Vec<u8>>();
        bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |b, (i, bit)| b | bit << i)).collect::<Vec<u8>>()
    };
    assert_eq!(inflate(&blocks(1000), 0), Ok(Vec::new()));
    assert_eq!(inflate(&blocks(2000), 0), Err("too many empty blocks"));
    // Five headers in a row; the extra field of each reaches to one content.
    let text = [b'x'; 900];
    let mut shared = Zip::new();
    for i in 0..5usize {
        let name = format!("A-{i}.json");
        let before = shared.data.len();
        shared = shared.file(&name, &name, 0, &text, &text, text.len());
        shared.data.truncate(before + 38);
        let extra = (38 * (4 - i)) as u16;
        shared.data[before + 28..before + 30].copy_from_slice(&extra.to_le_bytes());
    }
    shared.data.extend_from_slice(&text);
    assert!(read(&shared.end()).unwrap_err().contains("larger than itself"));
    let honest = (0..5).fold(Zip::new(), |z, i| z.stored(&format!("A-{i}.json"), &text));
    assert_eq!(read(&honest.end()).unwrap().len(), 5);
    // Stored, and packed is not what comes out.
    let lying = Zip::new().file("A.json", "A.json", 0, &[b' '; 500], b"", 0);
    assert!(read(&lying.end()).unwrap_err().contains("not what"));
}

#[test]
fn a_zip_file_is_read_and_a_lying_one_refused() {
    let text = b"hello world hello world hello world";
    let good = Zip::new().stored("A-1.json", b"{}").file("A-2.json", "A-2.json", 8, &hex(FIXED), text, text.len()).end();
    assert_eq!(read(&good).unwrap(), [("A-1".to_string(), b"{}".to_vec()), ("A-2".to_string(), text.to_vec())]);
    for name in ["../A.json", "/etc/A.json", "a/b.json", "A.txt", ".json", "..json", "a\\b.json", "A\n.json", "", "A.json/"] {
        assert!(read(&Zip::new().stored(name, b"{}").end()).is_err(), "{name:?}");
    }
    let zip = |z: Zip| read(&z.end()).unwrap_err();
    assert!(zip(Zip::new().stored("A.json", b"1").stored("A.json", b"2")).contains("twice"));
    assert!(zip(Zip::new().file("A.json", "B.json", 0, b"{}", b"{}", 2)).contains("two names"));
    // A bomb: it says 3 bytes and holds 35.
    assert!(zip(Zip::new().file("A.json", "A.json", 8, &hex(FIXED), text, 3)).contains("limit"));
    assert!(zip(Zip::new().file("A.json", "A.json", 0, b"{}", b"[]", 2)).contains("not what"));
    assert!(zip(Zip::new().file("A.json", "A.json", 12, b"{}", b"{}", 2)).contains("not read"));
    assert!(zip(Zip::new().file("A.json", "A.json", 0, b"{}", b"{}", 1001)).contains("larger"));
    let many = (0..6).fold(Zip::new(), |z, i| z.stored(&format!("A-{i}.json"), &[b' '; 1000]));
    assert!(zip(many).contains("5000 bytes"));
    let many = (0..101).fold(Zip::new(), |z, i| z.stored(&format!("A-{i}.json"), b"1"));
    assert!(zip(many).contains("100 files"));
    for n in 0..good.len() {
        assert!(read(&good[..n]).is_err(), "cut at {n}");
        for x in [0, 1, 0x7F, 0xFF] {
            let mut broken = good.clone();
            broken[n] = x;
            let _ = read(&broken);
        }
    }
}

/// The source: a list and entries that a test can change.
#[derive(Default)]
struct Fake {
    entries: RefCell<BTreeMap<String, (String, String)>>,
    asked: RefCell<Vec<String>>,
    /// Answers with an error, or `None` for the real answer.
    broken: RefCell<Option<&'static str>>,
    /// The entry file is older than the list (a cache on the way).
    late: RefCell<Option<(String, String)>>,
    list: RefCell<Option<String>>,
}

fn json(id: &str, modified: &str, krate: &str, extra: &str) -> String {
    format!(
        r#"{{"id":"{id}","modified":"{modified}",{extra}"affected":[{{"package":{{"ecosystem":"crates.io","name":"{krate}"}},"ranges":[{{"type":"SEMVER","events":[{{"introduced":"0"}},{{"fixed":"9.0.0"}}]}}]}}]}}"#
    )
}

impl Fake {
    fn with(n: usize) -> Fake {
        let f = Fake::default();
        (0..n).for_each(|i| f.set(&format!("T-{i}"), "2026-12-01T10:00:00Z", ""));
        f
    }

    fn set(&self, id: &str, modified: &str, extra: &str) {
        self.entries.borrow_mut().insert(id.to_string(), (modified.to_string(), json(id, modified, &format!("crate-{id}"), extra)));
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }
}

impl Origin for Fake {
    fn get(&self, path: &str, etag: Option<&str>, _max: u64) -> Result<Answer, String> {
        self.asked.borrow_mut().push(path.to_string());
        if let Some(why) = *self.broken.borrow() {
            return Err(why.to_string());
        }
        let entries = self.entries.borrow();
        let body = |bytes: Vec<u8>, etag| Ok(Answer::Body { bytes, etag });
        match path.strip_prefix("crates.io/").unwrap() {
            "modified_id.csv" => {
                let list = self.list.borrow().clone().unwrap_or_else(|| entries.iter().map(|(id, e)| format!("{},{id}\n", e.0)).collect());
                let tag = format!("\"{}\"", koval_log::digest(list.as_bytes()));
                if etag == Some(&tag) {
                    return Ok(Answer::NotModified);
                }
                body(list.into_bytes(), Some(tag))
            }
            "all.zip" => body(entries.iter().fold(Zip::new(), |z, (id, e)| z.stored(&format!("{id}.json"), e.1.as_bytes())).end(), None),
            name => {
                let id = name.strip_suffix(".json").unwrap();
                match &*self.late.borrow() {
                    Some((late, text)) if late == id => body(text.clone().into_bytes(), None),
                    _ => entries.get(id).map_or(Ok(Answer::Missing), |e| body(e.1.clone().into_bytes(), None)),
                }
            }
        }
    }
}

fn at(hour: i64) -> Timestamp {
    clock::parse_stored("2026-12-24T00:00:00Z").unwrap() + clock::secs(3600 * hour)
}

fn run(dir: &Dir, fake: &Fake, hour: i64) -> Result<bool, Vec<Problem>> {
    run_with(dir, fake, hour, false)
}

fn run_with(dir: &Dir, fake: &Fake, hour: i64, accept_smaller: bool) -> Result<bool, Vec<Problem>> {
    Updater { root: dir.0.clone(), origin: fake, now: at(hour), accept_smaller, ecosystems: &["crates.io"], least: &[("crates.io", 3)], well_known: &[] }.run()
}

fn load(dir: &Dir) -> Database {
    Database::load(&dir.0.join(CURRENT)).unwrap()
}

fn code(r: Result<bool, Vec<Problem>>) -> &'static str {
    r.unwrap_err()[0].code
}

#[test]
fn only_what_changed_is_fetched_and_the_date_moves() {
    let (d, f) = (Dir::new(), Fake::with(30));
    assert_eq!(run(&d, &f, 0), Ok(true));
    assert_eq!(f.asked(), ["crates.io/modified_id.csv", "crates.io/all.zip"]);
    let first = load(&d);
    assert_eq!((first.fetched_at.as_str(), first.ecosystems["crates.io"]), ("2026-12-24T00:00:00Z", 30));
    // The same list: only the date moves, and the server need not read again.
    assert_eq!(run(&d, &f, 1), Ok(false));
    assert_eq!(f.asked(), ["crates.io/modified_id.csv"]);
    let second = Database::refreshed(Some(&first), &d.0.join(CURRENT), &Limits::everything()).unwrap();
    assert_eq!((second.fetched_at.as_str(), &second.revision), ("2026-12-24T01:00:00Z", &first.revision));
    f.set("T-3", "2026-12-24T01:30:00Z", r#""summary":"changed","#);
    f.set("T-NEW", "2026-12-24T01:31:00Z", "");
    assert_eq!(run(&d, &f, 2), Ok(true));
    assert_eq!(f.asked(), ["crates.io/modified_id.csv", "crates.io/T-3.json", "crates.io/T-NEW.json"]);
    let third = load(&d);
    assert_eq!(third.ecosystems["crates.io"], 31);
    assert_ne!(third.revision, first.revision);
    assert_eq!(third.of_package("crates.io", "crate-T-3").next().unwrap().summary, "changed");
    assert_eq!(third.of_package("crates.io", "crate-T-NEW").count(), 1);
    // The new copy and the one before, nothing else.
    assert_eq!(std::fs::read_dir(d.0.join("copies")).unwrap().count(), 2);
    assert_eq!(last_outcome(&d.0.join(CURRENT)), Some(Outcome { schema: 1, tried_at: "2026-12-24T02:00:00Z".into(), ok: true, ..Default::default() }));
}

#[test]
fn a_failed_update_keeps_the_old_copy_with_its_date_and_says_so() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    *f.broken.borrow_mut() = Some("no route");
    assert_eq!(code(run(&d, &f, 5)), "network");
    assert_eq!(load(&d).fetched_at, "2026-12-24T00:00:00Z");
    let o = last_outcome(&d.0.join(CURRENT)).unwrap();
    assert!(!o.ok && o.problems["crates.io"].text.contains("no route"), "{o:?}");
    // A list that is nonsense, one with a path in it, an entry that is another.
    *f.broken.borrow_mut() = None;
    for list in ["", "nonsense\n", "2026-12-24T01:30:00Z,../../x\n", "2026-12-24T01:30:00Z,T-1\n2026-12-24T01:30:00Z,T-1\n"] {
        *f.list.borrow_mut() = Some(list.to_string());
        assert_eq!(code(run(&d, &f, 6)), "source", "{list:?}");
    }
    *f.list.borrow_mut() = None;
    f.entries.borrow_mut().insert("T-1".into(), ("2026-12-24T01:00:00Z".into(), json("T-2", "2026-12-24T01:00:00Z", "x", "")));
    assert_eq!(code(run(&d, &f, 7)), "source");
    assert_eq!((load(&d).fetched_at.as_str(), std::fs::read_dir(d.0.join("copies")).unwrap().count()), ("2026-12-24T00:00:00Z", 1));
}

#[test]
fn a_source_cannot_empty_the_data_without_a_word() {
    let (d, f) = (Dir::new(), Fake::with(60));
    run(&d, &f, 0).unwrap();
    let whole = f.entries.borrow().clone();
    // Most entries are gone.
    f.entries.borrow_mut().retain(|id, _| id == "T-1");
    assert_eq!(code(run(&d, &f, 1)), "shrunk");
    // Most are withdrawn, or say nothing any more.
    for text in [r#""withdrawn":"2026-12-24T01:00:00Z","#, ""] {
        for id in whole.keys() {
            f.set(id, "2026-12-24T01:00:00Z", text);
            if text.is_empty() {
                let empty = format!(r#"{{"id":"{id}","modified":"2026-12-24T01:00:00Z","affected":[{{"package":{{"ecosystem":"crates.io","name":"x"}}}}]}}"#);
                f.entries.borrow_mut().get_mut(id).unwrap().1 = empty;
            }
        }
        assert_eq!(code(run(&d, &f, 2)), "shrunk");
    }
    assert_eq!(load(&d).of_package("crates.io", "crate-T-9").filter(|a| !a.withdrawn).count(), 1);
    // The administrator has looked.
    assert_eq!(run_with(&d, &f, 3, true), Ok(true));
    // A first copy that is nearly empty.
    assert_eq!(code(run(&Dir::new(), &Fake::with(2), 0)), "shrunk");
}

#[test]
fn older_entries_are_not_taken_back_and_a_few_lost_ones_stay() {
    let (d, f) = (Dir::new(), Fake::with(30));
    f.set("T-5", "2026-12-20T00:00:00Z", r#""summary":"new","#);
    run(&d, &f, 0).unwrap();
    // The source goes back to an earlier state of one entry and loses another.
    f.set("T-5", "2026-12-02T00:00:00Z", r#""summary":"old","#);
    f.entries.borrow_mut().remove("T-6");
    f.set("T-7", "2026-12-24T00:30:00Z", "");
    assert_eq!(run(&d, &f, 1), Ok(true));
    let db = load(&d);
    assert_eq!(db.of_package("crates.io", "crate-T-5").next().unwrap().summary, "new");
    assert_eq!(db.of_package("crates.io", "crate-T-6").count(), 1);
    // An entry from next year would never be replaced again.
    f.set("T-8", "2027-12-24T00:30:00Z", "");
    assert_eq!(code(run(&d, &f, 2)), "source");
}

#[test]
fn an_entry_that_a_cache_still_holds_is_asked_for_again() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    let old = f.entries.borrow()["T-4"].1.clone();
    f.set("T-4", "2026-12-24T01:00:00Z", r#""summary":"changed","#);
    *f.late.borrow_mut() = Some(("T-4".into(), old));
    assert_eq!(run(&d, &f, 1), Ok(false));
    *f.late.borrow_mut() = None;
    assert_eq!(run(&d, &f, 2), Ok(true));
    assert_eq!(load(&d).of_package("crates.io", "crate-T-4").next().unwrap().summary, "changed");
}

#[test]
fn an_interrupted_run_and_a_damaged_copy_are_cured() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    std::fs::create_dir_all(d.0.join("copies/20261224T010000.part/crates.io")).unwrap();
    std::fs::write(d.0.join("current/crates.io/T-1.json"), "").unwrap();
    std::fs::remove_file(d.0.join("current/crates.io/T-2.json")).unwrap();
    assert!(Database::load(&d.0.join(CURRENT)).is_err());
    f.set("T-3", "2026-12-24T01:00:00Z", "");
    assert_eq!(run(&d, &f, 2), Ok(true));
    assert_eq!((load(&d).ecosystems["crates.io"], load(&d).unreadable), (30, 0));
    assert!(!std::fs::read_dir(d.0.join("copies")).unwrap().flatten().any(|e| e.path().extension().is_some()));
    let u = Updater { root: d.0.clone(), origin: &f, now: at(3), accept_smaller: false, ecosystems: &["crates.io"], least: &[], well_known: &[] };
    let _held = u.lock().unwrap();
    assert_eq!(code(run(&d, &f, 3)), "busy");
}

/// Nothing new at the source: the date must not move over a broken copy.
#[test]
fn a_damaged_copy_gets_no_new_date() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    std::fs::remove_file(d.0.join("current/crates.io/T-2.json")).unwrap();
    assert_eq!(run(&d, &f, 1), Ok(true), "fetched whole again");
    assert_eq!(load(&d).ecosystems["crates.io"], 30);
}

/// Two in a hundred each hour would empty the data in two days.
#[test]
fn the_data_cannot_be_emptied_step_by_step() {
    let (d, f) = (Dir::new(), Fake::with(100));
    run(&d, &f, 0).unwrap();
    let results: Vec<bool> = (1..4)
        .map(|hour| {
            (0..15).for_each(|i| f.set(&format!("T-{}", (hour - 1) * 15 + i), &format!("2026-12-24T0{hour}:00:00Z"), r#""withdrawn":"2026-12-24T01:00:00Z","#));
            run(&d, &f, hour).is_ok()
        })
        .collect();
    assert_eq!(results, [true, false, false]);
    // Looked at and accepted: from there on it counts anew.
    assert_eq!(run_with(&d, &f, 4, true), Ok(true));
    f.set("T-99", "2026-12-24T05:00:00Z", "");
    assert_eq!(run(&d, &f, 5), Ok(true));
}

#[test]
fn a_shorter_list_that_was_accepted_stays_accepted() {
    let (d, f) = (Dir::new(), Fake::with(100));
    run(&d, &f, 0).unwrap();
    f.entries.borrow_mut().retain(|id, _| id.len() == 3);
    assert_eq!(code(run(&d, &f, 1)), "shrunk");
    assert_eq!(run_with(&d, &f, 2, true), Ok(true));
    assert_eq!(load(&d).ecosystems["crates.io"], 10);
    assert_eq!(run(&d, &f, 3), Ok(false));
}

/// An entry with this one range (JSON of the events) for its crate.
fn ranged(f: &Fake, id: &str, modified: &str, krate: &str, events: &str) {
    let text = format!(r#"{{"id":"{id}","modified":"{modified}","affected":[{{"package":{{"ecosystem":"crates.io","name":"{krate}"}},"ranges":[{{"type":"SEMVER","events":[{events}]}}]}}]}}"#);
    f.entries.borrow_mut().insert(id.to_string(), (modified.to_string(), text));
}

/// Every entry still says something, and nearly nothing.
#[test]
fn many_entries_that_say_less_are_not_taken() {
    let (d, f) = (Dir::new(), Fake::with(100));
    run(&d, &f, 0).unwrap();
    let whole = f.entries.borrow().clone();
    let now = "2026-12-24T01:00:00Z";
    type Rewrite = fn(&Fake, &str);
    let ways: [Rewrite; 5] = [
        |f, id| ranged(f, id, "2026-12-24T01:00:00Z", &format!("crate-{id}"), r#"{"introduced":"0"},{"fixed":"0.0.1"}"#),
        |f, id| ranged(f, id, "2026-12-24T01:00:00Z", "another", r#"{"introduced":"0"},{"fixed":"9.0.0"}"#),
        |f, id| ranged(f, id, "2026-12-24T01:00:00Z", &format!("crate-{id}"), r#"{"introduced":"0"},{"fixed":"nonsense"}"#),
        |f, id| f.set(id, "2026-12-24T01:00:00Z", r#""database_specific":{"informational":"unmaintained"},"#),
        // Guard cannot read it; the updater's own look at it can.
        |f, id| f.set(id, "2026-12-24T01:00:00Z", r#""aliases":["not an id"],"#),
    ];
    for (n, rewrite) in ways.iter().enumerate() {
        whole.keys().take(21).for_each(|id| rewrite(&f, id));
        assert_eq!(code(run(&d, &f, 1)), "rewritten", "{n}");
        assert_eq!(load(&d).of_package("crates.io", "crate-T-1").count(), 1);
        *f.entries.borrow_mut() = whole.clone();
    }
    // As many that say the same or more are an ordinary day.
    whole.keys().take(60).for_each(|id| ranged(&f, id, now, &format!("crate-{id}"), r#"{"introduced":"0"},{"fixed":"9.0.1"}"#));
    assert_eq!(run(&d, &f, 1), Ok(true));
    assert!(last_outcome(&d.0.join(CURRENT)).unwrap().less.is_empty());
}

/// A few each hour come to the same.
#[test]
fn entries_that_say_less_are_counted_for_a_month() {
    let (d, f) = (Dir::new(), Fake::with(100));
    run(&d, &f, 0).unwrap();
    let narrow = |from: usize, hour: i64| (from..from + 8).for_each(|i| ranged(&f, &format!("T-{i}"), &format!("{}Z", &clock::stored(at(hour))[..19]), &format!("crate-T-{i}"), r#"{"introduced":"0"},{"fixed":"1.0.0"}"#));
    let less = |d: &Dir| last_outcome(&d.0.join(CURRENT)).unwrap().less.get("crates.io").copied();
    narrow(0, 1);
    assert_eq!(run(&d, &f, 1), Ok(true));
    // A run without news, and one that fails, forget nothing.
    assert_eq!(run(&d, &f, 2), Ok(false));
    *f.broken.borrow_mut() = Some("no route");
    assert!(run(&d, &f, 3).is_err());
    *f.broken.borrow_mut() = None;
    assert_eq!(less(&d), Some(8));
    narrow(8, 4);
    assert_eq!(run(&d, &f, 4), Ok(true));
    narrow(16, 5);
    assert_eq!(code(run(&d, &f, 5)), "rewritten");
    assert_eq!(less(&d), Some(16));
    // Looked at and accepted: from there on it counts anew.
    assert_eq!(run_with(&d, &f, 6, true), Ok(true));
    assert_eq!(less(&d), None);
    narrow(24, 7);
    assert_eq!(run(&d, &f, 7), Ok(true));
    // After a month they are ordinary changes of long ago.
    narrow(32, 7 + 31 * 24);
    assert_eq!(run(&d, &f, 7 + 31 * 24), Ok(true));
    assert_eq!(less(&d), Some(8));
}

#[test]
fn what_says_less_and_what_does_not() {
    let entry = |rest: &str| database::parse_advisory(format!(r#"{{"id":"T-1","modified":"2026-12-24T01:00:00Z",{rest}}}"#).as_bytes()).unwrap();
    let ranges = |events: &[&str]| entry(&format!(r#""affected":[{{"package":{{"ecosystem":"crates.io","name":"a"}},"ranges":[{}]}}]"#, events.iter().map(|e| format!(r#"{{"type":"SEMVER","events":[{e}]}}"#)).collect::<Vec<_>>().join(",")));
    let (zero, open) = (r#"{"introduced":"0"},{"fixed":"2.0.0"}"#, r#"{"introduced":"0"}"#);
    let old = ranges(&[zero]);
    for less in [
        &[r#"{"introduced":"0"},{"fixed":"1.9.9"}"#][..],
        &[r#"{"introduced":"0.0.1"},{"fixed":"2.0.0"}"#],
        &[r#"{"introduced":"0"},{"fixed":"1.0.0"}"#, r#"{"introduced":"1.0.1"},{"fixed":"2.0.0"}"#],
        &[r#"{"introduced":"0"},{"last_affected":"1.9.9"}"#],
        &[r#"{"introduced":"5.0.0"}"#],
        &[],
    ] {
        assert!(check::says_less(&old, &ranges(less)), "{less:?}");
    }
    for same in [&[zero][..], &[open], &[r#"{"introduced":"0"},{"fixed":"1.0.0"}"#, r#"{"introduced":"1.0.0"},{"fixed":"2.0.0"}"#], &[r#"{"introduced":"0"},{"last_affected":"2.0.0"}"#]] {
        assert!(!check::says_less(&old, &ranges(same)), "{same:?}");
    }
    // The first repaired version looks like a rewritten entry.
    assert!(check::says_less(&ranges(&[open]), &old));
    // Listed versions, commits, and the word "malicious".
    let listed = |v: &str| entry(&format!(r#""aliases":["MAL-2026-1"],"affected":[{{"package":{{"ecosystem":"crates.io","name":"a"}},"versions":[{v}]}}]"#));
    assert!(check::says_less(&listed(r#""1.0.0","1.0.1""#), &listed(r#""1.0.0""#)));
    assert!(!check::says_less(&listed(r#""1.0.0""#), &listed(r#""1.0.0","1.0.1""#)));
    let mut renamed = listed(r#""1.0.0""#);
    renamed.aliases.clear();
    assert!(check::says_less(&listed(r#""1.0.0""#), &renamed));
    let git = |c: &str| entry(&format!(r#""affected":[{{"ranges":[{{"type":"GIT","repo":"https://example.invalid/r","events":[{{"introduced":"{c}"}}]}}]}}]"#));
    assert!(check::says_less(&git(&"a".repeat(40)), &git(&"b".repeat(40))));
    assert!(!check::says_less(&git(&"a".repeat(40)), &git(&"a".repeat(40))));
}

/// Listed as changed, and the file is missing, old or not readable.
#[test]
fn entries_that_could_not_be_had_are_counted() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    f.set("T-4", "2026-12-24T01:00:00Z", "");
    *f.late.borrow_mut() = Some(("T-4".into(), "not json".into()));
    f.set("T-5", "2026-12-24T01:00:00Z", "");
    run(&d, &f, 1).unwrap();
    assert_eq!(last_outcome(&d.0.join(CURRENT)).unwrap().waiting, BTreeMap::from([("crates.io".to_string(), 1)]));
    *f.late.borrow_mut() = None;
    run(&d, &f, 2).unwrap();
    assert!(last_outcome(&d.0.join(CURRENT)).unwrap().waiting.is_empty());
}

/// Listed and never given out: the copy grows old from the first look on, though
/// other entries still change. A later id does not start the time anew.
#[test]
fn a_change_that_is_kept_back_makes_the_copy_old() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    let list = |f: &Fake, hidden: &[(&str, &str)]| {
        let shown: String = f.entries.borrow().iter().map(|(id, e)| format!("{},{id}\n", e.0)).collect();
        *f.list.borrow_mut() = Some(shown + &hidden.iter().map(|(id, at)| format!("{at},{id}\n")).collect::<String>());
    };
    list(&f, &[("T-900", "2026-12-24T01:00:00Z")]);
    assert_eq!(run(&d, &f, 1), Ok(false));
    f.set("T-3", "2026-12-25T16:00:00Z", "");
    list(&f, &[("T-900", "2026-12-24T01:00:00Z"), ("T-901", "2026-12-25T10:00:00Z")]);
    assert_eq!(run(&d, &f, 41), Ok(true));
    assert_eq!(run(&d, &f, 42), Ok(false));
    assert_eq!(load(&d).fetched_at, "2026-12-24T01:00:00Z");
    assert_eq!(last_outcome(&d.0.join(CURRENT)).unwrap().waiting["crates.io"], 2);
    // The first one comes: now it is as old as the second.
    f.set("T-900", "2026-12-24T01:00:00Z", "");
    list(&f, &[("T-901", "2026-12-25T10:00:00Z")]);
    assert_eq!(run(&d, &f, 43), Ok(true));
    assert_eq!(load(&d).fetched_at, "2026-12-25T17:00:00Z");
    *f.list.borrow_mut() = None;
    run(&d, &f, 44).unwrap();
    assert_eq!(load(&d).fetched_at, "2026-12-25T20:00:00Z");
}

#[test]
fn the_newest_entry_is_one_that_says_something() {
    let (d, f) = (Dir::new(), Fake::with(30));
    f.set("T-5", "2026-12-20T00:00:00Z", r#""withdrawn":"2026-12-20T00:00:00Z","#);
    run(&d, &f, 0).unwrap();
    assert_eq!(load(&d).newest_unix, Some(clock::parse_stored("2026-12-01T10:00:00Z").unwrap().as_second()));
    // A range without a beginning says nothing.
    let (_, known) = facts(br#"{"id":"T-1","modified":"2026-12-24T01:00:00Z","affected":[{"ranges":[{"type":"SEMVER","events":[{"fixed":"1.0.0"}]}]}]}"#).unwrap();
    assert!(!known.active);
}

/// Before a first copy there is nothing to compare with.
#[test]
fn a_first_copy_has_to_know_old_advisories() {
    let known = [("T-1", "crate-T-1", "1.0.0"), ("T-2", "crate-T-2", "1.0.0"), ("T-3", "crate-T-3", "1.0.0"), ("T-4", "crate-T-4", "1.0.0")];
    let first = |rewritten: usize, accept_smaller: bool| {
        let (d, f) = (Dir::new(), Fake::with(30));
        (1..=rewritten).for_each(|i| ranged(&f, &format!("T-{i}"), "2026-12-01T10:00:00Z", &format!("crate-T-{i}"), r#"{"introduced":"0"},{"fixed":"0.0.1"}"#));
        Updater { root: d.0.clone(), origin: &f, now: at(0), accept_smaller, ecosystems: &["crates.io"], least: &[], well_known: &known }.run()
    };
    assert_eq!((first(0, false), first(2, false)), (Ok(true), Ok(true)));
    assert_eq!(code(first(3, false)), "rewritten");
    assert_eq!(first(3, true), Ok(true));
}

/// Two sources: `crates.io` cannot be reached, `Debian` can.
struct Half<'a>(&'a Fake);

impl Origin for Half<'_> {
    fn get(&self, path: &str, etag: Option<&str>, max: u64) -> Result<Answer, String> {
        match path.strip_prefix("Debian/") {
            Some(rest) => self.0.get(&format!("crates.io/{rest}"), etag, max),
            None => Err("no route".to_string()),
        }
    }
}

struct Two<'a>(&'a Fake);

impl Origin for Two<'_> {
    fn get(&self, path: &str, etag: Option<&str>, max: u64) -> Result<Answer, String> {
        self.0.get(&format!("crates.io/{}", path.split_once('/').unwrap().1), etag, max)
    }
}

fn run_two(dir: &Dir, origin: &dyn Origin, hour: i64) -> Result<bool, Vec<Problem>> {
    Updater { root: dir.0.clone(), origin, now: at(hour), accept_smaller: false, ecosystems: &["crates.io", "Debian"], least: &[], well_known: &[] }.run()
}

/// The copy that the server reads never loses a source, whatever else is broken.
#[test]
fn a_source_that_fails_is_never_left_out_of_the_copy() {
    // One entry of the other source is damaged: that alone leads to a new start.
    let (d, f) = (Dir::new(), Fake::with(30));
    run_two(&d, &Two(&f), 0).unwrap();
    std::fs::remove_file(d.0.join("current/Debian/T-2.json")).unwrap();
    f.set("T-3", "2026-12-24T01:00:00Z", "");
    assert!(run_two(&d, &Half(&f), 1).is_err());
    let manifest = |d: &Dir| -> serde_json::Value { serde_json::from_slice(&std::fs::read(d.0.join("current").join(MANIFEST)).unwrap()).unwrap() };
    assert_eq!(manifest(&d)["ecosystems"]["crates.io"]["files"], 30, "{}", manifest(&d));
    // Cured as soon as both can be reached.
    assert_eq!(run_two(&d, &Two(&f), 2), Ok(true));
    assert_eq!(load(&d).ecosystems.len(), 2);
}

#[test]
fn a_copy_with_an_unreadable_index_keeps_all_its_sources() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run_two(&d, &Two(&f), 0).unwrap();
    std::fs::write(d.0.join("current/crates.io.index"), "nonsense\n").unwrap();
    assert!(run_two(&d, &Half(&f), 1).is_err());
    let db = load(&d);
    assert_eq!((db.ecosystems.len(), db.fetched_at.as_str()), (2, "2026-12-24T00:00:00Z"));
    assert_eq!(run_two(&d, &Two(&f), 2), Ok(true));
    assert_eq!(load(&d).ecosystems.len(), 2);
}

/// Nothing of what is compared: that is no copy with nothing in it.
#[test]
fn a_first_copy_without_the_compared_source_is_missing() {
    let (d, f) = (Dir::new(), Fake::with(30));
    assert!(run_two(&d, &Half(&f), 0).is_err());
    assert!(matches!(Database::load_with(&d.0.join(CURRENT), &Limits::compared()), Err(database::DbError::Missing(_))));
}

/// A real HTTP answer of each kind, over plain http on this computer.
#[test]
fn https_only_no_redirects_and_a_limit_on_size_and_time() {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut s = s.unwrap();
                let mut request = [0u8; 4096];
                let n = s.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).to_string();
                log.lock().unwrap().push(request.clone());
                let answer = |s: &mut std::net::TcpStream, t: &str| s.write_all(t.as_bytes()).unwrap_or(());
                match request.split(' ').nth(1).unwrap_or("") {
                    "/redirect" => answer(&mut s, "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                    "/ok" => answer(&mut s, "HTTP/1.1 200 OK\r\nETag: \"a\"\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"),
                    "/endless" => {
                        answer(&mut s, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                        while s.write_all(&[b'x'; 1000]).is_ok() {}
                    }
                    _ => {
                        answer(&mut s, "HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n");
                        while s.write_all(b"x").is_ok() {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            });
        }
    });
    let h = Https::at(&base, false, Duration::from_secs(60)).unwrap();
    assert!(matches!(h.get("ok", None, 10), Ok(Answer::Body { bytes, etag }) if bytes == b"hi" && etag.as_deref() == Some("\"a\"")));
    assert!(matches!(h.get("redirect", None, 10), Err(e) if e.contains("302")));
    assert!(matches!(h.get("endless", None, 5000), Err(e) if e.contains("larger")));
    assert!(matches!(Https::at(&base, false, Duration::from_secs(1)).unwrap().get("slow", None, 200_000), Err(e) if e.contains("too long")));
    assert!(Https::at(&base, true, Duration::from_secs(5)).unwrap().get("ok", None, 10).is_err(), "plain http");
    // Nothing about this server in a request.
    let first = seen.lock().unwrap()[0].to_lowercase();
    let headers: Vec<&str> = first.lines().skip(1).filter_map(|l| l.split(':').next()).filter(|l| !l.is_empty()).collect();
    let headers: std::collections::BTreeSet<&str> = headers.into_iter().collect();
    assert_eq!(headers, ["accept", "host", "user-agent"].into(), "{first}");
}

/// A whole export of the source, read by our own reader:
/// `KOVAL_GUARD_ZIP=/path/Debian.zip cargo test --release -p server real_archive -- --ignored --nocapture`
#[test]
#[ignore = "needs a downloaded export"]
fn real_archive() {
    let Some(path) = std::env::var_os("KOVAL_GUARD_ZIP") else { return };
    let zip = std::fs::read(path).unwrap();
    let start = Instant::now();
    let bounds = Bounds { files: MAX_ENTRIES, file_bytes: MAX_ENTRY_BYTES as usize, total_bytes: MAX_TOTAL_BYTES };
    let (mut bytes, mut unread) = (0, 0);
    let n = each(&zip, &bounds, |_, b| {
        bytes += b.len();
        unread += usize::from(facts(&b).is_none());
        Ok(())
    });
    println!("{n:?} files, {bytes} bytes, {unread} not entries, {:?}", start.elapsed());
    assert!(n.is_ok() && unread == 0);
}

/// `KOVAL_GUARD_COPY=<copy>`: an honest copy knows all of them.
#[test]
#[ignore = "needs a downloaded copy"]
fn the_well_known_ones_are_in_a_real_copy() {
    let Some(copy) = std::env::var_os("KOVAL_GUARD_COPY") else { return };
    let db = Database::load_with(Path::new(&copy), &Limits::compared()).unwrap();
    for (id, name, version) in WELL_KNOWN {
        assert!(check::finds(&db, id, name, version), "{id}");
    }
}

/// The folder belongs to another user than the server: what stands there is
/// asked about once it is open, and `current` leads nowhere else.
#[test]
fn a_pipe_or_a_link_out_of_the_folder_is_no_copy() {
    let (d, f) = (Dir::new(), Fake::with(30));
    run(&d, &f, 0).unwrap();
    let current = d.0.join(CURRENT);
    // What was opened stays, though another folder takes its name; and a source
    // that is a link is none.
    let held = database::Folder::open(&current).unwrap();
    let copy = current.canonicalize().unwrap();
    std::fs::rename(&copy, d.0.join("copies/away")).unwrap();
    std::fs::create_dir(&copy).unwrap();
    assert!(held.at().join(MANIFEST).exists() && !copy.join(MANIFEST).exists());
    std::fs::remove_dir(&copy).unwrap();
    std::fs::rename(d.0.join("copies/away"), &copy).unwrap();
    std::fs::rename(copy.join("crates.io"), d.0.join("copies/elsewhere")).unwrap();
    std::os::unix::fs::symlink(d.0.join("copies/elsewhere"), copy.join("crates.io")).unwrap();
    assert!(matches!(Database::load(&current), Err(database::DbError::Damaged(w)) if w.contains("not a directory") && !w.contains("/proc/")));
    std::fs::remove_file(copy.join("crates.io")).unwrap();
    std::fs::rename(d.0.join("copies/elsewhere"), copy.join("crates.io")).unwrap();
    let pipe = std::ffi::CString::new(d.0.join("pipe").to_str().unwrap()).unwrap();
    // SAFETY: a path that ends in a zero byte.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    std::os::unix::fs::symlink(d.0.join(RESULT), d.0.join("link")).unwrap();
    for name in ["pipe", "link", "copies"] {
        assert!(database::read_bounded(&d.0.join(name), 100).unwrap_err().contains("not a regular file"), "{name}");
    }
    let other = Dir::new();
    std::fs::remove_file(&current).unwrap();
    std::fs::rename(&copy, other.0.join("copy")).unwrap();
    std::os::unix::fs::symlink(other.0.join("copy"), &current).unwrap();
    let why = Database::load(&current).unwrap_err();
    assert!(matches!(&why, database::DbError::Missing(w) if w.contains("leads out")), "{why:?}");
    // A plain folder, as `advisories-check` takes one.
    assert!(Database::load(&other.0.join("copy")).is_ok());
}

#[test]
fn the_bucket_is_asked_with_a_post_quantum_exchange() {
    let peer = crate::tls_tests::peer();
    let h = Https::at(&format!("https://localhost:{}", peer.port), true, Duration::from_secs(20)).unwrap();
    assert!(h.runtime.block_on(h.once("x", None, 10)).is_err(), "nobody's certificate");
    crate::tls_tests::post_quantum(peer);
}
