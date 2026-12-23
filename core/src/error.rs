//! Error type with stable machine codes (`KV-xxxx`) and exit-code mapping.
//!
//! Codes never change meaning once released. Exit codes keep the plugin
//! contract: 0 ok, 1 build failed, 2 usage/environment, 5 policy refusal;
//! 3 and 4 are reserved and never used.

use crate::lang::Text;
use serde::Serialize;
use std::fmt;

/// Process exit codes (design table 5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum ExitCode {
    Ok = 0,
    BuildFailed = 1,
    Usage = 2,
    Policy = 5,
    Auth = 6,
    NotFound = 7,
    Infra = 10,
    RateLimited = 11,
    Timeout = 12,
    Pending = 13,
    Cancelled = 14,
    VerifyFailed = 20,
    Interrupted = 130,
}

impl ExitCode {
    pub fn code(self) -> i32 {
        self as u8 as i32
    }

    /// Stable lowercase class name used in JSON (`"class"`).
    pub fn class(self) -> &'static str {
        match self {
            ExitCode::Ok => "ok",
            ExitCode::BuildFailed => "build_failed",
            ExitCode::Usage => "usage",
            ExitCode::Policy => "policy",
            ExitCode::Auth => "auth",
            ExitCode::NotFound => "not_found",
            ExitCode::Infra => "infra",
            ExitCode::RateLimited => "rate_limited",
            ExitCode::Timeout => "timeout",
            ExitCode::Pending => "pending",
            ExitCode::Cancelled => "cancelled",
            ExitCode::VerifyFailed => "verify_failed",
            ExitCode::Interrupted => "interrupted",
        }
    }

    /// Whether retrying the same request may succeed.
    pub fn retryable(self) -> bool {
        matches!(self, ExitCode::Infra | ExitCode::RateLimited | ExitCode::Timeout | ExitCode::Pending)
    }
}

/// Stable error codes. Families: U usage, A auth, P policy, N not-found,
/// B build, I infra, R rate-limit, V verification, C cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    UsageGeneric,
    ServerNotConfigured,
    NotYetImplemented,
    BadRequest,
    LocalIo,
    NoToken,
    Unauthorized,
    Forbidden,
    TokenSourceUnavailable,
    LoginRequired,
    DeviceCodeExpired,
    AccessDenied,
    IssuerInvalid,
    IssuerChanged,
    PolicyRefused,
    NotFound,
    NotFinished,
    BuildFailed,
    IsaViolation,
    SwarogFailed,
    IsaException,
    SubmoduleRefused,
    SubmoduleDepth,
    ClockDependentFailure,
    TimeTravelFailed,
    ExtLinkFailed,
    ExtLinkNotRedirected,
    Infra,
    Network,
    BadResponse,
    Timeout,
    RateLimited,
    Cancelled,
    JobFinished,
    Interrupted,
    VerifyFailed,
    SignatureMissing,
    SignatureInvalid,
    DigestMismatch,
    UntrustedKey,
    LogProofInvalid,
    BundleMalformed,
    NoTrustedKeys,
}

/// Static catalogue entry, used by `koval explain` and `koval schema`.
pub struct CodeInfo {
    pub code: &'static str,
    pub name: &'static str,
    pub exit: ExitCode,
    pub summary: &'static str,
    pub hint: &'static str,
}

const CATALOG: &[(ErrorCode, CodeInfo)] = &[
    (ErrorCode::UsageGeneric, CodeInfo { code: "KV-U0001", name: "usage", exit: ExitCode::Usage,
        summary: "Invalid flags or arguments.", hint: "Run the command with --help." }),
    (ErrorCode::ServerNotConfigured, CodeInfo { code: "KV-U0002", name: "server_not_configured", exit: ExitCode::Usage,
        summary: "No server URL is configured.", hint: "Run: koval config set-server <url> (or set KOVAL_SERVER)." }),
    (ErrorCode::NotYetImplemented, CodeInfo { code: "KV-U0003", name: "not_yet_implemented", exit: ExitCode::Usage,
        summary: "The command exists in the design but needs server support that is not available yet.",
        hint: "Run `koval schema --commands` to see what is implemented." }),
    (ErrorCode::BadRequest, CodeInfo { code: "KV-U0004", name: "bad_request", exit: ExitCode::Usage,
        summary: "The server rejected the request as invalid (HTTP 400/422).", hint: "Check the arguments; the message carries the server reason." }),
    (ErrorCode::LocalIo, CodeInfo { code: "KV-U0005", name: "local_io", exit: ExitCode::Usage,
        summary: "A local file or directory could not be read or written.", hint: "Check the path and permissions." }),
    (ErrorCode::NoToken, CodeInfo { code: "KV-A0001", name: "no_token", exit: ExitCode::Auth,
        summary: "No bearer token is available.", hint: "Set KOVAL_TOKEN or run: koval config set-token <token>." }),
    (ErrorCode::Unauthorized, CodeInfo { code: "KV-A0002", name: "unauthorized", exit: ExitCode::Auth,
        summary: "The server rejected the token (HTTP 401): missing, invalid, revoked or inactive.", hint: "Create or refresh the token." }),
    (ErrorCode::Forbidden, CodeInfo { code: "KV-A0003", name: "forbidden", exit: ExitCode::Auth,
        summary: "The token lacks permission for this operation (HTTP 403).", hint: "Use a token with a wider scope." }),
    (ErrorCode::TokenSourceUnavailable, CodeInfo { code: "KV-A0010", name: "token_source_unavailable", exit: ExitCode::Usage,
        summary: "This token source cannot be used here: the OIDC device flow needs a human (not available in agent mode) or the service account is only partly configured.", hint: "Set KOVAL_OIDC_CLIENT_ID and KOVAL_OIDC_CLIENT_SECRET_FILE, or use KOVAL_TOKEN." }),
    (ErrorCode::LoginRequired, CodeInfo { code: "KV-A0011", name: "login_required", exit: ExitCode::Auth,
        summary: "The stored OIDC login expired or was revoked.", hint: "Run: koval login" }),
    (ErrorCode::DeviceCodeExpired, CodeInfo { code: "KV-A0012", name: "device_code_expired", exit: ExitCode::Auth,
        summary: "The device login code expired before it was approved.", hint: "Run: koval login again and approve faster." }),
    (ErrorCode::AccessDenied, CodeInfo { code: "KV-A0013", name: "access_denied", exit: ExitCode::Auth,
        summary: "The identity provider refused the login (denied by the user or not permitted).", hint: "Check the account and that the client allows the device flow." }),
    (ErrorCode::IssuerInvalid, CodeInfo { code: "KV-A0014", name: "issuer_invalid", exit: ExitCode::Auth,
        summary: "The OIDC issuer URL is not acceptable: it must be https (plain http only on loopback).", hint: "Check KOVAL_OIDC_ISSUER, the config value or the server's /auth/config." }),
    (ErrorCode::IssuerChanged, CodeInfo { code: "KV-A0015", name: "issuer_changed", exit: ExitCode::Auth,
        summary: "The server announces a different OIDC issuer than the one cached in the config file. This can mean a compromised or misconfigured server.", hint: "If the change is expected, run: koval login --accept-new-issuer" }),
    (ErrorCode::PolicyRefused, CodeInfo { code: "KV-P0001", name: "policy_refused", exit: ExitCode::Policy,
        summary: "Refused by policy: disallowed source, blocked flag or unmet signature requirement.", hint: "Adjust the request or the project policy." }),
    (ErrorCode::NotFound, CodeInfo { code: "KV-N0001", name: "not_found", exit: ExitCode::NotFound,
        summary: "The job, artifact or profile does not exist (HTTP 404).", hint: "List jobs with: koval job list." }),
    (ErrorCode::NotFinished, CodeInfo { code: "KV-N0002", name: "not_finished", exit: ExitCode::Pending,
        summary: "The job has not finished, so it has no result yet.", hint: "Wait for it: koval job wait <id>." }),
    (ErrorCode::BuildFailed, CodeInfo { code: "KV-B0001", name: "build_failed", exit: ExitCode::BuildFailed,
        summary: "The build of the user's project failed.", hint: "Inspect the job status for the error message and fix the project." }),
    (ErrorCode::IsaViolation, CodeInfo { code: "KV-B0002", name: "isa_violation", exit: ExitCode::BuildFailed,
        summary: "The built binaries contain instructions the target CPU cannot execute and that are not proven to run only after a CPUID test (host-side ISA scan against the hardware profile). The message says for each site whether it is unguarded or unknown, and why.",
        hint: "Let SWARog lower the intrinsics ([swarog] enable = true in koval.toml), remove inline assembly for newer CPUs, or set [swarog] on_violation = \"warn\" when the code is behind a CPUID check the server cannot prove." }),
    (ErrorCode::SwarogFailed, CodeInfo { code: "KV-B0003", name: "swarog_failed", exit: ExitCode::BuildFailed,
        summary: "SWARog could not be applied or refused an intrinsic (no lowering, a hard error such as RDPKRU, or an opt-in not given).",
        hint: "Read the swarog: lines of the build log; opt-ins go in [swarog] allow, or set [swarog] enable = false." }),
    (ErrorCode::IsaException, CodeInfo { code: "KV-B0004", name: "isa_exception_invalid", exit: ExitCode::BuildFailed,
        summary: "A [[swarog.exception]] entry in koval.toml is invalid or has expired (reason and until are required; a dated until in the past is an error).",
        hint: "Fix the entry, or remove it and fix the cause; an exception is a temporary, documented allowance." }),
    (ErrorCode::SubmoduleRefused, CodeInfo { code: "KV-B0005", name: "submodule_refused", exit: ExitCode::BuildFailed,
        summary: "A git submodule was refused: unsafe URL (not plain https), unsafe path, a custom update command, or the commit could not be fetched.",
        hint: "Submodules are fetched only with [source] submodules = true, over https without credentials, at the commit the parent pins." }),
    (ErrorCode::SubmoduleDepth, CodeInfo { code: "KV-B0006", name: "submodule_depth", exit: ExitCode::BuildFailed,
        summary: "Submodules are nested deeper than submodule_depth allows, or submodule_depth exceeds the server's KOVAL_MAX_SUBMODULE_DEPTH.",
        hint: "Raise [source] submodule_depth (up to the server limit) or flatten the dependency." }),
    (ErrorCode::ClockDependentFailure, CodeInfo { code: "KV-B0007", name: "clock_dependent_failure", exit: ExitCode::BuildFailed,
        summary: "The [time_travel] test passes at the real time but fails with the build VM's clock set to one of the chosen instants (for example after the 32-bit time_t overflow on 2038-01-19T03:14:07Z).",
        hint: "Read the time-travel lines of the job log; store times in 64-bit types (time_t, int64_t), or set [time_travel] on_failure = \"warn\" to accept the build while you fix it." }),
    (ErrorCode::TimeTravelFailed, CodeInfo { code: "KV-B0008", name: "time_travel_failed", exit: ExitCode::BuildFailed,
        summary: "The [time_travel] test gave no verdict: the table is invalid, the target cannot run in the build VM, the program fails at the real time too, the guest clock could not be set, or results were missing.",
        hint: "Check [time_travel] in koval.toml (run names a returned program; instants are presets or YYYY-MM-DDTHH:MM:SSZ) and the job log." }),
    (ErrorCode::ExtLinkFailed, CodeInfo { code: "KV-B0009", name: "ext_link_failed", exit: ExitCode::BuildFailed,
        summary: "A SWARog Ext link rule ([swarog_ext] link) was refused or could not be proven: an unknown rule, a rule that does not apply to this build, an oracle that found a difference between the original function and the replacement, or no verdict. A failing oracle stops the job before the build starts.",
        hint: "Read the error and the swarog-ext lines of the job log; remove the rule from [swarog_ext] link if it does not fit the project." }),
    (ErrorCode::ExtLinkNotRedirected, CodeInfo { code: "KV-B0010", name: "ext_link_not_redirected", exit: ExitCode::BuildFailed,
        summary: "Calls in a returned binary still reach a function that a SWARog Ext link rule replaces: the binary defines it itself (--wrap does not redirect calls inside that object file) or was linked without LDFLAGS.",
        hint: "The error lists the sites. Make the build use LDFLAGS, or set [swarog_ext] on_unredirected = \"warn\" to accept and record them." }),
    (ErrorCode::Infra, CodeInfo { code: "KV-I0001", name: "server_error", exit: ExitCode::Infra,
        summary: "The server reported an infrastructure error (HTTP 5xx or queue full).", hint: "Retry with backoff." }),
    (ErrorCode::Network, CodeInfo { code: "KV-I0002", name: "network", exit: ExitCode::Infra,
        summary: "The server could not be reached.", hint: "Check the server URL and network." }),
    (ErrorCode::BadResponse, CodeInfo { code: "KV-I0003", name: "bad_response", exit: ExitCode::Infra,
        summary: "The server answered with a body this client cannot parse.", hint: "Client and server versions may be incompatible; update koval." }),
    (ErrorCode::Timeout, CodeInfo { code: "KV-I0004", name: "timeout", exit: ExitCode::Timeout,
        summary: "The client timeout elapsed; the job may still be running.", hint: "Resume with: koval job wait <id>." }),
    (ErrorCode::RateLimited, CodeInfo { code: "KV-R0001", name: "rate_limited", exit: ExitCode::RateLimited,
        summary: "Too many requests (HTTP 429).", hint: "Wait for retry_after_s, then retry." }),
    (ErrorCode::Cancelled, CodeInfo { code: "KV-C0001", name: "cancelled", exit: ExitCode::Cancelled,
        summary: "The job was cancelled.", hint: "Resubmit if needed." }),
    (ErrorCode::JobFinished, CodeInfo { code: "KV-C0002", name: "job_already_finished", exit: ExitCode::Usage,
        summary: "The job cannot be cancelled: it already finished (done or failed), or it is signing its result (past the point of no return).",
        hint: "Check the job with: koval job status <id>. A finished job's artifact and log stay available." }),
    (ErrorCode::Interrupted, CodeInfo { code: "KV-C0003", name: "interrupted", exit: ExitCode::Interrupted,
        summary: "koval was interrupted (Ctrl+C) while waiting or downloading. The job on the server goes on.",
        hint: "To stop the job: koval job cancel <id>." }),
    (ErrorCode::VerifyFailed, CodeInfo { code: "KV-V0001", name: "verify_failed", exit: ExitCode::VerifyFailed,
        summary: "Signature or digest verification failed (integrity error).", hint: "Do not use the artifact." }),
    (ErrorCode::SignatureMissing, CodeInfo { code: "KV-V0002", name: "signature_missing", exit: ExitCode::VerifyFailed,
        summary: "A signature the policy requires is absent: Koval provenance must carry both an ML-DSA-87 and an SLH-DSA-SHA2-256s signature, on the statement and on the log checkpoint.",
        hint: "Do not use the artifact. Fetch the bundle again from the server (GET /build/{id}/provenance); a bundle with one signature is never accepted." }),
    (ErrorCode::SignatureInvalid, CodeInfo { code: "KV-V0003", name: "signature_invalid", exit: ExitCode::VerifyFailed,
        summary: "A signature does not verify: the statement or checkpoint was changed after signing, or the signature is corrupt.",
        hint: "Do not use the artifact. The `checks` list in --json output names the failing signature." }),
    (ErrorCode::DigestMismatch, CodeInfo { code: "KV-V0004", name: "digest_mismatch", exit: ExitCode::VerifyFailed,
        summary: "The artifact's SHA-512 / SHA-384 digest differs from the digest in the signed statement (wrong file or tampered artifact).",
        hint: "Do not use the artifact. Check that the bundle belongs to this file." }),
    (ErrorCode::UntrustedKey, CodeInfo { code: "KV-V0005", name: "untrusted_key", exit: ExitCode::VerifyFailed,
        summary: "A signature was made with a key id that is not trusted, of the wrong algorithm, or not the one named inside the signed statement.",
        hint: "Pin the server's keys with --keys <file> (from GET /keys over a channel you trust); after a key rotation, add the new keys to the pinned file." }),
    (ErrorCode::LogProofInvalid, CodeInfo { code: "KV-V0006", name: "log_proof_invalid", exit: ExitCode::VerifyFailed,
        summary: "The transparency log inclusion proof does not lead to the signed checkpoint root, or the checkpoint does not match the proof.",
        hint: "Do not use the artifact; the statement is not shown to be in the server's append-only log." }),
    (ErrorCode::BundleMalformed, CodeInfo { code: "KV-V0007", name: "bundle_malformed", exit: ExitCode::VerifyFailed,
        summary: "The provenance bundle cannot be read: unknown format, not canonical JSON, wrong payload type or an unsupported algorithm.",
        hint: "Fetch the bundle again; check that this koval version supports the bundle's media type." }),
    (ErrorCode::NoTrustedKeys, CodeInfo { code: "KV-V0008", name: "no_trusted_keys", exit: ExitCode::Usage,
        summary: "No public keys to verify against: no --keys file was given and none could be fetched from the server.",
        hint: "Pass --keys <file> (a saved GET /keys document) or configure the server URL and use --fetch-keys." }),
];

impl ErrorCode {
    pub fn info(self) -> &'static CodeInfo {
        &CATALOG.iter().find(|(c, _)| *c == self).expect("catalog covers every code").1
    }
    pub fn code(self) -> &'static str {
        self.info().code
    }
    pub fn exit(self) -> ExitCode {
        self.info().exit
    }
    /// What the code means, in Polish.
    pub fn summary_pl(self) -> &'static str {
        crate::error_pl::polish(self).0
    }
    /// What to do about it, in Polish.
    pub fn hint_pl(self) -> &'static str {
        crate::error_pl::polish(self).1
    }
    /// Every code in the catalogue.
    pub fn all() -> impl Iterator<Item = &'static CodeInfo> {
        CATALOG.iter().map(|(_, i)| i)
    }
    /// The variant for a code string such as `KV-A0002` (case-insensitive).
    pub fn from_code(code: &str) -> Option<ErrorCode> {
        CATALOG.iter().find(|(_, i)| i.code.eq_ignore_ascii_case(code)).map(|(c, _)| *c)
    }
    /// Look up a code string such as `KV-A0002` (case-insensitive).
    pub fn lookup(code: &str) -> Option<&'static CodeInfo> {
        Self::all().find(|i| i.code.eq_ignore_ascii_case(code))
    }
}

/// Error returned by every fallible `koval-core` operation.
#[derive(Debug, Clone, PartialEq)]
pub struct KovalError {
    pub code: ErrorCode,
    /// English; the text of machine output.
    pub message: String,
    pub hint: Option<String>,
    /// The same for a person who reads Polish, where there is such a text.
    pub message_pl: Option<String>,
    pub hint_pl: Option<String>,
    pub retry_after_s: Option<u64>,
    pub http_status: Option<u16>,
    /// Structured detail for the JSON error document (`details`), e.g. the
    /// checks of `koval verify`.
    pub details: Option<serde_json::Value>,
}

impl KovalError {
    pub fn new(code: ErrorCode, message: impl Into<Text>) -> Self {
        let Text { en, pl } = message.into();
        KovalError { code, message: en, hint: None, message_pl: pl, hint_pl: None, retry_after_s: None, http_status: None, details: None }
    }

    pub fn with_hint(mut self, hint: impl Into<Text>) -> Self {
        let Text { en, pl } = hint.into();
        self.hint = Some(en);
        self.hint_pl = pl;
        self
    }

    /// The message for a person, in the chosen language.
    pub fn shown_message(&self) -> &str {
        match &self.message_pl {
            Some(pl) if crate::lang::polish() => pl,
            _ => &self.message,
        }
    }

    /// The hint for a person, in the chosen language.
    pub fn shown_hint(&self) -> &str {
        if crate::lang::polish() {
            self.effective_hint_pl()
        } else {
            self.effective_hint()
        }
    }

    /// The Polish message, else the English one.
    pub fn message_or_en(&self) -> &str {
        self.message_pl.as_deref().unwrap_or(&self.message)
    }

    /// The Polish hint; a hint that exists only in English wins over the
    /// general Polish one, because it is about this very error.
    pub fn effective_hint_pl(&self) -> &str {
        self.hint_pl.as_deref().or(self.hint.as_deref()).unwrap_or(self.code.hint_pl())
    }

    pub fn exit(&self) -> ExitCode {
        self.code.exit()
    }

    /// Hint explicitly set, else the catalogue default.
    pub fn effective_hint(&self) -> &str {
        self.hint.as_deref().unwrap_or(self.code.info().hint)
    }

    /// Map an HTTP failure to a stable code. A JSON error body
    /// (`{"schema":1,"code":"KV-…","message":"…"}`) with a known code wins;
    /// otherwise (plain text from a proxy or an older server) the status class
    /// decides.
    pub fn from_http(status: u16, body: &str, retry_after_s: Option<u64>) -> Self {
        let parsed = serde_json::from_str::<serde_json::Value>(body.trim()).ok();
        let body_code = parsed
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(|c| c.as_str())
            .and_then(ErrorCode::from_code);
        let body_msg = parsed.as_ref().and_then(|v| v.get("message")).and_then(|m| m.as_str()).map(str::to_string);
        let (body, body_code) = match (body_code, body_msg) {
            (Some(c), Some(m)) => (m, Some(c)),
            (Some(c), None) => (String::new(), Some(c)),
            _ => (body.to_string(), None),
        };
        let code = body_code.unwrap_or(match status {
            401 => ErrorCode::Unauthorized,
            403 => ErrorCode::Forbidden,
            404 => ErrorCode::NotFound,
            429 => ErrorCode::RateLimited,
            400 | 422 => ErrorCode::BadRequest,
            500..=599 => ErrorCode::Infra,
            _ => ErrorCode::BadRequest,
        });
        let body: String = body.trim().chars().take(500).collect();
        let message = if body.is_empty() { format!("server returned HTTP {status}") } else { format!("server returned HTTP {status}: {body}") };
        // The server speaks English; the catalogue says what its answer means.
        let message_pl = Some(match (code.summary_pl(), body.is_empty()) {
            (what, true) => format!("{what} (HTTP {status})"),
            (what, false) => format!("{what} Odpowiedź serwera: {body}"),
        });
        KovalError { code, message, hint: None, message_pl, hint_pl: None, retry_after_s, http_status: Some(status), details: None }
    }
}

impl fmt::Display for KovalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code.code(), self.message)
    }
}

impl std::error::Error for KovalError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_status_maps_to_exit_codes() {
        let cases = [(401, 6), (403, 6), (404, 7), (429, 11), (400, 2), (422, 2), (500, 10), (503, 10)];
        for (status, exit) in cases {
            assert_eq!(KovalError::from_http(status, "x", None).exit().code(), exit, "status {status}");
        }
    }

    #[test]
    fn exit_codes_keep_plugin_contract() {
        assert_eq!(ExitCode::Ok.code(), 0);
        assert_eq!(ExitCode::BuildFailed.code(), 1);
        assert_eq!(ExitCode::Usage.code(), 2);
        assert_eq!(ExitCode::Policy.code(), 5);
        // 3 and 4 are reserved and must never be produced.
        for info in ErrorCode::all() {
            assert!(info.exit.code() != 3 && info.exit.code() != 4);
        }
    }

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for info in ErrorCode::all() {
            assert!(seen.insert(info.code), "duplicate {}", info.code);
            assert!(info.code.starts_with("KV-") && info.code.len() == 8, "{}", info.code);
        }
    }

    #[test]
    fn lookup_is_case_insensitive_and_catalog_total() {
        assert_eq!(ErrorCode::lookup("kv-a0002").unwrap().name, "unauthorized");
        assert!(ErrorCode::lookup("KV-X9999").is_none());
        // info() must not panic for any variant listed.
        for c in [ErrorCode::UsageGeneric, ErrorCode::VerifyFailed, ErrorCode::Cancelled, ErrorCode::PolicyRefused] {
            let _ = c.info();
        }
    }

    #[test]
    fn rate_limit_carries_retry_after() {
        let e = KovalError::from_http(429, "", Some(7));
        assert_eq!(e.retry_after_s, Some(7));
        assert!(e.exit().retryable());
        assert!(!KovalError::from_http(401, "", None).exit().retryable());
    }

    #[test]
    fn json_body_code_wins_over_status() {
        let b = r#"{"schema":1,"code":"KV-P0001","message":"blocked flag"}"#;
        let e = KovalError::from_http(400, b, None);
        assert_eq!(e.code, ErrorCode::PolicyRefused);
        assert_eq!(e.exit().code(), 5);
        assert!(e.message.contains("blocked flag") && !e.message.contains("schema"), "{}", e.message);
        // Unknown codes and plain text fall back to the status class.
        assert_eq!(KovalError::from_http(404, r#"{"code":"KV-X9999","message":"m"}"#, None).code, ErrorCode::NotFound);
        assert_eq!(KovalError::from_http(401, "Invalid token", None).code, ErrorCode::Unauthorized);
        assert_eq!(KovalError::from_http(429, r#"{"schema":1,"code":"KV-R0001","message":"slow down"}"#, Some(5)).retry_after_s, Some(5));
    }

    #[test]
    fn every_code_has_its_own_polish_text() {
        let mut seen = std::collections::HashSet::new();
        for (code, info) in CATALOG {
            let (summary, hint) = (code.summary_pl(), code.hint_pl());
            assert!(seen.insert(summary), "{}: a copied summary", info.code);
            assert!(!hint.is_empty() && summary != info.summary && hint != info.hint, "{}", info.code);
        }
    }

    #[test]
    fn the_english_message_does_not_depend_on_the_polish_one() {
        let e = KovalError::new(ErrorCode::NoToken, crate::text!("no token in {}", "brak tokenu w {}", "x")).with_hint("do it");
        assert_eq!((e.message.as_str(), e.shown_message(), e.message_or_en()), ("no token in x", "no token in x", "brak tokenu w x"));
        assert_eq!((e.effective_hint(), e.effective_hint_pl()), ("do it", "do it"));
    }

    #[test]
    fn long_bodies_are_truncated() {
        let e = KovalError::from_http(500, &"a".repeat(5000), None);
        assert!(e.message.len() < 600);
    }
}
