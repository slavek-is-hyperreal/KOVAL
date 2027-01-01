//! Error type with stable machine codes (`KV-xxxx`) and exit-code mapping.
//!
//! Codes never change meaning once released. Exit codes keep the plugin
//! contract: 0 ok, 1 build failed, 2 usage/environment, 5 policy refusal;
//! 3 and 4 are reserved and never used.

use crate::lang::Text;
use crate::text;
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

/// Stable error codes. Families: U usage, A auth, P policy, G Guard, N not-found,
/// B build, I infra, R rate-limit, V verification, C cancellation, X the
/// interface of a plugin.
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
    SourceLimit,
    FetchRefused,
    PluginRefused,
    Infra,
    LogDown,
    GuardRefused,
    GuardUnchecked,
    GuardNoRight,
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
    PluginAnswer,
    PluginNotYet,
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
        summary: "No bearer token is available.", hint: "Run: koval login. Agents and CI use a service account; in an emergency KOVAL_TOKEN holds a break-glass token." }),
    (ErrorCode::Unauthorized, CodeInfo { code: "KV-A0002", name: "unauthorized", exit: ExitCode::Auth,
        summary: "The server rejected the token (HTTP 401): missing, invalid, revoked or inactive.", hint: "Sign in again: koval login." }),
    (ErrorCode::Forbidden, CodeInfo { code: "KV-A0003", name: "forbidden", exit: ExitCode::Auth,
        summary: "The token lacks permission for this operation (HTTP 403).", hint: "Ask an administrator for the role: koval-read, koval-build or koval-admin. Have you no role here at all? Then: koval access" }),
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
        summary: "The job, artifact or profile does not exist (HTTP 404).", hint: "List your jobs with: koval job list. A job of somebody else is found only with --all, by an administrator." }),
    (ErrorCode::NotFinished, CodeInfo { code: "KV-N0002", name: "not_finished", exit: ExitCode::Pending,
        summary: "The job has not finished, so it has no result yet.", hint: "Wait for it: koval job wait <id>." }),
    (ErrorCode::BuildFailed, CodeInfo { code: "KV-B0001", name: "build_failed", exit: ExitCode::BuildFailed,
        summary: "The build of the user's project failed.", hint: "Inspect the job status for the error message and fix the project." }),
    (ErrorCode::IsaViolation, CodeInfo { code: "KV-B0002", name: "isa_violation", exit: ExitCode::BuildFailed,
        summary: "The built binaries contain instructions the target CPU cannot execute and that are not proven to run only after a CPUID test (host-side ISA scan against the hardware profile). The message says for each site whether it is unguarded or unknown, and why.",
        hint: "Let SWARog lower the intrinsics ([swarog] enable = true in koval.toml), remove inline assembly for newer CPUs, or set [swarog] on_violation = \"warn\" when the code is behind a CPUID check the server cannot prove. If the message says that the rebuild did not happen, build again." }),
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
    (ErrorCode::SourceLimit, CodeInfo { code: "KV-B0011", name: "source_limit", exit: ExitCode::BuildFailed,
        summary: "The source with its submodules and dependencies is larger than the server allows, or fetching it took longer than the server allows.",
        hint: "The message names the limit and the setting. Make the source smaller (fewer submodules or crates), or ask the administrator to raise it." }),
    (ErrorCode::FetchRefused, CodeInfo { code: "KV-B0012", name: "fetch_refused", exit: ExitCode::BuildFailed,
        summary: "A source of [[fetch]] was refused: a mistake in the table, an address the server may not fetch from, a redirect, a content with another digest, or an archive that is not unpacked (links out of it, devices, a zip).",
        hint: "The message names the entry and the reason. Every entry has a name and either url with sha256, sha384 or sha512, or git with the full commit." }),
    (ErrorCode::PluginRefused, CodeInfo { code: "KV-B0013", name: "plugin_refused", exit: ExitCode::BuildFailed,
        summary: "The build needs a plugin that it cannot have: an administrator switched it off or blocked it, it does not fit this server, or a scanner did not check the finished programs as the policy or an enabled scanner demands.",
        hint: "The message names the plugin and the reason. An administrator of the server can authorize a version of it, remove it, or change the policy." }),
    (ErrorCode::Infra, CodeInfo { code: "KV-I0001", name: "server_error", exit: ExitCode::Infra,
        summary: "The server reported an infrastructure error (HTTP 5xx or queue full).", hint: "Retry with backoff." }),
    (ErrorCode::LogDown, CodeInfo { code: "KV-L0001", name: "log_unwritable", exit: ExitCode::Infra,
        summary: "The server's event log cannot be written, so the server starts no job and gives no right (HTTP 503).",
        hint: "An administrator of the server finds the reason in the server's own log (docs/log.md)." }),
    (ErrorCode::GuardRefused, CodeInfo { code: "KV-G0001", name: "guard_refused", exit: ExitCode::Policy,
        summary: "KOVAL Guard refused the build: a part of the program has a known vulnerability and the policy is \"deny\", or a public database lists it as malicious. Nothing was built.",
        hint: "Update the part to the version the message names and commit the lock file. A vulnerability can be allowed for a time: koval guard allow --help. A malicious package cannot." }),
    (ErrorCode::GuardUnchecked, CodeInfo { code: "KV-G0002", name: "guard_unchecked", exit: ExitCode::Policy,
        summary: "KOVAL Guard could not check the program and the policy is \"deny\": the advisories on the server are missing, damaged or too old, or the list of parts cannot be read. Nothing was built.",
        hint: "Look at: koval guard status. An administrator of the server finds the reason with: systemctl status koval-advisories." }),
    (ErrorCode::GuardNoRight, CodeInfo { code: "KV-G0003", name: "guard_no_right", exit: ExitCode::Auth,
        summary: "Your roles do not have the right guard.allow, which accepting a known advisory needs (HTTP 403). Building alone does not give it.",
        hint: "Update the part instead, or ask an administrator of the server: they have this right, and root can give it to a role in the role file (docs/roles.md)." }),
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
        summary: "Signature or digest verification failed, or the signed statement is not for what was required (integrity error).", hint: "Do not use the artifact." }),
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
        summary: "A signature was made with a key id that is not trusted, is revoked or has a status this version does not know, is of the wrong algorithm, or is not the one named inside the signed statement.",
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
    (ErrorCode::PluginAnswer, CodeInfo { code: "KV-X0001", name: "plugin_answer", exit: ExitCode::Usage,
        summary: "A plugin in use on the server has no answer at this address that KOVAL can give: its file is no JSON or too large, or the recorded result has no such part (HTTP 502).",
        hint: "Asking again does not help. The server's own messages say more; the fault is the plugin's: tell its publisher." }),
    (ErrorCode::PluginNotYet, CodeInfo { code: "KV-X0002", name: "plugin_not_yet", exit: ExitCode::Usage,
        summary: "This address runs the plugin for one question, which this version of KOVAL does not do yet (HTTP 501).", hint: "See what can be asked: koval plugin call <plugin>." }),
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
    /// The code of a `failed` job: the server starts `error_msg` with `KV-I0001`
    /// when it, and not the project, is the reason (a restart).
    pub fn of_failed_job(error_msg: &str) -> ErrorCode {
        if error_msg.starts_with("KV-I0001:") {
            ErrorCode::Infra
        } else if error_msg.starts_with("KV-G0001:") {
            ErrorCode::GuardRefused
        } else if error_msg.starts_with("KV-G0002:") {
            ErrorCode::GuardUnchecked
        } else {
            ErrorCode::BuildFailed
        }
    }
    /// What the code means.
    pub fn summary(self) -> Text {
        Text::new(&crate::LANGUAGES, self.info().summary, Vec::new())
    }
    /// What to do about it.
    pub fn hint(self) -> Text {
        Text::new(&crate::LANGUAGES, self.info().hint, Vec::new())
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

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    message: Text,
    hint: Option<Text>,
}

/// Error returned by every fallible `koval-client` operation.
#[derive(Debug, Clone, PartialEq)]
pub struct KovalError {
    pub code: ErrorCode,
    /// English; the text of machine output.
    pub message: String,
    pub hint: Option<String>,
    /// The same in a form that can be translated, for people.
    shown: Box<Shown>,
    pub retry_after_s: Option<u64>,
    pub http_status: Option<u16>,
    /// Structured detail for the JSON error document (`details`), e.g. the
    /// checks of `koval verify`.
    pub details: Option<serde_json::Value>,
    /// Set when the same request would fail the same way again, whatever the
    /// code says (a certificate that is not accepted).
    lasting: bool,
}

/// Whether a failed HTTP request has a cause that waiting does not remove.
pub(crate) fn is_lasting(e: &reqwest::Error) -> bool {
    e.is_builder() || e.is_redirect() || certificate_refused(e) || koval_tls::nothing_in_common(e)
}

/// The TLS library names the refused certificate only deep in the chain of
/// causes, and `reqwest` has no question for it.
fn certificate_refused(e: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(e), |e| e.source()).any(|e| e.to_string().contains("invalid peer certificate"))
}

impl KovalError {
    /// With what a failed request itself says about its cause.
    pub(crate) fn because_of(self, e: &reqwest::Error) -> Self {
        let error = self.lasting_if(is_lasting(e));
        if koval_tls::nothing_in_common(e) {
            return error.with_hint(text!("The server accepts nothing KOVAL offers. Usually it knows none of the key exchanges SecP384r1MLKEM1024, X25519MLKEM768 and P-384, or has only TLS 1.2 with a P-256 certificate. What whoever runs it can change: docs/install.md."));
        }
        error
    }

    pub fn new(code: ErrorCode, message: impl Into<Text>) -> Self {
        let text = message.into();
        KovalError { code, message: text.english(), shown: Box::new(Shown { message: text, hint: None }), hint: None, retry_after_s: None, http_status: None, details: None, lasting: false }
    }

    pub fn with_hint(mut self, hint: impl Into<Text>) -> Self {
        let hint = hint.into();
        self.hint = Some(hint.english());
        self.shown.hint = Some(hint);
        self
    }

    /// Marks a failure that asking again does not mend.
    pub(crate) fn lasting_if(mut self, lasting: bool) -> Self {
        self.lasting = lasting;
        self
    }

    /// Whether the same request may succeed in a moment: the server (or a
    /// proxy in front of it) is away or in trouble. `429` is not counted: it
    /// says when to ask again. An answer that cannot be read is not counted.
    pub fn is_temporary(&self) -> bool {
        match self.http_status {
            _ if self.lasting => false,
            // The status first: a body can name any code.
            Some(status) => status == 408 || (500..600).contains(&status),
            None => matches!(self.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::Infra),
        }
    }

    /// The same error with another message.
    pub fn with_message(mut self, message: impl Into<Text>) -> Self {
        self.shown.message = message.into();
        self.message = self.shown.message.english();
        self
    }

    /// People see this text; `message` stays as it is.
    pub fn shown_as(mut self, text: Text) -> Self {
        self.shown.message = text;
        self
    }

    /// Takes a secret out of everything the error can show.
    pub fn without_secret(mut self, secret: &str) -> Self {
        if !secret.is_empty() {
            self.message = self.message.replace(secret, "***");
            self.hint = self.hint.map(|h| h.replace(secret, "***"));
            self.shown.message.remove(secret);
            if let Some(h) = &mut self.shown.hint {
                h.remove(secret);
            }
        }
        self
    }

    /// The message, to be shown in the reader's language.
    pub fn message_text(&self) -> Text {
        self.shown.message.clone()
    }

    /// The hint, to be shown in the reader's language.
    pub fn effective_hint_text(&self) -> Text {
        self.shown.hint.clone().unwrap_or_else(|| self.code.hint())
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
        // For programs: which refusal it is, and the plugins it is about.
        let details = parsed.as_ref().filter(|v| v["reason"].is_string()).map(|v| {
            let mut d = serde_json::json!({ "reason": v["reason"] });
            if v["plugins"].is_array() {
                d["plugins"] = v["plugins"].clone();
            }
            d
        });
        // Some refusals bring their sentence in both languages.
        let own = parsed.as_ref().and_then(|v| v["text"]["pl"].as_str()).filter(|_| Some(crate::lang::current()) == crate::lang::Lang::find("pl"));
        let body = own.map_or(body, |t| t.trim().chars().take(500).collect());
        // The server speaks English; the catalogue says what its answer means.
        let text = match body.is_empty() {
            true => text!("{what} (HTTP {status})", what = code.summary(), status),
            false => text!("{what} The server says: {body}", what = code.summary(), body),
        };
        KovalError { code, message, shown: Box::new(Shown { message: text, hint: None }), hint: None, retry_after_s, http_status: Some(status), details, lasting: false }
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
    use crate::lang::Lang;

    #[test]
    fn http_status_maps_to_exit_codes() {
        let cases = [(401, 6), (403, 6), (404, 7), (429, 11), (400, 2), (422, 2), (500, 10), (503, 10)];
        for (status, exit) in cases {
            assert_eq!(KovalError::from_http(status, "x", None).exit().code(), exit, "status {status}");
        }
    }

    #[test]
    fn temporary_errors_are_those_that_waiting_can_mend() {
        for (status, body, temporary) in [
            (500, "x", true),
            (502, "x", true),
            (503, r#"{"code":"KV-I0001","message":"m"}"#, true),
            (504, r#"{"code":"KV-I0004","message":"m"}"#, true),
            (408, "x", true),
            (401, "x", false),
            (403, "x", false),
            (404, "x", false),
            (429, "x", false),
            (400, r#"{"code":"KV-I0001","message":"m"}"#, false),
        ] {
            assert_eq!(KovalError::from_http(status, body, None).is_temporary(), temporary, "{status}");
        }
        for (code, temporary) in [(ErrorCode::Network, true), (ErrorCode::Timeout, true), (ErrorCode::BadResponse, false), (ErrorCode::LoginRequired, false), (ErrorCode::NoToken, false)] {
            assert_eq!(KovalError::new(code, text!("x")).is_temporary(), temporary, "{code:?}");
        }
        assert!(!KovalError::new(ErrorCode::Network, text!("x")).lasting_if(true).is_temporary());
    }

    #[test]
    fn a_refused_certificate_is_found_among_the_causes() {
        #[derive(Debug)]
        struct Outer(std::io::Error);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("error sending request")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        assert!(certificate_refused(&Outer(std::io::Error::other("invalid peer certificate: UnknownIssuer"))));
        assert!(!certificate_refused(&Outer(std::io::Error::other("connection refused"))));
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
    fn every_code_is_explained_in_polish() {
        let pl = Lang::find("pl").unwrap();
        for info in ErrorCode::all() {
            assert!([info.summary, info.hint].iter().all(|t| crate::LANGUAGES.lookup(pl, t).is_some()), "{}", info.code);
        }
        assert_eq!(crate::LANGUAGES.faults(), Vec::<String>::new());
    }

    #[test]
    fn the_message_is_english_and_the_text_is_translated() {
        let e = KovalError::new(ErrorCode::NoToken, text!("cannot fetch {url}: {e}", url = "u", e = 1)).with_hint("do it");
        assert_eq!((e.message.as_str(), e.effective_hint()), ("cannot fetch u: 1", "do it"));
        let pl = Lang::find("pl").unwrap();
        assert_eq!((e.message_text().show(pl), e.effective_hint_text().show(pl)), ("nie udało się pobrać u: 1".into(), "do it".into()));
        let clean = KovalError::from_http(400, "bad s3cret", None).with_hint(text!("log stream: {e}", e = "s3cret")).without_secret("s3cret");
        for shown in [clean.message.clone(), clean.effective_hint().to_string(), clean.message_text().show(pl), clean.effective_hint_text().show(pl)] {
            assert!(!shown.contains("s3cret") && shown.contains("***"), "{shown}");
        }
        let e = KovalError::from_http(401, "gone", None);
        assert_eq!(e.message, "server returned HTTP 401: gone");
        assert!(e.message_text().show(pl).ends_with("Odpowiedź serwera: gone"));
    }

    #[test]
    fn long_bodies_are_truncated() {
        let e = KovalError::from_http(500, &"a".repeat(5000), None);
        assert!(e.message.len() < 600);
    }
}
