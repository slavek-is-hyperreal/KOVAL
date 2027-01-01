//! What KOVAL Guard says: known vulnerabilities in the parts of a program
//! (docs/guard.md). One form for the job, the plan, the signed statement, the
//! command line and the panel. The words are text and not closed types, so
//! that an older client can show what a newer server says.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const GUARD_SCHEMA: u32 = 1;

fn none<T>(v: &Option<T>) -> bool {
    v.is_none()
}

/// The verdict on one build. It never says that something is safe.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardReport {
    pub schema: u32,
    /// `off`, `warn` or `deny`: the strictest of the administrator's floor, the
    /// request and the project.
    pub policy: String,
    /// `refused`, `found`, `allowed`, `none_known`, `none_known_partial`,
    /// `nothing_identified` or `not_checked`.
    pub verdict: String,
    pub refused: bool,
    /// `KV-G0001` (what is in the program) or `KV-G0002` (it could not be
    /// checked), when refused.
    #[serde(default, skip_serializing_if = "none")]
    pub code: Option<String>,
    pub reasons: Vec<String>,
    pub database: GuardDatabase,
    /// Parts compared completely.
    pub compared: usize,
    pub not_compared_count: usize,
    /// The first of them.
    pub not_compared: Vec<GuardPart>,
    pub findings_count: usize,
    /// The worst first; of a very long list only its start.
    pub findings: Vec<GuardFinding>,
    /// Lists of parts that could not be read.
    pub problems: Vec<String>,
    /// What this version does not look at.
    pub not_examined: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardDatabase {
    /// `ok`, `missing` or `damaged`.
    pub state: String,
    /// Older than `max_age_days`, or a source that has not changed for weeks.
    pub stale: bool,
    /// When the copy was last compared with its source.
    pub fetched_at: Option<String>,
    pub age_days: Option<i64>,
    pub max_age_days: u32,
    /// The last change of its newest entry.
    #[serde(default)]
    pub newest_at: Option<String>,
    /// Source to number of entries.
    pub entries: BTreeMap<String, usize>,
    /// Sources that builds are not compared with; Debian's are for `server`.
    #[serde(default)]
    pub held: BTreeMap<String, usize>,
    /// Entries that could not be read, and the first of them.
    pub unreadable: usize,
    #[serde(default)]
    pub unreadable_entries: Vec<String>,
    pub incomplete: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardPart {
    pub component: String,
    pub version: Option<String>,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardFinding {
    pub component: String,
    pub version: Option<String>,
    pub id: String,
    /// Its other names.
    pub aliases: Vec<String>,
    /// `malicious`, `vulnerability` or `notice` (such as "unmaintained").
    pub kind: String,
    /// `critical`, `high`, `medium`, `low` or `unrated`.
    pub severity: String,
    /// The advisory's own words, cleaned.
    pub summary: String,
    /// The first versions this advisory does not speak of.
    pub fixed: Vec<String>,
    /// The lowest repaired version of which the data say nothing bad: it ends every
    /// finding of this part. Without it there may still be a version in `fixed`
    /// that ends this one alone. Of a Debian package it is the version that ends
    /// every finding that has an end.
    pub update_to: Option<String>,
    /// Only the name and version agree (a git dependency, or a crate that lies in
    /// the project).
    pub possible: bool,
    pub refuses: bool,
    /// Only the tests of the project use this part (a dev-dependency): it does
    /// not get into the program, and does not refuse unless it is malicious.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tests_only: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub allowed: Option<GuardAllowed>,
    pub url: String,
}

/// The exception that covers a finding.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardAllowed {
    pub until: String,
    pub reason: String,
    pub by_admin: bool,
}

/// A verdict in a list of builds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardSummary {
    pub verdict: String,
    /// Open findings, notices included.
    pub found: usize,
    pub allowed: usize,
    /// Parts that were not identified or compared.
    pub unknown: usize,
    /// The data were old.
    pub stale: bool,
}

/// `guard` of `POST /build` and `POST /plan`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardRequest {
    /// `off`, `warn` or `deny`; it can only be stricter than the server's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<GuardAllow>,
}

/// One advisory for one version of one part, for a time.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardAllow {
    /// Any of its names.
    pub advisory: String,
    pub component: String,
    pub version: String,
    /// 10 to 200 characters.
    pub reason: String,
    /// The last day, `YYYY-MM-DD`, at most 90 days ahead.
    pub until: String,
}

/// The program: one project, and what of it is built.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GuardProgram {
    pub project: String,
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub binary: Option<String>,
}

/// `POST /guard/exceptions`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardExceptionRequest {
    #[serde(flatten)]
    pub program: GuardProgram,
    pub advisory: String,
    pub component: String,
    pub version: String,
    pub reason: String,
    pub until: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardException {
    pub id: i64,
    #[serde(flatten)]
    pub program: GuardProgram,
    pub advisory: String,
    pub component: String,
    pub version: String,
    pub reason: String,
    pub until: String,
    pub made_at: String,
    /// Given by an administrator: it holds for everybody who builds this
    /// program, and also when the server's own policy is `deny`.
    pub by_admin: bool,
    /// `false`: its last day is over, or it ended before (`ended_why`).
    pub active: bool,
    /// `right_lost`, `account_blocked`, `provider_changed` or `token_over`: it
    /// ended with the right of the person who gave it. Shown for 30 days.
    #[serde(default, skip_serializing_if = "none")]
    pub ended_why: Option<String>,
    /// Only in the list of everybody's: the number and name of the account.
    #[serde(default, skip_serializing_if = "none")]
    pub given_by: Option<String>,
}

/// `GET /guard/status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardStatus {
    pub schema: u32,
    /// The administrator's floor.
    pub policy: String,
    pub database: GuardDatabase,
    /// How the last run of the updater ended; `None`: it left no word.
    pub last_update: Option<GuardUpdate>,
    /// Since when the stored builds are compared with the present data.
    pub builds_compared_at: Option<String>,
    /// Finished builds of the caller without a list of parts: from before Guard, or
    /// old and replaced by newer ones.
    pub builds_without_list: usize,
    /// Open alerts of the caller.
    pub open_alerts: usize,
    /// Only for those who may read the builds of others: what was found here in
    /// the last 30 days or before, and new data no longer say of the same part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<GuardTakenBack>,
    /// Only for those who may read the builds of others; `None` until the first look.
    #[serde(default, skip_serializing_if = "none")]
    pub server: Option<GuardServer>,
}

/// What the server itself runs: its build images, the kernel of the VMs,
/// Firecracker, Rust.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardServer {
    pub checked_at: String,
    pub database: GuardDatabase,
    pub things: Vec<GuardServerThing>,
    /// Packages compared.
    pub compared: usize,
    /// Packages about which the data could say nothing.
    #[serde(default)]
    pub not_compared_count: usize,
    pub findings_count: usize,
    /// Those for which a repair exists; at most 200.
    pub findings: Vec<GuardServerFinding>,
    /// Known, and Debian has not repaired them: a new image changes nothing.
    pub without_repair: usize,
}

impl GuardServer {
    /// Whether all of it was compared with data that could be read. Only then
    /// "no finding" says that nothing is known.
    pub fn complete(&self) -> bool {
        let data = self.database.state == "ok" && self.database.incomplete.is_empty();
        data && self.compared > 0 && self.not_compared_count == 0 && self.things.iter().all(|t| t.problem.is_none())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardServerThing {
    /// `image_c`, `image_rust`, `block_<name>`, `rust`, `kernel` or `firecracker`.
    pub what: String,
    pub file: String,
    pub version: Option<String>,
    /// Packages in an image.
    pub parts: usize,
    /// `false`: only its version is told, the data here do not speak of it.
    pub compared: bool,
    /// Why an image could not be read.
    #[serde(default, skip_serializing_if = "none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardServerFinding {
    #[serde(flatten)]
    pub finding: GuardFinding,
    /// The images that have the part.
    pub places: Vec<String>,
    pub since: String,
}

/// The body of the webhook `guard.server_alert`, for administrators.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardServerEvent {
    pub schema: u32,
    /// `guard.server_alert`
    pub event: String,
    pub sent_at: String,
    /// The number of new ones; `findings` holds at most 50.
    pub count: usize,
    pub findings: Vec<GuardServerFinding>,
}

/// A finding that new data took back: the advisory was corrected, or somebody
/// rewrote it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardTakenBack {
    pub id: String,
    pub component: String,
    pub version: Option<String>,
    pub severity: String,
    pub url: String,
    /// When it was noticed.
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardUpdate {
    pub tried_at: String,
    pub ok: bool,
    pub problems: Vec<String>,
    /// Source to entries that it lists as changed and does not give out yet.
    #[serde(default)]
    pub waiting: BTreeMap<String, usize>,
    /// Source to entries that came to say less within the last 30 days, and
    /// were taken. More than 3 percent are not.
    #[serde(default)]
    pub less: BTreeMap<String, usize>,
}

/// One advisory in one program that was built here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardAlert {
    /// `GA-` and 8 hex digits; stays the same for this program and advisory.
    pub id: String,
    /// `open` or `closed`.
    pub state: String,
    #[serde(flatten)]
    pub program: GuardProgram,
    pub finding: GuardFinding,
    pub opened_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
    /// `rebuilt`, `allowed` or `advisory_changed`.
    #[serde(default)]
    pub closed_why: Option<String>,
    /// The newest build for each machine and target that has the part.
    pub builds: Vec<GuardBuild>,
    /// Only in the list of everybody's: the number and name of the account.
    #[serde(default, skip_serializing_if = "none")]
    pub owner: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardBuild {
    pub job: String,
    pub git_ref: String,
    pub commit: Option<String>,
    pub target: Option<String>,
    /// The machine it was built for: the start of its profile's digest.
    pub machine: String,
    pub finished_at: Option<String>,
}

/// The body of the webhook `guard.taken_back`, for administrators.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardTakenBackEvent {
    pub schema: u32,
    /// `guard.taken_back`
    pub event: String,
    pub sent_at: String,
    /// The number of them; `findings` holds at most 50.
    pub count: usize,
    pub findings: Vec<GuardTakenBack>,
}

/// The body of the webhook `guard.alert`: every alert that one comparison
/// opened for one person.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuardAlertEvent {
    pub schema: u32,
    /// `guard.alert`
    pub event: String,
    pub sent_at: String,
    /// The number of new alerts; `alerts` holds at most 50 of them.
    pub count: usize,
    pub alerts: Vec<GuardAlert>,
}
