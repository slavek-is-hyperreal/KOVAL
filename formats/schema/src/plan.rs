//! The answer of `POST /plan` (`koval plan`): what a build request would do.
//! Contract: docs/api.md.

use serde::{Deserialize, Serialize};

/// Value of [`BuildPlan::schema`].
pub const PLAN_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildPlan {
    pub schema: u32,
    /// Always `build_plan`.
    #[serde(rename = "type")]
    pub kind: String,
    pub project: String,
    pub git_ref: String,
    /// The commit `git_ref` resolved to.
    pub commit: String,
    pub submodules: Vec<PlanSubmodule>,
    /// `[[fetch]]`: what the server fetches before the build, sorted by name
    /// (absent without the table). A plan fetches none of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fetch: Vec<FetchedSource>,
    /// `rust` or `c`.
    pub backend: String,
    pub build_system: String,
    /// `standard` or `pgo_instrument`.
    pub job_type: String,
    /// `None`: the architecture of the build host.
    pub target: Option<String>,
    /// `firecracker` or `host-unsafe-dev`.
    pub sandbox: String,
    /// Digests of the guest images (in the VM).
    pub image: Option<PlanImage>,
    /// Tools that the image does not have, laid over it (absent without one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<PlanBlock>,
    /// The plugins that take part (absent without one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<PlanPlugin>,
    /// `rustc -vV` and `cargo -vV` (without a VM).
    pub toolchain: Option<String>,
    /// Committer time of the commit, as `SOURCE_DATE_EPOCH`.
    pub source_date_epoch: String,
    /// Flags, features, environment and CMake arguments, each with its origin.
    pub flags: Vec<PlanFlag>,
    /// For every table of `koval.toml`, where its settings come from (absent
    /// from an older server).
    #[serde(default)]
    pub settings: Vec<PlanSetting>,
    /// The recipe of the request, when it has one.
    #[serde(default)]
    pub recipe: Option<crate::RecipeUsed>,
    pub cache_defines: bool,
    pub swarog: PlanSwarog,
    /// `[swarog_ext] link` rule ids.
    pub link_rules: Vec<String>,
    pub time_travel: Option<PlanTimeTravel>,
    pub cache: PlanCache,
    pub warnings: Vec<String>,
    /// The verdict of KOVAL Guard: with `refused` a build would end there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<crate::guard::GuardReport>,
}

/// A block: a file of the server with more tools for the build image.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanBlock {
    pub name: String,
    pub sha256: String,
    /// Who asked for it: a file of the project, `koval.toml`, the recipe or the
    /// request.
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanSubmodule {
    pub path: String,
    pub url: String,
    pub commit: String,
}

/// A source of `[[fetch]]`, the same in the plan, the job's metadata and the
/// cache key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchedSource {
    pub name: String,
    pub url: String,
    /// `sha256:`, `sha384:` or `sha512:` and the digest of the archive, or
    /// `gitCommit:` and the full commit.
    pub digest: String,
    /// The directory of the source that the build is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanImage {
    pub kernel: String,
    /// Empty when the root image is that of a plugin.
    pub rootfs: String,
}

/// A plugin that takes part in the build.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanPlugin {
    pub id: String,
    pub version: String,
    /// `sha384:<hex>` of its manifest.
    pub digest: String,
}

/// Who had a say in one table of `koval.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanSetting {
    /// Without brackets: `rules`, `c`, `swarog`, ...
    pub table: String,
    /// `request`, `recipe` and `koval.toml`, the first one wins (except in
    /// `[swarog]`, see `keys`); `default` when none of them says anything.
    pub sources: Vec<String>,
    /// Only for `swarog`, where a later one cannot weaken the check: each key with its
    /// value and the one that decided it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<PlanKey>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanKey {
    pub key: String,
    pub value: String,
    /// One of `request`, `recipe`, `koval.toml` and `default`.
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanFlag {
    /// `rustflags`, `cflags`, `cxxflags`, `ldflags`, `feature`, `env` or
    /// `cmake_arg`.
    pub kind: String,
    pub value: String,
    /// The rule or default that gave it.
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanSwarog {
    /// `off`, `scan`, `auto` or `on`.
    pub mode: String,
    /// Whether the returned binaries would be built with SWARog: `yes`, `no`
    /// or `unknown` (only a build can tell).
    pub applied: String,
    pub reason: String,
    /// The host's ISA scan: `not_run`, or `after_build` (its result is unknown
    /// until then).
    pub isa_scan: String,
    pub target_features: Vec<String>,
    pub allow: Vec<String>,
    /// Version of the SWARog plugin of the build image.
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanTimeTravel {
    pub run: Vec<String>,
    pub at: Vec<String>,
    /// `error` or `warn`.
    pub on_failure: String,
    pub timeout_secs: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanCache {
    /// `hit`, `miss`, `not_cacheable` or `unknown`.
    pub status: String,
    pub key: Option<String>,
    pub reason: String,
}
