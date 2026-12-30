use super::check::*;
use super::components::*;
use super::database::*;
use super::version::{self, Scheme};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const FETCHED: &str = "2026-12-24T03:00:00Z";

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata")
}

fn db() -> Database {
    Database::load(&testdata().join("db")).expect("test database")
}

/// One hour after the data was fetched.
fn now() -> i64 {
    crate::clock::utc_seconds(&FETCHED[..19]).unwrap() + 3600
}

fn krate(name: &str, version: &str) -> Component {
    Component { tests_only: false, name: name.into(), version: Some(version.into()), source: Source::CratesIo }
}

fn inv(c: Vec<Component>) -> Inventory {
    Inventory { components: c, failed: Vec::new() }
}

fn run(i: &Inventory, p: Policy) -> Report {
    check(i, Ok(&db()), p, 3, now(), &NoHistory)
}

fn ids(r: &Report) -> Vec<&str> {
    r.findings.iter().map(|f| f.id.as_str()).collect()
}

// ---- version ordering -------------------------------------------------------

fn lt(s: Scheme, a: &str, b: &str) {
    assert_eq!(version::compare(s, a, b), Some(Ordering::Less), "{a} < {b}");
    assert_eq!(version::compare(s, b, a), Some(Ordering::Greater), "{b} > {a}");
}

#[test]
fn semver_order_of_the_specification() {
    let v = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1", "1.2.0", "1.10.0", "2.0.0", "99999999999999999999999999.0.0"];
    for w in v.windows(2) {
        lt(Scheme::Semver, w[0], w[1]);
    }
    assert_eq!(version::compare(Scheme::Semver, "1.0.0+a", "1.0.0+b"), Some(Ordering::Equal));
    lt(Scheme::Semver, "0.0.0-0", "0.0.0");
    for bad in ["", "1", "1.0", "1.0.0.0", "1.0.x", "01.0.0", "1.0.0-", "1.0.0-01", "1.0.0 ", "v1.0.0", "1.0.0-a..b"] {
        assert_eq!(version::compare(Scheme::Semver, bad, "1.0.0"), None, "{bad:?}");
    }
}

const DEBIAN_ORDER: &[&str] = &["~~", "~~a", "~", "0", "1.0~rc1", "1.0", "1.0-1~bpo1", "1.0-1", "1.0-1+deb13u1", "1.0-1+deb13u10", "1.0-2", "1.0a", "1.0+", "1.0.1", "1.9", "1.10", "1:0.1", "2:0"];

#[test]
fn debian_order_of_dpkg() {
    for w in DEBIAN_ORDER.windows(2) {
        lt(Scheme::Debian, w[0], w[1]);
    }
    for (a, b) in [("1.0", "1.0-0"), ("0:1.0", "1.0"), ("1.001", "1.1")] {
        assert_eq!(version::compare(Scheme::Debian, a, b), Some(Ordering::Equal), "{a} = {b}");
    }
    lt(Scheme::Debian, "1.2-3-1", "1.2-4-1");
    for bad in ["", "1 0", "a:1.0", ":1", "1:", "1.0-é"] {
        assert_eq!(version::compare(Scheme::Debian, bad, "1.0"), None, "{bad:?}");
    }
}

/// xorshift: the property tests are the same in every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len())]
    }

    fn semver(&mut self) -> String {
        const N: &[&str] = &["0", "1", "2", "10", "18446744073709551616"];
        const P: &[&str] = &["0", "1", "11", "a", "alpha", "rc", "-", "a-1", "0a"];
        let mut s = format!("{}.{}.{}", self.pick(N), self.pick(N), self.pick(N));
        for i in 0..self.below(4) {
            s.push(if i == 0 { '-' } else { '.' });
            s.push_str(self.pick(P));
        }
        if self.below(5) == 0 {
            s.push_str("+b.1");
        }
        s
    }

    fn debian(&mut self) -> String {
        const C: &[&str] = &["0", "1", "2", "9", "00", "a", "z", "A", "~", ".", "+", "rc", "deb13u"];
        let mut s = if self.below(4) == 0 { format!("{}:", self.below(3)) } else { String::new() };
        s.push_str(&self.below(3).to_string());
        for _ in 0..self.below(5) {
            s.push_str(self.pick(C));
        }
        if self.below(2) == 0 {
            s.push('-');
            s.push_str(self.pick(C));
        }
        s
    }
}

fn total_order(s: Scheme, make: impl Fn(&mut Rng) -> String) {
    let mut r = Rng(0x2026_1225);
    let cmp = |a: &str, b: &str| version::compare(s, a, b).unwrap_or_else(|| panic!("unreadable: {a:?} or {b:?}"));
    for _ in 0..20_000 {
        let (a, b, c) = (make(&mut r), make(&mut r), make(&mut r));
        assert_eq!(cmp(&a, &a), Ordering::Equal, "{a}");
        assert_eq!(cmp(&a, &b), cmp(&b, &a).reverse(), "{a} {b}");
        if cmp(&a, &b) != Ordering::Greater && cmp(&b, &c) != Ordering::Greater {
            assert_ne!(cmp(&a, &c), Ordering::Greater, "{a} {b} {c}");
        }
    }
}

#[test]
fn version_orders_are_total() {
    total_order(Scheme::Semver, Rng::semver);
    total_order(Scheme::Debian, Rng::debian);
}

/// Against `dpkg` itself, where it is installed (skipped elsewhere).
#[test]
fn debian_order_agrees_with_dpkg() {
    let mut r = Rng(77);
    for _ in 0..600 {
        let (a, b) = (r.debian(), r.debian());
        let is = |op: &str| std::process::Command::new("dpkg").args(["--compare-versions", &a, op, &b]).output().map(|o| o.status.success());
        let Ok(less) = is("lt") else { return };
        let theirs = if less {
            Ordering::Less
        } else if is("eq").unwrap_or(false) {
            Ordering::Equal
        } else {
            Ordering::Greater
        };
        assert_eq!(version::compare(Scheme::Debian, &a, &b), Some(theirs), "{a} vs {b}");
    }
}

// ---- matching ---------------------------------------------------------------

#[test]
fn fips204_is_found_once_with_its_fix() {
    let r = run(&inv(vec![krate("fips204", "0.5.1")]), Policy::Warn);
    assert_eq!(ids(&r), ["RUSTSEC-2026-0707"], "aliases are one finding");
    let f = &r.findings[0];
    assert_eq!(f.aliases, ["GHSA-test-fips-0001"]);
    assert_eq!(f.fixed, ["0.5.2"]);
    assert_eq!(f.severity, Severity::Low);
    assert_eq!((r.verdict, r.refused, r.compared), (Verdict::Found, false, 1));
    let r = run(&inv(vec![krate("fips204", "0.5.2")]), Policy::Deny);
    assert_eq!((r.verdict, r.refused), (Verdict::NoneKnown, false));
}

#[test]
fn ranges_at_their_edges() {
    for (v, hit) in [("0.9.9", true), ("1.0.0-alpha", true), ("1.0.0", false), ("1.9.9", false), ("2.0.0-alpha", false), ("2.0.0-rc.1", true), ("2.0.0", true)] {
        let r = run(&inv(vec![krate("leftpad", v)]), Policy::Warn);
        assert_eq!(!r.findings.is_empty(), hit, "{v}");
    }
    let r = run(&inv(vec![krate("leftpad", "2.0.0")]), Policy::Deny);
    assert!(r.refused && r.findings[0].fixed.is_empty());
    assert_eq!(r.reasons, [Reason::VulnerableUnfixed]);
    let text = &r.findings[0].summary;
    assert!(!text.chars().any(|c| c.is_control() || c == '\u{202e}'), "{text:?}");
}

#[test]
fn withdrawn_notice_and_malicious() {
    let r = run(&inv(vec![krate("itoa", "1.0.11")]), Policy::Deny);
    assert_eq!((r.verdict, r.findings.len()), (Verdict::NoneKnown, 0));
    let r = run(&inv(vec![krate("oldcrate", "3.0.0")]), Policy::Deny);
    assert_eq!((r.refused, r.findings[0].kind), (false, Kind::Notice));
    for p in [Policy::Warn, Policy::Deny] {
        let r = run(&inv(vec![krate("evilcrate", "0.1.1")]), p);
        assert_eq!((r.refused, r.findings[0].kind, r.verdict), (true, Kind::Malicious, Verdict::Refused));
        assert_eq!(r.reasons, [Reason::Malicious]);
    }
    assert!(run(&inv(vec![krate("evilcrate", "0.2.0")]), Policy::Deny).findings.is_empty());
}

#[test]
fn unreadable_range_is_undecided_not_clean() {
    let r = run(&inv(vec![krate("oddcrate", "1.0.0"), krate("itoa", "1.0.11")]), Policy::Warn);
    assert_eq!(r.verdict, Verdict::NoneKnownPartial);
    assert_eq!(r.not_compared[0].why, Why::UnreadableRange);
    assert_eq!(r.compared, 1);
    let r = run(&inv(vec![krate("itoa", "one")]), Policy::Warn);
    assert_eq!(r.verdict, Verdict::NothingIdentified, "a version that cannot be read was not compared");
}

#[test]
fn debian_release_and_source_package() {
    let deb = |name: &str, v: &str, release: &str| Component { tests_only: false, name: name.into(), version: Some(v.into()), source: Source::Debian { release: release.into() } };
    let r = run(&inv(vec![deb("glibc", "2.41-12+deb13u1", "13")]), Policy::Warn);
    assert_eq!(r.findings[0].fixed, ["2.41-12+deb13u2"]);
    let r = run(&inv(vec![deb("glibc", "2.41-12+deb13u2", "13")]), Policy::Warn);
    assert_eq!(r.verdict, Verdict::NoneKnown);
    for (v, hit) in [("1:1.2.13", false), ("1:1.3~rc1", true), ("1:1.3.dfsg-1", true), ("1:1.3.dfsg-2", false)] {
        assert_eq!(!run(&inv(vec![deb("zlib", v, "13")]), Policy::Warn).findings.is_empty(), hit, "{v}");
    }
    let r = run(&inv(vec![deb("glibc", "2.41-1", "14")]), Policy::Warn);
    assert_eq!((r.verdict, r.not_compared[0].why), (Verdict::NothingIdentified, Why::ReleaseNotInData));
}

/// Debian's data name source packages: `libc6` found nowhere must not look like
/// "nothing known".
#[test]
fn installed_packages_are_compared_by_their_source() {
    let one = |package: &str, rest: &str| format!("Package: {package}\nStatus: install ok installed\nMaintainer: x\n{rest}Description: a\n b\n .\n Version: 9\n\n");
    let status = one("libc6", "Source: glibc\nVersion: 2.41-12+deb13u1\n") + &one("libc-bin", "Version: 2.41-12+deb13u1+b1\nSource: glibc (2.41-12+deb13u1)\n") + &one("linux-libc-dev", "Source: linux\nVersion: 6.12-1\n") + "Package: gone\nStatus: deinstall ok config-files\nVersion: 1\n\n";
    let list = debian_packages(&status, "13").unwrap();
    assert_eq!(list.iter().map(|c| (c.name.as_str(), c.version.as_deref().unwrap())).collect::<Vec<_>>(), [("glibc", "2.41-12+deb13u1")]);
    assert_eq!(ids(&run(&inv(list), Policy::Warn)), ["CVE-2099-1000"]);
    assert!(debian_packages("", "13").is_err() && debian_packages("Package: a\nStatus: install ok installed\n", "13").is_err());
}

struct Line(Vec<&'static str>);

impl History for Line {
    fn is_ancestor(&self, _repo: &str, ancestor: &str, commit: &str) -> Option<bool> {
        let at = |c: &str| self.0.iter().position(|x| c.starts_with(x));
        Some(at(ancestor)? <= at(commit)?)
    }
}

fn sub(commit: char, url: &str) -> Component {
    Component { tests_only: false, name: "3rdparty/libfoo".into(), version: None, source: Source::Submodule { repository: repository(url), commit: commit.to_string().repeat(40) } }
}

#[test]
fn commits_need_history_except_at_the_named_ones() {
    let url = "https://github.com/example/libfoo";
    let r = run(&inv(vec![sub('1', url)]), Policy::Warn);
    assert_eq!(ids(&r), ["OSV-2099-7"]);
    assert_eq!(r.findings[0].fixed, ["3".repeat(40)]);
    assert_eq!(run(&inv(vec![sub('3', url)]), Policy::Warn).verdict, Verdict::NoneKnown);
    let r = run(&inv(vec![sub('2', url)]), Policy::Warn);
    assert_eq!((r.verdict, r.not_compared[0].why), (Verdict::NothingIdentified, Why::CommitHistoryNeeded));
    let history = Line(vec!["0", "1", "2", "3", "4"]);
    for (c, hit) in [('0', false), ('1', true), ('2', true), ('3', false), ('4', false)] {
        let r = check(&inv(vec![sub(c, url)]), Ok(&db()), Policy::Warn, 3, now(), &history);
        assert_eq!(!r.findings.is_empty(), hit, "commit {c}");
    }
    let r = run(&inv(vec![sub('2', "https://example.org/unknown.git")]), Policy::Warn);
    assert_eq!(r.not_compared[0].why, Why::NoDataForRepository);
}

// ---- components -------------------------------------------------------------

#[test]
fn cargo_lock_sources_are_told_apart() {
    let text = std::fs::read_to_string(testdata().join("Cargo.lock")).unwrap();
    let c = cargo_lock(&text, &["app".to_string()], &Default::default()).unwrap();
    let find = |n: &str| &c.iter().find(|c| c.name == n).unwrap().source;
    assert_eq!(*find("app"), Source::Own);
    assert_eq!(*find("fips204"), Source::CratesIo);
    assert_eq!(*find("itoa"), Source::CratesIo);
    assert_eq!(*find("private"), Source::OtherRegistry { registry: "https://crates.example.org/index".into() });
    assert_eq!(*find("leftpad"), Source::Git { repository: "https://example.org/me/leftpad".into(), commit: "2".repeat(40) });
    assert_eq!(*find("vendored"), Source::Path);
    let json = serde_json::to_string(&c).unwrap();
    assert!(!json.contains("secret") && !json.contains("token"), "{json}");
    assert_eq!(serde_json::from_str::<Vec<Component>>(&json).unwrap(), c);

    let r = run(&inv(c), Policy::Deny);
    assert_eq!((r.compared, r.own, r.not_compared.len()), (2, 1, 3));
    // The git fork has a name and version with an advisory: told, never more.
    let fork = r.findings.iter().find(|f| f.component.name == "leftpad").unwrap();
    assert_eq!((fork.basis, fork.refuses), (Basis::SameNameAndVersion, false));
}

#[test]
fn damaged_lock_files_are_errors() {
    for bad in ["", "[[package]]\nname = 1\n", "not toml [", "[[package]]\nname = \"a\"\n", "[[package]]\nname = \"a\\u001b\"\nversion = \"1.0.0\"\n"] {
        assert!(cargo_lock(bad, &[], &Default::default()).is_err(), "{bad:?}");
    }
    assert!(cargo_lock(&" ".repeat(MAX_LOCK_BYTES + 1), &[], &Default::default()).is_err());
    let mut i = Inventory::default();
    i.add_cargo_lock(Ok(None), Path::new("/nonexistent"));
    assert_eq!(i.failed.len(), 1, "a Rust project without a lock file");
    let r = run(&i, Policy::Deny);
    assert_eq!((r.refused, r.verdict), (true, Verdict::Refused));
    assert_eq!(r.reasons, [Reason::ComponentListUnreadable]);
    let r = run(&i, Policy::Warn);
    assert_eq!((r.refused, r.verdict), (false, Verdict::NothingIdentified));
}

#[test]
fn submodules_project_and_unknown_c_code() {
    let mut i = Inventory::default();
    i.add_submodules(&[crate::submodules::SubmoduleInfo { path: "a/b".into(), url: "https://x@github.com/example/libfoo.git".into(), commit: "1".repeat(40), level: 2 }]);
    i.add_project("https://example.org/me/app", &"a".repeat(40));
    i.add_copied_sources();
    i.components.push(Component { tests_only: false, name: "libz.so.1".into(), version: None, source: Source::SharedLibrary });
    let r = run(&i, Policy::Deny);
    assert_eq!(ids(&r), ["OSV-2099-7"]);
    assert_eq!((r.compared, r.own), (1, 1), "the project's own commit without data is not an unknown part");
    let why: Vec<Why> = r.not_compared.iter().map(|n| n.why).collect();
    assert_eq!(why, [Why::CopiedSource, Why::UnknownLibrary]);
}

// ---- policy -----------------------------------------------------------------

#[test]
fn a_project_can_only_make_the_policy_stricter() {
    use Policy::*;
    assert_eq!(effective(Warn, None, None), Ok(Warn));
    assert_eq!(effective(Warn, None, Some("off")), Ok(Warn));
    assert_eq!(effective(Warn, Some(Off), Some("off")), Ok(Warn));
    assert_eq!(effective(Warn, None, Some("deny")), Ok(Deny));
    assert_eq!(effective(Deny, Some(Warn), Some("warn")), Ok(Deny));
    assert_eq!(effective(Off, Some(Warn), None), Ok(Warn));
    assert!(effective(Warn, None, Some("Deny ")).is_err(), "a typo is an error, not the default");
    let s = Settings::from_values(None, None, None, "/srv/k/koval.db").unwrap();
    assert_eq!((s.floor, s.max_age_days, s.dir), (Warn, 3, PathBuf::from("/srv/k/advisories/current")));
    assert!(Settings::from_values(Some("denny"), None, None, "k.db").is_err());
    assert!(Settings::from_values(None, Some("never"), None, "k.db").is_err());
}

#[test]
fn off_is_not_checked() {
    let r = run(&inv(vec![krate("evilcrate", "0.1.1")]), Policy::Off);
    assert_eq!((r.verdict, r.refused, r.findings.len(), r.compared), (Verdict::NotChecked, false, 0, 0));
}

#[test]
fn old_missing_and_future_data() {
    let i = inv(vec![krate("itoa", "1.0.11")]);
    let day = 86_400;
    let at = |p, t| check(&i, Ok(&db()), p, 3, t, &NoHistory);
    let fetched = now() - 3600;
    assert!(!at(Policy::Deny, fetched + 3 * day).database.stale);
    let r = at(Policy::Deny, fetched + 3 * day + 1);
    assert_eq!((r.database.stale, r.refused), (true, true));
    assert_eq!(r.reasons, [Reason::DatabaseStale]);
    let r = at(Policy::Warn, fetched + 30 * day);
    assert_eq!((r.database.stale, r.refused, r.database.age_days), (true, false, Some(30)));
    // Data from the future: a wrong clock, or a forged manifest.
    let r = at(Policy::Deny, fetched - 2 * day);
    assert_eq!((r.database.state, r.verdict, r.refused), (DbState::Damaged, Verdict::Refused, true));

    let e = Database::load(Path::new("/nonexistent/koval-advisories")).unwrap_err();
    assert!(matches!(e, DbError::Missing(_)));
    let r = check(&i, Err(&e), Policy::Warn, 3, now(), &NoHistory);
    assert_eq!((r.verdict, r.refused, r.database.state, r.compared), (Verdict::NotChecked, false, DbState::Missing, 0));
    let r = check(&i, Err(&e), Policy::Deny, 3, now(), &NoHistory);
    assert_eq!((r.verdict, r.refused), (Verdict::Refused, true));
    assert_eq!(r.reasons, [Reason::DatabaseMissing]);
}

#[test]
fn an_ecosystem_that_was_not_fetched_covers_nothing() {
    let d = copy("noeco");
    std::fs::write(d.join("koval-advisories.json"), format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{"crates.io":{{"files":7}}}}}}"#)).unwrap();
    let database = Database::load(&d).unwrap();
    let i = inv(vec![Component { tests_only: false, name: "glibc".into(), version: Some("2.0-1".into()), source: Source::Debian { release: "13".into() } }, sub('1', "https://github.com/example/libfoo")]);
    let r = check(&i, Ok(&database), Policy::Warn, 3, now(), &NoHistory);
    assert_eq!(r.verdict, Verdict::NothingIdentified);
    assert!(r.not_compared.iter().all(|n| n.why == Why::NoDataForEcosystem));
}

#[test]
fn deny_refuses_when_the_needed_data_was_not_fetched() {
    let d = copy("nocrates");
    std::fs::write(d.join("koval-advisories.json"), format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{"Debian":{{"files":2}}}}}}"#)).unwrap();
    let database = Database::load(&d).unwrap();
    let r = check(&inv(vec![krate("fips204", "0.5.1")]), Ok(&database), Policy::Deny, 3, now(), &NoHistory);
    assert_eq!((r.refused, r.verdict), (true, Verdict::Refused));
    assert_eq!(r.reasons, [Reason::DatabaseMissing]);
    let deb = Component { tests_only: false, name: "glibc".into(), version: Some("2.41-1".into()), source: Source::Debian { release: "14".into() } };
    let r = run(&inv(vec![deb]), Policy::Deny);
    assert_eq!(r.reasons, [Reason::DatabaseMissing], "a release that the data do not cover");
}

/// A git dependency whose repository has commit data is still compared by
/// name and version: an answer "not at this commit" must not hide the other.
#[test]
fn git_dependency_is_compared_by_name_too() {
    let c = Component {
        tests_only: false,
        name: "fips204".into(),
        version: Some("0.5.1".into()),
        source: Source::Git { repository: repository("https://github.com/example/libfoo"), commit: "3".repeat(40) },
    };
    assert_eq!(ids(&run(&inv(vec![c.clone()]), Policy::Warn)), ["RUSTSEC-2026-0707"]);
}

/// Workspace members are the project itself; a vendored directory is not.
#[test]
fn own_packages_of_a_workspace() {
    let d = copy("own");
    for (dir, name) in [("", "app"), ("crates/a", "a"), ("tool", "tool"), ("vendor/x", "x")] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
        let ws = if dir.is_empty() { "[workspace]\nmembers = [\"crates/*\", \"tool\", \"../..\", \"link\"]\n" } else { "" };
        std::fs::write(d.join(dir).join("Cargo.toml"), format!("[package]\nname = \"{name}\"\n{ws}")).unwrap();
    }
    std::os::unix::fs::symlink("/", d.join("link")).unwrap();
    assert_eq!(own_packages(&d), ["a", "app", "tool"]);
}

#[test]
fn a_list_without_an_end_and_no_data_are_said() {
    let long: String = (0..20_002).map(|i| format!("Package: p{i}\nStatus: install ok installed\nVersion: 1\n\n")).collect();
    assert!(debian_packages(&long, "13").unwrap_err().contains("too long"));
    let e = DbError::Missing(String::new());
    let r = check(&inv(vec![krate("itoa", "1.0.11")]), Err(&e), Policy::Warn, 3, now(), &NoHistory);
    assert_eq!((r.verdict, r.compared), (Verdict::NotChecked, 0));
}

// ---- damaged data -----------------------------------------------------------

fn copy(tag: &str) -> PathBuf {
    let base = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("koval_guard_{tag}_{}", uuid::Uuid::new_v4()));
    let from = testdata().join("db");
    for sub in ["crates.io", "Debian", "GIT"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
        for f in std::fs::read_dir(from.join(sub)).unwrap() {
            let f = f.unwrap();
            std::fs::copy(f.path(), d.join(sub).join(f.file_name())).unwrap();
        }
    }
    std::fs::copy(from.join("koval-advisories.json"), d.join("koval-advisories.json")).unwrap();
    d
}

fn damaged(tag: &str, spoil: impl FnOnce(&Path)) {
    let d = copy(tag);
    spoil(&d);
    let e = Database::load(&d).expect_err(tag);
    assert!(matches!(e, DbError::Damaged(_)), "{tag}: {e:?}");
}

#[test]
fn a_damaged_copy_is_refused_whole() {
    let one = "crates.io/RUSTSEC-2099-0001.json";
    let write = |rel: &'static str, text: String| move |d: &Path| std::fs::write(d.join(rel), text).unwrap();
    damaged("file gone", |d| std::fs::remove_file(d.join(one)).unwrap());
    damaged("extra file", |d| std::fs::write(d.join("crates.io/X-2.json"), "{\"id\":\"X-2\"}").unwrap());
    damaged("link", |d| {
        std::fs::remove_file(d.join(one)).unwrap();
        std::os::unix::fs::symlink("/dev/zero", d.join(one)).unwrap();
    });
    damaged("directory", |d| {
        std::fs::remove_file(d.join(one)).unwrap();
        std::fs::create_dir(d.join(one)).unwrap();
    });
    damaged("manifest", write("koval-advisories.json", "{".into()));
    damaged("schema", write("koval-advisories.json", format!(r#"{{"schema":2,"fetched_at":"{FETCHED}","ecosystems":{{"crates.io":{{"files":7}}}}}}"#)));
    damaged("date", write("koval-advisories.json", r#"{"schema":1,"fetched_at":"yesterday","ecosystems":{"crates.io":{"files":7}}}"#.into()));
    damaged("empty", write("koval-advisories.json", format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{}}}}"#)));
    damaged("zero", write("koval-advisories.json", format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{"crates.io":{{"files":0}}}}}}"#)));
    damaged("path", write("koval-advisories.json", format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{"../..":{{"files":1}}}}}}"#)));
    // Too many unreadable entries: half of an ecosystem, or more than the bound.
    damaged("half", |d| {
        for f in ["DEBIAN-CVE-2099-1000.json", "DEBIAN-CVE-2099-1001.json"] {
            std::fs::write(d.join("Debian").join(f), "{").unwrap();
        }
    });
    let d = copy("bound");
    std::fs::write(d.join(one), "{").unwrap();
    let strict = Limits { bad_files: 0, ..Limits::default() };
    assert!(matches!(Database::load_with(&d, &strict), Err(DbError::Damaged(_))));
}

/// One malformed upstream entry must not switch Guard off, nor look like
/// "nothing known".
#[test]
fn one_unreadable_entry_is_counted_and_named() {
    let one = "crates.io/RUSTSEC-2099-0001.json";
    let load = |tag: &str, text: String| {
        let d = copy(tag);
        std::fs::write(d.join(one), text).unwrap();
        Database::load(&d).unwrap()
    };
    let on = |db: &Database, c: Component, p| check(&inv(vec![c]), Ok(db), p, 3, now(), &NoHistory);

    // It names its package: only that package is not fully checked, and
    // `deny` refuses the programs that use it (it could say "malicious").
    let db = load("named", r#"{"id":"a b","affected":[{"package":{"ecosystem":"crates.io","name":"leftpad"}}]}"#.into());
    let r = on(&db, krate("leftpad", "1.5.0"), Policy::Warn);
    assert_eq!((r.verdict, r.refused, r.database.unreadable), (Verdict::NothingIdentified, false, 1));
    assert_eq!(r.not_compared[0].why, Why::UnreadableEntry);
    assert_eq!(r.database.unreadable_entries, [one]);
    let r = on(&db, krate("leftpad", "1.5.0"), Policy::Deny);
    assert_eq!((r.refused, r.reasons.clone()), (true, vec![Reason::DatabaseDamaged]));
    let r = on(&db, krate("itoa", "1.0.11"), Policy::Deny);
    assert_eq!((r.refused, r.verdict), (false, Verdict::NoneKnown));

    // It names nothing: the whole ecosystem is not fully checked, never "fine",
    // and nobody's build stops.
    for (tag, text) in [("cut", r#"{"id":"X-1","affec"#.to_string()), ("deep", format!(r#"{{"id":"X-1","database_specific":{}{}}}"#, "[".repeat(100_000), "]".repeat(100_000))), ("nameless", "{}".to_string())] {
        let r = on(&load(tag, text), krate("itoa", "1.0.11"), Policy::Deny);
        assert_eq!((r.refused, r.verdict), (false, Verdict::NoneKnownPartial), "{tag}");
        assert_eq!(r.database.incomplete, ["crates.io"], "{tag}");
    }
}

#[test]
fn oversized_data_is_refused() {
    let d = testdata().join("db");
    for l in [Limits { file_bytes: 100, ..Limits::default() }, Limits { total_bytes: 1000, ..Limits::default() }, Limits { files: 5, ..Limits::default() }] {
        assert!(matches!(Database::load_with(&d, &l), Err(DbError::Damaged(_))));
    }
}

// ---- real entries -----------------------------------------------------------

fn real(releases: &[&str]) -> Database {
    let l = Limits { debian_releases: releases.iter().map(|r| r.to_string()).collect(), ..Limits::default() };
    Database::load_with(&testdata().join("real"), &l).unwrap()
}

fn on(db: &Database, c: Component, h: &dyn History) -> Report {
    check(&inv(vec![c]), Ok(db), Policy::Warn, 3, now(), h)
}

fn deb(name: &str, v: &str, release: &str) -> Component {
    Component { tests_only: false, name: name.into(), version: Some(v.into()), source: Source::Debian { release: release.into() } }
}

#[test]
fn real_rustsec_entry_with_two_intervals() {
    let db = real(&["12", "13"]);
    for (v, hit) in [("0.3.23", true), ("0.3.24", false), ("0.4.0", true), ("0.4.1", true), ("0.4.2", false)] {
        assert_eq!(!on(&db, krate("h2", v), &NoHistory).findings.is_empty(), hit, "{v}");
    }
    let r = on(&db, krate("h2", "0.3.23"), &NoHistory);
    assert_eq!(r.findings[0].fixed, ["0.3.24", "0.4.2"]);
    assert_eq!((r.findings[0].kind, r.findings[0].severity), (Kind::Vulnerability, Severity::Unrated));
}

#[test]
fn real_github_entry_with_a_short_version() {
    let db = real(&["12", "13"]);
    let a = db.of_package("crates.io", "boa_engine").next().expect("boa_engine");
    assert_eq!(a.affected[0].ranges[0].events, [Event::Introduced("0.16.0-0".into()), Event::Fixed("0.19.0".into())]);
    assert_eq!(on(&db, krate("boa_engine", "0.15.0"), &NoHistory).verdict, Verdict::NoneKnown);
    let r = on(&db, krate("boa_engine", "0.16.0"), &NoHistory);
    assert_eq!((r.verdict, r.findings[0].fixed.clone()), (Verdict::Found, vec!["0.19.0".to_string()]));
    assert_eq!(on(&db, krate("boa_engine", "0.19.0"), &NoHistory).verdict, Verdict::NoneKnown);
}

#[test]
fn real_debian_entries_and_releases_in_use() {
    let db = real(&["12", "13"]);
    let r = on(&db, deb("git", "1:2.39.5-0+deb12u2", "12"), &NoHistory);
    assert_eq!((ids(&r), r.findings[0].fixed.clone()), (vec!["CVE-2025-48384"], vec!["1:2.39.5-0+deb12u3".to_string()]));
    assert_eq!(on(&db, deb("git", "1:2.47.3-0+deb13u1", "13"), &NoHistory).verdict, Verdict::NoneKnown);
    // Releases that no image uses are not kept, and are said to be missing.
    for release in ["11", "14"] {
        let r = on(&db, deb("openssl", "1.1.1n-0+deb11u4", release), &NoHistory);
        assert_eq!(r.not_compared[0].why, Why::ReleaseNotInData, "{release}");
    }
}

/// A `DSA` lists the CVEs it repairs. It is not counted beside all of them,
/// and stays while one of them has no entry of its own.
#[test]
fn a_debian_bundle_is_not_counted_twice() {
    let openssl = || deb("openssl", "1.1.1n-0+deb11u4", "11");
    assert_eq!(ids(&on(&real(&["11"]), openssl(), &NoHistory)), ["DSA-5417-1"]);
    let d = copy("dsa");
    let from = testdata().join("real/Debian/DSA-5417-1.json");
    std::fs::copy(from, d.join("Debian/DSA-5417-1.json")).unwrap();
    let cves = ["CVE-2023-0464", "CVE-2023-0465", "CVE-2023-0466", "CVE-2023-2650"];
    for (n, cve) in cves.iter().enumerate() {
        let e = format!(r#"{{"id":"DEBIAN-{cve}","upstream":["{cve}"],"affected":[{{"package":{{"ecosystem":"Debian:11","name":"openssl"}},"ranges":[{{"type":"ECOSYSTEM","events":[{{"introduced":"0"}},{{"fixed":"1.1.1n-0+deb11u5"}}]}}]}}]}}"#);
        std::fs::write(d.join(format!("Debian/DEBIAN-{cve}.json")), e).unwrap();
        std::fs::write(d.join("koval-advisories.json"), format!(r#"{{"schema":1,"fetched_at":"{FETCHED}","ecosystems":{{"Debian":{{"files":{}}}}}}}"#, n + 4)).unwrap();
        let l = Limits { debian_releases: vec!["11".into()], ..Limits::default() };
        let r = on(&Database::load_with(&d, &l).unwrap(), openssl(), &NoHistory);
        let has_bundle = ids(&r).contains(&"DSA-5417-1");
        assert_eq!((r.findings.len(), has_bundle), if n < 3 { (n + 2, true) } else { (4, false) }, "{:?}", ids(&r));
    }
}

/// Every commit the entry names, in one line of history.
struct Real(Vec<String>);

impl History for Real {
    fn is_ancestor(&self, _: &str, ancestor: &str, commit: &str) -> Option<bool> {
        let at = |c: &str| self.0.iter().position(|x| x == c);
        Some(at(ancestor)? <= at(commit)?)
    }
}

#[test]
fn real_git_entry_with_several_intervals() {
    let db = real(&["12", "13"]);
    let text = std::fs::read(testdata().join("real/GIT/CVE-2025-48384.json")).unwrap();
    let events = parse_advisory(&text).unwrap().affected[0].ranges[0].events.clone();
    let (mut line, mut open, mut shut) = (Vec::new(), Vec::new(), Vec::new());
    for e in &events {
        match e {
            Event::Introduced(c) if c != "0" => open.push(c.clone()),
            Event::Fixed(c) => shut.push(c.clone()),
            _ => continue,
        }
        line.push(match e {
            Event::Introduced(c) | Event::Fixed(c) => c.clone(),
            _ => unreachable!(),
        });
    }
    assert!(open.len() > 1 && shut.len() > 2, "several intervals: {events:?}");
    let at = |c: &str| Component { tests_only: false, name: "git".into(), version: None, source: Source::Submodule { repository: repository("https://github.com/git/git.git"), commit: c.into() } };
    assert!(on(&db, at(&shut[0]), &NoHistory).findings.is_empty());
    assert_eq!(ids(&on(&db, at(&open[0]), &NoHistory)), ["CVE-2025-48384"]);
    // Between the second start and the second fix, and after it.
    let second = line.iter().position(|c| *c == open[0]).unwrap();
    line.insert(second + 1, "a".repeat(40));
    let fix = line.iter().position(|c| *c == shut[1]).unwrap();
    line.insert(fix + 1, "b".repeat(40));
    let history = Real(line);
    assert_eq!(ids(&on(&db, at(&"a".repeat(40)), &history)), ["CVE-2025-48384"]);
    assert!(on(&db, at(&"b".repeat(40)), &history).findings.is_empty());
}

// ---- exceptions ---------------------------------------------------------------

#[test]
fn an_exception_is_for_one_advisory_one_version_and_a_time() {
    let i = inv(vec![krate("fips204", "0.5.1")]);
    let day = |s: &str| crate::clock::parse_date(s).unwrap();
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not our target".into(), until: day("2026-12-24"), by_admin: false };
    let with = |e: &Exception, only_admins| {
        let rules = Rules { policy: Policy::Deny, max_age_days: 3, now_unix: now(), allowed: std::slice::from_ref(e), only_admins };
        check_by(&i, Ok(&db()), &rules, &NoHistory)
    };
    let r = with(&e, false);
    assert_eq!((r.refused, r.verdict, r.findings[0].allowed), (false, Verdict::Allowed, Some(0)));
    // By any of its names.
    let alias = r.findings[0].aliases[0].clone();
    assert!(!with(&Exception { advisory: alias, ..e.clone() }, false).refused);
    for other in [
        Exception { advisory: "RUSTSEC-2026-0708".into(), ..e.clone() },
        Exception { version: "0.5.0".into(), ..e.clone() },
        Exception { component: "itoa".into(), ..e.clone() },
        Exception { until: day("2026-12-23"), ..e.clone() },
    ] {
        assert_eq!(with(&other, false).verdict, Verdict::Refused, "{other:?}");
    }
    // Under the administrator's `deny` only theirs count.
    assert!(with(&e, true).refused);
    assert!(!with(&Exception { by_admin: true, ..e.clone() }, true).refused);
}

#[test]
fn nobody_can_allow_a_malicious_package() {
    let database = db();
    let bad = database.of_malicious().expect("the test data have one");
    let i = inv(vec![krate(&bad.0, &bad.1)]);
    let plain = run(&i, Policy::Warn);
    assert!(plain.refused, "{plain:?}");
    let allowed: Vec<Exception> = std::iter::once(&plain.findings[0].id)
        .chain(&plain.findings[0].aliases)
        .map(|n| Exception { advisory: n.clone(), component: bad.0.clone(), version: bad.1.clone(), reason: "x".into(), until: crate::clock::parse_date("2027-01-01").unwrap(), by_admin: true })
        .collect();
    let rules = Rules { policy: Policy::Warn, max_age_days: 3, now_unix: now(), allowed: &allowed, only_admins: false };
    assert!(check_by(&i, Ok(&database), &rules, &NoHistory).refused);
}

/// The last look is of today, but the source has said nothing new for weeks.
#[test]
fn a_source_that_stands_still_is_old_data() {
    let mut database = db();
    database.newest_unix = Some(now() - MAX_SILENCE_SECS - 1);
    let r = check(&inv(vec![krate("itoa", "1.0.11")]), Ok(&database), Policy::Deny, 3, now(), &NoHistory);
    assert_eq!((r.refused, r.database.stale, r.reasons.as_slice()), (true, true, &[Reason::DatabaseStale][..]));
}

/// The real case of December 2026: what `cargo deny` found in KOVAL itself.
/// The eleven entries are those of the source, cut to the fields that are read.
#[test]
fn lettre_of_november_2026() {
    let database = Database::load(&testdata().join("lettre")).unwrap();
    let at = |v: &str| check(&inv(vec![krate("lettre", v)]), Ok(&database), Policy::Deny, 3, database.fetched_unix, &NoHistory);
    let r = at("0.11.23");
    let first = ["RUSTSEC-2026-0560", "RUSTSEC-2026-0561", "RUSTSEC-2026-0562", "RUSTSEC-2026-0563", "RUSTSEC-2026-0564", "RUSTSEC-2026-0565"];
    let second = ["RUSTSEC-2026-0665", "RUSTSEC-2026-0666", "RUSTSEC-2026-0667", "RUSTSEC-2026-0668", "RUSTSEC-2026-0669"];
    assert_eq!(ids(&r), [&first[..], &second[..]].concat());
    assert!(r.refused);
    assert_eq!(ids(&at("0.11.24")), second);
    let good = at("0.11.26");
    assert_eq!((good.verdict, good.refused), (Verdict::NoneKnown, false));
}

#[test]
fn the_report_serializes_in_one_form() {
    let r = run(&inv(vec![krate("fips204", "0.5.1")]), Policy::Warn);
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["verdict"], "found");
    assert_eq!(v["policy"], "warn");
    assert_eq!(v["database"]["fetched_at"], FETCHED);
    assert_eq!(v["findings"][0]["kind"], "vulnerability");
    assert_eq!(serde_json::from_value::<Report>(v).unwrap(), r);
}

// ---- a real copy ------------------------------------------------------------

/// Not a test of the code: a look at a downloaded copy, for the mirror.
///
/// `KOVAL_GUARD_REAL_DATA=<dir> [KOVAL_GUARD_SCAN=1] [KOVAL_GUARD_LOCK=<checkout>]
/// cargo test --release -p server real_copy -- --ignored --nocapture`
#[test]
#[ignore = "needs a downloaded copy"]
fn real_copy_report() {
    let Some(dir) = std::env::var_os("KOVAL_GUARD_REAL_DATA").map(PathBuf::from) else { return };
    if std::env::var_os("KOVAL_GUARD_SCAN").is_some() {
        return scan(&dir);
    }
    let memory = || std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")).collect::<Vec<_>>().join(", ");
    println!("before: {}", memory());
    let start = std::time::Instant::now();
    let db = Database::load(&dir).expect("load");
    println!("loaded in {:?}: {:?}, unreadable {}, incomplete {:?}, releases {:?}", start.elapsed(), db.ecosystems, db.unreadable, db.incomplete, db.debian_releases);
    println!("after: {}", memory());
    if let Some(root) = std::env::var_os("KOVAL_GUARD_LOCK").map(PathBuf::from) {
        let mut i = Inventory::default();
        let own = own_packages(&root);
        // Not `read_project_file`: any size, for the look.
        i.add_cargo_lock(std::fs::read_to_string(root.join("Cargo.lock")).map(Some).map_err(|e| e.to_string()), &root);
        let start = std::time::Instant::now();
        let r = check(&i, Ok(&db), Policy::Deny, 3, db.fetched_unix, &NoHistory);
        println!("own crates {own:?}; {} entries; checked in {:?}: {:?}, refused {}, reasons {:?}", i.components.len(), start.elapsed(), r.verdict, r.refused, r.reasons);
        println!("{}", serde_json::to_string_pretty(&r.findings).unwrap());
        for n in &r.not_compared {
            println!("not compared: {} {:?} {:?}", n.component.name, n.component.version, n.why);
        }
    }
}

fn scan(dir: &Path) {
    let mut count: std::collections::BTreeMap<String, usize> = Default::default();
    let mut add = |k: String| *count.entry(k).or_default() += 1;
    for eco in ECOSYSTEMS {
        for f in std::fs::read_dir(dir.join(eco)).into_iter().flatten().flatten() {
            add(format!("{eco}: files"));
            let a = match parse_advisory(&std::fs::read(f.path()).unwrap()) {
                Ok(a) => a,
                Err(e) => {
                    let why = e.split(" at line").next().unwrap_or("").to_string();
                    println!("{eco}: {:?}: {e}", f.file_name());
                    add(format!("{eco}: NOT READ: {why}"));
                    continue;
                }
            };
            let prefix = a.id.split('-').next().unwrap_or("").to_string();
            add(format!("{eco}: id {prefix}"));
            add(format!("{eco}: severity {:?}", a.severity));
            if a.withdrawn {
                add(format!("{eco}: withdrawn"));
            }
            for x in a.affected.iter().filter(|x| !x.ecosystem.starts_with("Debian:") || DEBIAN_RELEASES.iter().any(|r| x.ecosystem.ends_with(r))) {
                if x.notice {
                    add(format!("{eco}: affected: notice"));
                }
                if x.ranges.is_empty() && x.versions.is_empty() {
                    add(format!("{eco}: affected: neither range nor versions (undecided)"));
                }
                let scheme = if x.ecosystem.starts_with("Debian:") { Scheme::Debian } else { Scheme::Semver };
                for r in &x.ranges {
                    add(format!("{eco}: range {:?}", r.kind));
                    for e in &r.events {
                        match e {
                            Event::Unknown => add(format!("{eco}: unknown event (undecided)")),
                            Event::Introduced(v) | Event::Fixed(v) | Event::LastAffected(v) if r.kind != RangeKind::Git && v != "0" && !version::readable(scheme, v) => {
                                add(format!("{eco}: unreadable version (undecided)"));
                                println!("{}: {} version {v:?}", a.id, x.name);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    for (k, n) in count {
        println!("{n:>7}  {k}");
    }
}

#[test]
fn a_summary_has_no_sign_that_hides() {
    assert_eq!(super::database::clean("a\u{61c}\u{ad}b\nc\u{206a}", 99), "ab c");
}

/// `KOVAL_GUARD_COPY=<copy> KOVAL_GUARD_OUT=<file>`: what every crates.io entry
/// of a real copy says at each place where its answer can change. To compare two
/// states of the matching, and to see that nothing real is undecided.
#[test]
#[ignore = "needs a downloaded copy"]
fn every_answer_of_a_real_copy() {
    let (Some(copy), Some(out)) = (std::env::var_os("KOVAL_GUARD_COPY"), std::env::var_os("KOVAL_GUARD_OUT")) else { return };
    let db = Database::load_with(Path::new(&copy), &Limits::compared()).unwrap();
    // `KOVAL_GUARD_PROBES`: a fixed list instead, to compare two versions of this code.
    let given = std::env::var_os("KOVAL_GUARD_PROBES").map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or_default();
    let mut probes: std::collections::BTreeSet<(String, String)> = given.lines().filter_map(|l| l.split_once(' ')).map(|(n, v)| (n.to_string(), v.to_string())).collect();
    for f in db.all().iter().flat_map(|a| &a.affected).filter(|f| given.is_empty() && f.ecosystem == "crates.io") {
        let mut probe = |v: &str| probes.insert((f.name.clone(), if v == "0" { "0.0.0".to_string() } else { v.to_string() }));
        for v in ["0.0.0-0", "0.0.0", "999999999.0.0"].into_iter().chain(f.versions.iter().map(|v| v.as_ref())) {
            probe(v);
        }
        for e in f.ranges.iter().filter(|r| r.kind != RangeKind::Git).flat_map(|r| &r.events) {
            if let Event::Introduced(v) | Event::Fixed(v) | Event::LastAffected(v) | Event::Limit(v) = e {
                probe(v);
                probe(&version::after(Scheme::Semver, v));
            }
        }
    }
    let at = db.fetched_unix;
    let lines: Vec<String> = probes
        .iter()
        .map(|(name, v)| {
            let r = check(&inv(vec![krate(name, v)]), Ok(&db), Policy::Warn, 3, at, &NoHistory);
            let found: Vec<&str> = r.findings.iter().map(|f| f.id.as_str()).collect();
            format!("{name} {v} {} {:?}", found.join(","), r.not_compared.first().map(|n| n.why))
        })
        .collect();
    let undecided: Vec<&String> = lines.iter().filter(|l| !l.ends_with("None")).collect();
    undecided.iter().take(20).for_each(|l| println!("{l}"));
    println!("{} answers, {} undecided, {} entries unreadable", lines.len(), undecided.len(), db.unreadable);
    std::fs::write(out, lines.join("\n")).unwrap();
}

/// Events at one version, bounds that are written short, "0", and names that
/// crates.io takes for the same.
#[test]
fn ranges_and_names_as_the_data_mean_them() {
    let load = |name: &str, events: &[(&str, &str)]| {
        let events: Vec<_> = events.iter().map(|(k, v)| serde_json::json!({ *k: v })).collect();
        let entry = serde_json::json!({ "id": "T-1", "affected": [{ "package": { "ecosystem": "crates.io", "name": name }, "ranges": [{ "type": "SEMVER", "events": events }] }] });
        let dir = std::env::temp_dir().join(format!("koval_guard_ranges_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("crates.io")).unwrap();
        std::fs::write(dir.join("crates.io/T-1.json"), entry.to_string()).unwrap();
        std::fs::write(dir.join(MANIFEST), serde_json::json!({ "schema": 1, "fetched_at": FETCHED, "ecosystems": { "crates.io": { "files": 1 } } }).to_string()).unwrap();
        let db = Database::load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        db
    };
    let hit = |name: &str, events: &[(&str, &str)], v: &str| finds(&load("a", events), "T-1", name, v);
    let (i, f, l) = ("introduced", "fixed", "last_affected");
    for (events, inside, outside) in [
        (&[(i, "1.0.0"), (l, "1.0.0")][..], &["1.0.0"][..], &["1.0.1", "0.9.9"][..]),
        (&[(i, "0.10.0"), (f, "0.10.0")], &[], &["0.10.0", "0.10.1", "1.0.0"]),
        (&[(i, "0"), (f, "1.0.0"), (i, "1.0.0"), (f, "2.0.0")], &["0.5.0", "1.0.0", "1.5.0"], &["2.0.0"]),
        (&[(i, "0"), (l, "1.0.0"), (i, "1.0.0")], &["0.5.0", "1.0.0", "3.0.0"], &[]),
        (&[(i, "0.0"), (f, "1.0")], &["0.0.0-alpha.1", "0.9.9"], &["1.0.0"]),
        (&[(i, "0.65"), (l, "0.66")], &["0.65.0-rc.1", "0.65.0", "0.66.7"], &["0.64.9", "0.67.0-a"]),
        (&[(i, "1"), (l, "1")], &["1.0.0", "1.9.9", "1.9.2026123001"], &["0.9.9", "2.0.0", "2.0.0-0"]),
        (&[(i, "0"), (l, "0")], &["0.0.0-0", "0.0.1", "0.5.0", "0.12.2026123001"], &["1.0.0-0", "1.0.0"]),
        (&[(i, "0"), (l, "0.65")], &["0.65.2026123001"], &["0.66.0-0", "0.66.0"]),
        (&[(i, "0"), (f, "0")], &[], &["0.0.0", "0.1.0", "1.0.0"]),
        // The newer branch first.
        (&[(i, "1.0.0"), (f, "2.0.0"), (i, "0"), (f, "1.0.0")], &["0.5.0", "1.0.0", "1.5.0"], &["2.0.0"]),
        (&[(i, "1.0.0"), (f, "2.0.0"), (i, "0"), (l, "1.0.0")], &["0.5.0", "1.0.0", "1.5.0"], &["2.0.0"]),
        (&[(i, "0.10.0"), (f, "0.10.0"), (i, "0"), (f, "0.7.1")], &["0.5.0"], &["0.7.1", "0.10.0", "0.10.1"]),
    ] {
        inside.iter().for_each(|v| assert!(hit("a", events, v), "{events:?} {v}"));
        outside.iter().for_each(|v| assert!(!hit("a", events, v), "{events:?} {v}"));
    }
    for (entry, lock) in [("inflector", "Inflector"), ("serde-yaml", "serde_yaml"), ("ic_cdk", "ic-cdk")] {
        assert!(finds(&load(entry, &[(i, "0")]), "T-1", lock, "1.0.0"), "{entry} {lock}");
    }
    assert!(!finds(&load("serde-yaml", &[(i, "0")]), "T-1", "serdeyaml", "1.0.0"));
    // Names of Debian are exact, and "0" is a version there but for a beginning.
    assert!(same_name("crates.io", "A-b", "a_B") && !same_name("Debian:13", "A-b", "a_B"));
    let debian = |v: &str| {
        let entry = r#"{"id":"D-1","affected":[{"package":{"ecosystem":"Debian:13","name":"x"},"ranges":[{"type":"ECOSYSTEM","events":[{"introduced":"0~alpha"},{"fixed":"0"}]}]}]}"#;
        let a = parse_advisory(entry.as_bytes()).unwrap();
        says_at(&a, "Debian:13", "x", v)
    };
    assert_eq!((debian("0~rc1"), debian("0"), debian("0.1")), (Some(true), Some(false), Some(false)));
}

/// A copy among the project's own crates is compared by name and version, and
/// no name of an own crate ever refuses.
#[test]
fn a_crate_in_the_project_is_compared_and_never_refuses() {
    let lying = |name: &str, version: &str, source: Source| Component { source, ..krate(name, version) };
    for source in [Source::Own, Source::Path] {
        let r = run(&inv(vec![lying("fips204", "0.5.1", source.clone()), lying("evilcrate", "0.1.0", source.clone()), krate("itoa", "1.0.11")]), Policy::Deny);
        assert_eq!(ids(&r), ["MAL-2099-0004", "RUSTSEC-2026-0707"], "{source:?}");
        assert!(!r.refused && r.verdict == Verdict::Found && r.findings.iter().all(|f| f.basis == Basis::SameNameAndVersion && !f.refuses), "{r:?}");
        // One without a known name, or of an odd version, is as before.
        let r = run(&inv(vec![lying("app", "1.x", source.clone()), lying("fips204", "0.5.2", source.clone()), krate("itoa", "1.0.11")]), Policy::Deny);
        assert!(!r.refused && r.findings.is_empty(), "{r:?}");
        assert_eq!(r.not_compared.len(), if source == Source::Path { 2 } else { 0 });
    }
    // Names that no registry has.
    let lock = |name: &str, from: &str| cargo_lock(&format!("[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\n{from}"), &[], &Default::default());
    let registry = "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
    assert!(lock("-a", registry).is_err() && lock("a;b", registry).is_err() && lock("a b", registry).is_err() && lock("a_b-C9", registry).is_ok() && lock("żółw", "").is_ok());
}

/// An entry is a set of intervals; their order in it says nothing (OSV schema:
/// sorting is recommended, not required). Every order of intervals that lie
/// apart, touch, or are empty means the union of them.
#[test]
fn intervals_mean_the_same_in_every_order() {
    // (from, to, whether `to` is still affected), as positions of 1.0.0, 2.0.0 ...
    let sets: [&[(u32, u32, bool)]; 8] = [
        &[(1, 2, false), (2, 4, false), (5, 5, false)],
        &[(1, 2, false), (2, 2, false), (2, 3, false)],
        &[(1, 2, false), (2, 2, false)],
        &[(1, 2, true), (2, 4, false), (4, 4, true)],
        &[(1, 1, true), (3, 3, false), (5, 6, true)],
        &[(2, 2, false), (2, 2, false), (2, 3, true)],
        &[(1, 3, false), (3, 4, true), (6, 6, false)],
        &[(4, 4, false)],
    ];
    fn orders<T: Clone>(all: &[T]) -> Vec<Vec<T>> {
        if all.is_empty() {
            return vec![Vec::new()];
        }
        let without = |i: usize| all.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect::<Vec<T>>();
        (0..all.len()).flat_map(|i| orders(&without(i)).into_iter().map(move |mut o| { o.insert(0, all[i].clone()); o })).collect()
    }
    for set in sets {
        for order in orders(set) {
            let events: Vec<serde_json::Value> = order
                .iter()
                .flat_map(|(from, to, last)| [serde_json::json!({ "introduced": format!("{from}.0.0") }), serde_json::json!({ if *last { "last_affected" } else { "fixed" }: format!("{to}.0.0") })])
                .collect();
            let entry = serde_json::json!({ "id": "T-1", "affected": [{ "package": { "ecosystem": "crates.io", "name": "a" }, "ranges": [{ "type": "SEMVER", "events": events }] }] });
            let a = parse_advisory(entry.to_string().as_bytes()).unwrap();
            for (n, v) in (0..8).flat_map(|n| [(2 * n, format!("{n}.0.0")), (2 * n + 1, format!("{n}.5.0"))]) {
                let within = |&(from, to, last): &(u32, u32, bool)| n >= 2 * from && if last { n <= 2 * to } else { n < 2 * to };
                assert_eq!(says_at(&a, "crates.io", "a", &v), Some(set.iter().any(within)), "{v} in {entry}");
            }
        }
    }
    let said = |events: serde_json::Value, v: &str| {
        let entry = serde_json::json!({ "id": "T-1", "affected": [{ "package": { "ecosystem": "crates.io", "name": "a" }, "ranges": [{ "type": "SEMVER", "events": events }] }] });
        says_at(&parse_advisory(entry.to_string().as_bytes()).unwrap(), "crates.io", "a", v)
    };
    // An end written twice before a beginning: less is not concluded from it.
    let twice = serde_json::json!([{ "introduced": "0" }, { "fixed": "1.0.0" }, { "fixed": "1.0.0" }, { "introduced": "1.0.0" }]);
    assert_eq!(["0.5.0", "1.5.0"].map(|v| said(twice.clone(), v)), [Some(true), None]);
    // An end with nothing before it, then a beginning: two meanings, so no answer after it.
    let entry = r#"{"id":"T-1","affected":[{"package":{"ecosystem":"crates.io","name":"a"},"ranges":[{"type":"SEMVER","events":[{"last_affected":"1.0.0"},{"introduced":"1.0.0"}]}]}]}"#;
    let a = parse_advisory(entry.as_bytes()).unwrap();
    assert_eq!(["0.9.0", "1.0.0", "1.0.1"].map(|v| says_at(&a, "crates.io", "a", v)), [Some(false), Some(true), None]);
}

/// The end of a short bound is nobody's repair, and is not told as one.
#[test]
fn a_completed_bound_is_no_repaired_version() {
    let entry = r#"{"id":"T-1","affected":[{"package":{"ecosystem":"crates.io","name":"a"},"ranges":[{"type":"SEMVER","events":[{"introduced":"0"},{"last_affected":"0.65"}]}]}]}"#;
    let old = parse_advisory(entry.as_bytes()).unwrap();
    let events = &old.affected[0].ranges[0].events;
    assert_eq!(events[1], Event::Before("0.66.0-0".into()));
    let narrower = parse_advisory(entry.replace("0.65", "0.64").as_bytes()).unwrap();
    assert!(says_less(&old, &narrower) && !says_less(&narrower, &old) && !says_less(&old, &old));
}

/// Commits of a range with a limit, and words that are no commits.
#[test]
fn commits_and_limits() {
    let sha = |c: char| c.to_string().repeat(40);
    let says = |events: serde_json::Value, commit: char| {
        let d = copy("gitlimit");
        let entry = serde_json::json!({ "id": "OSV-2099-7", "affected": [{ "ranges": [{ "type": "GIT", "repo": "https://github.com/example/libfoo", "events": events }] }] });
        std::fs::write(d.join("GIT/OSV-2099-7.json"), entry.to_string()).unwrap();
        let r = check(&inv(vec![sub(commit, "https://github.com/example/libfoo")]), Ok(&Database::load(&d).unwrap()), Policy::Warn, 3, now(), &NoHistory);
        (ids(&r).contains(&"OSV-2099-7"), r.not_compared.first().map(|n| n.why))
    };
    let (i, l) = (serde_json::json!({ "introduced": sha('1') }), serde_json::json!({ "last_affected": sha('2') }));
    for limit in ["*".to_string(), sha('9')] {
        let events = serde_json::json!([i, l, { "limit": limit }]);
        assert_eq!([says(events.clone(), '1'), says(events.clone(), '2')], [(true, None), (true, None)], "{limit}");
        assert_eq!(says(events, '3'), (false, Some(Why::CommitHistoryNeeded)));
    }
    assert_eq!(says(serde_json::json!([i, { "fixed": "a\nb" }]), '1'), (false, Some(Why::CommitHistoryNeeded)));
    assert_eq!(says(serde_json::json!([{ "introduced": "A".repeat(40) }]), 'a'), (true, None));
}

/// One crate in thousands of versions is as many questions as the data have
/// places, and each version gets the answer that it gets alone.
#[test]
fn versions_at_one_place_get_one_answer() {
    let database = Database::load(&testdata().join("lettre")).unwrap();
    let mut versions: Vec<String> = (0..2000).flat_map(|n| [format!("0.11.23+{n}"), format!("0.11.24-a.{n}"), format!("0.{n}.7")]).collect();
    versions.extend(["0.11.23", "0.11.24", "0.11.26", "0.10.0", "0.0.0-0", "not a version"].map(str::to_string));
    let all = inv(versions.iter().map(|v| krate("lettre", v)).collect());
    let n = questions(&all, &database);
    assert!(n < 60, "{n} questions");
    let together = check(&all, Ok(&database), Policy::Deny, 3, database.fetched_unix, &NoHistory);
    let mut count = 0;
    for v in versions.iter().rev().take(200) {
        let alone = check(&inv(vec![krate("lettre", v)]), Ok(&database), Policy::Deny, 3, database.fetched_unix, &NoHistory);
        let same: Vec<_> = together.findings.iter().filter(|f| f.component.version.as_ref() == Some(v)).collect();
        assert!(same.iter().copied().eq(alone.findings.iter()), "{v}");
        count += same.len();
    }
    assert!(count > 0 && together.findings.len() > 20_000);
}
