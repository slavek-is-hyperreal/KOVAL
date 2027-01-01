//! `koval guard`: known vulnerabilities in what is built, and what KOVAL says
//! about them. The server decides; here its words are shown (docs/guard.md).
//! Advisory texts and the names of parts are strangers' words.

use crate::render::{table, Output, Painter};
use clap::{Args, Subcommand};
use koval_client::client::GuardParts;
use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang::plain::shell_word;
use koval_client::text::one_line;
use koval_client::{text, tr, word, ApiClient};
use schema::guard::{GuardAlert, GuardDatabase, GuardException, GuardExceptionRequest, GuardFinding, GuardProgram, GuardReport, GuardServer, GuardStatus, GuardSummary};

#[derive(Args, Debug)]
pub struct GuardArgs {
    #[command(subcommand)]
    pub command: GuardSubcommands,
}

#[derive(Subcommand, Debug)]
pub enum GuardSubcommands {
    /// The advisories on the server: how old they are, how the last update ended, and the policy
    Status,
    /// Compare a project with the known advisories without building it. Exit 5 when the policy would refuse the build
    Check(Box<crate::RequestArgs>),
    /// Known advisories in programs that were already built
    Alerts {
        /// Alerts of every user (administrators only)
        #[arg(long)]
        all: bool,
        /// Also those that are over
        #[arg(long)]
        closed: bool,
    },
    /// Every part of a build that Guard found, with where it comes from; what is known about them stands in `koval job status`
    Parts {
        job_id: String,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
    /// Accept one advisory for one version of one package in one program, until a day at most 90 days ahead. Needs the right guard.allow
    Allow {
        /// The project's https address
        project: String,
        /// The advisory, by any of its names, such as RUSTSEC-2026-0707
        #[arg(long, value_name = "ID")]
        advisory: String,
        /// The part it is about, with its version, such as fips204@0.5.1
        #[arg(long, value_name = "NAME@VERSION")]
        part: String,
        /// The last day it is accepted, YYYY-MM-DD
        #[arg(long, value_name = "DATE")]
        until: String,
        /// Why (10 to 200 characters); kept with every build
        #[arg(long, value_name = "TEXT")]
        reason: String,
        /// Only for builds of this package (as in `koval build --package`)
        #[arg(long)]
        package: Option<String>,
        /// Only for builds of this binary (as in `koval build --binary`)
        #[arg(long)]
        binary: Option<String>,
        /// For everybody who builds this program (needs the right guard.allow:all, as administrators have; the only way when the server's policy is "deny")
        #[arg(long)]
        all: bool,
    },
    /// What is accepted now, with reasons and last days
    Allowed {
        /// Exceptions of every user (administrators only)
        #[arg(long)]
        all: bool,
    },
    /// End an exception now, by its number
    Disallow {
        id: i64,
        /// Also one of somebody else (administrators only)
        #[arg(long)]
        all: bool,
    },
}

/// What a `koval guard` command answers.
#[derive(Debug, Clone)]
pub enum Said {
    Status(Box<GuardStatus>),
    Check { project: String, git_ref: String, commit: String, report: Box<GuardReport> },
    Alerts(Vec<GuardAlert>),
    Parts(Box<GuardParts>),
    Allowed(GuardException),
    Exceptions(Vec<GuardException>),
    Ended(i64),
}

pub fn run(api: ApiClient, command: GuardSubcommands) -> Result<Said, KovalError> {
    Ok(match command {
        GuardSubcommands::Status => Said::Status(Box::new(api.guard_status()?)),
        GuardSubcommands::Check(args) => {
            let hardware = args.profile.as_deref().map(crate::read_profile).transpose()?.unwrap_or_default();
            let recipe = args.recipe.as_deref().map(crate::read_recipe).transpose()?;
            let mut asked = args.into_request(hardware);
            asked.options.recipe = recipe;
            let plan = api.plan(&asked).map_err(crate::ref_hint)?;
            if !crate::recipe_taken(asked.options.recipe.as_deref(), plan.recipe.as_ref()) {
                return Err(KovalError::new(ErrorCode::BadResponse, text!("the server did not take the recipe: its plan is made without it")));
            }
            let report = plan.guard.ok_or_else(|| KovalError::new(ErrorCode::BadResponse, text!("the server says nothing about advisories; it is older than KOVAL Guard")))?;
            Said::Check { project: plan.project, git_ref: plan.git_ref, commit: plan.commit, report: Box::new(report) }
        }
        GuardSubcommands::Alerts { all, closed } => Said::Alerts(api.of_everybody(all).guard_alerts(closed)?),
        GuardSubcommands::Parts { job_id, all } => Said::Parts(Box::new(api.of_everybody(all).guard_parts(&job_id)?)),
        GuardSubcommands::Allow { project, advisory, part, until, reason, package, binary, all } => {
            let (component, version) = part.rsplit_once('@').filter(|(n, v)| !n.is_empty() && !v.is_empty()).ok_or_else(|| {
                KovalError::new(ErrorCode::UsageGeneric, text!("--part needs a name and a version, such as fips204@0.5.1"))
            })?;
            let asked = GuardExceptionRequest { program: GuardProgram { project, package, binary }, advisory, component: component.into(), version: version.into(), reason, until };
            Said::Allowed(api.of_everybody(all).guard_allow(&asked)?)
        }
        GuardSubcommands::Allowed { all } => Said::Exceptions(api.of_everybody(all).guard_exceptions()?),
        GuardSubcommands::Disallow { id, all } => {
            api.of_everybody(all).guard_disallow(id)?;
            Said::Ended(id)
        }
    })
}

impl Said {
    pub fn kind(&self) -> &'static str {
        match self {
            Said::Status(_) => "guard_status",
            Said::Check { .. } => "guard_check",
            Said::Alerts(_) => "guard_alerts",
            Said::Parts(_) => "guard_parts",
            Said::Allowed(_) => "guard_exception",
            Said::Exceptions(_) => "guard_exceptions",
            Said::Ended(_) => "guard_exception_ended",
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Said::Status(s) => json!(s),
            Said::Check { project, git_ref, commit, report } => json!({ "project": project, "git_ref": git_ref, "commit": commit, "guard": report }),
            Said::Alerts(v) => json!({ "count": v.len(), "alerts": v }),
            Said::Parts(x) => json!(x),
            Said::Allowed(e) => json!(e),
            Said::Exceptions(v) => json!({ "count": v.len(), "exceptions": v }),
            Said::Ended(id) => json!({ "id": id }),
        }
    }

    /// 5 when the policy refuses.
    pub fn exit_code(&self) -> i32 {
        match self {
            Said::Check { report, .. } if report.refused => koval_client::ExitCode::Policy.code(),
            _ => 0,
        }
    }

    pub fn to_human(&self, p: Painter) -> String {
        match self {
            Said::Status(s) => status(s, p),
            Said::Check { project, git_ref, commit, report } => {
                tr!("{project} @ {git_ref} ({commit})\nNothing was built.\n", project = one_line(project), git_ref = one_line(git_ref), commit = one_line(&commit.chars().take(12).collect::<String>())) + &report_human(report, p)
            }
            Said::Alerts(v) if v.is_empty() => tr!("No alerts. Only published advisories for identified parts are found.\n"),
            Said::Alerts(v) => v.iter().map(|a| alert(a, p)).collect(),
            Said::Parts(x) => parts(x, p),
            Said::Allowed(e) => tr!("Allowed until {until}: {advisory} for {part} in {program}. This repairs nothing.\nTo end it: koval guard disallow {id}\n", until = one_line(&e.until), advisory = one_line(&e.advisory), part = one_line(&format!("{} {}", e.component, e.version)), program = program(&e.program), id = e.id),
            Said::Exceptions(v) if v.is_empty() => tr!("Nothing is allowed.\n"),
            Said::Exceptions(v) => {
                let rows = v
                    .iter()
                    .map(|e| {
                        let end = match e.ended_why.as_deref() {
                            None if e.active => e.until.clone(),
                            None => tr!("{until} (over)", until = e.until),
                            Some("right_lost") => word!("over: who gave it lost the right").to_string(),
                            Some("account_blocked") => word!("over: the account of who gave it is blocked").to_string(),
                            Some("token_over") => word!("over: the break-glass token is over").to_string(),
                            Some(_) => word!("over: who gave it can no longer sign in").to_string(),
                        };
                        let who = if e.by_admin { word!("everybody") } else { word!("one person") };
                        let who = e.given_by.as_ref().map_or_else(|| who.to_string(), |by| tr!("{who}, given by account {by}", who, by));
                        vec![e.id.to_string(), e.advisory.clone(), format!("{} {}", e.component, e.version), program(&e.program), end, who, e.reason.clone()]
                    })
                    .collect();
                table(&["ID", word!("ADVISORY"), word!("PART"), word!("PROGRAM"), word!("UNTIL"), word!("FOR"), word!("WHY")], rows, &[0, 0, 30, 50, 0, 0, 60], p, |_, c| c.to_string())
            }
            Said::Ended(id) => tr!("Exception {id} is over: the next build is judged without it.\n", id),
        }
    }
}

/// All of them; nothing here says that one is good.
fn parts(x: &GuardParts, p: Painter) -> String {
    let mut out = report_human(&x.guard, p);
    let Some(all) = &x.components else { return out + &tr!("The server kept no list of the parts of this build.\n") };
    out += &tr!("Parts that Guard found: {count}\n", count = all.len());
    let rows = all.iter().map(|c| vec![c.name.clone(), c.version.clone().unwrap_or_default(), c.origin().show(koval_client::lang::current()), if c.tests_only { word!("only for tests").to_string() } else { String::new() }]).collect();
    out + &table(&[word!("PART"), word!("VERSION"), word!("FROM"), word!("NOTE")], rows, &[60, 40, 90, 0], p, |_, c| c.to_string())
}

fn program(g: &GuardProgram) -> String {
    let what: Vec<&str> = [&g.package, &g.binary].into_iter().flatten().map(String::as_str).collect();
    one_line(&if what.is_empty() { g.project.clone() } else { format!("{} ({})", g.project, what.join(", ")) })
}

fn severity(f: &GuardFinding) -> &str {
    match f.severity.as_str() {
        "critical" => word!("critical"),
        "high" => word!("high"),
        "medium" => word!("medium"),
        "low" => word!("low"),
        "unrated" => word!("not rated"),
        other => other,
    }
}

/// The verdict in a list of builds. Never "safe".
pub fn cell(g: Option<&GuardSummary>) -> String {
    let Some(g) = g else { return word!("not checked").to_string() };
    let said = match g.verdict.as_str() {
        "refused" => word!("refused").to_string(),
        "found" => tr!("found {count}", count = g.found),
        "allowed" => tr!("allowed {count}", count = g.allowed),
        "none_known" => word!("none known").to_string(),
        "none_known_partial" if g.unknown == 0 => word!("not all read").to_string(),
        "none_known_partial" => tr!("{count} unknown", count = g.unknown),
        "nothing_identified" => word!("all unknown").to_string(),
        "not_checked" => word!("not checked").to_string(),
        other => other.to_string(),
    };
    if g.stale { tr!("{said}, old data", said) } else { said }
}

fn age(d: &GuardDatabase, p: Painter) -> String {
    match (d.state.as_str(), &d.fetched_at) {
        ("ok", Some(at)) => {
            let said = tr!("compared with the source on {date}", date = one_line(&at.replace('T', " ").replace('Z', " UTC")));
            if d.stale { format!("{said} {}", p.red(&tr!("OLD DATA (the limit is {days} days, and the source must still change)", days = d.max_age_days))) } else { said }
        }
        ("damaged", _) => p.red(word!("DAMAGED: nothing is compared")),
        _ => p.red(word!("MISSING: nothing is compared")),
    }
}

fn why(reason: &str) -> &str {
    match reason {
        "other_registry" => word!("from another registry"),
        "git_source" => word!("from a git repository without advisories by commit"),
        "local_path" => word!("a directory, origin unknown"),
        "no_source_package" | "unknown_library" => word!("origin unknown"),
        "copied_source" => word!("copied code is not recognised"),
        "no_data_for_ecosystem" | "release_not_in_data" | "no_data_for_repository" => word!("no advisories of its kind here"),
        "commit_history_needed" => word!("the advisory speaks of commits that cannot be ordered here"),
        "unreadable_version" => word!("its version cannot be read"),
        "unreadable_range" => word!("an advisory about it cannot be read completely"),
        "unreadable_entry" => word!("an advisory about it cannot be read"),
        other => other,
    }
}

/// The report below a build, a plan or a check.
pub fn report_human(r: &GuardReport, p: Painter) -> String {
    let mut out = String::new();
    let mut line = |label: &str, text: &str| out.push_str(&format!("  {label:<11} {text}\n"));
    let open = summary(r).found;
    let verdict = match r.verdict.as_str() {
        "refused" if r.code.as_deref() == Some("KV-G0002") => p.red(&tr!("REFUSED: it could not be checked, and the policy is {policy}", policy = one_line(&r.policy))),
        "refused" => p.red(&tr!("REFUSED by the policy ({policy})", policy = one_line(&r.policy))),
        "found" => p.yellow(&tr!("known advisories: {count}; policy: {policy}", count = open, policy = one_line(&r.policy))),
        "allowed" => p.yellow(word!("only advisories that are allowed for a time")),
        "none_known" => tr!("no known advisory for the {count} parts that were identified", count = r.compared),
        "none_known_partial" if r.not_compared_count == 0 => tr!("no known advisory for the {count} parts that were identified, but not all advisories or lists could be read", count = r.compared),
        "none_known_partial" => tr!("no known advisory for the {count} parts that were identified; {unknown} parts were not", count = r.compared, unknown = r.not_compared_count),
        "nothing_identified" => p.yellow(word!("no part was identified, so nothing was compared")),
        "not_checked" if r.policy == "off" => word!("not checked (policy off)").to_string(),
        "not_checked" => p.yellow(word!("not checked")),
        other => one_line(other),
    };
    line("Guard:", &verdict);
    if r.policy != "off" {
        line(word!("Advisories:"), &age(&r.database, p));
    }
    for f in &r.findings {
        out.push_str(&finding(f, p));
    }
    if r.findings_count > r.findings.len() {
        out.push_str(&tr!("    and {count} more\n", count = r.findings_count - r.findings.len()));
    }
    for problem in &r.problems {
        out.push_str(&format!("    {} {}\n", p.yellow(word!("warning:")), one_line(problem)));
    }
    const SHOWN: usize = 8;
    if r.not_compared_count > 0 && r.policy != "off" && r.database.state == "ok" {
        out.push_str(&tr!("    Not compared: {count}\n", count = r.not_compared_count));
        for n in r.not_compared.iter().take(SHOWN) {
            out.push_str(&format!("      {}: {}\n", one_line(&format!("{} {}", n.component, n.version.as_deref().unwrap_or(""))), one_line(why(&n.why))));
        }
        if r.not_compared_count > SHOWN {
            out.push_str(&tr!("      and {count} more\n", count = r.not_compared_count - SHOWN));
        }
    }
    out
}

fn finding(f: &GuardFinding, p: Painter) -> String {
    let part = one_line(&format!("{} {}", f.component, f.version.as_deref().unwrap_or("")));
    let head = match f.kind.as_str() {
        "malicious" if f.possible => p.red(&tr!("Has the name and version of a MALICIOUS PACKAGE: {part}", part)),
        "malicious" => p.red(&tr!("MALICIOUS PACKAGE {part}", part)),
        "notice" => tr!("Notice: {part}", part),
        _ if f.possible => tr!("Possibly vulnerable: {part}", part),
        _ => p.yellow(&tr!("Vulnerable: {part}", part)),
    };
    let names: Vec<&str> = std::iter::once(&f.id).chain(&f.aliases).map(String::as_str).collect();
    let mut out = format!("    {head}  {} ({})\n", one_line(&names.join(", ")), one_line(severity(f)));
    if !f.summary.is_empty() {
        out.push_str(&format!("      \"{}\"\n", one_line(&f.summary)));
    }
    if f.tests_only {
        out.push_str(&format!("      {}\n", tr!("Only the tests of the project use it: it does not get into the program.")));
    }
    let todo = match (f.kind.as_str(), &f.update_to, &f.allowed) {
        (_, _, Some(a)) => tr!("allowed until {until}: {reason}", until = a.until, reason = a.reason),
        ("malicious", ..) if f.possible => tr!("Look where this copy comes from. If it is that package: remove it, and examine a machine that ran it."),
        (_, Some(to), _) if f.possible => tr!("Repaired in {to}. Whether this copy is, only its source shows.", to),
        ("malicious", ..) => tr!("Remove it. It cannot be allowed. A machine that ran it should be examined."),
        ("notice", None, _) => String::new(),
        // A name that begins as an option does is no word of a command.
        (_, Some(to), _) => match (shell_word(&f.component).filter(|n| !n.starts_with('-')), shell_word(to).filter(|v| !v.starts_with('-'))) {
            (Some(name), Some(to)) => tr!("Repair: cargo update -p {name} --precise {to}", name, to),
            _ => tr!("Repaired in {to}.", to),
        },
        _ if !f.fixed.is_empty() => tr!("This one is repaired in {versions}. No version is known that ends everything known about this part.", versions = f.fixed.iter().take(3).cloned().collect::<Vec<_>>().join(", ")),
        _ => tr!("No repaired version yet."),
    };
    if !todo.is_empty() {
        out.push_str(&format!("      {}\n", one_line(&todo)));
    }
    out + &format!("      {}\n", p.dim(&one_line(&f.url)))
}

fn alert(a: &GuardAlert, p: Painter) -> String {
    let state = match (a.state.as_str(), a.closed_why.as_deref()) {
        ("open", _) => p.red(word!("open")),
        (_, Some("rebuilt")) => word!("over: a newer build no longer has it").to_string(),
        (_, Some("allowed")) => word!("over: allowed for a time").to_string(),
        (_, Some("advisory_changed")) => word!("over: the advisory was changed or withdrawn").to_string(),
        _ => word!("over").to_string(),
    };
    let builds: Vec<String> = a.builds.iter().take(5).map(|b| format!("{} ({})", b.job, b.git_ref)).collect();
    let more = if a.builds.len() > 5 { tr!(" and {count} more", count = a.builds.len() - 5) } else { String::new() };
    let whose = a.owner.as_ref().map(|who| tr!("    Account: {who}\n", who = one_line(who))).unwrap_or_default();
    tr!("{id}  {state}\n    Program: {program}\n    Builds:  {builds}{more}\n", id = p.bold(&one_line(&a.id)), state, program = program(&a.program), builds = one_line(&builds.join(", ")), more) + &whose + &finding(&a.finding, p) + "\n"
}

/// What the server itself runs, apart from the builds; administrators see it.
fn own_things(s: &GuardServer, p: Painter, line: &mut dyn FnMut(&str, String)) {
    let all = match s.findings_count {
        0 if !s.complete() => p.yellow(&tr!("NOT completely compared: {count} packages of its build images were, {missing} were not", count = s.compared, missing = s.not_compared_count)),
        0 => tr!("no known vulnerability with a repair in {count} packages of its build images", count = s.compared),
        n => p.red(&tr!("{count} known vulnerabilities that have a repair: build new images (docs/deployment-firecracker.md)", count = n)),
    };
    line(word!("Server:"), all);
    for f in s.findings.iter().take(10) {
        let (f, to) = (&f.finding, f.finding.update_to.as_deref().unwrap_or("?"));
        line("", one_line(&format!("{} {} > {}  {}  {}", f.component, f.version.as_deref().unwrap_or(""), to, f.id, f.url)));
    }
    if s.findings_count > 10 {
        line("", tr!("and {count} more: koval guard status --json", count = s.findings_count - 10));
    }
    if s.findings_count > 0 && !s.complete() {
        line("", p.yellow(&tr!("NOT completely compared: {count} packages of its build images were, {missing} were not", count = s.compared, missing = s.not_compared_count)));
    }
    if s.without_repair > 0 {
        line("", tr!("{count} more are known and not repaired by Debian; new images change nothing about them", count = s.without_repair));
    }
    if s.database.stale || s.database.state != "ok" {
        line("", age(&s.database, p));
    }
    for t in &s.things {
        let block = t.what.strip_prefix("block_").map(|name| tr!("block {name}", name));
        let what = match t.what.as_str() {
            _ if block.is_some() => block.as_deref().unwrap_or_default(),
            "image_c" => word!("image for C and C++"),
            "image_rust" => word!("image for Rust"),
            "kernel" => word!("kernel of the VMs"),
            other => other,
        };
        let name = one_line(&[what, t.version.as_deref().unwrap_or(""), &t.file].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "));
        match &t.problem {
            Some(why) => line("", p.yellow(&tr!("{name}: could not be read: {why}", name, why = one_line(why)))),
            None if t.compared => line("", tr!("{name}: {count} packages", name, count = t.parts)),
            None => line("", tr!("{name}: not compared, look for a newer version yourself", name)),
        }
    }
}

fn status(s: &GuardStatus, p: Painter) -> String {
    let policy = match s.policy.as_str() {
        "off" => word!("off: nothing is checked unless a build or a project asks for it"),
        "warn" => word!("warn: builds are made, with a warning; only malicious packages are refused"),
        "deny" => word!("deny: a program with a known vulnerability is refused"),
        other => other,
    };
    let mut out = String::new();
    let mut line = |label: &str, text: String| out.push_str(&format!("{label:<12} {text}\n"));
    line(word!("Policy:"), one_line(policy));
    line(word!("Advisories:"), age(&s.database, p));
    for (name, n) in &s.database.entries {
        line("", tr!("{name}: {count} entries", name = one_line(name), count = n));
    }
    for (name, n) in &s.database.held {
        line("", tr!("{name}: {count} entries, for what the server itself runs", name = one_line(name), count = n));
    }
    if let Some(at) = &s.database.newest_at {
        line(word!("Newest:"), one_line(at));
    }
    if s.database.unreadable > 0 {
        line(word!("Not read:"), p.yellow(&tr!("{count} entries", count = s.database.unreadable)));
    }
    for (name, n) in s.last_update.iter().flat_map(|u| &u.waiting) {
        line("", p.yellow(&tr!("{name}: {count} changed entries were listed but could not be fetched yet", name = one_line(name), count = n)));
    }
    for (name, n) in s.last_update.iter().flat_map(|u| &u.less) {
        line("", tr!("{name}: {count} entries say less than 30 days ago; a few are usual, many are not taken", name = one_line(name), count = n));
    }
    match &s.last_update {
        None => line(word!("Update:"), p.yellow(word!("no word of any update: is koval-advisories.timer running on the server?"))),
        Some(u) if u.ok => line(word!("Update:"), tr!("the last one, {at}, went well", at = one_line(&u.tried_at))),
        Some(u) => {
            line(word!("Update:"), p.red(&tr!("the last one, {at}, FAILED; the older copy is in use", at = one_line(&u.tried_at))));
            u.problems.iter().for_each(|x| line("", one_line(x)));
        }
    }
    line(word!("Alerts:"), if s.open_alerts > 0 { p.yellow(&tr!("{count} open: koval guard alerts", count = s.open_alerts)) } else { tr!("none open") });
    if !s.taken_back.is_empty() {
        line(word!("Taken back:"), p.red(word!("found here before, and the advisories no longer say it. Look whether that is right:")));
        for t in &s.taken_back {
            line("", one_line(&format!("{}  {} {}  {}  {}", t.at.get(..10).unwrap_or(""), t.component, t.version.as_deref().unwrap_or(""), t.id, t.url)));
        }
    }
    if let Some(own) = &s.server {
        own_things(own, p, &mut line);
    }
    if s.builds_without_list > 0 {
        line(word!("Builds:"), tr!("{count} of your builds have no list of parts here: they are from before Guard, or old and replaced by newer ones", count = s.builds_without_list));
    }
    out
}

/// What `job status` and `build --wait` show of a job.
pub fn job_human(s: &koval_client::JobStatusView, p: Painter) -> String {
    let Some(then) = &s.guard else { return String::new() };
    match s.guard_now.as_ref().filter(|_| !then.refused) {
        None => report_human(then, p),
        Some(now) => tr!("  Known today (compared on {date}); at the time of the build it was: {then}\n", date = one_line(&now.compared_at), then = cell(Some(&summary(then)))) + &report_human(&now.report, p),
    }
}

fn summary(r: &GuardReport) -> GuardSummary {
    let allowed = r.findings.iter().filter(|f| f.allowed.is_some()).count();
    GuardSummary { verdict: r.verdict.clone(), found: r.findings_count.saturating_sub(allowed), allowed, unknown: r.not_compared_count, stale: r.database.stale }
}

impl From<Said> for Output {
    fn from(s: Said) -> Output {
        Output::Guard(Box::new(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> GuardReport {
        let f = GuardFinding {
            component: "lettre".into(),
            version: Some("0.11.23".into()),
            id: "RUSTSEC-2026-0560".into(),
            kind: "vulnerability".into(),
            severity: "unrated".into(),
            summary: "bad\u{1b}[2J thing\nsecond line".into(),
            fixed: vec!["0.11.24".into()],
            update_to: Some("0.11.26".into()),
            url: "https://rustsec.org/advisories/RUSTSEC-2026-0560.html".into(),
            ..Default::default()
        };
        GuardReport { policy: "deny".into(), verdict: "refused".into(), refused: true, code: Some("KV-G0001".into()), findings_count: 1, findings: vec![f], ..Default::default() }
    }

    #[test]
    fn a_refused_check_ends_with_5_and_names_the_repair() {
        let said = Said::Check { project: "https://example.invalid/p".into(), git_ref: "main".into(), commit: "a".repeat(40), report: Box::new(report()) };
        assert_eq!(said.exit_code(), 5);
        let text = said.to_human(Painter(false));
        assert!(text.contains("REFUSED") && text.contains("cargo update -p lettre --precise 0.11.26") && text.contains("RUSTSEC-2026-0560"), "{text}");
        assert!(!text.contains('\u{1b}') && !text.contains("thing\nsecond"), "{text}");
        assert_eq!(said.to_json()["guard"]["findings"][0]["update_to"], "0.11.26");
    }

    /// A line to copy holds one word for the part, whatever its name; and of a
    /// copy in the project no command is said to repair it.
    #[test]
    fn a_command_to_copy_is_quoted() {
        let of = |name: &str, possible: bool, kind: &str| finding(&GuardFinding { component: name.into(), possible, kind: kind.into(), update_to: Some("1.0.0".into()), ..Default::default() }, Painter(false));
        assert!(of("foo;id", false, "vulnerability").contains("cargo update -p 'foo;id' --precise 1.0.0"));
        assert!(!of("foo\u{200b}", false, "vulnerability").contains("cargo update"));
        let copy = of("lettre", true, "vulnerability");
        assert!(copy.contains("Possibly") && !copy.contains("cargo update"), "{copy}");
        assert!(!of("evil", true, "malicious").contains("Remove it. It cannot"));
    }

    /// Without data about the server's own images nothing is said to be known, and a
    /// repair of one thing is not told as the repair of all.
    #[test]
    fn what_was_not_compared_is_no_good_news() {
        let of = |s: &GuardServer| {
            let mut out = String::new();
            own_things(s, Painter(false), &mut |_, t| out.push_str(&(t + "\n")));
            out
        };
        let good = GuardServer { database: GuardDatabase { state: "ok".into(), ..Default::default() }, compared: 5, ..Default::default() };
        assert!(of(&good).contains("no known vulnerability with a repair in 5"));
        for bad in [GuardServer { compared: 0, ..good.clone() }, GuardServer { not_compared_count: 2, ..good.clone() }, GuardServer { database: Default::default(), ..good.clone() }] {
            let text = of(&bad);
            assert!(text.contains("NOT completely compared") && !text.contains("no known"), "{text}");
        }
        let part = finding(&GuardFinding { component: "foo".into(), kind: "vulnerability".into(), fixed: vec!["1.0.1".into()], ..Default::default() }, Painter(false));
        assert!(part.contains("repaired in 1.0.1. No version is known") && !part.contains("cargo update"), "{part}");
        let option = finding(&GuardFinding { component: "-Zx".into(), kind: "vulnerability".into(), update_to: Some("1.0.1".into()), ..Default::default() }, Painter(false));
        assert!(option.contains("Repaired in 1.0.1.") && !option.contains("cargo update"), "{option}");
        assert_eq!(cell(Some(&GuardSummary { verdict: "none_known_partial".into(), ..Default::default() })), "not all read");
    }

    /// Nothing that was compared is called safe, and old data say so.
    #[test]
    fn no_verdict_promises_more_than_it_knows() {
        for verdict in ["refused", "found", "allowed", "none_known", "none_known_partial", "nothing_identified", "not_checked"] {
            let r = GuardReport { verdict: verdict.into(), policy: "warn".into(), ..Default::default() };
            let s = GuardSummary { verdict: verdict.into(), stale: true, ..Default::default() };
            let text = (report_human(&r, Painter(false)) + &cell(Some(&s))).to_lowercase();
            assert!(!["safe", "secure", "clean"].iter().any(|w| text.contains(w)), "{text}");
            assert!(text.contains("old data"), "{text}");
        }
        assert_eq!(cell(None), "not checked");
    }
}
