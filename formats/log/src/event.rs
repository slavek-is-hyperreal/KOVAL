//! What the server can write down. Closed types: a field takes only what it is
//! for, and a stranger's words get in only through [`Foreign`], which masks
//! and cleans them.

use crate::mask::Masker;
use crate::record::{Head, Record};
use crate::Class;
use std::collections::BTreeMap;
use std::net::IpAddr;

/// A name the core knows: job, run, setting, permission, plugin id. Letters,
/// digits and `._:+-`, at most 80, and nothing shaped like a secret. It is not
/// a place for anything a stranger chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident(String);

impl Ident {
    pub fn new(s: &str) -> Option<Ident> {
        let ok = !s.is_empty()
            && s.len() <= 80
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:+-".contains(&b))
            && Masker::new().is_clean(s);
        ok.then(|| Ident(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The id the server gives a job or a run: a UUID in its usual lower-case
/// form, so that no other text fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uid(String);

impl Uid {
    pub fn parse(s: &str) -> Option<Uid> {
        let ok = s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
            });
        ok.then(|| Uid(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The id of a line: 32 hex digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineId(String);

impl LineId {
    pub fn parse(s: &str) -> Option<LineId> {
        (s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| LineId(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `sha384:` and 96 hex digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Digest(String);

impl Digest {
    pub fn of(bytes: &[u8]) -> Digest {
        Digest(crate::digest(bytes))
    }

    pub fn parse(s: &str) -> Option<Digest> {
        let hex = s.strip_prefix("sha384:")?;
        (hex.len() == 96 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| Digest(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! words {
    ($($name:ident { $($variant:ident => $word:literal),* })*) => {
        $(
            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            pub enum $name { $($variant),* }
            impl $name {
                pub const ALL: &'static [$name] = &[$($name::$variant),*];
                pub fn word(self) -> &'static str {
                    match self { $($name::$variant => $word),* }
                }
                pub fn of_word(s: &str) -> Option<$name> {
                    Self::ALL.iter().copied().find(|w| w.word() == s)
                }
            }
        )*
    };
}

words! {
    Severity { Info => "info", Warn => "warn", Error => "error" }
    Outcome { Ok => "ok", Refused => "refused", Failed => "failed" }
    Method { Get => "GET", Head => "HEAD", Post => "POST", Put => "PUT", Patch => "PATCH", Delete => "DELETE" }
    Why {
        NotSignedIn => "not_signed_in", WrongRole => "wrong_role", NoPermission => "no_permission",
        NotListed => "not_listed", BadRequest => "bad_request", Expired => "expired", Size => "size",
        Rate => "rate", Blocked => "blocked", Disabled => "disabled", Timeout => "timeout",
        Crash => "crash", NoFactor => "no_factor", WrongProof => "wrong_proof", WrongCode => "wrong_code", ByOwner => "by_owner", ByAdmin => "by_admin", FullLog => "full_log", Other => "other"
    }
    Limit { Time => "time", Memory => "memory", Size => "size", Count => "count", Rate => "rate" }
    Scope { Own => "own", All => "all", Global => "global" }
    Role { Read => "read", Build => "build", Admin => "admin" }
    Factor { Computer => "computer", Phone => "phone", Root => "root", ReleaseList => "release-list", None => "none" }
    Act {
        PluginAuthorize => "plugin.authorize", PluginRemove => "plugin.remove", PluginImport => "plugin.import",
        PluginStop => "plugin.stop", PolicyWrite => "policy.write", RightsGrant => "rights.grant",
        AdminLock => "admin.lock", AccountBlock => "account.block", NoticeLower => "notice.lower",
        FactorEnrol => "factor.enrol", KeyRevoke => "key.revoke", DataPurge => "data.purge"
    }
    Subject { Role => "role", Setting => "setting", Policy => "policy", Notice => "notice", Factor => "factor", Key => "key" }
    FileRole {
        Source => "source", Artifact => "artifact", Findings => "findings", Profile => "profile",
        Request => "request", Answer => "answer", BuildLog => "log", Other => "other"
    }
    // The actions of the permission table (WZORCE.md section 8). `Plugin`: an
    // address of a plugin was called; `what` is the id of its route.
    Action {
        SelfRead => "self.read", JobRead => "job.read", ArtifactRead => "artifact.read", JobPlan => "job.plan",
        JobCreate => "job.create", JobCancel => "job.cancel", GuardAllow => "guard.allow", PgoRead => "pgo.read", PgoWrite => "pgo.write",
        WebhookCreate => "webhook.create", WebhookRead => "webhook.read", WebhookDelete => "webhook.delete",
        AccountRead => "account.read", AccountBlock => "account.block", PluginRead => "plugin.read",
        PluginImport => "plugin.import", PluginStop => "plugin.stop", CachePurge => "cache.purge",
        PairCreate => "pair.create", PairRevoke => "pair.revoke", FactorRead => "factor.read",
        FactorRemove => "factor.remove", NoticeWrite => "notice.write", InviteWrite => "invite.write",
        AuditRead => "audit.read", PluginAuthorize => "plugin.authorize", PluginRemove => "plugin.remove",
        AdminLock => "admin.lock", NoticeLower => "notice.lower", FactorEnrol => "factor.enrol",
        PolicyWrite => "policy.write", RightsGrant => "rights.grant", KeyRevoke => "key.revoke",
        DataPurge => "data.purge", Plugin => "plugin.action"
    }
    ForeignKey {
        Says => "says", Project => "project", Ref => "ref", Account => "account", Publisher => "publisher",
        Server => "server", Path => "path", Params => "params", Sudo => "sudo"
    }
}

/// What a line needs from a disk with no room (PACZKA 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Without the line the thing does not happen; the kept-back room is not
    /// for it: new jobs, everything that gives rights.
    Gate,
    /// May use the kept-back room; refused when that is gone too: purging,
    /// blocking a plugin, dangerous acts that only protect.
    Reserve,
    /// Goes on even when nothing is left; the lost line is counted: signing
    /// in, reading, cancelling, disabling, the ordinary blocking.
    Always,
    /// Written after the fact: counted when lost, takes no kept-back room.
    After,
}

impl Act {
    pub fn need(self) -> Need {
        match self {
            Act::PluginStop | Act::AccountBlock => Need::Always,
            Act::PluginRemove | Act::DataPurge | Act::KeyRevoke | Act::AdminLock => Need::Reserve,
            _ => Need::Gate,
        }
    }
}

/// Strangers' words. The only way in is through the masker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Foreign(BTreeMap<String, String>);

impl Foreign {
    pub fn add(mut self, masker: &Masker, key: ForeignKey, text: &str) -> Foreign {
        self.0.insert(key.word().to_string(), masker.foreign(text));
        self
    }

    /// A whole output as one `Foreign` per line (`says`), at most `max`, and
    /// how many lines were left out.
    pub fn says(masker: &Masker, output: &str, max: usize) -> (Vec<Foreign>, u64) {
        let (lines, more) = masker.foreign_lines(output, max);
        (lines.into_iter().map(|l| Foreign(BTreeMap::from([("says".to_string(), l)]))).collect(), more)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum By {
    #[default]
    Core,
    Person(u64),
    Root,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: Ident,
    pub version: Ident,
    pub digest: Digest,
}

/// Who and what an event is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub by: By,
    pub run: Option<Uid>,
    pub job: Option<Uid>,
    pub plugin: Option<Plugin>,
    /// The install pass that asked, by its number: on lines that have no
    /// `grant` of their own.
    pub pass: Option<u64>,
    pub foreign: Foreign,
}

/// Small numbers in words, so that equal behaviour gives equal text.
fn size(n: u64) -> &'static str {
    match n {
        0 => "empty",
        1..=65_535 => "small size",
        65_536..=16_777_215 => "normal size",
        _ => "large size",
    }
}

fn duration(ms: u64) -> &'static str {
    match ms {
        0..=999 => "quickly",
        1_000..=59_999 => "in normal time",
        _ => "after a long time",
    }
}

/// Declares [`Event`] with, for each, its name, class and need.
macro_rules! events {
    ($($(#[$m:meta])* $variant:ident { $($field:ident: $ty:ty),* } => $name:literal, $class:ident, $need:ident;)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum Event {
            $($(#[$m])* $variant { $($field: $ty),* },)*
        }

        /// Every name this version writes.
        pub const NAMES: &[&str] = &[$($name),*];

        impl Event {
            fn kind(&self) -> (&'static str, Class, Need) {
                match self {
                    $(Event::$variant { .. } => ($name, Class::$class, Need::$need),)*
                }
            }
        }
    };
}

events! {
    PluginImport {} => "plugin.import", Ordinary, Gate;
    /// Consent to a plugin.
    PluginAuthorize {} => "plugin.authorize", Lasting, Gate;
    PluginDisable {} => "plugin.disable", Lasting, Always;
    PluginBlock {} => "plugin.block", Lasting, Reserve;
    PluginRemove {} => "plugin.remove", Lasting, Reserve;
    PublisherAdd {} => "publisher.add", Lasting, Gate;
    PublisherRevoke {} => "publisher.revoke", Lasting, Reserve;
    Start {} => "start", Ordinary, Gate;
    End { exit: i64, ms: u64, memory: u64, result: Outcome } => "end", Ordinary, After;
    PermissionUsed { permission: Ident } => "permission.used", Ordinary, After;
    FileIn { role: FileRole, bytes: u64, sha384: Digest } => "file.in", Ordinary, After;
    FileOut { role: FileRole, bytes: u64, sha384: Digest } => "file.out", Ordinary, After;
    Answer { bytes: u64, result: Outcome } => "answer", Ordinary, After;
    Refused { why: Why, permission: Option<Ident> } => "refused", Refused, After;
    SendAsked { method: Method, bytes: u64 } => "send.asked", Refused, Gate;
    SendDone { method: Method, bytes: u64, ms: u64 } => "send.done", Ordinary, After;
    SendRefused { method: Method, bytes: u64, why: Why } => "send.refused", Refused, After;
    LimitHit { limit: Limit } => "limit.hit", Ordinary, After;
    Says {} => "says", Ordinary, After;
    SignIn { factor: Factor } => "sign.in", Ordinary, Always;
    SignRefused { why: Why } => "sign.refused", Refused, Always;
    /// Callers without a valid identity: only a number.
    UnknownCallers { address: Option<IpAddr>, count: u64, minute: Minute } => "callers.unknown", Address, After;
    /// The address that belongs to another line.
    Address { of: LineId, address: IpAddr } => "address", Address, After;
    Access { action: Action, scope: Scope, allowed: bool, role: Option<Role>, what: Option<Ident> } => "access", Ordinary, After;
    Changed { kind: Subject, what: Ident } => "changed", Lasting, Gate;
    AccountBlock { target: u64 } => "account.block", Lasting, Always;
    JobCreated {} => "job.created", Ordinary, Gate;
    JobStarted {} => "job.started", Ordinary, After;
    JobEnded { result: Outcome, ms: u64, bytes: Option<u64> } => "job.ended", Ordinary, After;
    JobCancelled { why: Why } => "job.cancelled", Ordinary, Always;
    Fetch { bytes: Option<u64> } => "fetch", Ordinary, After;
    CacheHit { sha384: Option<Digest> } => "cache.hit", Ordinary, After;
    CacheStored { bytes: Option<u64>, sha384: Option<Digest> } => "cache.stored", Ordinary, After;
    CachePurged { count: u64, bytes: u64 } => "cache.purged", Ordinary, Reserve;
    Sign { key: Option<Ident>, sha384: Option<Digest> } => "sign", Lasting, Reserve;
    Download { bytes: Option<u64>, sha384: Option<Digest> } => "download", Ordinary, Always;
    Webhook { result: Outcome, bytes: u64 } => "webhook.sent", Ordinary, After;
    /// Forced to disk before the database commits.
    ActBegun { act: Act, factor: Factor, object: Option<Ident>, target: Option<u64>, count: Option<u64>, sha384: Option<Digest> } => "act.begun", Lasting, Gate;
    ActDone { act: Act, of: LineId } => "act.done", Lasting, Reserve;
    ActNotDone { act: Act, of: LineId } => "act.not_done", Lasting, Reserve;
    /// A program asked for a dangerous act; nothing has happened.
    ActAsked { act: Act } => "act.asked", Ordinary, Always;
    /// The server refused somebody a step of an act: no proof, a wrong one, a
    /// program that may not. `act`: `None` when no wish of theirs was named.
    ActDenied { act: Option<Act>, why: Why } => "act.denied", Refused, After;
    ActRefused { act: Act } => "act.refused", Lasting, Always;
    /// "I did not ask for this", and how many wishes of the program ended.
    ActDisowned { act: Act, count: u64 } => "act.disowned", Lasting, Always;
    ServerStart { version: Ident } => "server.start", Ordinary, Always;
    ServerStop { version: Ident } => "server.stop", Ordinary, Always;
    StillHere { heads: BTreeMap<String, Head> } => "still.here", Ordinary, After;
    StatusPolls { count: u64, minute: Minute } => "status.polls", Ordinary, After;
    /// "N more dropped" after a run's 200 lines.
    Dropped { count: u64 } => "says.dropped", Ordinary, After;
    RefusalsCounted { count: u64 } => "refusals.counted", Refused, After;
    LinesLost { count: u64 } => "lines.lost", Lasting, Reserve;
    Recovered { of_class: Class, file: Ident, bytes: u64 } => "recovered", Lasting, Reserve;
    Restored { last: u64 } => "restored", Lasting, Reserve;
    FileClosed { of_class: Class, file: Ident, first: u64, last: u64, last_digest: Digest } => "file.closed", Lasting, Reserve;
    FileDeleted { of_class: Class, file: Ident, first: u64, last: u64, last_digest: Digest } => "file.deleted", Lasting, Reserve;
    /// Codes, passes, invitations and requests are named by their number in the database, never by their words.
    CodeMade { grant: u64 } => "code.made", Ordinary, Gate;
    PassGiven { grant: u64 } => "pass.given", Ordinary, Gate;
    PassUsed { grant: u64 } => "pass.used", Ordinary, After;
    GrantWithdrawn { grant: u64 } => "code.withdrawn", Ordinary, Always;
    InvitationMade { grant: u64 } => "invitation.made", Lasting, Gate;
    InvitationWithdrawn { grant: u64 } => "invitation.withdrawn", Lasting, Always;
    PasswordWrong {} => "password.wrong", Refused, Always;
    RequestMade { grant: u64 } => "request.made", Ordinary, After;
    RequestClosed { grant: u64 } => "request.closed", Ordinary, Always;
    /// The word of the verdict; what was found stands in the job.
    GuardVerdict { verdict: Ident } => "guard.verdict", Ordinary, After;
    GuardAlert { alert: Ident } => "guard.alert", Ordinary, After;
    GuardAlertClosed { alert: Ident } => "guard.alert_closed", Ordinary, After;
    /// New data no longer say what was found here: the advisory.
    GuardTakenBack { advisory: Ident } => "guard.taken_back", Lasting, After;
    /// The server's own images hold something with a known vulnerability and a repair.
    GuardServerAlert { advisory: Ident } => "guard.server_alert", Lasting, After;
    /// An advisory was accepted for a time: the number of the exception.
    GuardAllowed { exception: Ident } => "guard.allowed", Lasting, Gate;
    GuardAllowEnded { exception: Ident } => "guard.allow_ended", Lasting, Always;
    BreakGlass {} => "break_glass.made", Lasting, Reserve;
    /// A one-time code for setting up a second factor, by its number in the database.
    FactorCode { grant: u64 } => "factor.code", Lasting, Reserve;
    /// Many wrong codes in the name of a person who has an open one.
    FactorCodeTried { grant: u64 } => "factor.code_tried", Lasting, Always;
    /// Somebody else typed a code that was made for another person.
    FactorCodeForeign { grant: u64 } => "factor.code_foreign", Lasting, Always;
    /// `what`: `first` or `further`; the first one of a person is what somebody
    /// with a stolen sign-in would need.
    FactorAdded { grant: u64, what: Ident } => "factor.added", Lasting, Gate;
    /// By its own person.
    FactorRemoved { grant: u64 } => "factor.removed", Lasting, Always;
    /// The phone code `grant`, after ten wrong ones.
    FactorOff { grant: u64 } => "factor.off", Lasting, Always;
    FactorDenied { why: Why } => "factor.denied", Refused, After;
    /// The administrator's part, with the computer `grant`; `what`: `full` or `read`.
    PartOpened { grant: u64, what: Ident } => "part.opened", Lasting, Gate;
    /// By root on the server.
    AccountUnblocked { target: u64 } => "account.unblocked", Lasting, Reserve;
    /// `gives`: the file gives more than the one in force before.
    RolesLoaded { sha384: Option<Digest>, gives: bool } => "roles.loaded", Lasting, Gate;
    RolesRefused {} => "roles.refused", Lasting, Always;
    KeyMade { key: Ident } => "key.made", Lasting, Gate;
    KeyRevoked { key: Ident } => "key.revoked", Lasting, Reserve;
}

/// A UTC minute, `2026-12-25T10:07Z`; made from a clock, not from text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Minute(pub i64);

impl Minute {
    pub fn of_millis(ms: i64) -> Minute {
        Minute(ms.div_euclid(60_000))
    }

    pub fn word(self) -> String {
        let t = crate::event::stamp(self.0.saturating_mul(60_000));
        format!("{}Z", &t[..16])
    }
}

/// UTC with milliseconds; text order is time order.
pub fn stamp(ms: i64) -> String {
    let t = jiff::Timestamp::from_millisecond(ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

impl Event {
    pub fn name(&self) -> &'static str {
        self.kind().0
    }

    pub fn class(&self) -> Class {
        match self {
            // A permission refused stands with the refusals.
            Event::Access { allowed: false, .. } => Class::Refused,
            _ => self.kind().1,
        }
    }

    pub fn need(&self) -> Need {
        match self {
            Event::ActBegun { act, .. } => act.need(),
            // Taking rights away is written down with the last room there is.
            Event::RolesLoaded { gives: false, .. } => Need::Always,
            _ => self.kind().2,
        }
    }

    pub fn severity(&self) -> Severity {
        use Event::*;
        match self {
            Refused { .. } | ActDenied { .. } | FactorDenied { .. } | FactorCodeTried { .. } | FactorCodeForeign { .. } | FactorOff { .. } | ActDisowned { .. } | SendRefused { .. } | SignRefused { .. } | LimitHit { .. } | RefusalsCounted { .. } | Recovered { .. } | Restored { .. } => {
                Severity::Warn
            }
            Access { allowed: false, .. } | PluginBlock {} => Severity::Warn,
            End { result: Outcome::Failed, .. } | LinesLost { .. } => Severity::Error,
            _ => Severity::Info,
        }
    }

    /// The core's own sentence: fixed words, rough sizes, no ids, nothing of a
    /// stranger.
    pub fn text(&self) -> String {
        use Event::*;
        let fixed = match self {
            PluginImport {} => "a plugin was imported",
            PluginAuthorize {} => "a plugin was authorized",
            PluginDisable {} => "a plugin was disabled",
            PluginBlock {} => "a plugin was blocked",
            PluginRemove {} => "a plugin was removed",
            PublisherAdd {} => "a publisher was added",
            PublisherRevoke {} => "a publisher was revoked",
            Start {} => "a plugin was started",
            End { ms, result, .. } => return format!("a plugin ended {}, {}", duration(*ms), result.word()),
            PermissionUsed { .. } => "a plugin used a permission",
            FileIn { bytes, .. } => return format!("a plugin was given a file, {}", size(*bytes)),
            FileOut { bytes, .. } => return format!("a plugin returned a file, {}", size(*bytes)),
            Answer { bytes, result } => return format!("a plugin answered, {}, {}", size(*bytes), result.word()),
            Refused { why, .. } => return format!("a plugin was refused: {}", why.word()),
            SendAsked { bytes, .. } => return format!("a plugin asked to send, {}", size(*bytes)),
            SendDone { bytes, ms, .. } => return format!("a request was sent {}, {}", duration(*ms), size(*bytes)),
            SendRefused { why, .. } => return format!("a request was not sent: {}", why.word()),
            LimitHit { limit } => return format!("a limit was hit: {}", limit.word()),
            Says {} => "a plugin's own words",
            SignIn { .. } => "a person signed in",
            SignRefused { why } => return format!("a sign-in was refused: {}", why.word()),
            UnknownCallers { .. } => "callers without a valid identity",
            Address { .. } => "the address of another line",
            Access { allowed, .. } => return format!("a permission was decided: {}", if *allowed { "yes" } else { "no" }),
            Changed { kind, .. } => return format!("a {} was changed", kind.word()),
            AccountBlock { .. } => "an account was blocked",
            JobCreated {} => "a job was created",
            JobStarted {} => "a job was started",
            JobEnded { result, ms, .. } => return format!("a job ended {}, {}", duration(*ms), result.word()),
            JobCancelled { why } => return format!("a job was cancelled: {}", why.word()),
            Fetch { .. } => "sources were fetched",
            CacheHit { .. } => "a result was found in the cache",
            CacheStored { .. } => "a result was stored in the cache",
            CachePurged { .. } => "the cache was purged",
            Sign { .. } => "a result was signed",
            Download { .. } => "a result was downloaded",
            Webhook { result, .. } => return format!("a webhook was sent: {}", result.word()),
            ActBegun { act, .. } => return format!("{} begins", act.word()),
            ActDone { act, .. } => return format!("{} was done", act.word()),
            ActNotDone { act, .. } => return format!("{} was not done", act.word()),
            ActAsked { act } => return format!("{} was asked for", act.word()),
            ActDenied { why, .. } => return format!("a step of a dangerous act was refused: {}", why.word()),
            ActRefused { act } => return format!("{} was refused by the person", act.word()),
            ActDisowned { act, .. } => return format!("{} was not asked for by the person", act.word()),
            ServerStart { .. } => "the server started",
            ServerStop { .. } => "the server stopped",
            StillHere { .. } => "the log is still here",
            StatusPolls { .. } => "status was asked for",
            Dropped { .. } => "more lines of a plugin were dropped",
            RefusalsCounted { .. } => "more refusals of one person, only counted",
            LinesLost { .. } => "lines were lost while the disk was full",
            Recovered { .. } => "half a line was set aside after a crash",
            Restored { .. } => "the server was restored from a backup",
            FileClosed { .. } => "a file of the log is finished",
            FileDeleted { .. } => "an old file of the log is deleted",
            CodeMade { .. } => "an install code was made",
            PassGiven { .. } => "an install pass was given for a code",
            PassUsed { .. } => "an install pass started a job",
            GrantWithdrawn { .. } => "an install code or pass was withdrawn",
            InvitationMade { .. } => "an invitation password was made",
            InvitationWithdrawn { .. } => "an invitation password was withdrawn",
            PasswordWrong {} => "a wrong invitation password",
            RequestMade { .. } => "a request for access was made",
            RequestClosed { .. } => "a request for access was closed",
            GuardVerdict { .. } => "the parts of a program were compared with known advisories",
            GuardAlert { .. } => "a built program has a known advisory",
            GuardAlertClosed { .. } => "an alert about a built program is over",
            GuardTakenBack { .. } => "the source took back an advisory about a part that is used here",
            GuardServerAlert { .. } => "what the server itself runs has a known vulnerability with a repair",
            GuardAllowed { .. } => "a known advisory was accepted for a time",
            GuardAllowEnded { .. } => "the acceptance of a known advisory was withdrawn",
            BreakGlass {} => "a break-glass token was made",
            FactorCode { .. } => "a code for a second factor was made",
            FactorCodeTried { .. } => "many wrong codes were typed for a second factor",
            FactorCodeForeign { .. } => "a code for a second factor was typed by somebody else",
            FactorAdded { what, .. } => return format!("a second factor was added: {}", what.as_str()),
            FactorRemoved { .. } => "a second factor was removed",
            FactorOff { .. } => "a phone code was switched off after ten wrong ones",
            PartOpened { what, .. } => return format!("the administrator's part was opened: {}", what.as_str()),
            FactorDenied { why } => return format!("a second factor was refused: {}", why.word()),
            AccountUnblocked { .. } => "root unblocked an account",
            RolesLoaded { .. } => "the role file was taken",
            RolesRefused {} => "the role file was not taken",
            KeyMade { .. } => "a signing key appeared",
            KeyRevoked { .. } => "a signing key was revoked",
        };
        fixed.to_string()
    }

    fn fill(&self, r: &mut Record) {
        use Event::*;
        let text = |i: &Ident| Some(i.0.clone());
        let dig = |d: &Digest| Some(d.0.clone());
        let word = |w: &str| Some(w.to_string());
        match self {
            PluginImport {} | PluginAuthorize {} | PluginDisable {} | PluginBlock {} | PluginRemove {} | PublisherAdd {} | PublisherRevoke {} => {}
            Start {} | Says {} | JobCreated {} | JobStarted {} => {}
            End { exit, ms, memory, result } => {
                (r.exit, r.ms, r.memory, r.result) = (Some(*exit), Some(*ms), Some(*memory), word(result.word()));
            }
            PermissionUsed { permission } => r.permission = text(permission),
            FileIn { role, bytes, sha384 } | FileOut { role, bytes, sha384 } => {
                (r.what, r.bytes, r.sha384) = (word(role.word()), Some(*bytes), dig(sha384));
            }
            Answer { bytes, result } | Webhook { result, bytes } => (r.bytes, r.result) = (Some(*bytes), word(result.word())),
            Refused { why, permission } => {
                (r.why, r.permission, r.result) = (word(why.word()), permission.as_ref().and_then(text), word("refused"));
            }
            SendAsked { method, bytes } => (r.method, r.bytes) = (word(method.word()), Some(*bytes)),
            SendDone { method, bytes, ms } => (r.method, r.bytes, r.ms) = (word(method.word()), Some(*bytes), Some(*ms)),
            SendRefused { method, bytes, why } => {
                (r.method, r.bytes, r.why, r.result) = (word(method.word()), Some(*bytes), word(why.word()), word("refused"));
            }
            LimitHit { limit } => r.limit = word(limit.word()),
            SignIn { factor } => (r.factor, r.result) = (word(factor.word()), word("ok")),
            SignRefused { why } => (r.why, r.result) = (word(why.word()), word("refused")),
            UnknownCallers { address, count, minute } => {
                (r.address, r.count, r.minute) = (address.map(|a| a.to_string()), Some(*count), Some(minute.word()));
            }
            Address { of, address } => (r.of, r.address) = (word(of.as_str()), Some(address.to_string())),
            Access { action, scope, allowed, role, what } => {
                (r.action, r.scope, r.allowed) = (word(action.word()), word(scope.word()), Some(*allowed));
                r.what = what.as_ref().and_then(text);
                r.role = role.map(|x| x.word().to_string());
                r.result = word(if *allowed { "ok" } else { "refused" });
            }
            Changed { kind, what } => (r.what, r.action) = (text(what), word(kind.word())),
            AccountBlock { target } | AccountUnblocked { target } => r.target = Some(*target),
            JobEnded { result, ms, bytes } => (r.result, r.ms, r.bytes) = (word(result.word()), Some(*ms), *bytes),
            JobCancelled { why } => r.why = word(why.word()),
            Fetch { bytes } => r.bytes = *bytes,
            CacheHit { sha384 } => r.sha384 = sha384.as_ref().and_then(dig),
            CacheStored { bytes, sha384 } | Download { bytes, sha384 } => (r.bytes, r.sha384) = (*bytes, sha384.as_ref().and_then(dig)),
            CachePurged { count, bytes } => (r.count, r.bytes) = (Some(*count), Some(*bytes)),
            Sign { key, sha384 } => (r.key, r.sha384) = (key.as_ref().and_then(text), sha384.as_ref().and_then(dig)),
            FactorAdded { grant, what } | PartOpened { grant, what } => (r.grant, r.what) = (Some(*grant), text(what)),
            FactorDenied { why } => (r.why, r.result) = (word(why.word()), word("refused")),
            FactorRemoved { grant } | FactorOff { grant } | FactorCode { grant } | FactorCodeTried { grant } | FactorCodeForeign { grant } | CodeMade { grant } | PassGiven { grant } | PassUsed { grant } | GrantWithdrawn { grant } => r.grant = Some(*grant),
            InvitationMade { grant } | InvitationWithdrawn { grant } | RequestMade { grant } | RequestClosed { grant } => r.grant = Some(*grant),
            GuardVerdict { verdict: what } | GuardAlert { alert: what } | GuardAlertClosed { alert: what } | GuardTakenBack { advisory: what } | GuardServerAlert { advisory: what } => r.what = text(what),
            GuardAllowed { exception } | GuardAllowEnded { exception } => r.what = text(exception),
            PasswordWrong {} | BreakGlass {} | RolesRefused {} => {}
            RolesLoaded { sha384, .. } => r.sha384 = sha384.as_ref().and_then(dig),
            KeyMade { key } | KeyRevoked { key } => r.key = text(key),
            ActBegun { act, factor, object, target, count, sha384 } => {
                (r.act, r.factor, r.target, r.count) = (word(act.word()), word(factor.word()), *target, *count);
                (r.what, r.sha384) = (object.as_ref().and_then(text), sha384.as_ref().and_then(dig));
            }
            ActDone { act, of } | ActNotDone { act, of } => (r.act, r.of) = (word(act.word()), word(of.as_str())),
            ActDenied { act, why } => (r.act, r.why, r.result) = (act.and_then(|a| word(a.word())), word(why.word()), word("refused")),
            ActAsked { act } | ActRefused { act } => r.act = word(act.word()),
            ActDisowned { act, count } => (r.act, r.count) = (word(act.word()), Some(*count)),
            ServerStart { version } | ServerStop { version } => r.version = text(version),
            StillHere { heads } => r.heads = Some(heads.clone()),
            StatusPolls { count, minute } => (r.count, r.minute) = (Some(*count), Some(minute.word())),
            Dropped { count } | RefusalsCounted { count } | LinesLost { count } => r.count = Some(*count),
            Recovered { of_class, file, bytes } => {
                (r.of_class, r.file, r.bytes) = (word(of_class.name()), text(file), Some(*bytes));
            }
            Restored { last } => r.last = Some(*last),
            FileClosed { of_class, file, first, last, last_digest } | FileDeleted { of_class, file, first, last, last_digest } => {
                (r.of_class, r.file) = (word(of_class.name()), text(file));
                (r.first, r.last, r.last_digest) = (Some(*first), Some(*last), dig(last_digest));
            }
        }
    }
}

/// Where a line stands: the writer's part.
pub struct Place<'a> {
    pub seq: u64,
    pub id: &'a str,
    pub millis: i64,
    pub prev: &'a str,
    /// 128 random bits, hex; written beside an address.
    pub nonce: &'a str,
}

/// The line, without its end. Never longer than [`crate::MAX_LINE`]: a
/// stranger's words are dropped before that.
pub fn encode(masker: &Masker, entry: &Entry, event: &Event, at: &Place) -> String {
    let mut r = Record {
        v: 1,
        class: event.class().name().to_string(),
        seq: at.seq,
        id: at.id.to_string(),
        time: stamp(at.millis),
        severity: event.severity().word().to_string(),
        event: event.name().to_string(),
        text: event.text(),
        prev: at.prev.to_string(),
        ..Record::default()
    };
    match entry.by {
        By::Core => r.by = Some("core".into()),
        By::Root => r.by = Some("root".into()),
        By::Person(n) => (r.by, r.person) = (Some("person".into()), Some(n)),
    }
    r.run = entry.run.as_ref().map(|i| i.0.clone());
    r.job = entry.job.as_ref().map(|i| i.0.clone());
    r.grant = entry.pass;
    if let Some(p) = &entry.plugin {
        (r.plugin, r.version, r.digest) = (Some(p.id.0.clone()), Some(p.version.0.clone()), Some(p.digest.0.clone()));
    }
    if !entry.foreign.is_empty() {
        r.foreign = Some(entry.foreign.0.clone());
    }
    event.fill(&mut r);
    if r.address.is_some() {
        r.nonce = Some(at.nonce.to_string());
    }
    // The last guard over what is not from a closed list. Never over the
    // whole line: a weak secret such as a field's name would spoil the form.
    let words = r.foreign.iter_mut().flat_map(|f| f.values_mut());
    for s in [&mut r.plugin, &mut r.version, &mut r.permission, &mut r.what].into_iter().flatten().chain(words) {
        *s = masker.line(s);
    }
    let line = serde_json::to_string(&r).expect("strings and numbers");
    if line.len() <= crate::MAX_LINE {
        return line;
    }
    r.foreign = None;
    serde_json::to_string(&r).expect("strings and numbers")
}
