//! The provenance statement of one finished build: an in-toto Statement v1
//! with an SLSA Provenance v1 predicate (`docs/provenance.md`, "Statement").

use crate::digest::DigestSet;
use crate::keys::Algorithm;
use serde_json::{json, Map, Value};

pub const STATEMENT_V1: &str = "https://in-toto.io/Statement/v1";
pub const SLSA_PROVENANCE_V1: &str = "https://slsa.dev/provenance/v1";
/// Koval's build type; its meaning is documented in `docs/provenance.md`.
pub const BUILD_TYPE: &str = "urn:koval:build-type:v1";

/// Everything the server knows about a finished build that goes into the
/// statement. Values that contain floating-point numbers (the hardware
/// profile) enter only as digests, see [`crate::jcs`].
#[derive(Debug, Clone, Default)]
pub struct BuildFacts {
    /// File name of the artifact as served (`<job>.tar.gz`).
    pub artifact_name: String,
    pub artifact_digests: DigestSet,
    pub repository: String,
    pub git_ref: String,
    pub commit: String,
    /// (path, url, commit) of each fetched submodule.
    pub submodules: Vec<(String, String, String)>,
    /// (name, address, algorithm, digest) of each source of `[[fetch]]`;
    /// algorithm `gitCommit` for a git repository.
    pub fetched: Vec<(String, String, String, String)>,
    pub job_id: String,
    pub job_type: String,
    pub target: Option<String>,
    pub binary: Option<String>,
    pub package: Option<String>,
    pub cmake_args: Vec<String>,
    /// The other build options of the request, when it has any.
    pub options: Option<Value>,
    pub builder_id: String,
    pub builder_version: String,
    /// Guest image name -> digest set (kernel, rootfs).
    pub images: Vec<(String, DigestSet)>,
    /// (id, version, `sha384:<hex>` of the manifest) of each plugin that took
    /// part.
    pub plugins: Vec<(String, String, String)>,
    /// Toolchain description when no image digest exists (host builds).
    pub tool_versions: Option<String>,
    pub hardware_profile_digest: DigestSet,
    /// (algorithm id, value) of the build cache key.
    pub cache_key: (String, String),
    /// SHA-256 of the merged PGO profile (`pgo_optimize` jobs).
    pub pgo_profile_sha256: Option<String>,
    /// `built` or `cache_hit`. The job that first built a cached artifact is
    /// not named: it may belong to another user.
    pub cache_status: String,
    /// The server's build metadata document (SWARog plugin and what it
    /// lowered, time-travel results, submodules), if any.
    pub build_metadata: Option<Value>,
    /// The verdict of KOVAL Guard on this very job, also when the artifact came
    /// from the cache.
    pub guard: Option<Value>,
    pub started_on: Option<String>,
    pub finished_on: Option<String>,
    /// The (algorithm, key id) pairs that will sign this statement. They are
    /// part of the signed content, so a signature cannot be removed or
    /// swapped for another key without the statement noticing.
    pub signers: Vec<(Algorithm, String)>,
}

fn opt(v: &Option<String>) -> Value {
    v.as_ref().map(|s| json!(s)).unwrap_or(Value::Null)
}

/// `url` without `user:password@`: bundles travel with artifacts, so
/// credentials in a project URL must not reach the statement.
pub fn without_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => url.to_string(),
    }
}

/// Builds the statement as a JSON value (serialise it with
/// [`crate::jcs::canonicalize`]).
pub fn build(f: &BuildFacts) -> Value {
    let repository = without_credentials(&f.repository);
    let mut deps = vec![json!({
        "uri": format!("git+{repository}"),
        "annotations": { "ref": f.git_ref },
        "digest": { "gitCommit": f.commit },
    })];
    for (path, url, commit) in &f.submodules {
        deps.push(json!({ "name": format!("submodule:{path}"), "uri": format!("git+{}", without_credentials(url)), "digest": { "gitCommit": commit } }));
    }
    for (name, url, algorithm, digest) in &f.fetched {
        let git = if algorithm == "gitCommit" { "git+" } else { "" };
        deps.push(json!({ "name": format!("fetch:{name}"), "uri": format!("{git}{}", without_credentials(url)), "digest": { algorithm.as_str(): digest } }));
    }
    for (name, d) in &f.images {
        deps.push(json!({ "name": format!("image:{name}"), "digest": d }));
    }
    for (id, version, digest) in &f.plugins {
        let hex = digest.strip_prefix("sha384:").unwrap_or(digest);
        deps.push(json!({ "name": format!("plugin:{id}"), "annotations": { "version": version }, "digest": { "sha384": hex } }));
    }
    if let Some(d) = &f.pgo_profile_sha256 {
        deps.push(json!({ "name": "pgo-profile", "digest": { "sha256": d } }));
    }
    let mut internal = Map::new();
    internal.insert("cacheKey".into(), json!({ "alg": f.cache_key.0, "value": f.cache_key.1 }));
    internal.insert("hardwareProfile".into(), json!({ "digest": f.hardware_profile_digest, "form": "normalized-json" }));
    if let Some(t) = &f.tool_versions {
        internal.insert("toolVersions".into(), json!(t));
    }
    internal.insert(
        "signing".into(),
        json!({
            "context": String::from_utf8_lossy(crate::keys::CONTEXT),
            "signers": f.signers.iter().map(|(a, k)| json!({ "alg": a.id(), "keyid": k })).collect::<Vec<_>>(),
        }),
    );
    let mut byproducts = vec![json!({
        "name": "koval:cache",
        "annotations": { "status": f.cache_status },
    })];
    if let Some(m) = &f.build_metadata {
        byproducts.push(json!({ "name": "koval:build-metadata", "annotations": crate::jcs::with_large_numbers_as_text(m.clone()) }));
    }
    if let Some(g) = &f.guard {
        byproducts.push(json!({ "name": "koval:guard", "annotations": crate::jcs::with_large_numbers_as_text(g.clone()) }));
    }
    let mut statement = json!({
        "_type": STATEMENT_V1,
        "subject": [{ "name": f.artifact_name, "digest": f.artifact_digests }],
        "predicateType": SLSA_PROVENANCE_V1,
        "predicate": {
            "buildDefinition": {
                "buildType": BUILD_TYPE,
                "externalParameters": {
                    "source": { "repository": repository, "ref": f.git_ref },
                    "jobType": f.job_type,
                    "target": opt(&f.target),
                    "binary": opt(&f.binary),
                    "package": opt(&f.package),
                    "cmakeArgs": f.cmake_args,
                },
                "internalParameters": internal,
                "resolvedDependencies": deps,
            },
            "runDetails": {
                "builder": { "id": f.builder_id, "version": { "koval-server": f.builder_version } },
                "metadata": { "invocationId": f.job_id, "startedOn": opt(&f.started_on), "finishedOn": opt(&f.finished_on) },
                "byproducts": byproducts,
            },
        },
    });
    // Only when given, so that other statements keep their shape.
    if let Some(o) = &f.options {
        statement["predicate"]["buildDefinition"]["externalParameters"]["options"] = o.clone();
    }
    statement
}

/// The first subject's digest set, as a verifier reads it.
pub fn subject_digests(statement: &Value) -> Option<DigestSet> {
    let d = statement.get("subject")?.get(0)?.get("digest")?.as_object()?;
    Some(d.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
}

/// The job the statement was made for.
pub fn job_id(statement: &Value) -> Option<&str> {
    statement.pointer("/predicate/runDetails/metadata/invocationId")?.as_str()
}

/// The URL of the built project, as recorded (without credentials).
pub fn source_repository(statement: &Value) -> Option<&str> {
    statement.pointer("/predicate/buildDefinition/externalParameters/source/repository")?.as_str()
}

/// The ref that was asked for.
pub fn source_ref(statement: &Value) -> Option<&str> {
    statement.pointer("/predicate/buildDefinition/externalParameters/source/ref")?.as_str()
}

/// The commit of the project's source: the dependency without a `name`
/// (submodules and images have one).
pub fn source_commit(statement: &Value) -> Option<&str> {
    let deps = statement.pointer("/predicate/buildDefinition/resolvedDependencies")?.as_array()?;
    deps.iter().find(|d| d.get("name").is_none())?.pointer("/digest/gitCommit")?.as_str()
}

/// The signed list of (algorithm id, key id) signers.
pub fn signed_signers(statement: &Value) -> Option<Vec<(String, String)>> {
    let list = statement.pointer("/predicate/buildDefinition/internalParameters/signing/signers")?.as_array()?;
    list.iter().map(|s| Some((s.get("alg")?.as_str()?.to_string(), s.get("keyid")?.as_str()?.to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_external_parameters_only_when_given() {
        let at = "/predicate/buildDefinition/externalParameters/options";
        assert_eq!(build(&BuildFacts::default()).pointer(at), None);
        let f = BuildFacts { options: Some(json!({ "make_args": ["A=1"] })), ..Default::default() };
        assert_eq!(build(&f).pointer(at), Some(&json!({ "make_args": ["A=1"] })));
    }

    #[test]
    fn the_guard_verdict_is_a_byproduct_of_its_own() {
        let f = BuildFacts { guard: Some(json!({ "verdict": "found" })), ..Default::default() };
        let v = build(&f);
        let all = v.pointer("/predicate/runDetails/byproducts").unwrap().as_array().unwrap();
        assert_eq!(all.last().unwrap(), &json!({ "name": "koval:guard", "annotations": { "verdict": "found" } }));
        assert!(!build(&BuildFacts::default()).to_string().contains("koval:guard"));
    }

    #[test]
    fn fetched_sources_are_materials_with_address_and_digest() {
        let one = |a: &str, d: &str| ("lib".to_string(), "https://example.org/x".to_string(), a.to_string(), d.to_string());
        let f = BuildFacts { commit: "c".into(), fetched: vec![one("sha256", "aa"), one("gitCommit", "bb")], ..Default::default() };
        let v = build(&f);
        let deps = &v["predicate"]["buildDefinition"]["resolvedDependencies"];
        assert_eq!(deps[1], json!({ "name": "fetch:lib", "uri": "https://example.org/x", "digest": { "sha256": "aa" } }));
        assert_eq!(deps[2], json!({ "name": "fetch:lib", "uri": "git+https://example.org/x", "digest": { "gitCommit": "bb" } }));
        assert_eq!(source_commit(&v), Some("c"));
    }

    #[test]
    fn a_plugin_is_a_material_with_its_digest() {
        let f = BuildFacts { commit: "c".into(), plugins: vec![("c".into(), "0.1.0".into(), "sha384:ab".into())], ..Default::default() };
        let v = build(&f);
        let deps = &v["predicate"]["buildDefinition"]["resolvedDependencies"];
        assert_eq!(deps[1], json!({ "name": "plugin:c", "annotations": { "version": "0.1.0" }, "digest": { "sha384": "ab" } }));
        assert_eq!(source_commit(&v), Some("c"));
        assert!(!build(&BuildFacts::default()).to_string().contains("plugin:"));
    }

    #[test]
    fn credentials_never_reach_the_statement() {
        let f = BuildFacts { repository: "https://bob:hunter@example.org/p.git".into(), ..Default::default() };
        let text = build(&f).to_string();
        assert!(!text.contains("hunter") && !text.contains("bob"), "{text}");
        assert!(text.contains("https://example.org/p.git"));
        assert_eq!(without_credentials("https://example.org/a@b"), "https://example.org/a@b");
    }

    #[test]
    fn statement_is_canonicalizable_and_readable_back() {
        let mut f = BuildFacts { artifact_name: "j.tar.gz".into(), job_id: "j".into(), ..Default::default() };
        f.artifact_digests.insert("sha512".into(), "aa".into());
        f.signers = vec![(Algorithm::MlDsa87, "k1".into()), (Algorithm::SlhDsaSha2_256s, "k2".into())];
        f.build_metadata = Some(json!({ "schema": 1, "time_travel": { "verdict": "pass" } }));
        let v = build(&f);
        crate::jcs::canonicalize(&v).unwrap();
        assert_eq!(subject_digests(&v).unwrap()["sha512"], "aa");
        assert_eq!(signed_signers(&v).unwrap(), vec![("ML-DSA-87".into(), "k1".into()), ("SLH-DSA-SHA2-256s".into(), "k2".into())]);
        assert_eq!(v["predicateType"], SLSA_PROVENANCE_V1);
    }
}
