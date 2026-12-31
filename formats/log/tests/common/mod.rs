//! A small writer in memory, for the tests of the check and of reading.
#![allow(dead_code)]

use koval_log::event::*;
use koval_log::mask::Masker;
use koval_log::record::Head;
use koval_log::{first_prev, Class};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;

pub fn id(s: &str) -> Ident {
    Ident::new(s).unwrap()
}

/// A job's or run's id made from a short name.
pub fn uid(n: &str) -> Uid {
    let h = koval_log::digest(n.as_bytes())[7..].to_string();
    Uid::parse(&format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])).unwrap()
}

pub fn line_id() -> LineId {
    LineId::parse("0123456789abcdef0123456789abcdef").unwrap()
}

pub fn dg(s: &str) -> Digest {
    Digest::of(s.as_bytes())
}

/// One of every kind. A new variant must come here: the test compares names.
pub fn samples() -> Vec<Event> {
    use Event::*;
    let ip: IpAddr = "192.0.2.7".parse().unwrap();
    let heads = BTreeMap::from([("lasting".to_string(), Head { seq: 3, digest: koval_log::digest(b"x") })]);
    vec![
        PluginImport {},
        PluginAuthorize {},
        PluginDisable {},
        PluginBlock {},
        PluginRemove {},
        PublisherAdd {},
        PublisherRevoke {},
        Start {},
        End { exit: -9, ms: 61_000, memory: 1 << 30, result: Outcome::Failed },
        PermissionUsed { permission: id("findings.write") },
        FileIn { role: FileRole::Source, bytes: 1, sha384: dg("in") },
        FileOut { role: FileRole::Findings, bytes: 18_233, sha384: dg("out") },
        Answer { bytes: 0, result: Outcome::Ok },
        Refused { why: Why::NoPermission, permission: Some(id("send")) },
        SendAsked { method: Method::Post, bytes: 10 },
        SendDone { method: Method::Get, bytes: 10, ms: 5 },
        SendRefused { method: Method::Put, bytes: 10, why: Why::NotListed },
        LimitHit { limit: Limit::Memory },
        Says {},
        SignIn { factor: Factor::Phone },
        SignRefused { why: Why::Expired },
        UnknownCallers { address: Some(ip), count: 100_000, minute: Minute(29_000_000) },
        Address { of: line_id(), address: ip },
        Access { action: Action::JobRead, scope: Scope::All, allowed: true, role: Some(Role::Admin), what: None },
        Access { action: Action::Plugin, scope: Scope::Own, allowed: false, role: None, what: Some(id("doctor:fix")) },
        Changed { kind: Subject::Setting, what: id("smtp.password") },
        AccountBlock { target: 4 },
        JobCreated {},
        JobStarted {},
        JobEnded { result: Outcome::Ok, ms: 100, bytes: Some(4096) },
        JobCancelled { why: Why::ByOwner },
        Fetch { bytes: None },
        CacheHit { sha384: Some(dg("c")) },
        CacheStored { bytes: Some(7), sha384: None },
        CachePurged { count: 3, bytes: 7 },
        Sign { key: Some(id("key-1")), sha384: Some(dg("s")) },
        Download { bytes: Some(7), sha384: None },
        Webhook { result: Outcome::Ok, bytes: 300 },
        ActBegun { act: Act::DataPurge, factor: Factor::Computer, object: None, target: Some(2), count: Some(40), sha384: Some(dg("list")) },
        ActDone { act: Act::DataPurge, of: line_id() },
        ActNotDone { act: Act::KeyRevoke, of: line_id() },
        ActAsked { act: Act::RightsGrant },
        ActDenied { act: Some(Act::RightsGrant), why: Why::WrongProof },
        ActRefused { act: Act::DataPurge },
        ActDisowned { act: Act::AdminLock, count: 3 },
        ServerStart { version: id("0.1.0") },
        ServerStop { version: id("0.1.0") },
        StillHere { heads },
        StatusPolls { count: 30, minute: Minute(29_000_000) },
        Dropped { count: 9 },
        RefusalsCounted { count: 12 },
        LinesLost { count: 4 },
        Recovered { of_class: Class::Ordinary, file: id("ordinary-1.torn"), bytes: 17 },
        Restored { last: 40 },
        CodeMade { grant: 1 },
        PassGiven { grant: 1 },
        PassUsed { grant: 1 },
        GrantWithdrawn { grant: 1 },
        InvitationMade { grant: 2 },
        InvitationWithdrawn { grant: 2 },
        PasswordWrong {},
        RequestMade { grant: 3 },
        RequestClosed { grant: 3 },
        GuardVerdict { verdict: id("found") },
        GuardAlert { alert: id("GA-0123abcd") },
        GuardAlertClosed { alert: id("GA-0123abcd") },
        GuardTakenBack { advisory: id("RUSTSEC-2026-0707") },
        GuardServerAlert { advisory: id("CVE-2026-0001") },
        GuardAllowed { exception: id("7") },
        GuardAllowEnded { exception: id("7") },
        BreakGlass {},
        FactorCode { grant: 4 },
        FactorCodeTried { grant: 4 },
        FactorCodeForeign { grant: 4 },
        FactorAdded { grant: 5, what: id("first") },
        FactorDenied { why: Why::WrongCode },
        FactorRemoved { grant: 5 },
        FactorOff { grant: 5 },
        PartOpened { grant: 5, what: id("read") },
        AccountUnblocked { target: 9 },
        RolesLoaded { sha384: Some(dg("roles")), gives: true },
        RolesRefused {},
        KeyMade { key: id("key-2") },
        KeyRevoked { key: id("key-2") },
        FileClosed { of_class: Class::Ordinary, file: id("o.jsonl"), first: 1, last: 4, last_digest: dg("l") },
        FileDeleted { of_class: Class::Refused, file: id("r.jsonl"), first: 1, last: 4, last_digest: dg("l") },
    ]
}

pub fn entry() -> Entry {
    let m = Masker::new();
    Entry {
        by: By::Person(7),
        run: Some(uid("run-1")),
        job: Some(uid("job-1")),
        pass: None,
        plugin: Some(Plugin { id: id("doctor"), version: id("0.1.0"), digest: dg("plugin") }),
        foreign: Foreign::default().add(&m, ForeignKey::Project, "acme/tool").add(&m, ForeignKey::Ref, "main"),
    }
}

/// Lines per class, chained.
#[derive(Default, Clone)]
pub struct Log {
    pub lines: [Vec<String>; 4],
    millis: i64,
}

impl Log {
    pub fn head(&self, c: Class) -> Head {
        let l = &self.lines[c.index()];
        Head { seq: l.len() as u64, digest: l.last().map_or_else(first_prev, |l| koval_log::digest(l.as_bytes())) }
    }

    pub fn add(&mut self, entry: &Entry, event: &Event) -> String {
        let head = self.head(event.class());
        self.millis += 1000;
        let random = format!("{:032x}", self.millis);
        let at = Place { seq: head.seq + 1, id: &random, millis: 1_800_000_000_000 + self.millis, prev: &head.digest, nonce: &random };
        let line = encode(&Masker::new(), entry, event, &at);
        self.lines[event.class().index()].push(line.clone());
        line
    }
}

/// A fresh folder under the target directory.
pub fn folder(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!("koval-log-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

pub fn write(dir: &std::path::Path, files: &[(String, Vec<String>)]) {
    for e in std::fs::read_dir(dir).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    for (name, lines) in files {
        std::fs::write(dir.join(name), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    }
}
