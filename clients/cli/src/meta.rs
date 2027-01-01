//! `koval schema` and `koval explain`: machine-readable self description.

use crate::render::Output;
use clap::Command;
use koval_client::error::{ErrorCode, ExitCode, KovalError};
use koval_client::text;
use koval_client::SCHEMA_VERSION;
use serde_json::{json, Value};

/// Output document types: (type, command that emits it, top-level fields).
pub const OUTPUT_TYPES: &[(&str, &str, &[&str])] = &[
    ("config_saved", "config set-server|set-issuer", &["key", "value"]),
    ("config", "config show", &["path", "server_url", "token_set", "oidc_issuer", "oidc_issuer_source"]),
    ("tokens", "token list", &["count", "tokens"]),
    ("token_deleted", "token delete", &["id"]),
    ("token_restored", "token restore", &["id"]),
    ("jobs", "job list", &["count", "jobs"]),
    ("job_status", "job status", &["job", "status", "queued_at", "started_at", "finished_at", "error_msg", "error_text", "position", "job_type", "recipe", "artifact_sha256", "build_metadata", "guard", "guard_now"]),
    ("status", "build --wait, job wait, job log --follow (NDJSON event)", &["job", "status", "position"]),
    ("result", "job wait (final NDJSON line), build --wait", &["job", "status", "queued_at", "finished_at", "error_msg", "error_text", "recipe", "artifact_sha256", "build_metadata", "guard", "guard_now"]),
    ("recipe_written", "job status --write-recipe", &["job", "path", "command"]),
    ("build_submitted", "build (with --wait the first NDJSON line)", &["job", "project", "git_ref", "recipe"]),
    ("downloaded", "job download, build --output", &["job", "file", "bytes", "sha256", "checked", "extracted", "programs", "verify_command", "signature"]),
    ("job_cancel", "job cancel", &["job", "status"]),
    ("job_log", "job log", &["job", "lines"]),
    ("connection", "build --wait, job wait, job log --follow (NDJSON event: the server does not answer, then answers again)", &["job", "state", "code", "message"]),
    ("log", "build --wait, job log --follow (NDJSON event)", &["job", "seq", "first", "lines"]),
    ("gap", "build --wait, job log --follow (NDJSON event: lines the client missed)", &["job", "from", "to"]),
    ("reset", "build --wait, job log --follow (NDJSON event: discard the lines so far, the full log follows)", &["job", "reason"]),
    ("log_end", "job log --follow (final NDJSON line, job done)", &["job", "status"]),
    ("webhook_created", "webhook create", &["webhook"]),
    ("install_code", "install-code", &["id", "code", "expires_in", "server", "project", "ref", "command"]),
    ("install_codes", "install-code --list", &["count", "codes"]),
    ("install_code_withdrawn", "install-code --withdraw", &["id"]),
    ("computer_added", "computer add", &["name", "server", "key", "file"]),
    ("computer_removed", "computer remove", &["id", "key_deleted"]),
    ("phone_added", "phone add", &["id"]),
    ("phone_removed", "phone remove", &["id"]),
    ("acts", "approve", &["count", "acts"]),
    ("act_asked", "act ask; admin plugin authorize, block, remove, policy, publisher (exit 13: nothing has happened yet, a person approves it)", &["act", "number", "status", "message", "text", "link", "koval", "until", "interval"]),
    ("act_ended", "act wait", &["number", "status"]),
    ("unlocked", "unlock", &["server", "level", "until", "idle"]),
    ("locked", "lock", &["was_open"]),
    ("factors", "computer list", &["address", "identity", "person", "key_made_for", "count", "factors"]),
    ("webhooks", "webhook list", &["count", "webhooks"]),
    ("webhook_deleted", "webhook delete", &["id"]),
    ("pgo_submitted", "pgo instrument", &["job"]),
    ("pgo_uploaded", "pgo upload", &["merged_profile_url", "optimization_job"]),
    ("logged_in", "login", &["source", "issuer"]),
    ("logged_out", "logout", &["had_session"]),
    ("version", "version", &["cli"]),
    ("plugin_keys", "plugin keygen", &["publisher", "publisher_file", "keys"]),
    ("plugin_packed", "plugin pack", &["file", "bytes", "id", "version", "digest"]),
    ("plugin_signed", "plugin sign", &["file", "bytes", "id", "version", "digest", "publisher"]),
    ("plugin_check", "plugin check (exit 0 nothing found, 5 warnings, 20 errors, 21 not all judged)", &["result", "plugin", "signature", "against", "totals", "truncated", "findings"]),
    ("plugins", "plugin call (without an address)", &["plugins"]),
    ("plugin_answer", "plugin call", &["plugin", "route", "job", "complete", "items", "total", "next", "value"]),
    ("events", "log", &["count", "events", "more", "damaged", "log_writable"]),
    ("events_check", "log check (exit 0 whole, 20 broken or nothing to check)", &["folder", "result", "classes", "broken", "unfinished"]),
    ("hardware_profile", "probe", &["profile"]),
    ("build_plan", "plan", &["project", "git_ref", "commit", "submodules", "fetch", "backend", "build_system", "job_type", "target", "sandbox", "image", "plugins", "toolchain", "source_date_epoch", "flags", "settings", "recipe", "cache_defines", "swarog", "link_rules", "time_travel", "cache", "warnings", "guard"]),
    ("guard_status", "guard status", &["policy", "database", "last_update", "builds_compared_at", "builds_without_list", "open_alerts", "taken_back", "server"]),
    ("guard_check", "guard check (exit 5 when the policy would refuse the build)", &["project", "git_ref", "commit", "guard"]),
    ("guard_alerts", "guard alerts", &["count", "alerts"]),
    ("guard_exception", "guard allow", &["id", "project", "package", "binary", "advisory", "component", "version", "reason", "until", "made_at", "by_admin", "active", "ended_why", "given_by"]),
    ("guard_exceptions", "guard allowed", &["count", "exceptions"]),
    ("root_acts", "admin root", &["count", "acts"]),
    ("notices", "admin notices", &["unseen_acts", "acts", "notices"]),
    ("notice_choices", "admin notices settings", &["mail_server", "address", "choices"]),
    ("notice_set", "admin notices set", &["reason", "way"]),
    ("access", "access", &["issuer", "number", "has_role", "waiting_since"]),
    ("access_requested", "access request", &["id", "number"]),
    ("access_requests", "admin access requests", &["count", "mail_server", "mail_trouble", "requests"]),
    ("access_request_closed", "admin access close", &["id"]),
    ("invitation", "admin access invite", &["id", "password", "expires_at"]),
    ("invitations", "admin access invitations", &["count", "invitations"]),
    ("invitation_withdrawn", "admin access withdraw", &["id"]),
    ("guard_parts", "guard parts", &["job", "guard", "guard_now", "components"]),
    ("admin_plugins", "admin plugin list", &["plugins", "publishers", "policy"]),
    ("admin_plugin", "admin plugin show", &["plugin", "manifest", "unreadable", "in_use", "difference", "findings", "jobs"]),
    ("admin_plugin_imported", "admin plugin import", &["digest", "id", "version", "state", "result"]),
    ("admin_plugin_thrown_away", "admin plugin throw-away", &["digest"]),
    ("admin_plugin_disabled", "admin plugin disable", &["digest"]),
    ("guard_exception_ended", "guard disallow", &["id"]),
    ("verified", "verify", &["verified", "artifact", "bundle", "keys", "revocations", "checks", "skipped_keys", "statement"]),
    ("schema", "schema", &["cli", "commands", "exit_codes", "errors", "output_types"]),
    ("explain", "explain", &["code", "name", "class", "exit", "summary", "hint"]),
    ("error", "any command on failure", &["code", "class", "exit", "message", "hint", "retryable", "docs", "retry_after_s", "http_status", "details"]),
];

/// Commands that are designed but not implemented; they fail with KV-U0003.
pub const NOT_YET: &[&str] = &[];

fn command_json(c: &Command) -> Value {
    let args: Vec<Value> = c
        .get_arguments()
        .filter(|a| a.get_id() != "help" && a.get_id() != "version" && !a.is_hide_set())
        .map(|a| {
            json!({
                "id": a.get_id().as_str(),
                "long": a.get_long(),
                "required": a.is_required_set(),
                "positional": a.is_positional(),
                "takes_value": a.get_action().takes_values(),
                "default": a.get_default_values().iter().map(|v| v.to_string_lossy().into_owned()).collect::<Vec<_>>(),
                "help": a.get_help().map(|h| h.to_string()),
            })
        })
        .collect();
    let subs: Vec<Value> = c.get_subcommands().filter(|s| s.get_name() != "help").map(command_json).collect();
    json!({
        "name": c.get_name(),
        "about": c.get_about().map(|a| a.to_string()),
        "implemented": !NOT_YET.contains(&c.get_name()),
        "args": args,
        "subcommands": subs,
    })
}

fn exit_codes() -> Value {
    let all = [
        ExitCode::Ok, ExitCode::BuildFailed, ExitCode::Usage, ExitCode::Policy, ExitCode::Auth, ExitCode::NotFound,
        ExitCode::Infra, ExitCode::RateLimited, ExitCode::Timeout, ExitCode::Pending, ExitCode::Cancelled,
        ExitCode::VerifyFailed, ExitCode::Interrupted,
    ];
    Value::Array(all.iter().map(|e| json!({ "exit": e.code(), "class": e.class(), "retryable": e.retryable() })).collect())
}

fn errors() -> Value {
    Value::Array(
        ErrorCode::all()
            .map(|i| json!({ "code": i.code, "name": i.name, "exit": i.exit.code(), "class": i.exit.class(), "summary": i.summary }))
            .collect(),
    )
}

fn output_types() -> Value {
    Value::Array(OUTPUT_TYPES.iter().map(|(t, c, f)| json!({ "type": t, "command": c, "fields": f })).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    All,
    Commands,
    Errors,
}

/// `koval schema [--commands|--errors|--output <type>]`.
pub fn schema(root: &Command, section: Section, output: Option<&str>) -> Result<Output, KovalError> {
    if let Some(t) = output {
        let e = OUTPUT_TYPES
            .iter()
            .find(|(n, _, _)| *n == t)
            .ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, text!("unknown output type '{t}'", t)).with_hint(text!("Run: koval schema (lists output_types).")))?;
        return Ok(Output::Document(json!({
            "schema": SCHEMA_VERSION, "type": "schema", "output_type": e.0, "command": e.1, "fields": e.2,
            "note": "Every document also carries \"schema\" and \"type\"; unknown fields must be ignored.",
        })));
    }
    let mut v = json!({ "schema": SCHEMA_VERSION, "type": "schema", "cli": env!("CARGO_PKG_VERSION") });
    if matches!(section, Section::All | Section::Commands) {
        v["commands"] = Value::Array(root.get_subcommands().filter(|s| s.get_name() != "help").map(command_json).collect());
        let mut built = root.clone();
        built.build();
        // Also clap's own texts (`--help`, the `help` command), for scripts/lang.py.
        let own = built.get_arguments().filter_map(|a| a.get_help()).chain(built.get_subcommands().filter(|s| s.get_name() == "help").filter_map(|s| s.get_about()));
        let mut help: Vec<String> = root.get_about().into_iter().chain(own).map(|h| h.to_string()).collect();
        help.dedup();
        v["global_help"] = json!(help);
        v["global_flags"] = json!(["--json", "--color <auto|always|never>", "--no-input"]);
        v["env"] = json!({ "KOVAL_TOKEN": "a break-glass token, or an access token of the identity provider", "KOVAL_SERVER": "server URL", "KOVAL_OUTPUT": "json for agent mode", "NO_COLOR": "disable color", "KOVAL_LANG": "language of text for people, such as pl or en", "KOVAL_CONFIG": "config file path", "KOVAL_OIDC_ISSUER": "issuer address of the identity provider", "KOVAL_OIDC_CLIENT_ID": "service-account client id", "KOVAL_OIDC_CLIENT_SECRET_FILE": "file holding the service-account secret", "KOVAL_OIDC_SESSION": "path of the stored login" });
    }
    if matches!(section, Section::All | Section::Errors) {
        v["exit_codes"] = exit_codes();
        v["errors"] = errors();
    }
    if section == Section::All {
        v["output_types"] = output_types();
    }
    Ok(Output::Document(v))
}

/// `koval explain <KV-code>`.
pub fn explain(code: &str) -> Result<Output, KovalError> {
    let i = ErrorCode::lookup(code).ok_or_else(|| {
        KovalError::new(ErrorCode::UsageGeneric, text!("unknown error code '{code}'", code)).with_hint(text!("Run: koval schema --errors"))
    })?;
    Ok(Output::Document(json!({
        "schema": SCHEMA_VERSION, "type": "explain", "code": i.code, "name": i.name, "class": i.exit.class(),
        "exit": i.exit.code(), "retryable": i.exit.retryable(), "summary": i.summary, "hint": i.hint,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn explain_known_and_unknown() {
        let v = explain("kv-a0002").unwrap().to_json();
        assert_eq!(v["type"], "explain");
        assert_eq!(v["exit"], 6);
        assert_eq!(explain("KV-Z0000").unwrap_err().code, ErrorCode::UsageGeneric);
    }

    #[test]
    fn schema_lists_commands_errors_and_outputs() {
        let root = crate::Cli::command();
        let v = schema(&root, Section::All, None).unwrap().to_json();
        assert_eq!(v["schema"], 1);
        let names: Vec<&str> = v["commands"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        for n in ["build", "config", "token", "job", "webhook", "pgo", "schema", "explain", "plan", "login", "logout"] {
            assert!(names.contains(&n), "missing {n}");
        }
        let plan = v["commands"].as_array().unwrap().iter().find(|c| c["name"] == "plan").unwrap();
        assert_eq!(plan["implemented"], true);
        let fields = OUTPUT_TYPES.iter().find(|(t, _, _)| *t == "build_plan").unwrap().2;
        // the contract lists every field of the document
        let doc = serde_json::to_value(schema::plan::BuildPlan { fetch: vec![Default::default()], plugins: vec![Default::default()], guard: Some(Default::default()), ..Default::default() }).unwrap();
        let mut have: Vec<&str> = doc.as_object().unwrap().keys().map(String::as_str).filter(|k| !["schema", "type"].contains(k)).collect();
        let mut want = fields.to_vec();
        have.sort_unstable();
        want.sort_unstable();
        assert_eq!(have, want);
        assert!(v["errors"].as_array().unwrap().len() >= 10);
        assert!(schema(&root, Section::All, Some("jobs")).is_ok());
        assert!(schema(&root, Section::All, Some("nope")).is_err());
    }

    #[test]
    fn every_output_type_in_registry_is_documented_once() {
        let mut seen = std::collections::HashSet::new();
        for (t, _, _) in OUTPUT_TYPES {
            assert!(seen.insert(*t));
        }
        for t in ["jobs", "tokens", "webhooks", "error", "job_status", "result", "status"] {
            assert!(seen.contains(t), "{t}");
        }
    }
}
