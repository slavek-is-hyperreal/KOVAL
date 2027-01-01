//! The two renderers. Every command produces an `Output`; the agent renderer
//! serialises it (`to_json`), the human renderer formats the SAME typed data
//! (`to_human`), so human mode can never show data that is missing from JSON.

use crate::mode::Mode;
use anstyle::{AnsiColor, Style};
use koval_client::client::said;
use koval_client::error::KovalError;
use crate::words;
use koval_client::lang;
use koval_client::{tr, word};
use koval_client::text::{one_line, plain};
use koval_client::{JobStatusView, SCHEMA_VERSION};
use schema::{JobSummary, PgoUploadResponse, TokenRecord, WebhookRecord};
use serde_json::{json, Value};

/// Data produced by a successful command.
#[derive(Debug, Clone)]
pub enum Output {
    ConfigSaved { key: &'static str, value: String },
    Config { path: String, server_url: Option<String>, token_set: bool, oidc_issuer: Option<String>, oidc_issuer_source: Option<String> },
    Tokens(Vec<TokenRecord>),
    TokenDeleted { id: i64 },
    TokenRestored { id: i64 },
    Jobs(Vec<JobSummary>),
    /// `named`: the job as it is typed (`ID` or `ID --all`).
    JobStatus { job: String, named: String, status: JobStatusView },
    JobEvent { job: String, status: String, position: Option<usize> },
    JobResult { job: String, status: JobStatusView },
    JobCancel { job: String, status: String },
    /// `job status --write-recipe`: the file, and the command that builds with it.
    RecipeWritten { job: String, path: String, command: String },
    BuildSubmitted { job: String, project: String, git_ref: String, recipe: Option<schema::RecipeUsed> },
    Downloaded(crate::download::Downloaded),
    JobLog { job: String, text: String },
    LogLines { job: String, seq: u64, first: u64, lines: Vec<String> },
    LogGap { job: String, from: u64, to: u64 },
    LogReset { job: String, reason: String },
    LogEnd { job: String, status: String },
    InstallCode(koval_client::InstallCode),
    InstallCodes(Vec<koval_client::InstallGrant>),
    InstallWithdrawn { id: i64 },
    ComputerAdded { name: String, server: String, key: String, file: String },
    Factors(Box<crate::computer::Listed>),
    ComputerRemoved { id: i64, key_deleted: bool },
    PhoneAdded { id: i64 },
    PhoneRemoved { id: i64 },
    Acts(Vec<koval_client::client::WaitingAct>),
    ActAsked(koval_client::client::AskedAct),
    ActEnded(crate::approve::Ended),
    Unlocked { server: String, part: koval_client::client::Part },
    Locked { was_open: bool },
    WebhookCreated(Value),
    Webhooks(Vec<WebhookRecord>),
    WebhookDeleted { id: i64 },
    PgoSubmitted { job: String },
    PgoUploaded(PgoUploadResponse),
    Version { cli: &'static str },
    LoggedIn { source: &'static str, issuer: String },
    LoggedOut { had_session: bool },
    Verified(koval_client::verify::Verified),
    Plan(Box<schema::plan::BuildPlan>),
    Profile(Box<schema::HardwareProfile>),
    Document(Value),
    Plugin(Box<crate::plugin::Done>),
    PluginCall(Box<crate::plugin::call::Said>),
    Guard(Box<crate::guard::Said>),
    AdminPlugin(Box<crate::adminplugin::Said>),
    RootActs(crate::adminroot::Read),
    Notices(Box<koval_client::client::UnseenNotices>),
    NoticeChoices(koval_client::client::NoticeChoices),
    NoticeSet { reason: String, way: String },
    Access(Box<crate::access::Said>),
    Log(Box<crate::eventlog::Done>),
}

/// ANSI painter; a no-op when color is off.
#[derive(Clone, Copy)]
pub struct Painter(pub bool);

impl Painter {
    pub fn paint(&self, style: Style, text: &str) -> String {
        if self.0 {
            format!("{style}{text}{style:#}")
        } else {
            text.to_string()
        }
    }
    pub fn bold(&self, t: &str) -> String {
        self.paint(Style::new().bold(), t)
    }
    pub fn green(&self, t: &str) -> String {
        self.paint(Style::new().fg_color(Some(AnsiColor::Green.into())), t)
    }
    pub fn red(&self, t: &str) -> String {
        self.paint(Style::new().fg_color(Some(AnsiColor::Red.into())), t)
    }
    pub fn yellow(&self, t: &str) -> String {
        self.paint(Style::new().fg_color(Some(AnsiColor::Yellow.into())), t)
    }
    pub fn dim(&self, t: &str) -> String {
        self.paint(Style::new().dimmed(), t)
    }
    pub fn status(&self, s: &str) -> String {
        let word = words::state(s);
        match s {
            "done" => self.green(word),
            "failed" => self.red(word),
            "queued" | "building" => self.yellow(word),
            "cancelled" => self.dim(word),
            _ => word.to_string(),
        }
    }
}

fn doc(kind: &str, mut body: Value) -> Value {
    let map = body.as_object_mut().expect("document body is an object");
    map.insert("schema".into(), json!(SCHEMA_VERSION));
    map.insert("type".into(), json!(kind));
    body
}

fn status_json(job: &str, s: &JobStatusView) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
    v["job"] = json!(job);
    v
}

/// Yes, no or not known yet, as the server writes it.
fn yes_no(s: &str) -> &str {
    match s {
        "true" | "yes" => word!("yes"),
        "false" | "no" => word!("no"),
        "unknown" => word!("unknown"),
        other => other,
    }
}

fn setting_from(s: &str) -> &str {
    match s {
        "request" => word!("options"),
        "recipe" => word!("recipe"),
        "default" => word!("default"),
        other => other,
    }
}

fn cache_word(s: &str) -> &str {
    match s {
        "hit" => word!("hit"),
        "miss" => word!("miss"),
        other => other,
    }
}

fn verdict_word(s: &str) -> &str {
    match s {
        "pass" => word!("pass"),
        "fail" => word!("fail"),
        other => other,
    }
}

/// Where a login or an issuer address comes from.
pub fn source_word(s: &str) -> &str {
    match s {
        "config file" => word!("config file"),
        "server /auth/config" | "discovered" => word!("announced by the server"),
        "manual" => word!("set by you"),
        "device flow" => word!("device flow"),
        "service account" => word!("service account"),
        other => other,
    }
}

/// What SWARog did, as a sentence that starts with it.
fn swarog_line(applied: bool, decision: Option<&str>, metadata: &Value) -> String {
    let raw = decision.unwrap_or("");
    let known = words::swarog(raw, metadata);
    if !raw.is_empty() && known != raw {
        return known;
    }
    let state = if applied { word!("applied") } else { word!("not applied") };
    format!("{state} - {}", if raw.is_empty() { word!("no reason given").to_string() } else { said(metadata, raw).show(lang::current()) })
}

/// The summary or hint of an `explain` document in the chosen language.
fn explained(v: &Value, member: &str) -> String {
    let english = v[member].as_str().unwrap_or("");
    koval_client::LANGUAGES.lookup(lang::current(), english).unwrap_or(english).to_string()
}

fn plan_human(plan: &schema::plan::BuildPlan, p: Painter) -> String {
    let mut out = String::new();
    let mut line = |label: &str, value: String| out.push_str(&format!("{label:<11} {}\n", one_line(&value)));
    line(word!("Project:"), format!("{} @ {}", plan.project, plan.git_ref));
    line(word!("Commit:"), plan.commit.clone());
    for s in &plan.submodules {
        line(word!("Submodule:"), format!("{} {} {}", s.path, s.commit, s.url));
    }
    for s in &plan.fetch {
        let dir = s.subdir.as_ref().map(|d| format!(" ({d})")).unwrap_or_default();
        line(word!("Fetch:"), format!("{}{dir} {} {}", s.name, s.digest, s.url));
    }
    line(word!("Build:"), format!("{} ({}), {}", plan.backend, plan.build_system, plan.job_type));
    line(word!("Target:"), plan.target.clone().unwrap_or_else(|| tr!("the build host's architecture")));
    match (&plan.image, &plan.toolchain) {
        (Some(i), _) if i.rootfs.is_empty() => line(word!("Image:"), format!("{} kernel sha256:{}", plan.sandbox, i.kernel)),
        (Some(i), _) => line(word!("Image:"), format!("{} kernel sha256:{} rootfs sha256:{}", plan.sandbox, i.kernel, i.rootfs)),
        (None, t) => line(word!("Sandbox:"), format!("{} {}", plan.sandbox, t.as_deref().unwrap_or("").replace('\n', " "))),
    }
    for b in &plan.blocks {
        line(word!("Block:"), tr!("{name} sha256:{sha256} for: {source}", name = b.name, sha256 = b.sha256, source = b.source));
    }
    for p in &plan.plugins {
        line(word!("Plugin:"), format!("{} {} {}", p.id, p.version, p.digest));
    }
    if let Some(r) = &plan.recipe {
        line(word!("Recipe:"), format!("sha384 {}", r.sha384));
    }
    // Tables nobody wrote are only the defaults.
    for s in plan.settings.iter().filter(|s| s.sources.iter().any(|x| x != "default")) {
        for k in &s.keys {
            line(word!("Settings:"), tr!("[{table}] {key} = {value} from: {files}", table = s.table, key = k.key, value = k.value, files = setting_from(&k.source)));
        }
        if !s.keys.is_empty() {
            continue;
        }
        let from: Vec<&str> = s.sources.iter().map(|x| setting_from(x)).collect();
        line(word!("Settings:"), tr!("[{table}] from: {files}", table = s.table, files = from.join(", ")));
    }
    line(word!("Epoch:"), format!("SOURCE_DATE_EPOCH={}", plan.source_date_epoch));
    let sw = &plan.swarog;
    line("SWARog:", tr!("mode {mode}, applied: {applied} - {reason}", mode = sw.mode, applied = yes_no(&sw.applied.to_string()), reason = sw.reason));
    if sw.isa_scan == "after_build" {
        line(word!("ISA scan:"), tr!("runs after the build; its result is unknown until then"));
    }
    if let Some(plugin) = &sw.plugin {
        line(word!("Plugin:"), plugin.clone());
    }
    if !sw.target_features.is_empty() {
        line(word!("Features:"), sw.target_features.join(" "));
    }
    if !sw.allow.is_empty() {
        line(word!("Allowed:"), sw.allow.join(" "));
    }
    line(word!("Defines:"), if plan.cache_defines { "[cache] defines = true" } else { word!("off") }.to_string());
    if !plan.link_rules.is_empty() {
        line(word!("Link rules:"), plan.link_rules.join(", "));
    }
    match &plan.time_travel {
        Some(t) => line(word!("Time travel:"), tr!("{program} at {times} (on failure: {on_failure}, limit {limit} s)", program = t.run.join(" "), times = t.at.join(", "), on_failure = t.on_failure, limit = t.timeout_secs)),
        None => line(word!("Time travel:"), tr!("off")),
    }
    line(word!("Cache:"), format!("{} - {}", cache_word(&plan.cache.status), plan.cache.reason));
    if let Some(key) = &plan.cache.key {
        line(word!("Cache key:"), key.clone());
    }
    if let Some(g) = &plan.guard {
        out.push_str(&crate::guard::report_human(g, p));
    }
    out.push_str(&format!("{}\n", p.bold(word!("Flags, environment and arguments:"))));
    if plan.flags.is_empty() {
        out.push_str(word!("  none\n"));
    }
    for f in &plan.flags {
        out.push_str(&format!("  {:<15}{}\n                 {}\n", f.kind, one_line(&f.value), p.dim(&one_line(&f.source))));
    }
    for w in &plan.warnings {
        out.push_str(&format!("{} {}\n", p.yellow(word!("warning:")), one_line(w)));
    }
    out
}

impl Output {
    /// Value of the `"type"` field of the JSON document.
    pub fn kind(&self) -> &str {
        match self {
            Output::ConfigSaved { .. } => "config_saved",
            Output::Config { .. } => "config",
            Output::Tokens(_) => "tokens",
            Output::TokenDeleted { .. } => "token_deleted",
            Output::TokenRestored { .. } => "token_restored",
            Output::Jobs(_) => "jobs",
            Output::JobStatus { .. } => "job_status",
            Output::JobEvent { .. } => "status",
            Output::JobResult { .. } => "result",
            Output::JobCancel { .. } => "job_cancel",
            Output::RecipeWritten { .. } => "recipe_written",
            Output::BuildSubmitted { .. } => "build_submitted",
            Output::Downloaded(_) => "downloaded",
            Output::JobLog { .. } => "job_log",
            Output::LogLines { .. } => "log",
            Output::LogGap { .. } => "gap",
            Output::LogReset { .. } => "reset",
            Output::LogEnd { .. } => "log_end",
            Output::InstallCode(_) => "install_code",
            Output::InstallCodes(_) => "install_codes",
            Output::InstallWithdrawn { .. } => "install_code_withdrawn",
            Output::ComputerAdded { .. } => "computer_added",
            Output::Factors(_) => "factors",
            Output::ComputerRemoved { .. } => "computer_removed",
            Output::PhoneAdded { .. } => "phone_added",
            Output::PhoneRemoved { .. } => "phone_removed",
            Output::Acts(_) => "acts",
            Output::ActAsked(_) => "act_asked",
            Output::ActEnded(_) => "act_ended",
            Output::Unlocked { .. } => "unlocked",
            Output::Locked { .. } => "locked",
            Output::WebhookCreated(_) => "webhook_created",
            Output::Webhooks(_) => "webhooks",
            Output::WebhookDeleted { .. } => "webhook_deleted",
            Output::PgoSubmitted { .. } => "pgo_submitted",
            Output::PgoUploaded(_) => "pgo_uploaded",
            Output::Version { .. } => "version",
            Output::LoggedIn { .. } => "logged_in",
            Output::LoggedOut { .. } => "logged_out",
            Output::Plan(_) => "build_plan",
            Output::Profile(_) => "hardware_profile",
            Output::Plugin(done) => done.kind(),
            Output::PluginCall(said) => said.kind(),
            Output::Guard(said) => said.kind(),
            Output::AdminPlugin(said) => said.kind(),
            Output::RootActs(_) => "root_acts",
            Output::Notices(_) => "notices",
            Output::NoticeChoices(_) => "notice_choices",
            Output::NoticeSet { .. } => "notice_set",
            Output::Access(said) => said.kind(),
            Output::Log(done) => done.kind(),
            Output::Verified(_) => "verified",
            Output::Document(v) => v.get("type").and_then(|t| t.as_str()).unwrap_or("document"),
        }
    }

    pub fn to_json(&self) -> Value {
        let body = match self {
            Output::ConfigSaved { key, value } => json!({ "key": key, "value": value }),
            Output::Config { path, server_url, token_set, oidc_issuer, oidc_issuer_source } => {
                json!({ "path": path, "server_url": server_url, "token_set": token_set, "oidc_issuer": oidc_issuer, "oidc_issuer_source": oidc_issuer_source })
            }
            Output::Tokens(v) => json!({ "count": v.len(), "tokens": v }),
            Output::TokenDeleted { id } => json!({ "id": id }),
            Output::TokenRestored { id } => json!({ "id": id }),
            Output::Jobs(v) => json!({ "count": v.len(), "jobs": v }),
            Output::JobStatus { job, status, .. } | Output::JobResult { job, status } => status_json(job, status),
            Output::JobEvent { job, status, position } => json!({ "job": job, "status": status, "position": position }),
            Output::JobCancel { job, status } => json!({ "job": job, "status": status }),
            Output::RecipeWritten { job, path, command } => json!({ "job": job, "path": path, "command": command }),
            Output::BuildSubmitted { job, project, git_ref, recipe } => json!({ "job": job, "project": project, "git_ref": git_ref, "recipe": recipe }),
            Output::Downloaded(d) => serde_json::to_value(d).unwrap_or_else(|_| json!({})),
            Output::JobLog { job, text } => json!({ "job": job, "lines": text.lines().collect::<Vec<_>>() }),
            Output::LogLines { job, seq, first, lines } => json!({ "job": job, "seq": seq, "first": first, "lines": lines }),
            Output::LogGap { job, from, to } => json!({ "job": job, "from": from, "to": to }),
            Output::LogReset { job, reason } => json!({ "job": job, "reason": reason }),
            Output::LogEnd { job, status } => json!({ "job": job, "status": status }),
            Output::InstallCode(c) => json!(c),
            Output::InstallCodes(v) => json!({ "count": v.len(), "codes": v }),
            Output::InstallWithdrawn { id } => json!({ "id": id }),
            Output::ComputerAdded { name, server, key, file } => json!({ "name": name, "server": server, "key": key, "file": file }),
            Output::Factors(l) => l.json(),
            Output::ComputerRemoved { id, key_deleted } => json!({ "id": id, "key_deleted": key_deleted }),
            Output::PhoneAdded { id } | Output::PhoneRemoved { id } => json!({ "id": id }),
            Output::Acts(v) => json!({ "count": v.len(), "acts": v }),
            Output::ActAsked(a) => json!(a),
            Output::ActEnded(e) => json!({ "number": e.number, "status": e.status }),
            Output::Unlocked { server, part } => json!({ "server": server, "level": part.level, "until": part.until, "idle": part.idle }),
            Output::Locked { was_open } => json!({ "was_open": was_open }),
            Output::WebhookCreated(v) => json!({ "webhook": v }),
            Output::Webhooks(v) => json!({ "count": v.len(), "webhooks": v }),
            Output::WebhookDeleted { id } => json!({ "id": id }),
            Output::PgoSubmitted { job } => json!({ "job": job }),
            Output::PgoUploaded(r) => json!({ "merged_profile_url": r.merged_profile_url, "optimization_job": r.optimization_job_id }),
            Output::Version { cli } => json!({ "cli": cli }),
            Output::LoggedIn { source, issuer } => json!({ "source": source, "issuer": issuer }),
            Output::LoggedOut { had_session } => json!({ "had_session": had_session }),
            Output::Verified(v) => json!({
                "verified": v.report.verified,
                "artifact": v.artifact,
                "bundle": v.bundle,
                "keys": v.keys,
                "revocations": v.revocations,
                "checks": v.report.checks,
                "skipped_keys": v.report.skipped_keys,
                "statement": v.report.statement,
            }),
            Output::Plan(plan) => serde_json::to_value(plan).unwrap_or_else(|_| json!({})),
            Output::Profile(profile) => json!({ "profile": profile }),
            Output::Plugin(done) => done.to_json(),
            Output::PluginCall(said) => said.to_json(),
            Output::Guard(said) => said.to_json(),
            Output::AdminPlugin(said) => said.to_json(),
            Output::RootActs(read) => read.to_json(),
            Output::Notices(n) => json!(n),
            Output::NoticeChoices(c) => json!(c),
            Output::NoticeSet { reason, way } => json!({ "reason": reason, "way": way }),
            Output::Access(said) => said.to_json(),
            Output::Log(done) => done.to_json(),
            Output::Document(v) => return v.clone(),
        };
        doc(self.kind(), body)
    }

    pub fn to_human(&self, p: Painter) -> String {
        match self {
            Output::ConfigSaved { key, value } if *key == "server_url" => tr!("Server URL successfully saved: {value}\n", value = one_line(value)),
            Output::ConfigSaved { key, value } if *key == "oidc_issuer" => tr!("OIDC issuer successfully saved: {value}\n", value = one_line(value)),
            Output::ConfigSaved { .. } => tr!("Saved.\n"),
            Output::Config { path, server_url, token_set, oidc_issuer, oidc_issuer_source } => tr!("Config file: {path}\nServer URL:  {server_url}\nToken:       {title}\nOIDC issuer: {say}\n", path = one_line(path), server_url = one_line(server_url.as_deref().unwrap_or(word!("<not set>"))), title = if *token_set { "********" } else { word!("<not set>") }, say = match (oidc_issuer, oidc_issuer_source) {
                    (Some(i), Some(s)) => format!("{} ({})", one_line(i), source_word(s)),
                    (Some(i), None) => one_line(i),
                    _ => tr!("<not set; discovered from the server on login>"),
                }),
            Output::Tokens(v) if v.is_empty() => tr!("Nobody has signed in yet.\n"),
            Output::Tokens(v) => {
                let rows = v
                    .iter()
                    .map(|t| {
                        vec![
                            t.id.to_string(),
                            t.name.clone(),
                            if t.oidc { "account" } else { "break-glass" }.to_string(),
                            if t.active { word!("active") } else { word!("blocked") }.to_string(),
                            t.created_at.clone(),
                        ]
                    })
                    .collect();
                table(&["ID", word!("NAME"), word!("TYPE"), word!("STATE"), word!("CREATED AT")], rows, &[0, 0, 0, 0, 0], p, |_, c| c.to_string())
            }
            Output::TokenDeleted { .. } => tr!("Blocked: it cannot use KOVAL any more.\n"),
            Output::TokenRestored { id } => tr!("Principal {id} restored: it can use Koval again.\n", id),
            Output::Jobs(v) if v.is_empty() => tr!("No compilation jobs found.\n"),
            Output::Jobs(v) => {
                let rows = v
                    .iter()
                    .map(|j| vec![j.id.clone(), j.project.clone(), j.git_ref.clone(), words::state(&j.status).to_string(), crate::guard::cell(j.guard.as_ref()), j.queued_at.clone()])
                    .collect();
                // The cells hold the translated words; the colour follows the state.
                let raw = |word: &str| v.iter().find(|j| one_line(words::state(&j.status)) == word).map_or_else(String::new, |j| j.status.clone());
                table(&[word!("JOB ID"), word!("PROJECT"), word!("GIT REF"), word!("STATUS"), "GUARD", word!("QUEUED AT")], rows, &[0, 60, 20, 0, 0, 0], p, |col, c| {
                    if col == 3 { p.status(&raw(c)) } else { c.to_string() }
                })
            }
            Output::JobStatus { job, named, status } => status_human(job, named, status, p),
            // Short: the build was just watched; `job status` has the rest.
            Output::JobResult { job, status } => {
                let about = status.build_metadata.as_ref().map_or_else(String::new, |m| metadata_human(m, job, p));
                tr!("{job_word} {job}: {state}\n", job_word = p.bold(word!("Job")), job = one_line(job), state = p.status(&one_line(&status.status.status))) + &about + &crate::guard::job_human(status, p)
            }
            Output::JobEvent { job, status, position } => match position {
                Some(pos) => tr!("{job}: {status} (position {pos})\n", job = one_line(job), status = one_line(words::state(status)), pos),
                None => format!("{}: {}\n", one_line(job), one_line(words::state(status))),
            },
            Output::JobCancel { job, status } if status == "cancelling" => tr!("Job {job}: cancel requested; it is being stopped and will end {title}.\n", job = one_line(job), title = p.status("cancelled")),
            Output::JobCancel { job, .. } => tr!("Job {job}: {title}.\n", job = one_line(job), title = p.status("cancelled")),
            Output::RecipeWritten { path, command, .. } => tr!("Recipe written to {path}. Look at it, then build with it (add --profile FILE if you gave one):\n  {command}\n", path = one_line(path), command = one_line(command)),
            Output::BuildSubmitted { job, project, git_ref, .. } => {
                let job = one_line(job);
                tr!("Build queued: job {job}\n  Project: {project} @ {git_ref}\n  Follow:  koval job log {job} --follow\n  Result:  koval job download {job}\n", job, project = one_line(project), git_ref = one_line(git_ref))
            }
            Output::Downloaded(d) => d.human(p),
            Output::JobLog { text, .. } if text.is_empty() || text.ends_with('\n') => plain(text),
            Output::JobLog { text, .. } => format!("{}\n", plain(text)),
            Output::LogLines { lines, .. } => lines.iter().map(|l| format!("{}\n", plain(l))).collect(),
            Output::LogGap { from, to, .. } => p.dim(&tr!("[koval: lines {from} to {to} were skipped: the client fell behind the server's buffer]\n", from, to)),
            Output::LogReset { reason, .. } if reason == "second_build" => p.dim(word!("[koval: the project is built a second time; the log starts again with both builds]\n")),
            Output::LogReset { .. } => p.dim(word!("[koval: the live view was incomplete; the full log follows from line 1]\n")),
            Output::LogEnd { job, status } => p.dim(&tr!("[koval: job {job} ended: {status}]\n", job = one_line(job), status = one_line(words::state(status)))),
            Output::InstallCode(c) => {
                let warning = tr!("Type this code only into an installer that you started yourself. Do not tell it to anybody, KOVAL never asks for it by phone or mail.");
                let http = if c.server.starts_with("http://") { tr!("The server's address is plain http: it works only on this computer, or in a network you trust.\n") } else { String::new() };
                tr!("\nProject:  {project} ({git_ref})\nCode:     {code}\nValid:    {minutes} minutes, once\n\nOn the other computer:\n  {command}\nThe installer must name this server: {server}\n\n{warning}\n{http}", project = one_line(&c.project), git_ref = one_line(&c.git_ref), code = p.green(&one_line(&c.code)), minutes = c.expires_in / 60, command = one_line(&c.command), server = one_line(&c.server), warning = p.yellow(&warning), http = http)
            }
            Output::InstallCodes(v) if v.is_empty() => tr!("No codes or passes.\n"),
            Output::InstallCodes(v) => {
                let rows = v.iter().map(|g| vec![g.id.to_string(), g.state.clone(), g.project.clone(), g.git_ref.clone(), (g.expires_in / 60).to_string(), g.used_from.clone().unwrap_or_default(), g.note.clone().unwrap_or_default()]).collect();
                table(&["ID", word!("STATE"), word!("PROJECT"), "REF", word!("MINUTES"), word!("USED FROM"), word!("NOTE")], rows, &[0, 0, 40, 20, 0, 0, 60], p, |_, c| c.to_string())
            }
            Output::InstallWithdrawn { id } => tr!("Withdrawn: {id}. A build it had started is being stopped.\n", id),
            Output::ComputerAdded { name, server, key, file } => tr!("This computer ({name}) is your second factor at {server} now.\nKey {key}\nIt lies locked in {file}. Nobody can reset its password: if you forget it, add this computer again.\n", name, server, key, file),
            Output::PhoneAdded { .. } => tr!("Your phone is your second factor for the panel now. Each code works once; ten wrong ones in a row switch it off. An earlier phone of yours does not count any more.\n"),
            Output::PhoneRemoved { .. } => tr!("Removed: your phone code opens nothing any more. Delete its entry on the phone.\n"),
            Output::ComputerRemoved { id, key_deleted: true } => tr!("Removed: {id}. The key on this computer is deleted.\n", id),
            Output::ComputerRemoved { id, key_deleted: false } => tr!("Removed: {id}. Its key file, if there is one, opens nothing any more.\n", id),
            Output::Acts(v) if v.is_empty() => tr!("Nothing waits for your approval.\n"),
            Output::Acts(v) => {
                let rows = v.iter().map(crate::approve::row).collect();
                table(&[word!("NUMBER"), word!("ACT"), word!("PROGRAM"), word!("ADDRESS"), word!("ASKED AT")], rows, &[0, 0, 40, 0, 0], p, |_, c| c.to_string())
                    + &tr!("A ? stands behind a program that has not proven its name. To read and decide: koval approve NUMBER\n")
            }
            Output::ActAsked(a) => crate::approve::asked_human(a),
            Output::ActEnded(e) => e.to_human(),
            Output::Unlocked { server, part } => {
                let (until, minutes) = (crate::one_line(&part.until), part.idle / 60);
                tr!("The administrator's part of {server} is open. It ends after {minutes} minutes without use, at {until} at the latest, or with: koval lock\n", server, minutes, until)
            }
            Output::Locked { was_open: true } => tr!("The administrator's part is closed.\n"),
            Output::Locked { was_open: false } => tr!("The administrator's part was not open.\n"),
            Output::Factors(l) => {
                let mut out = if l.view.factors.is_empty() {
                    tr!("You have no second factor at {server}.\n", server = crate::one_line(&l.view.address))
                } else {
                    let own = l.json();
                    let row = |f: &serde_json::Value| {
                        let s = |k: &str| crate::one_line(f[k].as_str().unwrap_or("-"));
                        let note = if f["this_computer"] == true { word!("this computer") } else if f["off"] == true { word!("switched off after ten wrong codes") } else if f["kind"] == "phone" && f["works"] == false { word!("the server takes no phone codes now") } else if f["works"] == false { word!("made for another address") } else { "" };
                        vec![f["id"].to_string(), s("kind"), s("name"), s("made_at"), s("used_at"), note.to_string()]
                    };
                    let rows = own["factors"].as_array().into_iter().flatten().map(row).collect();
                    table(&["ID", word!("KIND"), word!("NAME"), word!("CREATED AT"), word!("LAST USED"), word!("NOTE")], rows, &[0, 0, 40, 0, 0, 0], p, |_, c| c.to_string())
                };
                out.push_str(&tr!("Your number at the identity provider, which the server's administrator needs for a one-time code: {number}\n", number = crate::one_line(&l.view.person.subject)));
                for remark in l.remarks() {
                    out.push_str(&remark);
                    out.push('\n');
                }
                out
            }
            Output::WebhookCreated(_) => tr!("Webhook registered successfully.\n"),
            Output::Webhooks(v) if v.is_empty() => tr!("No webhooks registered.\n"),
            Output::Webhooks(v) => {
                let rows = v.iter().map(|w| vec![w.id.to_string(), w.url.clone(), w.created_at.clone()]).collect();
                table(&["ID", word!("TARGET URL"), word!("CREATED AT")], rows, &[0, 60, 0], p, |_, c| c.to_string())
            }
            Output::WebhookDeleted { .. } => tr!("Webhook successfully deleted/deactivated.\n"),
            Output::Plan(plan) => plan_human(plan, p),
            Output::Profile(profile) => crate::probecmd::human(profile),
            Output::Plugin(done) => done.to_human(),
            Output::PluginCall(said) => said.to_human(p),
            Output::Guard(said) => said.to_human(p),
            Output::AdminPlugin(said) => said.to_human(p),
            Output::RootActs(read) => read.to_human(p),
            Output::Notices(n) => crate::notices::unseen_human(n, p),
            Output::Access(said) => said.to_human(p),
            Output::NoticeChoices(c) => crate::notices::choices_human(c, p),
            Output::NoticeSet { reason, way } => tr!("{reason}: from now on {way}. You are told of this once in the old way.\n", reason, way),
            Output::Log(done) => done.to_human(p),
            Output::PgoSubmitted { job } => {
                let bar = "=".repeat(55);
                tr!("{bar}\n  {title}\n  Job ID: {job}\n{bar}\n", bar, title = p.green(word!("PGO INSTRUMENTATION JOB SUBMITTED")), job = one_line(job))
            }
            Output::PgoUploaded(r) => {
                let bar = "=".repeat(55);
                tr!("{bar}\n  {title}\n  Merged Profile URL:   {merged_profile_url}\n  Optimization Job ID:  {optimization_job_id}\n{bar}\n", bar, title = p.green(word!("PGO PROFILES UPLOADED & MERGED")), merged_profile_url = one_line(&r.merged_profile_url), optimization_job_id = one_line(&r.optimization_job_id))
            }
            Output::LoggedIn { source, issuer } => tr!("Logged in via {source} ({issuer}).\n", source = source_word(source), issuer = one_line(issuer)),
            Output::LoggedOut { had_session: true } => tr!("Logged out; the refresh token was revoked.\n"),
            Output::LoggedOut { had_session: false } => tr!("No stored login to remove.\n"),
            Output::Version { cli } => tr!("koval {cli} (output schema {version})\n", cli, version = SCHEMA_VERSION),
            Output::Verified(v) => {
                let keys = match &v.keys {
                    koval_client::verify::KeySource::Pinned(f) => tr!("pinned ({f})", f = one_line(f)),
                    koval_client::verify::KeySource::Fetched(u) => tr!("fetched from {u}, not pinned", u = one_line(u)),
                };
                let mut out = tr!("{title} {artifact}\n  Bundle: {bundle}\n  Keys:   {keys}\n", title = p.green(word!("VERIFIED")), artifact = one_line(&v.artifact), bundle = one_line(&v.bundle), keys);
                out += &format!("  {}\n", revocation_line(&v.revocations, p));
                out += &v.report.statement.as_ref().map(statement_human).unwrap_or_default();
                for k in &v.report.skipped_keys {
                    out += &tr!("  Skipped key: {keyid}: {reason}\n", keyid = one_line(&k.keyid), reason = one_line(&k.reason));
                }
                for c in &v.report.checks {
                    out += &format!("  {}  {:40} {}\n", if c.ok { p.green("ok") } else { p.red(word!("FAIL")) }, one_line(&c.name), one_line(&c.detail));
                }
                out
            }
            Output::Document(v) => document_human(v, p),
        }
    }
}

/// What a verified statement says was built. It names no CPU: the machine
/// enters only as a digest of its profile.
fn statement_human(st: &Value) -> String {
    use koval_client::verify::statement;
    let shown = |s: Option<&str>| s.filter(|s| !s.is_empty()).map_or_else(|| word!("not stated").to_string(), one_line);
    let at = |pointer: &str| st.pointer(pointer).and_then(Value::as_str);
    let cache = st.pointer("/predicate/runDetails/byproducts").and_then(Value::as_array).and_then(|b| b.iter().find(|x| x["name"] == "koval:cache")?.pointer("/annotations/status")?.as_str());
    let how = match cache {
        Some("built") => word!("built by this job").to_string(),
        Some("cache_hit") => word!("served from the cache; the times are of this job, not of the compilation").to_string(),
        other => shown(other),
    };
    let target = shown(at("/predicate/buildDefinition/externalParameters/target"));
    tr!(
        "  Project: {project}\n  Commit:  {commit} (ref {git_ref})\n  Target:  {target}\n  Job:     {job}, {how}\n  Time:    {finished}\n  Builder: {builder} (koval-server {version})\n",
        project = shown(statement::source_repository(st)),
        commit = shown(statement::source_commit(st)),
        git_ref = shown(statement::source_ref(st)),
        target,
        job = shown(statement::job_id(st)),
        how,
        finished = shown(at("/predicate/runDetails/metadata/finishedOn")),
        builder = shown(at("/predicate/runDetails/builder/id")),
        version = shown(at("/predicate/runDetails/builder/version/koval-server"))
    )
}

pub(crate) fn revocation_line(r: &koval_client::verify::Revocations, p: Painter) -> String {
    use koval_client::verify::NotChecked;
    let from = one_line(r.from.as_deref().unwrap_or_default());
    let why = match r.reason {
        None => return tr!("Revocations: checked with {from}", from),
        Some(NotChecked::NotAsked) => tr!("the server was not asked"),
        Some(NotChecked::NoServer) => tr!("no server is configured"),
        Some(NotChecked::Unreachable) => tr!("no usable key list from the server: {error}", error = one_line(r.error.as_deref().unwrap_or_default())),
        Some(NotChecked::KeysNotListed) => tr!("the key list at {from} does not name the keys that signed", from),
    };
    tr!("Revocations: {not_checked} ({why}). A key revoked after your key file was saved is still accepted.", not_checked = p.red(word!("NOT CHECKED")), why)
}

fn status_human(job: &str, named: &str, s: &JobStatusView, p: Painter) -> String {
    let st = &s.status;
    let mut out = tr!("{job_word} {job}\n  Status:    {state}\n  Type:      {job_type}\n  Queued at: {queued_at}\n", job_word = p.bold(word!("Job")), job = one_line(job), state = p.status(&one_line(&st.status)), job_type = one_line(&st.job_type), queued_at = one_line(&st.queued_at));
    if let Some(x) = &st.started_at {
        out += &tr!("  Started:   {x}\n", x = one_line(x));
    }
    if let Some(x) = &st.finished_at {
        out += &tr!("  Finished:  {x}\n", x = one_line(x));
    }
    if let Some(x) = st.position {
        out += &tr!("  Position:  {x}\n", x);
    }
    if let Some(x) = s.reason(crate::suggest::shown(s)) {
        out += &tr!("  Error:     {title}\n", title = p.red(&plain(&x.show(lang::current()))));
    }
    if let Some(x) = &s.recipe {
        out += &tr!("  Recipe:    sha384 {x}\n", x = one_line(&x.sha384));
    }
    if let Some(x) = &s.artifact_sha256 {
        out += &tr!("  SHA-256:   {x}\n", x = one_line(x));
    }
    if let Some(m) = &s.build_metadata {
        out += &metadata_human(m, named, p);
    }
    out + &crate::guard::job_human(s, p)
}

/// The server's `build_metadata` in a few lines. Every member is optional;
/// of the reports written inside the build (`guest_report`), which the server
/// marks untrusted, only the numbers of assembly are shown, and as a report. `--json` carries the whole document.
fn metadata_human(m: &Value, job: &str, p: Painter) -> String {
    let mut out = String::new();
    let mut line = |label: &str, text: String| out.push_str(&format!("  {label:<10} {}\n", one_line(&text)));
    let count = |v: &Value| v.as_array().map_or(0, Vec::len);
    let texts = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    let mut warnings = Vec::new();
    let sw = &m["swarog"];
    if let Some(applied) = sw["applied"].as_bool() {
        line("SWARog:", swarog_line(applied, sw["decision"].as_str(), m));
    }
    // Files that can be run or unpacked and that the scan did not read
    // (absent from an older server).
    let unread = sw["unread"]["notable"].as_u64().unwrap_or(0);
    if let Some(scan) = sw["scan"].as_array().filter(|s| !s.is_empty()) {
        let outside: u64 = scan.iter().filter_map(|f| f["outside"].as_u64()).sum();
        let mut text = tr!("{count} file(s), {outside} instruction(s) outside the target CPU", count = scan.len(), outside);
        for (member, what) in [("guarded", word!("behind a CPUID test")), ("unproven", word!("not proven guarded"))] {
            if count(&sw[member]) > 0 {
                text += &tr!(", {count} file(s) with some {what}", count = count(&sw[member]), what);
            }
        }
        let unchecked = scan.iter().filter(|f| f["undecodable_reached"].as_u64().unwrap_or(0) > 0 || f["walk_cut"].as_bool() == Some(true)).count();
        if unchecked > 0 {
            text += &tr!(", {count} file(s) not fully checked", count = unchecked);
        }
        if unread > 0 {
            text += &tr!(", {count} other file(s) not read", count = unread);
        }
        line(word!("Scan:"), text);
    } else if unread > 0 {
        line(word!("Scan:"), tr!("{count} returned file(s) not read", count = unread));
    }
    let asm = &sw["guest_report"]["assembly"];
    if let (Some(replaced), Some(left)) = (asm["replaced"].as_u64(), asm["refused"].as_u64()) {
        line(
            word!("Assembly:"),
            tr!("the build reports {replaced} instruction(s) replaced, {left} left as they were (places: --json)", replaced, left),
        );
    }
    let inline = &sw["guest_report"]["inline_assembly"];
    if let (Some(replaced), Some(left), Some(kept)) = (inline["replaced"].as_u64(), inline["refused"].as_u64(), inline["kept"].as_u64()) {
        line(
            word!("Inline assembly:"),
            tr!("{replaced} block(s) replaced, {left} instruction(s) the target lacks left as they were, {kept} block(s) with nothing found, as the build reports (places: --json)", replaced, left, kept),
        );
    }
    let x87 = &sw["guest_report"]["x87"];
    let x87_types = x87["types"].as_array().filter(|t| !t.is_empty());
    if let Some(types) = x87_types {
        let has_f = types.iter().any(|v| v.as_str() == Some("float"));
        let has_d = types.iter().any(|v| v.as_str() == Some("double"));
        let kinds = match (has_f, has_d) {
            (true, true) => word!("float and double").to_string(),
            (true, false) => "float".to_string(),
            (false, true) => "double".to_string(),
            (false, false) => String::new(),
        };
        let modules = x87["modules"].as_u64().unwrap_or(0);
        let exact = x87["exact_mode"].as_bool().unwrap_or(false);
        let text = if exact {
            tr!("the build reports {modules} module(s) run {kinds} arithmetic on x87 (80-bit intermediates); low bits may differ from SSE/AVX (double is not exact yet)", modules, kinds)
        } else {
            tr!("the build reports {modules} module(s) run {kinds} arithmetic on x87 (80-bit intermediates); low bits may differ from SSE/AVX (set [swarog] x87 = \"exact\" for float; double is not exact yet)", modules, kinds)
        };
        line(word!("x87:"), text);
    } else if x87["float_exact_modules"].as_u64().unwrap_or(0) > 0 {
        let modules = x87["float_exact_modules"].as_u64().unwrap_or(0);
        line(word!("x87:"), tr!("the build reports {modules} module(s) with exact float rounding on x87", modules));
    }
    for e in sw["exceptions"].as_array().into_iter().flatten() {
        let t = |k: &str| e[k].as_str().unwrap_or("?").to_string();
        line(word!("Exception:"), tr!("{file} until {date}: {reason}", file = t("file"), date = t("until"), reason = t("reason")));
    }
    // The server's hint in the person's language; its English warning is then
    // left out. A verdict this client does not know keeps the server's words.
    let hint = swarog_hint(&sw["hint"], m);
    // The same for `notes`.
    let notes = crate::suggest::notes(&m["notes"]);
    let own = |w: &String| {
        (hint.is_some() && w.starts_with("SWARog hint: "))
            || (notes.is_some() && w.starts_with("Result note: "))
            || (x87_types.is_some() && w.starts_with("the build reports: ") && w.contains("on x87 (80-bit intermediates)"))
    };
    warnings.extend(texts(&sw["warnings"]).into_iter().chain(texts(&m["warnings"])).filter(|w| !own(w)).map(|w| said(m, &w).show(lang::current())));
    warnings.extend(notes.iter().flatten().cloned());
    let tt = &m["time_travel"];
    if let Some(verdict) = tt["verdict"].as_str() {
        line(word!("Time test:"), tr!("{verdict} (real time and {count} other instant(s))", verdict = verdict_word(verdict), count = count(&tt["instants"])));
        warnings.extend(texts(&tt["warnings"]).iter().map(|w| said(m, w).show(lang::current())));
    }
    if count(&m["source"]["submodules"]) > 0 {
        line(word!("Submodules:"), format!("{}", count(&m["source"]["submodules"])));
    }
    for s in m["source"]["fetch"].as_array().into_iter().flatten().take(32) {
        let t = |k: &str| s[k].as_str().unwrap_or("?").to_string();
        line(word!("Fetched:"), format!("{} {} {}", t("name"), t("digest"), t("url")));
    }
    if let Some(v) = m["c_target"]["glibc_required"].as_str() {
        line(word!("Needs:"), tr!("glibc {v} or newer", v));
    }
    for w in warnings {
        out.push_str(&format!("  {} {}\n", p.yellow(word!("warning:")), one_line(&w)));
    }
    // One line each, so that the lines of koval.toml can be copied as they are.
    for (indent, text) in hint.into_iter().chain(crate::suggest::block(&m["suggestions"], job)).flatten() {
        out.push_str(&format!("{:indent$}{}\n", "", one_line(&text)));
    }
    out
}

/// `build_metadata.swarog.hint` as `(indent, line)`: what SWARog can do for a
/// Rust project that is only scanned, and how to switch it on.
fn swarog_hint(h: &Value, metadata: &Value) -> Option<Vec<(usize, String)>> {
    let list = |k: &str| h[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>().join(", ");
    let head = match h["verdict"].as_str()? {
        "can_help" => tr!("SWARog can be switched on for this project to replace these instructions (by default a Rust project is only checked)."),
        "may_help" => tr!("SWARog can be switched on for this project, but it may not remove all of these instructions."),
        "cannot_help" => tr!("Switching SWARog on would not help here."),
        _ => return None,
    };
    let mut lines = vec![(2, format!("SWARog: {head}"))];
    for reason in h["reasons"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let text = match reason {
            "no_swarog_in_image" => tr!("The server's Rust build image has no SWARog."),
            "swarog_plugin_stopped" => tr!("This server cannot use SWARog now: {why}.", why = said(metadata, h["plugin_stopped"].as_str().unwrap_or("?"))),
            "image_unreadable" => tr!("The server could not tell whether its Rust build image has SWARog."),
            "no_replacement" => tr!("SWARog has no replacement for: {features}.", features = list("features_without_replacement")),
            "unknown_features" => tr!("For some of the features it is not known whether SWARog replaces them."),
            "opt_in" => tr!("Some need an opt-in that changes what the program does: {keys} (see docs/koval-toml.md).", keys = list("opt_ins")),
            "precompiled_std" => tr!("Some are in the precompiled part of the standard library, which SWARog does not reach."),
            "std_32_bit" => tr!("On a CPU without CMOV or SSE2 the precompiled standard library may hold such instructions too, which SWARog does not reach."),
            "not_all_listed" => tr!("There are more places than were examined, so where all of them come from is unknown."),
            "not_fully_checked" => tr!("Part of the result could not be checked, and SWARog does not change that."),
            "outside_rust_code" => tr!("Some are not in Rust functions (C or assembly built with the project, or a #[no_mangle] function): SWARog may not reach them."),
            "no_symbols" => tr!("Some are in code without function names, so where they come from is unknown."),
            other => other.to_string(),
        };
        lines.push((4, text));
    }
    if let Some((toml, option)) = hinted_table(h) {
        lines.push((4, tr!("SWARog does not reach prebuilt objects. In .S files it replaces only ordinary instructions and SSE3 to SSE4.2, in inline assembly only blocks of one such instruction, if the build image is new enough.")));
        lines.push((4, tr!("In koval.toml (change the [swarog] table if the project has one):")));
        let warns = toml.iter().any(|l| l.starts_with("on_violation"));
        lines.extend(toml.into_iter().map(|l| (6, l)));
        if let Some(option) = option {
            lines.push((4, tr!("Or for one build: {command}", command = format!("koval build <project> {option}"))));
        }
        lines.push((4, if warns {
            tr!("What remains outside the target stays a warning; if SWARog refuses an instruction, the build fails (KV-B0003) and you can take these lines out again.")
        } else {
            tr!("If instructions outside the target remain after that, the job fails (KV-B0002).")
        }));
    }
    Some(lines)
}

/// The `[swarog]` table of the server's hint, line by line, and the options of
/// `koval build` that ask for the same, if it has some. Both are written here
/// from the values: nothing of the server's text is shown to be copied. `None`
/// for a table with anything else in it.
fn hinted_table(h: &Value) -> Option<(Vec<String>, Option<String>)> {
    let all: toml::Table = toml::from_str(h["koval_toml"].as_str()?).ok()?;
    let table = all.get("swarog").filter(|_| all.len() == 1)?.as_table()?;
    let (mut enable, mut warns, mut allow) = (None, false, Vec::new());
    for (key, value) in table {
        match (key.as_str(), value) {
            ("enable", toml::Value::Boolean(true)) => enable = Some("true"),
            ("enable", toml::Value::String(s)) if s == "auto" => enable = Some("auto"),
            ("on_violation", toml::Value::String(s)) if s == "warn" => warns = true,
            ("allow", toml::Value::Array(keys)) => allow = keys.iter().map(|k| k.as_str().filter(|k| crate::suggest::opt_in(k))).collect::<Option<Vec<_>>>()?,
            _ => return None,
        }
    }
    let enable = enable?;
    let mut lines = vec!["[swarog]".to_string(), if enable == "auto" { "enable = \"auto\"".to_string() } else { "enable = true".to_string() }];
    if warns {
        lines.push("on_violation = \"warn\"".to_string());
    }
    if !allow.is_empty() {
        lines.push(format!("allow = [{}]", allow.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", ")));
    }
    // A request cannot set `on_violation`.
    let option = (h["build_option"].is_string() && !warns).then(|| allow.iter().fold(format!("--swarog {enable}"), |o, k| format!("{o} --swarog-allow {k}")));
    Some((lines, option))
}

/// Free-form documents (schema, explain) render as indented lines.
fn document_human(v: &Value, p: Painter) -> String {
    match v.get("type").and_then(|t| t.as_str()) {
        Some("explain") => format!(
            "{}  {}\n  {}: {} ({})\n  {}\n  {}: {}\n",
            p.bold(v["code"].as_str().unwrap_or("")),
            v["name"].as_str().unwrap_or(""),
            word!("Exit code"),
            v["exit"],
            v["class"].as_str().unwrap_or(""),
            explained(v, "summary"),
            word!("Fix"),
            explained(v, "hint")
        ),
        _ => plain(&serde_json::to_string_pretty(v).unwrap_or_default()) + "\n",
    }
}

/// ASCII table. `caps[i]` is the maximum width of column i (0 = unlimited).
pub(crate) fn table(headers: &[&str], rows: Vec<Vec<String>>, caps: &[usize], p: Painter, style: impl Fn(usize, &str) -> String) -> String {
    // Cells hold names and URLs that other people chose.
    let rows: Vec<Vec<String>> = rows.into_iter().map(|r| r.iter().map(|c| one_line(c)).collect()).collect();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    for (i, cap) in caps.iter().enumerate() {
        if *cap > 0 && widths[i] > *cap {
            widths[i] = *cap;
        }
    }
    let mut divider = String::new();
    for w in &widths {
        divider.push('+');
        divider.push_str(&"-".repeat(w + 2));
    }
    divider.push_str("+\n");
    let line = |cells: Vec<String>| {
        let mut s = String::new();
        for c in cells {
            s.push_str("| ");
            s.push_str(&c);
            s.push(' ');
        }
        s.push_str("|\n");
        s
    };
    let fit = |text: &str, w: usize| -> String {
        let t: String = text.chars().take(w).collect();
        format!("{t:w$}")
    };
    let mut out = divider.clone();
    out += &line(headers.iter().enumerate().map(|(i, h)| p.bold(&fit(h, widths[i]))).collect());
    out += &divider;
    for r in &rows {
        out += &line(r.iter().enumerate().map(|(i, c)| {
            let cell = fit(c, widths[i]);
            // Style the trimmed text, keep the padding outside the escape codes.
            let trimmed = cell.trim_end();
            let pad = &cell[trimmed.len()..];
            format!("{}{}", style(i, trimmed), pad)
        }).collect());
    }
    out += &divider;
    out
}

/// JSON document for an error.
pub fn error_json(e: &KovalError) -> Value {
    let exit = e.exit();
    let mut v = doc(
        "error",
        json!({
            "code": e.code.code(),
            "class": exit.class(),
            "exit": exit.code(),
            "message": e.message,
            "hint": e.effective_hint(),
            "retryable": exit.retryable(),
            "docs": format!("koval explain {}", e.code.code()),
        }),
    );
    if let Some(s) = e.retry_after_s {
        v["retry_after_s"] = json!(s);
    }
    if let Some(s) = e.http_status {
        v["http_status"] = json!(s);
    }
    if let Some(d) = &e.details {
        v["details"] = d.clone();
    }
    v
}

pub fn error_human(e: &KovalError, p: Painter) -> String {
    let mut s = format!("{} [{}] {}\n", p.red(word!("Error")), e.code.code(), plain(&e.message_text().show(lang::current())));
    s += &format!("{} {}\n", p.dim(word!("Hint:")), plain(&e.effective_hint_text().show(lang::current())));
    if let Some(r) = e.retry_after_s {
        s += &format!("{} {r}s\n", p.dim(word!("Retry after:")));
    }
    s
}

/// The renderer for one process invocation.
pub struct Renderer {
    pub mode: Mode,
}

impl Renderer {
    pub fn painter(&self) -> Painter {
        Painter(self.mode.color)
    }

    fn stdout(&self) -> anstream::AutoStream<std::io::Stdout> {
        anstream::AutoStream::new(std::io::stdout(), if self.mode.color { anstream::ColorChoice::Always } else { anstream::ColorChoice::Never })
    }

    fn stderr(&self) -> anstream::AutoStream<std::io::Stderr> {
        anstream::AutoStream::new(std::io::stderr(), if self.mode.color { anstream::ColorChoice::Always } else { anstream::ColorChoice::Never })
    }

    /// Print a result (stdout): one JSON line in agent mode, text otherwise.
    pub fn emit(&self, out: &Output) {
        use std::io::Write;
        let mut w = self.stdout();
        let _ = if self.mode.json {
            writeln!(w, "{}", crate::eventlog::mark(out.to_json()))
        } else {
            write!(w, "{}", out.to_human(self.painter()))
        };
    }

    /// Print an error. Agent mode: JSON document on stdout (the single
    /// document contract); human mode: text on stderr.
    pub fn emit_error(&self, e: &KovalError) {
        use std::io::Write;
        if self.mode.json {
            let _ = writeln!(self.stdout(), "{}", error_json(e));
        } else {
            let _ = write!(self.stderr(), "{}", error_human(e, self.painter()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use koval_client::error::ErrorCode;

    fn jobs() -> Vec<JobSummary> {
        vec![JobSummary {
            id: "j_1".into(),
            project: "https://example.invalid/p.git".into(),
            git_ref: "main".into(),
            status: "done".into(),
            queued_at: "2026-01-01T00:00:00Z".into(),
            started_at: None,
            finished_at: None,
            guard: None,
        }]
    }

    #[test]
    fn human_never_shows_data_missing_from_json() {
        // Every cell shown in the human table must be present in the JSON.
        let o = Output::Jobs(jobs());
        let json = o.to_json().to_string();
        let human = o.to_human(Painter(false));
        for cell in ["j_1", "https://example.invalid/p.git", "main", "done", "2026-01-01T00:00:00Z"] {
            assert!(human.contains(cell) && json.contains(cell), "{cell}");
        }
    }

    #[test]
    fn json_documents_carry_schema_and_type() {
        let outs = vec![
            Output::Jobs(jobs()),
            Output::Tokens(vec![]),
            Output::TokenDeleted { id: 3 },
            Output::TokenRestored { id: 3 },
            Output::Webhooks(vec![]),
            Output::InstallCode(koval_client::InstallCode { id: 1, code: "ABCD-EFGH".into(), expires_in: 600, server: "http://127.0.0.1:1".into(), project: "p".into(), git_ref: "main".into(), command: "curl".into() }),
            Output::InstallCodes(vec![]),
            Output::InstallWithdrawn { id: 1 },
            Output::WebhookDeleted { id: 1 },
            Output::PgoSubmitted { job: "j".into() },
            Output::Version { cli: "0.1.0" },
            Output::LoggedIn { source: "device flow", issuer: "i".into() },
            Output::LoggedOut { had_session: true },
            Output::ConfigSaved { key: "server_url", value: "http://x".into() },
            Output::Config { path: "p".into(), server_url: None, token_set: false, oidc_issuer: None, oidc_issuer_source: None },
        ];
        for o in outs {
            let v = o.to_json();
            assert_eq!(v["schema"], 1, "{:?}", o);
            assert_eq!(v["type"], o.kind());
        }
    }

    #[test]
    fn the_scan_line_names_files_that_were_not_fully_checked() {
        let m = json!({"swarog": {"scan": [{"outside": 0, "undecodable_reached": 2}, {"outside": 0, "undecodable": 5}]}});
        let text = metadata_human(&m, "j1", Painter(false));
        assert!(text.contains("2 file(s), 0 instruction(s) outside the target CPU, 1 file(s) not fully checked"), "{text}");
        let cut = json!({"swarog": {"scan": [{"outside": 0, "walk_cut": true}]}});
        assert!(metadata_human(&cut, "j1", Painter(false)).contains("1 file(s) not fully checked"));
        let table = json!({"swarog": {"scan": [{"outside": 0, "undecodable": 5, "undecodable_reached": 0}]}});
        assert!(!metadata_human(&table, "j1", Painter(false)).contains("not fully checked"));
        let asm = serde_json::json!({ "swarog": { "applied": true, "guest_report": { "assembly": { "replaced": 72, "refused": 3 } } } });
        assert!(metadata_human(&asm, "j1", Painter(false)).contains("reports 72 instruction(s) replaced, 3 left"));
        let inline = json!({"swarog": {"applied": true, "guest_report": {"inline_assembly": {"replaced": 4, "refused": 1, "kept": 9, "sites": []}}}});
        let text = metadata_human(&inline, "j1", Painter(false));
        assert!(text.contains("4 block(s) replaced, 1 instruction(s)") && text.contains("9 block(s) with nothing found"), "{text}");
    }

    #[test]
    fn the_x87_line_reports_unrounded_types_and_exact_float_mode() {
        let fast = json!({"swarog": {"applied": true, "warnings": ["the build reports: 2 module(s) run float and double arithmetic on x87 (80-bit intermediates); low bits may differ from SSE/AVX (set [swarog] x87 = \"exact\" (or SWAROG_X87=exact) for exact float rounding; double is not exact yet)"], "guest_report": {"x87": {"modules": 2, "types": ["double", "float"], "float_exact_modules": 0, "exact_mode": false}}}});
        let text = metadata_human(&fast, "j1", Painter(false));
        assert!(text.contains("x87:") && text.contains("2 module(s)") && text.contains("float and double") && text.contains("x87 = \"exact\""), "{text}");
        assert!(!text.contains("warning:"), "server duplicate warning should be hidden when x87 line is shown: {text}");
        let exact_f = json!({"swarog": {"applied": true, "guest_report": {"x87": {"modules": 0, "types": [], "float_exact_modules": 3, "exact_mode": true}}}});
        let text = metadata_human(&exact_f, "j1", Painter(false));
        assert!(text.contains("3 module(s) with exact float rounding on x87"), "{text}");
    }

    #[test]
    fn the_swarog_hint_is_shown_with_lines_that_can_be_copied() {
        let server = "SWARog hint: SWARog can be switched on...\n[swarog]";
        let m = |verdict: &str| json!({"swarog": {"warnings": ["x cannot execute", server], "hint": {
            "verdict": verdict, "reasons": ["opt_in"], "features_without_replacement": [], "opt_ins": ["rtm-abort"],
            "koval_toml": "[swarog]\nenable = \"auto\"\nallow = [\"rtm-abort\"]", "build_option": "--swarog auto --swarog-allow rtm-abort"}}});
        let text = metadata_human(&m("can_help"), "j1", Painter(false));
        assert!(text.contains("x cannot execute") && !text.contains("SWARog hint:"), "{text}");
        assert!(text.contains("can be switched on") && text.contains("changes what the program does: rtm-abort"), "{text}");
        assert!(text.contains("\n      [swarog]\n      enable = \"auto\"\n      allow = [\"rtm-abort\"]\n"), "{text}");
        assert!(text.contains("koval build <project> --swarog auto --swarog-allow rtm-abort") && text.contains("KV-B0002"), "{text}");
        let mut warn = m("may_help");
        warn["swarog"]["hint"]["koval_toml"] = json!("[swarog]\nenable = true\non_violation = \"warn\"");
        assert!(metadata_human(&warn, "j1", Painter(false)).contains("KV-B0003"));
        // A verdict from a newer server: its own words.
        assert!(metadata_human(&m("new"), "j1", Painter(false)).contains("SWARog hint:"));
    }

    #[test]
    fn the_swarog_hint_shows_only_keys_and_words_it_knows() {
        let shown = |toml: &str, option: &str| {
            let m = json!({"swarog": {"hint": {"verdict": "can_help", "koval_toml": toml, "build_option": option}}});
            metadata_human(&m, "j1", Painter(false))
        };
        let auto = "[swarog]\nenable = \"auto\"";
        // The command is made from the table, whatever the server's line says.
        let text = shown(auto, "--swarog auto; echo marker");
        assert!(text.contains("koval build <project> --swarog auto\n") && !text.contains("marker"), "{text}");
        for toml in ["[swarog]\nenable = \"auto\"\nallow = [\"x; echo marker\"]", "[swarog]\nenable = false # marker", "[swarog]\nmarker = 1", "[marker]\nx = 1", "$(marker)"] {
            let text = shown(toml, "--swarog auto");
            assert!(text.contains("can be switched on") && !text.contains("marker") && !text.contains("koval build <project>"), "{text}");
        }
    }

    #[test]
    fn the_scan_line_counts_files_that_were_not_read() {
        let shown = |m: Value| metadata_human(&m, "j1", Painter(false));
        let m = json!({"swarog": {"scan": [{"outside": 0}], "unread": {"total": 9, "notable": 2}}});
        assert!(shown(m).contains("1 file(s), 0 instruction(s) outside the target CPU, 2 other file(s) not read"));
        let only = json!({"swarog": {"scan": [], "unread": {"total": 2, "notable": 2}}});
        assert!(shown(only).contains("2 returned file(s) not read"));
        // Headers and texts only, and the metadata of an older server.
        for quiet in [json!({"total": 9, "notable": 0}), Value::Null] {
            let m = json!({"swarog": {"scan": [{"outside": 0}], "unread": quiet}});
            assert!(!shown(m).contains("not read"));
        }
    }

    #[test]
    fn jobs_json_shape() {
        let v = Output::Jobs(jobs()).to_json();
        assert_eq!(v["type"], "jobs");
        assert_eq!(v["count"], 1);
        assert_eq!(v["jobs"][0]["id"], "j_1");
        assert_eq!(v["jobs"][0]["git_ref"], "main");
    }

    #[test]
    fn error_json_shape() {
        let mut e = KovalError::new(ErrorCode::RateLimited, "slow down");
        e.retry_after_s = Some(9);
        let v = error_json(&e);
        assert_eq!(v["schema"], 1);
        assert_eq!(v["type"], "error");
        assert_eq!(v["code"], "KV-R0001");
        assert_eq!(v["class"], "rate_limited");
        assert_eq!(v["exit"], 11);
        assert_eq!(v["retryable"], true);
        assert_eq!(v["retry_after_s"], 9);
        assert_eq!(v["docs"], "koval explain KV-R0001");
    }


    #[test]
    fn plain_painter_emits_no_escape_codes_and_color_does() {
        let o = Output::Jobs(jobs());
        assert!(!o.to_human(Painter(false)).contains('\x1b'));
        assert!(o.to_human(Painter(true)).contains('\x1b'));
    }

    #[test]
    fn table_truncates_multibyte_without_panic() {
        let rows = vec![vec!["héllo wörld".to_string()]];
        let t = table(&["X"], rows, &[4], Painter(false), |_, c| c.to_string());
        assert!(t.contains("héll"));
    }
}
