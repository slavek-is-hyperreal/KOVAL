//! `koval verify`: checks an artifact against its provenance bundle
//! (`docs/provenance.md`). The cryptography lives in `koval-provenance`;
//! this module reads files, picks the keys and maps failures to KV-V codes.

use crate::error::{ErrorCode, KovalError};
use crate::lang::{self, Text};
use crate::text;
use crate::text::one_line;
pub use koval_provenance::bundle::Bundle;
pub use koval_provenance::keys::KeyList;
use koval_provenance::keys::KeyState;
pub use koval_provenance::statement;
use koval_provenance::verify::{verify_bundle, Check, FailureKind, Policy, Report, TrustedKeys};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the trusted keys came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "from")]
pub enum KeySource {
    /// A file the user chose to trust (`--keys`).
    Pinned(String),
    /// `GET /keys` of the configured server, trusted on this use only.
    Fetched(String),
}

/// Whether the pinned keys were compared with the server's current list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Revocations {
    /// False: a key revoked since the key file was saved is still accepted.
    pub checked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<NotChecked>,
    /// The failure of the request, when `reason` is `unreachable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotChecked {
    /// The caller did not run [`check_revocations`].
    NotAsked,
    NoServer,
    /// No answer, an error status or a body that is not a key list.
    Unreachable,
    /// The server's list does not name every key that signed.
    KeysNotListed,
}

impl Revocations {
    fn checked(from: &str) -> Self {
        Revocations { checked: true, from: Some(from.to_string()), reason: None, error: None }
    }

    fn not_checked(reason: NotChecked, from: Option<String>, error: Option<String>) -> Self {
        Revocations { checked: false, from, reason: Some(reason), error }
    }
}

/// Asks the server which of the pinned `keys` it has revoked (or gave a status
/// this version does not know) and marks them.
/// The answer can only take trust away ([`KeyList::take_revocations`]); it
/// never adds a key. A server that was broken into can hide a revocation.
pub fn check_revocations(server_url: Option<&str>, keys: &mut KeyList, bundle: &Bundle) -> Revocations {
    let Some(server) = server_url else {
        return Revocations::not_checked(NotChecked::NoServer, None, None);
    };
    let url = format!("{}/keys", server.trim_end_matches('/'));
    match fetch_key_list(server) {
        Ok(current) => {
            keys.take_revocations(&current);
            let signatures = bundle.dsse_envelope.signatures.iter().chain(&bundle.log.checkpoint.signatures);
            let mut signers = signatures.map(|s| &s.keyid).peekable();
            if signers.peek().is_some() && signers.all(|id| current.state(id).is_some()) {
                Revocations::checked(&url)
            } else {
                Revocations::not_checked(NotChecked::KeysNotListed, Some(url), None)
            }
        }
        Err(e) => Revocations::not_checked(NotChecked::Unreachable, Some(url), Some(e.message)),
    }
}

/// The result of a successful verification.
#[derive(Debug, Clone, Serialize)]
pub struct Verified {
    pub artifact: String,
    pub bundle: String,
    pub keys: KeySource,
    /// For pinned keys, [`check_revocations`] fills this in; fetched keys are
    /// the server's current list.
    pub revocations: Revocations,
    pub report: Report,
}

/// What the caller requires of a signed statement; `None` is not compared.
#[derive(Debug, Clone, Default)]
pub struct Expected {
    pub job: Option<String>,
    /// A project URL, compared by [`same_project`].
    pub project: Option<String>,
    pub git_ref: Option<String>,
    /// A full commit hash ([`is_full_commit`]); letter case does not count.
    pub commit: Option<String>,
}

/// A commit hash in full: 40 (SHA-1) or 64 (SHA-256) hex digits.
pub fn is_full_commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether two URLs name one project (`docs/cli.md`, "Verifying"). Equal:
/// with or without `user:password@`, any letter case of scheme and host, the
/// https port `:443`, one `/` and then one `.git` at the end. All else, the
/// letter case of the path included, must be byte for byte the same.
pub fn same_project(a: &str, b: &str) -> bool {
    project_form(a) == project_form(b)
}

fn project_form(url: &str) -> String {
    let url = statement::without_credentials(url);
    let Some((scheme, rest)) = url.split_once("://") else { return url };
    // With a query or fragment the end of the text is not the end of the path.
    if rest.contains(['?', '#']) {
        return url;
    }
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (scheme, host) = (scheme.to_ascii_lowercase(), host.to_ascii_lowercase());
    let host = host.strip_suffix(":443").filter(|_| scheme == "https").unwrap_or(&host);
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").filter(|p| !p.is_empty() && !p.ends_with('/')).unwrap_or(path);
    format!("{scheme}://{host}{path}")
}

impl Verified {
    /// Compares the verified statement with what the caller requires. Each
    /// comparison becomes a `statement.*` check; a value the statement does
    /// not hold differs. A difference is KV-V0001 with the checks in
    /// `details`.
    pub fn expect(mut self, want: &Expected) -> Result<Self, KovalError> {
        let artifact = one_line(&self.artifact);
        let st = self.report.statement.clone().unwrap_or_default();
        let shown = |s: Option<&str>| s.map_or_else(|| "-".to_string(), |s| one_line(&statement::without_credentials(s)));
        let mut failed: Option<(&str, Text)> = None;
        let mut compare = |name: &'static str, got: Option<&str>, want: &str, same: bool, m: &dyn Fn(String, String) -> Text| {
            let (got, want) = (shown(got), shown(Some(want)));
            let detail = format!("statement: {got}; required: {want}");
            self.report.checks.push(Check { name: name.to_string(), ok: same, detail, failure: None, key_state: None });
            if !same && failed.is_none() {
                failed = Some((name, m(got, want)));
            }
        };
        if let Some(w) = &want.job {
            let got = statement::job_id(&st);
            compare("statement.job", got, w, got == Some(w.as_str()), &|got, want| {
                text!("{artifact}: the signed statement belongs to job {got}, not to the requested job {want}", artifact, got, want)
            });
        }
        if let Some(w) = &want.project {
            let got = statement::source_repository(&st);
            compare("statement.project", got, w, got.is_some_and(|g| same_project(g, w)), &|got, want| {
                text!("{artifact}: the signed statement names the project {got}, not {want}", artifact, got, want)
            });
        }
        if let Some(w) = &want.git_ref {
            let got = statement::source_ref(&st);
            compare("statement.ref", got, w, got == Some(w.as_str()), &|got, want| {
                text!("{artifact}: the signed statement names the ref {got}, not {want}", artifact, got, want)
            });
        }
        if let Some(w) = &want.commit {
            let got = statement::source_commit(&st);
            compare("statement.commit", got, w, got.is_some_and(|g| g.eq_ignore_ascii_case(w)), &|got, want| {
                text!("{artifact}: the signed statement names the commit {got}, not {want}", artifact, got, want)
            });
        }
        let Some((first, message)) = failed else { return Ok(self) };
        let mut e = KovalError::new(ErrorCode::VerifyFailed, message).with_hint(text!("Do not use the artifact: its signatures are good, but it is not the build that was required."));
        e.details = Some(serde_json::json!({
            "artifact": self.artifact,
            "bundle": self.bundle,
            "keys": self.keys,
            "revocations": self.revocations,
            "first_failure": first,
            "checks": self.report.checks,
            "skipped_keys": self.report.skipped_keys,
        }));
        Err(e)
    }
}

/// The stable error code of a verification failure.
pub fn code_for(kind: FailureKind) -> ErrorCode {
    match kind {
        FailureKind::Malformed => ErrorCode::BundleMalformed,
        FailureKind::SignatureMissing => ErrorCode::SignatureMissing,
        FailureKind::SignatureInvalid => ErrorCode::SignatureInvalid,
        FailureKind::UntrustedKey => ErrorCode::UntrustedKey,
        FailureKind::DigestMismatch => ErrorCode::DigestMismatch,
        FailureKind::LogProofInvalid => ErrorCode::LogProofInvalid,
    }
}

fn io(m: Text) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, m)
}

/// The bundle path next to an artifact: `<name>.provenance.json` for
/// `<name>.tar.gz` (as the server stores it), else `<artifact>.provenance.json`.
pub fn default_bundle_path(artifact: &Path) -> PathBuf {
    let s = artifact.to_string_lossy();
    if let Some(stem) = s.strip_suffix(".tar.gz") {
        let p = PathBuf::from(format!("{stem}.provenance.json"));
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(format!("{s}.provenance.json"))
}

pub fn read_bundle(path: &Path) -> Result<Bundle, KovalError> {
    let bytes = std::fs::read(path).map_err(|e| io(text!("cannot read bundle {path}: {e}", path = path.display(), e = lang::io(&e))))?;
    serde_json::from_slice(&bytes).map_err(|e| KovalError::new(ErrorCode::BundleMalformed, text!("{path} is not a Koval provenance bundle: {e}", path = path.display(), e)))
}

pub fn read_key_list(path: &Path) -> Result<KeyList, KovalError> {
    let bytes = std::fs::read(path).map_err(|e| io(text!("cannot read keys {path}: {e}", path = path.display(), e = lang::io(&e))))?;
    serde_json::from_slice(&bytes).map_err(|e| KovalError::new(ErrorCode::NoTrustedKeys, text!("{path} is not a key list (GET /keys document): {e}", path = path.display(), e)))
}

/// `GET /keys` of `server_url`. No token is sent: the keys are public.
pub fn fetch_key_list(server_url: &str) -> Result<KeyList, KovalError> {
    let url = format!("{}/keys", server_url.trim_end_matches('/'));
    let client = crate::redirect::client()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| KovalError::new(ErrorCode::Network, text!("failed to build HTTP client: {e}", e)))?;
    let resp = client.get(&url).send().map_err(|e| KovalError::new(ErrorCode::Network, text!("cannot fetch {url}: {e}", url, e)).because_of(&e))?;
    let resp = crate::redirect::refuse(resp, crate::redirect::Setting::Server)?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        return Err(KovalError::from_http(status, &crate::answer::refusal(resp), None));
    }
    let broken = |e: reqwest::Error| KovalError::new(ErrorCode::Network, text!("cannot fetch {url}: {e}", url, e));
    let body = crate::answer::whole(resp, crate::answer::ONE, broken)?;
    serde_json::from_slice(&body).map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("{url}: not a key list: {e}", url, e)))
}

/// Verifies `artifact` against `bundle` with `keys`. On failure the error
/// carries the report of the checks that ran in `details`.
pub fn verify_artifact(artifact: &Path, bundle_path: &Path, bundle: &Bundle, keys: &KeyList, source: KeySource) -> Result<Verified, KovalError> {
    verify_artifact_as(artifact, artifact, bundle_path, bundle, keys, source)
}

/// Like [`verify_artifact`] for a file that does not have its final name yet:
/// the bytes are read from `file`, errors and the result name `artifact`.
pub fn verify_artifact_as(file: &Path, artifact: &Path, bundle_path: &Path, bundle: &Bundle, keys: &KeyList, source: KeySource) -> Result<Verified, KovalError> {
    let (trusted, _) = TrustedKeys::from_list(keys);
    if trusted.is_empty() {
        let mut e = KovalError::new(ErrorCode::NoTrustedKeys, text!("the key list contains no usable key"));
        if !trusted.skipped().is_empty() {
            let reasons: Vec<String> = trusted.skipped().iter().map(|k| format!("{}: {}", k.keyid, k.reason)).collect();
            let why = text!("the key list contains no usable key; skipped: {reasons}", reasons = reasons.join("; "));
            e = KovalError::new(ErrorCode::NoTrustedKeys, why);
        }
        return Err(e);
    }
    let digests = koval_provenance::digest::digest_file(file).map_err(|e| io(text!("cannot read artifact {artifact}: {e}", artifact = artifact.display(), e = lang::io(&e))))?;
    let report = verify_bundle(bundle, &digests, &trusted, &Policy::default());
    if let Some((kind, check)) = report.failure() {
        let failed: Vec<String> = report.checks.iter().filter(|c| !c.ok).map(|c| format!("{}: {}", c.name, c.detail)).collect();
        let mut e = KovalError::new(code_for(kind), text!("{artifact} failed verification: {join}", artifact = artifact.display(), join = failed.join("; ")));
        e.details = Some(serde_json::json!({
            "artifact": artifact.display().to_string(),
            "bundle": bundle_path.display().to_string(),
            "keys": source,
            "first_failure": check.name,
            "checks": report.checks,
            "skipped_keys": report.skipped_keys,
        }));
        let states: Vec<KeyState> = report.checks.iter().filter(|c| !c.ok).filter_map(|c| c.key_state).collect();
        if states.contains(&KeyState::Revoked) {
            e = e.with_hint(text!("Do not use the artifact. A revoked key proves nothing, so genuine programs built before the revocation are refused too: get the new key file from the operator over a channel you trust and build the program again."));
        } else if states.contains(&KeyState::Unknown) {
            e = e.with_hint(text!("Do not use the artifact. The key list may come from a newer Koval: update koval."));
        }
        return Err(e);
    }
    let revocations = match &source {
        KeySource::Fetched(url) => Revocations::checked(url),
        KeySource::Pinned(_) => Revocations::not_checked(NotChecked::NotAsked, None, None),
    };
    Ok(Verified { artifact: artifact.display().to_string(), bundle: bundle_path.display().to_string(), keys: source, revocations, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_kind_has_a_verify_code() {
        for k in [
            FailureKind::Malformed,
            FailureKind::SignatureMissing,
            FailureKind::SignatureInvalid,
            FailureKind::UntrustedKey,
            FailureKind::DigestMismatch,
            FailureKind::LogProofInvalid,
        ] {
            let c = code_for(k);
            assert!(c.code().starts_with("KV-V"), "{}", c.code());
            assert_eq!(c.exit().code(), 20);
        }
    }

    /// A bundle made the way the server makes it verifies, and each kind of
    /// tampering gives its own KV-V code with the checks in `details`.
    #[test]
    fn verify_artifact_maps_failures_to_codes() {
        use koval_provenance::bundle;
        use koval_provenance::keys::{Algorithm, SecretKey, Signer};
        use koval_provenance::merkle;
        let d = std::env::temp_dir().join(format!("koval-va-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let art = d.join("j.tar.gz");
        std::fs::write(&art, b"bytes").unwrap();
        let ml = SecretKey::generate(Algorithm::MlDsa87).unwrap();
        let slh = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
        let signers: [&dyn Signer; 2] = [&ml, &slh];
        let facts = koval_provenance::statement::BuildFacts {
            artifact_name: "j.tar.gz".into(),
            artifact_digests: koval_provenance::digest::digest_file(&art).unwrap(),
            job_id: "j".into(),
            ..Default::default()
        };
        let env = bundle::sign_statement(&facts, &signers).unwrap();
        let leaves = vec![merkle::leaf_hash(&merkle::statement_leaf_data(&env.payload_bytes().unwrap()))];
        let cp = bundle::sign_checkpoint("o", &leaves, &signers).unwrap();
        let b = Bundle::new(env, bundle::log_proof(&leaves, 0, cp).unwrap());
        let keys = KeyList { keys: vec![ml.public_key("active", None), slh.public_key("active", None)] };
        let src = KeySource::Pinned("k.json".into());
        let ok = verify_artifact(&art, Path::new("b"), &b, &keys, src.clone()).unwrap();
        assert!(ok.report.verified);

        let mut one = b.clone();
        one.dsse_envelope.signatures.pop();
        let e = verify_artifact(&art, Path::new("b"), &one, &keys, src.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::SignatureMissing);
        assert_eq!(e.details.as_ref().unwrap()["first_failure"], "statement.signature.SLH-DSA-SHA2-256s");

        std::fs::write(&art, b"bytez").unwrap();
        let e = verify_artifact(&art, Path::new("b"), &b, &keys, src.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::DigestMismatch);
        assert_eq!(e.exit().code(), 20);

        let e = verify_artifact(&art, Path::new("b"), &b, &KeyList::default(), src).unwrap_err();
        assert_eq!(e.code, ErrorCode::NoTrustedKeys);
        std::fs::remove_file(&art).unwrap();
    }

    #[test]
    fn project_urls_are_compared_as_documented() {
        let base = "https://host.example/a/p";
        for same in ["https://host.example/a/p.git", "https://host.example/a/p/", "https://host.example/a/p.git/", "HTTPS://Host.Example/a/p", "https://host.example:443/a/p", "https://u:s@host.example/a/p"] {
            assert!(same_project(base, same) && same_project(same, base), "{same}");
        }
        for other in [
            "http://host.example/a/p",
            "https://host.example:8443/a/p",
            "https://host.example/a/P",
            "https://host.example/a/q",
            "https://host.example/a/p//",
            "https://host.example/a/p.git.git",
            "https://host.example/a/p/.git",
            "https://host.example/a/p?x",
            "https://host.example.org/a/p",
            "https://host.example/a%2Fp",
            "git@host.example:a/p",
            "",
        ] {
            assert!(!same_project(base, other), "{other}");
        }
        assert!(!same_project("https://host.example/p?a=1/", "https://host.example/p?a=1"));
    }

    #[test]
    fn default_bundle_path_follows_the_server_layout() {
        let d = std::env::temp_dir().join(format!("koval-vp-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = d.join("j.tar.gz");
        assert_eq!(default_bundle_path(&a), d.join("j.tar.gz.provenance.json"));
        std::fs::write(d.join("j.provenance.json"), b"{}").unwrap();
        assert_eq!(default_bundle_path(&a), d.join("j.provenance.json"));
        std::fs::remove_file(d.join("j.provenance.json")).unwrap();
    }
}
