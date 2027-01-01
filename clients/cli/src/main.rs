use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use koval_client::client::check_job_id;
use koval_client::error::{ErrorCode, ExitCode, KovalError};
use koval_client::issuer::{self, IssuerSource, ResolvedIssuer, Use};
use koval_client::oidc::{self, OidcSettings};
use koval_client::text::one_line;
use koval_client::verify::{is_full_commit, Expected};
use koval_client::token::{ChainTokenSource, DeviceFlow, EnvToken, ServiceAccount, TokenSource};
use koval_client::lang::{self, Text};
use koval_client::{text, tr, ApiClient, Config};
use std::io::IsTerminal;
use std::time::{Duration, Instant};

mod access;
mod approve;
mod archive;
mod computer;
mod phone;
mod download;
mod eventlog;
mod adminplugin;
mod adminroot;
mod notices;
mod guard;
mod help;
mod helper;
mod interrupt;
mod link;
mod live;
mod meta;
mod mode;
mod pin;
mod plugin;
mod probecmd;
mod render;
mod suggest;
mod tty;
mod words;

use mode::{ColorArg, EnvSnapshot, Mode};
use render::{Output, Renderer};

koval_client::lang::languages!("pl");

#[derive(Parser, Debug)]
#[command(name = "koval", version, about = "Koval High-Performance Compiler Sandbox CLI")]
pub struct Cli {
    /// Machine-readable output: one JSON document (NDJSON for streams)
    #[arg(long, global = true)]
    json: bool,
    /// When to use color in human output
    #[arg(long, global = true, value_enum, default_value = "auto")]
    color: ColorArg,
    /// Never prompt (koval never prompts; accepted for script compatibility)
    #[arg(long, global = true)]
    no_input: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Manage CLI configuration settings
    Config(ConfigArgs),
    /// The users and services that have signed in (administrators)
    Token(TokenArgs),
    /// Make a one-time code that lets the installer on another computer build one project for it
    InstallCode {
        /// The project's https address
        #[arg(required_unless_present_any = ["list", "withdraw"])]
        project: Option<String>,
        /// Branch, tag or commit (default: the project's default branch)
        #[arg(long = "ref")]
        git_ref: Option<String>,
        /// Your codes and passes that are waiting, in use or just ended
        #[arg(long, conflicts_with_all = ["project", "git_ref", "withdraw"])]
        list: bool,
        /// End a code or pass of yours, and the build it made
        #[arg(long, value_name = "ID", conflicts_with_all = ["project", "git_ref"])]
        withdraw: Option<i64>,
    },
    /// You are signed in and have no role here: your number, and a request with the invitation password of an administrator
    Access(access::AccessArgs),
    /// This computer as your second factor
    Computer(computer::ComputerArgs),
    /// Your phone's six digits as your second factor, for the panel
    Phone(phone::PhoneArgs),
    /// Open the administrator's part with the key of this computer, for 15 minutes without use and 8 hours at most. Needs a terminal
    Unlock {
        /// Only lists and states of others: no contents, no change
        #[arg(long)]
        read_only: bool,
    },
    /// Close the administrator's part
    Lock,
    /// Approve a dangerous act with the key of this computer, or refuse it. Needs a terminal
    Approve(approve::ApproveArgs),
    /// Ask for a dangerous act, and wait for its end
    Act(approve::ActArgs),
    /// Track and inspect compilation job histories
    Job(JobArgs),
    /// Manage active webhook notification endpoints
    Webhook(WebhookArgs),
    /// Profile-Guided Optimization (PGO) operations
    Pgo(PgoArgs),
    /// Build a project for a machine. Without --profile the machine is this one, measured now
    Build {
        #[command(flatten)]
        request: RequestArgs,
        /// Follow the live log, then show the final status. Exit 0 done, 1 failed, 5 refused by KOVAL Guard, 14 cancelled
        #[arg(long)]
        wait: bool,
        /// Download the result into this directory when the build is done and unpack it there (implies --wait)
        #[arg(long, value_name = "DIR")]
        output: Option<String>,
        /// Show the whole build log in a terminal instead of one changing line
        #[arg(long)]
        log: bool,
    },
    /// Show what a build would do, without building: commit, flags and their origin, SWARog, cache
    Plan(RequestArgs),
    /// Known vulnerabilities in what is built: the advisories, a check, alerts, exceptions
    Guard(guard::GuardArgs),
    /// What only administrators of the server do
    Admin(adminplugin::AdminArgs),
    /// Hardware profile of this machine (measured now), or of a saved profile file
    Probe {
        /// How long to measure: quick (seconds), standard (about 30 s), full (at most 5 minutes)
        #[arg(long, default_value = "quick", value_parser = ["quick", "standard", "full"])]
        level: String,
        /// Show this profile file instead of measuring
        #[arg(long, value_name = "FILE", conflicts_with_all = ["level", "cache"])]
        read: Option<String>,
        /// Keep the result in this file and use it again while the machine stays the same
        #[arg(long, value_name = "FILE")]
        cache: Option<String>,
        /// Also write the profile to this file, for `koval plan --profile`
        #[arg(long, value_name = "FILE")]
        save: Option<String>,
    },
    /// Verify an artifact against its signed provenance: both post-quantum signatures (ML-DSA-87 and SLH-DSA), the artifact digest and the transparency log proof. Exit 20 on any failure. With pinned keys the configured server is asked for revocations
    Verify {
        /// The artifact file, e.g. <job>.tar.gz
        artifact: String,
        /// Provenance bundle (default: <name>.provenance.json next to <name>.tar.gz, else <artifact>.provenance.json)
        #[arg(long)]
        bundle: Option<String>,
        /// Download the bundle of this job from the server instead of reading a file
        #[arg(long, conflicts_with = "bundle")]
        job: Option<String>,
        /// Look for --job among the jobs of every user, not only your own (administrators)
        #[arg(long, requires = "job")]
        all: bool,
        /// Pinned public keys: a saved GET /keys document (default: trusted-keys.json next to the config file, if present)
        #[arg(long)]
        keys: Option<String>,
        /// Fetch the public keys from the configured server (trusted for this run only; reported as "fetched")
        #[arg(long, conflicts_with = "keys")]
        fetch_keys: bool,
        /// Require the signed statement to name this project. Equal: with or without user@, case of scheme and host, :443, a final / and .git
        #[arg(long, value_name = "URL")]
        project: Option<String>,
        /// Require the signed statement to name this commit (the full hash, 40 or 64 hex digits)
        #[arg(long, value_name = "SHA")]
        commit: Option<String>,
    },
    /// Print the machine-readable description of commands, exit codes, errors and output types
    Schema {
        /// Only the command tree
        #[arg(long, conflicts_with_all = ["errors", "output"])]
        commands: bool,
        /// Only exit codes and error codes
        #[arg(long, conflicts_with_all = ["commands", "output"])]
        errors: bool,
        /// Field contract of one output document type (e.g. jobs)
        #[arg(long, value_name = "TYPE")]
        output: Option<String>,
    },
    /// Explain a stable error code, e.g. KV-A0002
    Explain {
        code: String,
    },
    /// Sign in at the identity provider (device flow). Never waits in agent mode (--json or --no-input)
    Login {
        /// Accept an issuer that differs from the cached one (use only when the change is expected)
        #[arg(long)]
        accept_new_issuer: bool,
    },
    /// Revoke the stored login and delete it
    Logout,
    /// Make, sign and examine plugin packages (local files only), and ask a plugin that is in use on the server
    Plugin(plugin::PluginArgs),
    /// Read the server's event log: what you did and what happened to your builds, or everybody's (administrators)
    Log(eventlog::LogArgs),
    /// Print CLI and output-contract versions
    Version,
}

/// The options that make a build request: the same for `build` and `plan`.
#[derive(Args, Debug)]
pub struct RequestArgs {
    /// Project git URL
    project: String,
    /// Git reference (branch, tag, or commit SHA). HEAD is the project's default branch
    #[arg(long = "ref", alias = "git-ref", default_value = "HEAD")]
    git_ref: String,
    /// Hardware profile of the target machine (JSON written by `koval probe --save` or koval-probe). Without it `build` measures this machine and `plan` assumes a machine with no known CPU features
    #[arg(long, value_name = "FILE")]
    profile: Option<String>,
    /// Compilation target triple. Default: the build host's; C/C++ builds take
    /// i686-unknown-linux-gnu when the profile is of a 32-bit x86 CPU
    #[arg(long)]
    target: Option<String>,
    /// Build only this binary
    #[arg(long)]
    binary: Option<String>,
    /// Build only this package
    #[arg(long)]
    package: Option<String>,
    /// Extra CMake cache definition -DNAME=VALUE (repeatable)
    #[arg(long = "cmake-arg", value_name = "-DNAME=VALUE", allow_hyphen_values = true)]
    cmake_args: Vec<String>,
    /// Argument of ./configure, such as --enable-avx (repeatable)
    #[arg(long = "configure-arg", value_name = "ARG", allow_hyphen_values = true)]
    configure_args: Vec<String>,
    /// Variable or goal of make, such as TARGET=SANDYBRIDGE (repeatable)
    #[arg(long = "make-arg", value_name = "VAR=VALUE")]
    make_args: Vec<String>,
    /// Option of Meson, such as -Denable_tests=false (repeatable)
    #[arg(long = "meson-arg", value_name = "-Dname=VALUE", allow_hyphen_values = true)]
    meson_args: Vec<String>,
    /// A block of the server: tools that the build image does not have, such as meson with ninja and nasm (repeatable). A Meson project gets it by itself
    #[arg(long = "block", value_name = "NAME")]
    blocks: Vec<String>,
    /// The directory of a C/C++ project inside the repository (default: what koval.toml says, else the root)
    #[arg(long, value_name = "DIR")]
    source_dir: Option<String>,
    /// A recipe: a koval.toml of your own for a project that has none, or in place of tables of the project's. Arguments given as options are added to its own; --source-dir, --submodules and --swarog go before it
    #[arg(long, value_name = "FILE")]
    recipe: Option<String>,
    /// Fetch git submodules, or not (default: what koval.toml says)
    #[arg(long)]
    submodules: Option<bool>,
    /// Return these binaries (repeatable; not with --binary)
    #[arg(long = "bin", value_name = "NAME")]
    binaries: Vec<String>,
    /// Always build with SWARog ("true") or rebuild when needed ("auto")
    #[arg(long, value_name = "auto|true", value_parser = ["auto", "true"])]
    swarog: Option<String>,
    /// SWARog opt-in, such as fma-unfused (repeatable; some change results)
    #[arg(long = "swarog-allow", value_name = "KEY")]
    swarog_allow: Vec<String>,
    /// What KOVAL Guard does with known vulnerabilities: warn, or refuse the build ("deny"). It can only be stricter than the server and the project
    #[arg(long, value_name = "warn|deny", value_parser = ["warn", "deny"])]
    guard: Option<String>,
    /// The instrumented build of PGO
    #[arg(long)]
    pgo_instrument: bool,
}

impl RequestArgs {
    fn into_request(self, hardware: schema::HardwareProfile) -> schema::JobRequest {
        schema::JobRequest {
            hardware,
            project: self.project,
            git_ref: self.git_ref,
            binary: self.binary,
            package: self.package,
            target: self.target,
            pgo_phase: self.pgo_instrument.then(|| "instrument".to_string()),
            cmake_args: (!self.cmake_args.is_empty()).then_some(self.cmake_args),
            options: schema::BuildOptions {
                configure_args: self.configure_args,
                make_args: self.make_args,
                meson_args: self.meson_args,
                blocks: self.blocks,
                source_dir: self.source_dir,
                submodules: self.submodules,
                binaries: self.binaries,
                swarog: swarog_request(self.swarog, self.swarog_allow),
                guard: self.guard.map(|policy| schema::guard::GuardRequest { policy: Some(policy), allow: Vec::new() }),
                // The text of the file: see `read_recipe`.
                recipe: None,
            },
        }
    }
}

#[derive(Args, Debug)]
struct ConfigArgs {
    #[command(subcommand)]
    command: ConfigSubcommands,
}

#[derive(Subcommand, Debug)]
enum ConfigSubcommands {
    /// Save the target Koval server API base URL
    SetServer { url: String },
    /// Save the identity provider's issuer address (with Keycloak: the realm URL); it wins over server discovery
    SetIssuer { url: String },
    /// View the current active CLI configuration
    Show,
}

#[derive(Args, Debug)]
struct TokenArgs {
    #[command(subcommand)]
    command: TokenSubcommands,
}

#[derive(Subcommand, Debug)]
enum TokenSubcommands {
    /// List the users and service accounts, blocked ones too (Admin only)
    List,
    /// Block a user or service account, or end a break-glass token, by ID
    Delete { id: i64 },
    /// Unblock a user or service account that was blocked (Admin only)
    Restore { id: i64 },
}

#[derive(Args, Debug)]
struct JobArgs {
    #[command(subcommand)]
    command: JobSubcommands,
}

#[derive(Subcommand, Debug)]
enum JobSubcommands {
    /// List last 50 jobs for the active developer token
    List {
        /// Jobs of every user (administrators only)
        #[arg(long)]
        all: bool,
    },
    /// Inspect the detailed status of a specific job
    Status {
        job_id: String,
        /// Write the options KOVAL suggests for the job as a recipe into this new file, for `koval build --recipe`. An existing file is never replaced
        #[arg(long, value_name = "FILE")]
        write_recipe: Option<String>,
        /// The recipe the job was built with, if it had one: its other tables are kept
        #[arg(long, value_name = "FILE", requires = "write_recipe")]
        recipe: Option<String>,
        /// For sources that the build wanted to download and the project names without a digest or commit: download each once, on this computer, and write what came into the recipe
        #[arg(long, requires = "write_recipe")]
        pin: bool,
        /// Keep the archives that --pin downloads in this folder. Without it they are only read and nothing is stored
        #[arg(long, value_name = "DIR", requires = "pin")]
        pin_dir: Option<std::path::PathBuf>,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
    /// Cancel a job: a queued job never starts, a running job is stopped and ends `cancelled`. KV-C0002 when it already finished
    Cancel {
        job_id: String,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
    /// Print a job's build log; --follow streams it live until the job ends (NDJSON with --json). Exit 0 done, 1 failed, 5 refused by KOVAL Guard, 10 lost to a restart of the server, 14 cancelled
    Log {
        job_id: String,
        /// Stream the log live (Server-Sent Events) until the job ends
        #[arg(long, short = 'f')]
        follow: bool,
        /// Write the log bytes as the build produced them, control characters included
        #[arg(long)]
        raw: bool,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
    /// Download the result of a finished job as <DIR>/<job_id>.tar.gz, checking its SHA-256
    Download {
        job_id: String,
        /// Directory to write into (made if missing)
        #[arg(long, value_name = "DIR", default_value = ".")]
        output: String,
        /// Also unpack the archive into <DIR>/<job_id>/
        #[arg(long)]
        extract: bool,
        /// Largest total size of the unpacked files, in MiB
        #[arg(long, value_name = "MIB", default_value_t = archive::MAX_SIZE_MIB, requires = "extract")]
        max_size: u64,
        /// Largest number of files, directories and links unpacked
        #[arg(long, value_name = "N", default_value_t = archive::MAX_ENTRIES, requires = "extract")]
        max_entries: u64,
        /// Replace the file and the unpacked directory if they exist
        #[arg(long)]
        force: bool,
        /// With pinned keys, accept a job that the server did not sign. A wrong signature is still refused
        #[arg(long)]
        allow_unsigned: bool,
        /// Take the result although an administrator has blocked a plugin that took part in the build. Only for this job; the server writes it down
        #[arg(long)]
        accept_blocked: bool,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
    /// Wait until a job finishes (NDJSON events with --json). A server that does not answer is asked again until --timeout. Exit 0 done, 1 failed, 5 refused by KOVAL Guard, 10 lost to a restart of the server, 12 timeout, 14 cancelled
    Wait {
        job_id: String,
        /// Give up after this many seconds (job keeps running on the server)
        #[arg(long, default_value_t = 1800)]
        timeout: u64,
        /// Poll interval in seconds (default 4 stays under the default server rate limit)
        #[arg(long, default_value_t = 4)]
        interval: u64,
        /// Look among the jobs of every user, not only your own (administrators)
        #[arg(long)]
        all: bool,
    },
}

impl JobSubcommands {
    /// Whether the person asked for the jobs of everybody.
    fn all(&self) -> bool {
        match self {
            JobSubcommands::List { all }
            | JobSubcommands::Status { all, .. }
            | JobSubcommands::Cancel { all, .. }
            | JobSubcommands::Log { all, .. }
            | JobSubcommands::Download { all, .. }
            | JobSubcommands::Wait { all, .. } => *all,
        }
    }
}

/// A job as the person named it: with `--all` or without.
#[derive(Clone, Copy)]
pub struct Named<'a> {
    pub id: &'a str,
    pub all: bool,
}

impl Named<'_> {
    /// As it has to stand in a command that is shown to be typed.
    pub fn typed(&self) -> String {
        if self.all { format!("{} --all", self.id) } else { self.id.to_string() }
    }
}

#[derive(Args, Debug)]
struct WebhookArgs {
    #[command(subcommand)]
    command: WebhookSubcommands,
}

#[derive(Subcommand, Debug)]
enum WebhookSubcommands {
    /// Register a new webhook target endpoint with HMAC signing secret
    Create {
        #[arg(long)]
        url: String,
        /// File that holds the signing secret (one line, at least 32 bytes); - reads it from standard input
        #[arg(long, value_name = "FILE", required_unless_present = "secret", conflicts_with = "secret")]
        secret_file: Option<String>,
        // Still taken, with a warning: other users of the machine can see it. Hidden like `--cpu`.
        #[arg(long, hide = true)]
        secret: Option<String>,
    },
    /// List registered webhooks for the active token
    List,
    /// Deactivate a webhook endpoint by ID
    Delete { id: i64 },
}

#[derive(Args, Debug)]
struct PgoArgs {
    #[command(subcommand)]
    command: PgoSubcommands,
}

#[derive(Subcommand, Debug)]
enum PgoSubcommands {
    /// Submit a new job with PGO phase set to 'instrument'
    Instrument {
        /// Project git URL
        project: String,
        /// Git reference (branch, tag, or commit SHA). HEAD is the project's default branch
        #[arg(long, default_value = "HEAD")]
        git_ref: String,
        /// target architecture target triple
        #[arg(long)]
        target: Option<String>,
        /// Hardware profile of the target machine (JSON written by `koval probe --save` or koval-probe). Without it this machine is measured. The optimized build uses the same profile
        #[arg(long, value_name = "FILE")]
        profile: Option<String>,
        // Refused with a hint. Hidden and without help: --help and `koval schema` do not offer it.
        #[arg(long, hide = true)]
        cpu: Option<String>,
    },
    /// Upload profraw files and trigger optimization phase
    Upload {
        /// Instrumented job ID
        instrument_job_id: String,
        /// Directory containing .profraw files
        profiles_dir: String,
    },
}

/// Resolves the OIDC issuer: env, then config, then the server's
/// `/auth/config`. Records a newly discovered issuer in the config (best
/// effort; `persist` makes a save failure an error).
fn resolve_issuer(config: &mut Config, use_: Use, accept_new: bool) -> Result<Option<ResolvedIssuer>, KovalError> {
    let env = std::env::var("KOVAL_OIDC_ISSUER").ok();
    let server = config.effective_server_url();
    let snapshot = config.clone();
    let mut discover = || match &server {
        Some(s) => Ok(issuer::fetch_auth_config(s)?.issuer),
        None => Ok(None),
    };
    issuer::resolve(env.as_deref(), &snapshot, use_, accept_new, &mut discover)
}

/// The `swarog` member of a request, when a flag asks for one.
fn swarog_request(enable: Option<String>, allow: Vec<String>) -> Option<schema::SwarogRequest> {
    if enable.is_none() && allow.is_empty() {
        return None;
    }
    let enable = enable.map(|e| if e == "true" { schema::SwarogEnable::Bool(true) } else { schema::SwarogEnable::Mode(e) });
    Some(schema::SwarogRequest { enable, allow: (!allow.is_empty()).then_some(allow) })
}

/// Token source that reports a configuration problem instead of being skipped.
struct Failing(KovalError);

impl TokenSource for Failing {
    fn name(&self) -> &'static str {
        "oidc issuer"
    }
    fn token(&self) -> Result<String, KovalError> {
        Err(self.0.clone())
    }
}

fn token_chain(config: &mut Config) -> ChainTokenSource {
    // Environment first (break-glass, or an access token), then an OIDC
    // service account and a stored OIDC login. The issuer is looked up (and
    // possibly discovered) only when an OIDC source could actually be used.
    let env_token = std::env::var("KOVAL_TOKEN").map(|t| !t.trim().is_empty()).unwrap_or(false);
    let service = std::env::var("KOVAL_OIDC_CLIENT_ID").map(|v| !v.trim().is_empty()).unwrap_or(false);
    let wants_oidc = !env_token && (service || oidc::session_path().exists());
    let mut oidc_sources: Vec<Box<dyn TokenSource>> = Vec::new();
    if wants_oidc {
        match resolve_issuer(config, Use::Cached, false) {
            Ok(r) => {
                let iss = r.map(|r| {
                    if r.cache {
                        config.cache_discovered_issuer(&r.issuer);
                        let _ = config.save();
                    }
                    r.issuer
                });
                oidc_sources.push(Box::new(ServiceAccount::from_env_with_issuer(iss.clone())));
                oidc_sources.push(Box::new(DeviceFlow::new(iss.as_deref().map(|i| OidcSettings::for_issuer(i).client(config.cli_client_id())), oidc::session_path())));
            }
            Err(e) => oidc_sources.push(Box::new(Failing(e))),
        }
    }
    let mut chain: Vec<Box<dyn TokenSource>> = vec![Box::new(EnvToken::new())];
    chain.extend(oidc_sources);
    ChainTokenSource(chain)
}

fn client(config: &Config, tokens: &dyn TokenSource) -> Result<ApiClient, KovalError> {
    Ok(helper::signed(config, unsigned(config, tokens)?))
}

/// Without the key of an open part.
fn unsigned(config: &Config, tokens: &dyn TokenSource) -> Result<ApiClient, KovalError> {
    Ok(ApiClient::new(config.effective_server_url(), tokens)?.noting(eventlog::UNWRITTEN.clone()).counting(adminroot::UNSEEN.clone()).counting_acts(notices::UNSEEN.clone()))
}

/// Largest hardware profile file read.
const MAX_PROFILE_BYTES: u64 = 1024 * 1024;

fn read_profile(path: &str) -> Result<schema::HardwareProfile, KovalError> {
    use std::io::Read;
    let io = |e: std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("cannot read the profile '{path}': {e}", path, e = lang::io(&e)));
    let mut text = String::new();
    std::fs::File::open(path).map_err(io)?.take(MAX_PROFILE_BYTES + 1).read_to_string(&mut text).map_err(io)?;
    if text.len() as u64 > MAX_PROFILE_BYTES {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the profile '{path}' is larger than 1 MiB", path)));
    }
    serde_json::from_str(&text)
        .map_err(|e| KovalError::new(ErrorCode::UsageGeneric, text!("'{path}' is not a hardware profile: {e}", path, e)))
}

const MAX_RECIPE_BYTES: u64 = 64 * 1024;

/// The text of a recipe, as it is: the server checks it, and its digest is
/// that of the file.
fn read_recipe(path: &str) -> Result<String, KovalError> {
    use std::io::Read;
    let io = |e: std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("cannot read the recipe '{path}': {e}", path, e = lang::io(&e)));
    let mut text = String::new();
    std::fs::File::open(path).map_err(io)?.take(MAX_RECIPE_BYTES + 1).read_to_string(&mut text).map_err(io)?;
    if text.len() as u64 > MAX_RECIPE_BYTES {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the recipe '{path}' is larger than 64 KiB", path)));
    }
    Ok(text)
}

/// `koval job status --write-recipe`.
fn write_recipe(job: &str, status: &koval_client::JobStatusView, earlier: Option<&str>, path: &str, pin: Option<Option<&std::path::Path>>) -> Result<Output, KovalError> {
    let usage = |m: Text| KovalError::new(ErrorCode::UsageGeneric, m);
    let suggested = status.build_metadata.as_ref().map(|m| &m["suggestions"]).filter(|s| s.is_object());
    let Some(suggested) = suggested else {
        return Err(usage(text!("nothing is suggested for job {job}: no recipe was written", job)));
    };
    match (&status.recipe, earlier) {
        (Some(_), None) => return Err(usage(text!("job {job} was built with a recipe: name that file too, with --recipe FILE", job))),
        (used, Some(_)) if used.is_none() || !recipe_taken(earlier, used.as_ref()) => {
            return Err(usage(text!("job {job} was not built with the recipe that --recipe names (its SHA-384 is another)", job)));
        }
        _ => {}
    }
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(KovalError::new(ErrorCode::LocalIo, text!("the file '{path}' exists; name a new one", path)));
    }
    let mut suggested = suggested.clone();
    if let Some(dir) = pin {
        let list = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
        let mut tell = |line: String| eprintln!("{}", tr!("Downloading once, to work out the digest: {line}", line));
        let entries = pin::entries(&list(&suggested["downloads"]), &list(&suggested["tables"]["fetch"]), &pin::PUBLIC, dir, &mut tell)?;
        if !entries.is_empty() {
            suggested["tables"]["fetch"] = entries.into();
        }
    } else if let Some(name) = suggest::incomplete(&suggested) {
        return Err(usage(text!("the project names no digest or commit for '{name}': add --pin, and koval downloads it once on this computer and writes the digest of what came", name)));
    }
    let (text, command) = suggest::recipe(&suggested, earlier, path)
        .ok_or_else(|| KovalError::new(ErrorCode::BadResponse, text!("the server's suggestions for job {job} cannot be written as a recipe", job)))?;
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot write the recipe '{path}': {e}", path, e = lang::io(&e))))?;
    Ok(Output::RecipeWritten { job: job.to_string(), path: path.to_string(), command })
}

/// Whether the server took the recipe that was sent. An older one ignores it
/// and would build something else.
fn recipe_taken(sent: Option<&str>, taken: Option<&schema::RecipeUsed>) -> bool {
    use sha2::Digest;
    sent.is_none_or(|text| taken.is_some_and(|t| t.sha384 == format!("{:x}", sha2::Sha384::digest(text))))
}

fn read_profraw_dir(dir: &str) -> Result<Vec<(String, Vec<u8>)>, KovalError> {
    let io = |m: Text| KovalError::new(ErrorCode::LocalIo, m);
    let path = std::path::Path::new(dir);
    if !path.is_dir() {
        return Err(io(text!("directory '{dir}' does not exist or is not a directory", dir)));
    }
    let entries = std::fs::read_dir(path).map_err(|e| io(text!("failed to read directory '{dir}': {e}", dir, e = lang::io(&e))))?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("profraw") {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            let content = std::fs::read(&p).map_err(|e| io(text!("failed to read file '{title}': {e}", title = p.display(), e = lang::io(&e))))?;
            files.push((name, content));
        }
    }
    if files.is_empty() {
        return Err(io(text!("no .profraw files found in directory '{dir}'", dir)));
    }
    Ok(files)
}

/// The error of a job that ended `failed`.
fn job_failed(named: Named, reason: Option<Text>) -> KovalError {
    let job = named.id;
    let msg = reason.unwrap_or_else(|| text!("build failed"));
    let code = ErrorCode::of_failed_job(&msg.english());
    let mut failed = KovalError::new(code, text!("job {job} failed: {msg}", job, msg));
    if code == ErrorCode::BuildFailed {
        failed = failed.with_hint(text!("Read the log: koval job log {job}, then fix the project.", job = named.typed()));
    }
    ref_hint(failed)
}

/// [`job_failed`], with what the server suggests to build again with.
fn with_suggestions(named: Named, view: &koval_client::JobStatusView) -> KovalError {
    let none = serde_json::Value::Null;
    let suggested = view.build_metadata.as_ref().map_or(&none, |m| &m["suggestions"]);
    let mut failed = job_failed(named, view.reason(suggest::shown(view)));
    if let Some(lines) = suggest::block(suggested, &named.typed()) {
        let lines: String = lines.into_iter().map(|(indent, line)| format!("\n{:indent$}{line}", "")).collect();
        failed = failed.with_hint(text!("Read the log: koval job log {job}{lines}", job = named.typed(), lines));
        failed.details = Some(serde_json::json!({ "suggestions": suggested }));
    }
    failed
}

/// How long to stay away after a `429`.
fn rate_limit_pause(e: &KovalError, otherwise: u64) -> Duration {
    Duration::from_secs(e.retry_after_s.unwrap_or(otherwise).clamp(1, 60))
}

/// Poll a job until it reaches a terminal state. Intermediate changes are
/// emitted as events; the final state is returned as the command result.
/// `connect` makes a client with a token that is valid now: a wait can
/// outlive an access token. A server that does not answer is asked again
/// until `timeout`; without one (`u64::MAX`) as long as [`link::Link`] allows.
fn job_wait(connect: &dyn Fn() -> Result<ApiClient, KovalError>, r: &Renderer, named: Named, timeout: u64, interval: u64, link: &mut link::Link) -> Result<Output, KovalError> {
    let job = named.id;
    let mut api: Option<ApiClient> = None;
    // Whether a 401 is answered with a new token: after the current one was
    // accepted, and after an outage, which it may not have outlived.
    let mut may_renew = false;
    let start = Instant::now();
    let spinner = if r.mode.progress {
        let pb = indicatif::ProgressBar::new_spinner();
        pb.enable_steady_tick(Duration::from_millis(120));
        Some(pb)
    } else {
        None
    };
    let say = |line: &str| match &spinner {
        Some(pb) => pb.suspend(|| eprintln!("{line}")),
        None => eprintln!("{line}"),
    };
    let mut last: Option<(String, Option<usize>)> = None;
    let finish = |pb: &Option<indicatif::ProgressBar>| {
        if let Some(pb) = pb {
            pb.finish_and_clear();
        }
    };
    loop {
        let asked = match &api {
            Some(a) => a.job_status(job),
            None => connect().and_then(|a| api.insert(a).job_status(job)),
        };
        // After the request, which can itself take seconds.
        let remaining = Duration::from_secs(timeout).saturating_sub(start.elapsed());
        let view = match asked {
            Ok(v) => {
                may_renew = true;
                link.back(r, job, &say);
                v
            }
            Err(e) if e.code == ErrorCode::Unauthorized && may_renew => {
                api = None;
                may_renew = false;
                continue;
            }
            // Rate limited: back off (honouring Retry-After) and keep waiting;
            // only the deadline ends the wait.
            Err(e) if e.code == ErrorCode::RateLimited => {
                link.back(r, job, &say);
                if remaining.is_zero() {
                    finish(&spinner);
                    return Err(KovalError::new(ErrorCode::Timeout, text!("job {job} still not finished after {timeout}s (rate limited by the server)", job, timeout))
                        .with_hint(text!("The job keeps running. Resume with: koval job wait {job}", job = named.typed())));
                }
                let pause = rate_limit_pause(&e, interval.max(1).saturating_mul(2));
                if spinner.is_none() && !r.mode.json {
                    eprintln!("{}", tr!("Rate limited by the server; retrying in {seconds} s", seconds = pause.as_secs()));
                }
                std::thread::sleep(pause.min(remaining.max(Duration::from_secs(1))));
                continue;
            }
            Err(e) if e.is_temporary() => {
                may_renew = true;
                let pause = link.lost(r, job, &e, &say);
                if timeout != u64::MAX && remaining.is_zero() {
                    finish(&spinner);
                    return Err(KovalError::new(ErrorCode::Timeout, text!("job {job}: no answer from the server when {timeout}s had passed ({why})", job, timeout, why = e.message_text()))
                        .with_hint(text!("Resume with: koval job wait {job}", job = named.typed())));
                }
                if timeout == u64::MAX && link.given_up() {
                    finish(&spinner);
                    return Err(link::gone(job, e).with_hint(text!("Resume with: koval job wait {job}", job = named.typed())));
                }
                std::thread::sleep(pause.min(remaining.max(Duration::from_secs(1))));
                continue;
            }
            Err(e) => {
                finish(&spinner);
                return Err(e);
            }
        };
        let st = view.status.status.clone();
        let key = (st.clone(), view.status.position);
        if last.as_ref() != Some(&key) {
            let ev = Output::JobEvent { job: job.to_string(), status: st.clone(), position: view.status.position };
            match &spinner {
                Some(pb) => pb.set_message(ev.to_human(r.painter()).trim_end().to_string()),
                None if r.mode.json => r.emit(&ev),
                None => eprint!("{}", ev.to_human(r.painter())),
            }
            last = Some(key);
        }
        match st.as_str() {
            "done" => {
                finish(&spinner);
                return Ok(Output::JobResult { job: job.to_string(), status: view });
            }
            "failed" => {
                finish(&spinner);
                return Err(with_suggestions(named, &view));
            }
            "cancelled" => {
                finish(&spinner);
                return Err(KovalError::new(ErrorCode::Cancelled, text!("job {job} was cancelled", job)));
            }
            _ => {}
        }
        if start.elapsed() >= Duration::from_secs(timeout) {
            finish(&spinner);
            return Err(KovalError::new(ErrorCode::Timeout, text!("job {job} still '{st}' after {timeout}s", job, st, timeout))
                .with_hint(text!("The job keeps running. Resume with: koval job wait {job}", job = named.typed())));
        }
        std::thread::sleep(Duration::from_secs(interval.max(1)));
    }
}

/// What the status says about a failed job: the log stream does not say why.
/// A few attempts, so that one lost request does not blame the project.
fn failure_reason(connect: &dyn Fn() -> Result<ApiClient, KovalError>, job: &str) -> Option<Text> {
    for tries in 0..4 {
        match connect().and_then(|api| api.job_status(job)) {
            Ok(v) => return v.reason(false),
            Err(e) if tries < 3 && (e.is_temporary() || e.code == ErrorCode::RateLimited) => std::thread::sleep(link::pause(tries, e.retry_after_s)),
            Err(_) => break,
        }
    }
    None
}

/// The exit of a finished job: done is a result, failed exit 1 (10 when a
/// restart of the server ended it), cancelled exit 14.
fn final_status(connect: &dyn Fn() -> Result<ApiClient, KovalError>, named: Named, status: &str) -> Result<Output, KovalError> {
    let job = named.id;
    match status {
        "done" => Ok(Output::LogEnd { job: job.to_string(), status: status.to_string() }),
        "failed" => {
            match failure_reason(connect, job) {
                Some(msg) if ErrorCode::of_failed_job(&msg.english()) != ErrorCode::BuildFailed => Err(job_failed(named, Some(msg))),
                _ => Err(KovalError::new(ErrorCode::BuildFailed, text!("job {job} failed", job)).with_hint(text!("Read the error with: koval job status {job}", job = named.typed()))),
            }
        }
        "cancelled" => Err(KovalError::new(ErrorCode::Cancelled, text!("job {job} was cancelled", job))),
        other => Err(KovalError::new(ErrorCode::BadResponse, text!("job {job} ended with an unknown status '{other}'", job, other))),
    }
}

/// `koval job log --follow`: the live log (`GET /build/{id}/log/stream`).
/// Lines go to stdout (human) or as NDJSON `log` documents (agent); status
/// changes and gaps go to stderr (human) or as `status`/`gap` documents. A
/// dropped connection is resumed with Last-Event-ID; see [`follow_log`].
fn job_log_follow(connect: &dyn Fn() -> Result<ApiClient, KovalError>, r: &Renderer, named: Named, raw: bool) -> Result<Output, KovalError> {
    let status = follow_log(connect, r, named, raw, &mut live::Live::lines(), &mut link::Link::default())?;
    final_status(connect, named, &status)
}

/// Writes to stdout past the renderer, which would remove escape sequences.
fn write_raw(text: &str) -> Result<(), KovalError> {
    use std::io::Write;
    let mut out = std::io::stdout();
    out.write_all(text.as_bytes())
        .and_then(|_| out.flush())
        .map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot write the log: {e}", e = lang::io(&e))))
}

/// Streams the log until the job ends and returns its final status. A stream
/// that breaks while the server answers is opened again up to 5 times in a
/// row; a server that does not answer is waited for as [`link::Link`] allows.
fn follow_log(connect: &dyn Fn() -> Result<ApiClient, KovalError>, r: &Renderer, named: Named, raw: bool, live: &mut live::Live, link: &mut link::Link) -> Result<String, KovalError> {
    let job = named.id;
    let silence = Duration::from_secs(60);
    let mut api = connect()?;
    let mut may_renew = false;
    let mut last: Option<String> = None;
    let mut failures = 0;
    loop {
        let mut stream = match api.log_stream(job, last.as_deref()) {
            Ok(s) => s,
            Err(e) if e.code == ErrorCode::RateLimited => {
                std::thread::sleep(rate_limit_pause(&e, 2));
                continue;
            }
            Err(e) if e.is_temporary() || (e.code == ErrorCode::Unauthorized && may_renew) => {
                // Is it the stream, or the server? The status tells.
                match api.job_status(job) {
                    Ok(_) if e.is_temporary() && failures < 5 => {
                        link.back(r, job, &|line| live.say(line));
                        failures += 1;
                        std::thread::sleep(Duration::from_secs(2));
                    }
                    Ok(_) => return Err(e),
                    Err(again) if again.code == ErrorCode::RateLimited => std::thread::sleep(rate_limit_pause(&again, 2)),
                    Err(again) if again.code == ErrorCode::Unauthorized && may_renew => {
                        may_renew = false;
                        match connect() {
                            Ok(new) => api = new,
                            // The identity provider is away as well.
                            Err(x) if x.is_temporary() => {
                                may_renew = true;
                                wait_for_server(r, named, x, live, link)?;
                            }
                            Err(x) => return Err(x),
                        }
                    }
                    Err(again) if again.is_temporary() => {
                        may_renew = true;
                        wait_for_server(r, named, again, live, link)?;
                    }
                    Err(again) => return Err(again),
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        may_renew = true;
        link.back(r, job, &|line| live.say(line));
        loop {
            let ev = match stream.next(silence) {
                Ok(Some(ev)) => ev,
                Ok(None) => break,
                Err(e) if e.is_temporary() && failures < 5 => break,
                Err(e) => return Err(e),
            };
            failures = 0;
            if ev.id.is_some() {
                last = ev.id.clone();
            }
            let data: serde_json::Value = serde_json::from_str(&ev.data)
                .map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("log stream: bad event data: {e}", e)))?;
            let num = |k: &str| data.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
            let text = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            match ev.name.as_str() {
                "log" => {
                    let lines: Vec<String> = data["lines"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    if live.is_one_line() {
                        live.log(&lines);
                    } else if raw && !r.mode.json {
                        write_raw(&lines.iter().map(|l| format!("{l}\n")).collect::<String>())?;
                    } else {
                        r.emit(&Output::LogLines { job: job.to_string(), seq: num("seq"), first: num("first"), lines });
                    }
                }
                "gap" => {
                    let o = Output::LogGap { job: job.to_string(), from: num("from"), to: num("to") };
                    if live.is_one_line() {
                        continue;
                    }
                    if r.mode.json { r.emit(&o) } else { eprint!("{}", o.to_human(r.painter())) }
                }
                "reset" => {
                    let o = Output::LogReset { job: job.to_string(), reason: text("reason") };
                    if live.is_one_line() {
                        live.restart();
                        continue;
                    }
                    if r.mode.json { r.emit(&o) } else { eprint!("{}", o.to_human(r.painter())) }
                }
                "status" => {
                    let o = Output::JobEvent { job: job.to_string(), status: text("status"), position: None };
                    if live.is_one_line() {
                        live.state(words::state(&text("status")));
                        continue;
                    }
                    if r.mode.json { r.emit(&o) } else { eprint!("{}", o.to_human(r.painter())) }
                }
                "end" => return Ok(text("status")),
                _ => {}
            }
        }
        failures += 1;
        if failures > 5 {
            return Err(KovalError::new(ErrorCode::Network, text!("log stream of job {job} ended without its end event", job))
                .with_hint(text!("Resume with: koval job log {job} --follow", job = named.typed())));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// One pause of [`follow_log`] while the server does not answer.
fn wait_for_server(r: &Renderer, named: Named, e: KovalError, live: &live::Live, link: &mut link::Link) -> Result<(), KovalError> {
    let job = named.id;
    let pause = link.lost(r, job, &e, &|line| live.say(line));
    if link.given_up() {
        return Err(link::gone(job, e).with_hint(text!("Resume with: koval job log {job} --follow", job = named.typed())));
    }
    std::thread::sleep(pause);
    Ok(())
}

/// Points at `--ref` when the server could not fetch what was asked for.
fn ref_hint(e: KovalError) -> KovalError {
    if e.message.contains("Failed to fetch git ref") || e.message.contains("Failed to checkout git ref") {
        e.with_hint(text!("Check the project URL, and that the branch, tag or commit exists: name it with --ref (without --ref the project's default branch is built)."))
    } else {
        e
    }
}

/// What `koval build` does when the job is queued.
struct After {
    wait: bool,
    output: Option<String>,
    /// Every line of the log also in a terminal.
    log: bool,
    /// The build is for this machine.
    here: bool,
    /// Names the directory of the unpacked result.
    name: String,
}

/// The name of a project for a directory: the last part of its URL.
fn project_name(url: &str) -> String {
    let last = url.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("");
    let name: String = last.trim_end_matches(".git").chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(64).collect();
    match name.trim_start_matches(['.', '-']) {
        "" => "build".to_string(),
        name => name.to_string(),
    }
}

/// `koval build`: submit (never retried), and with `--wait` or `--output`
/// follow the job to its end.
fn build(config: &Config, tokens: &dyn TokenSource, r: &Renderer, args: RequestArgs, after: After) -> Result<Output, KovalError> {
    let saved = args.profile.as_deref().map(read_profile).transpose()?;
    let recipe = args.recipe.as_deref().map(read_recipe).transpose()?;
    let api = client(config, tokens)?;
    // A directory that cannot be made must not cost a build.
    if let Some(dir) = &after.output {
        std::fs::create_dir_all(dir).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot use the output directory '{dir}': {e}", dir, e = lang::io(&e))))?;
    }
    let hardware = match saved {
        Some(p) => p,
        None => probecmd::this_machine(r.mode)?,
    };
    let mut req = args.into_request(hardware);
    req.options.recipe = recipe;
    let queued = api
        .submit_job(&req)
        .map_err(|e| match e.code {
            ErrorCode::RateLimited => e,
            _ if e.exit().retryable() => e.with_hint(text!("The build may have been queued: look at `koval job list` before you send it again.")),
            _ => e,
        })?;
    let job = queued.id;
    check_job_id(&job).map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("the server answered with a bad job id: {message}", message = e.message)))?;
    if !recipe_taken(req.options.recipe.as_deref(), queued.recipe.as_ref()) {
        return Err(KovalError::new(ErrorCode::BadResponse, text!("the server did not take the recipe: job {job} is built without it", job))
            .with_hint(text!("The server is older than this program. Stop the build: koval job cancel {job}. The same can be said with options (--make-arg, --cmake-arg ...).", job)));
    }
    // What the signed statement of the result has to name.
    let asked = Expected {
        job: None,
        project: Some(req.project.clone()),
        git_ref: Some(req.git_ref.clone()),
        commit: Some(req.git_ref.clone()).filter(|r| is_full_commit(r)),
    };
    let submitted = Output::BuildSubmitted { job: job.clone(), project: req.project, git_ref: req.git_ref, recipe: queued.recipe };
    if !after.wait && after.output.is_none() {
        return Ok(submitted);
    }
    // Before the job id is shown: from then on Ctrl+C has an answer.
    interrupt::watch(r.mode, interrupt::waiting(Named { id: &job, all: false }));
    if r.mode.json {
        r.emit(&submitted);
    } else {
        eprintln!("{}", tr!("Build queued: job {job}", job));
    }
    follow_and_fetch(config, tokens, r, &job, asked, after).map_err(|e| match e.code {
        // Nothing was built: there is nothing to wait for or to fetch.
        ErrorCode::BuildFailed | ErrorCode::Cancelled | ErrorCode::GuardRefused | ErrorCode::GuardUnchecked => e,
        // Fetching the same again is not the answer to a failed check.
        _ if e.exit() == ExitCode::VerifyFailed => e,
        _ => {
            let hint = text!("{hint} The job is {job}: koval job wait {job}, then koval job download {job}.", hint = e.effective_hint_text(), job);
            e.with_hint(hint)
        }
    })
}

/// What `build --wait` does after the job is queued.
fn follow_and_fetch(config: &Config, tokens: &dyn TokenSource, r: &Renderer, job: &str, asked: Expected, after: After) -> Result<Output, KovalError> {
    // The stream is a convenience: whatever breaks it, the status tells how
    // the job ends.
    let mut live = if r.mode.progress && !after.log { live::Live::one_line() } else { live::Live::lines() };
    let short = live.is_one_line();
    let connect = || client(config, tokens);
    let named = Named { id: job, all: false };
    let mut link = link::Link::default();
    let followed = follow_log(&connect, r, named, false, &mut live, &mut link);
    let tail = live.finish();
    if short && matches!(followed.as_deref(), Ok("failed")) {
        eprintln!("{}", tr!("The last lines of the log (all of it: koval job log {job}):", job));
        for l in tail {
            eprintln!("  {}", koval_client::text::plain(&l));
        }
    }
    if let Err(e) = followed {
        if !r.mode.json {
            eprintln!("{}", tr!("The live log is not available ({message}); waiting for the status.", message = one_line(&e.message)));
        }
    }
    let result = job_wait(&connect, r, named, u64::MAX, 4, &mut link)?;
    let Some(dir) = after.output else { return Ok(result) };
    r.emit(&result);
    let unpack = download::Unpack::Beside { name: &after.name, here: after.here };
    download::run(r, &connect, named, asked, &dir, unpack, false, false, false)
}

/// The server says which client id `koval login` uses at its identity
/// provider; kept only for the issuer it names, and only when it is not ours.
fn learn_client_id(config: &mut Config, issuer: &str) {
    let Some(server) = config.effective_server_url() else { return };
    let Ok(announced) = issuer::fetch_auth_config(&server) else { return };
    if announced.issuer.as_deref().map(|i| i.trim_end_matches('/')) != Some(issuer) {
        return;
    }
    let id = Some(announced.cli_client_id).filter(|i| i != oidc::CLI_CLIENT_ID);
    if id != config.oidc_client_id {
        config.oidc_client_id = id;
        let _ = config.save();
    }
}

/// `koval login`. Human mode runs the device flow and prints the URL and code
/// on stderr. Agent mode (`--json`, `--no-input`) never waits for a person: it
/// succeeds only through a non-interactive source (service account).
fn login(agent: bool, config: &mut Config, accept_new: bool) -> Result<Output, KovalError> {
    let resolved = resolve_issuer(config, Use::Verify, accept_new)?.ok_or_else(|| {
        KovalError::new(ErrorCode::UsageGeneric, text!("no OIDC issuer: KOVAL_OIDC_ISSUER is not set and the server announces none"))
            .with_hint(text!("Set KOVAL_OIDC_ISSUER or run `koval config set-issuer <realm URL>`, e.g. http://127.0.0.1:8180/realms/koval; or point koval at your KOVAL server: koval config set-server <url>."))
    })?;
    learn_client_id(config, &resolved.issuer);
    let settings = OidcSettings::for_issuer(&resolved.issuer).client(config.cli_client_id());
    let remember = |config: &mut Config| {
        if resolved.cache {
            config.cache_discovered_issuer(&resolved.issuer);
            let _ = config.save();
        }
    };
    let sa = ServiceAccount::from_env_with_issuer(Some(settings.issuer.clone()));
    if sa.is_configured() {
        sa.token()?;
        remember(config);
        return Ok(Output::LoggedIn { source: "service account", issuer: settings.issuer });
    }
    if agent {
        return Err(KovalError::new(ErrorCode::TokenSourceUnavailable, text!("device login needs a human and is disabled in agent mode"))
            .with_hint(text!("Set KOVAL_OIDC_CLIENT_ID and KOVAL_OIDC_CLIENT_SECRET_FILE for a service account, or run `koval login` in a terminal.")));
    }
    // Show where the user is about to authenticate before anything is sent.
    eprintln!("{}", tr!("Identity provider: {issuer} (from {label})", issuer = one_line(&settings.issuer), label = render::source_word(resolved.source.label())));
    let http = oidc::http_client()?;
    let auth = oidc::start_device_authorization(&http, &settings)?;
    match &auth.verification_uri_complete {
        Some(u) => eprintln!("{}", tr!("To sign in, open:\n  {u}\nand confirm the code {user_code}.", u = one_line(u), user_code = one_line(&auth.user_code))),
        None => eprintln!("{}", tr!("To sign in, open:\n  {verification_uri}\nand enter the code {user_code}.", verification_uri = one_line(&auth.verification_uri), user_code = one_line(&auth.user_code))),
    }
    eprintln!("{}", tr!("Waiting for approval (the code expires in {expires_in} s)...", expires_in = auth.expires_in));
    let sess = oidc::poll_device_token(&http, &settings, &auth, &mut std::thread::sleep)?;
    oidc::save_session(&oidc::session_path(), &sess)?;
    remember(config);
    Ok(Output::LoggedIn { source: "device flow", issuer: settings.issuer })
}

/// The signing secret of a webhook: one line of a file or of standard input.
/// What it holds is never repeated in a message.
fn webhook_secret(file: Option<&str>, argument: Option<String>) -> Result<String, KovalError> {
    const LONGEST: u64 = 4096;
    let Some(file) = file else {
        eprintln!("{}", tr!("Warning: a secret on the command line can be seen by other users of this computer and stays in the shell's history. Use --secret-file <FILE>, or --secret-file - for standard input."));
        return Ok(argument.unwrap_or_default());
    };
    let secret = line_of(file, LONGEST).map_err(|io| KovalError::new(ErrorCode::LocalIo, text!("cannot read the webhook secret from {file}: {io}", file, io = lang::io(&io))))?;
    secret.ok_or_else(|| {
        KovalError::new(ErrorCode::LocalIo, text!("{file} does not hold a webhook secret: one line of text, at most {longest} bytes", file, longest = LONGEST)).with_hint(text!("Make one with: openssl rand -hex 32 > secret.txt"))
    })
}

/// The one line of a file, or of standard input (`-`), without its end. `None`:
/// it holds something else.
fn line_of(file: &str, longest: u64) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    match file {
        "-" => std::io::stdin().lock().take(longest + 1).read_to_end(&mut bytes)?,
        path => std::fs::File::open(path).and_then(|f| f.take(longest + 1).read_to_end(&mut bytes))?,
    };
    let too_long = bytes.len() as u64 > longest;
    let text = String::from_utf8(bytes).unwrap_or_default();
    let line = text.strip_suffix('\n').map(|s| s.strip_suffix('\r').unwrap_or(s)).unwrap_or(&text);
    Ok((!too_long && !line.is_empty() && !line.contains(['\n', '\r'])).then(|| line.to_string()))
}

/// Default pinned key file: `trusted-keys.json` next to the config file.
fn default_pinned_keys() -> std::path::PathBuf {
    Config::file_path().parent().map(|p| p.join("trusted-keys.json")).unwrap_or_else(|| "trusted-keys.json".into())
}

#[allow(clippy::too_many_arguments)]
/// `koval verify`. Keys: `--keys` (pinned), else `--fetch-keys` (fetched
/// from the server, reported as such), else the default pinned file.
fn verify(config: &Config, tokens: &dyn TokenSource, artifact: &str, bundle: Option<String>, job: Option<String>, all: bool, keys: Option<String>, fetch_keys: bool, project: Option<String>, commit: Option<String>) -> Result<Output, KovalError> {
    use koval_client::verify::{self as kv, KeySource};
    if project.as_deref().is_some_and(|p| p.trim().is_empty()) {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("--project needs a URL")));
    }
    if commit.as_deref().is_some_and(|c| !is_full_commit(c)) {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("--commit needs the full commit hash: 40 or 64 hex digits")));
    }
    // With --job the bundle must be that job's.
    let asked = Expected { job: job.clone(), project, git_ref: None, commit };
    let artifact = std::path::Path::new(artifact);
    if !artifact.is_file() {
        return Err(KovalError::new(ErrorCode::LocalIo, text!("artifact '{artifact}' does not exist or is not a file", artifact = artifact.display())));
    }
    let (mut key_list, source) = if let Some(k) = keys {
        (kv::read_key_list(std::path::Path::new(&k))?, KeySource::Pinned(k))
    } else if fetch_keys {
        let server = config.effective_server_url().ok_or_else(|| KovalError::new(ErrorCode::ServerNotConfigured, text!("--fetch-keys needs a server URL")))?;
        let mut fetched = kv::fetch_key_list(&server)?;
        // A revocation the user has pinned holds against the server's list.
        let path = default_pinned_keys();
        let pinned = download::pinned_keys(&path).map_err(|e| e.with_hint(text!("Repair or remove {path}: the revocations written there apply to fetched keys too.", path = path.display())))?;
        if let Some(pinned) = pinned {
            fetched.take_revocations(&pinned);
        }
        (fetched, KeySource::Fetched(format!("{}/keys", server.trim_end_matches('/'))))
    } else {
        let p = default_pinned_keys();
        if !p.is_file() {
            return Err(KovalError::new(ErrorCode::NoTrustedKeys, text!("no --keys given and no pinned key file at {title}", title = p.display())));
        }
        (kv::read_key_list(&p)?, KeySource::Pinned(p.display().to_string()))
    };
    let (bundle, bundle_path) = match job {
        Some(id) => {
            let under = if all { "/admin" } else { "" };
            (client(config, tokens)?.of_everybody(all).provenance_bundle(&id)?, std::path::PathBuf::from(format!("server:{under}/build/{id}/provenance")))
        }
        None => {
            let p = bundle.map(std::path::PathBuf::from).unwrap_or_else(|| kv::default_bundle_path(artifact));
            (kv::read_bundle(&p)?, p)
        }
    };
    // Pinned keys: the server may only take trust away.
    let revocations = matches!(source, KeySource::Pinned(_)).then(|| kv::check_revocations(config.effective_server_url().as_deref(), &mut key_list, &bundle));
    match kv::verify_artifact(artifact, &bundle_path, &bundle, &key_list, source) {
        Ok(mut v) => {
            if let Some(r) = revocations {
                v.revocations = r;
            }
            v.expect(&asked).map(Output::Verified)
        }
        Err(mut e) => {
            if let (Some(r), Some(d)) = (revocations, e.details.as_mut()) {
                d["revocations"] = serde_json::json!(r);
            }
            Err(e)
        }
    }
}

fn run(cli: Cli, r: &Renderer) -> Result<Option<Output>, KovalError> {
    let agent = cli.no_input || r.mode.json;
    let (command, call) = match cli.command {
        Commands::Plugin(p) => match p.on_the_server() {
            Ok(call) => (None, Some(call)),
            // Local files only: no configuration, no token, no server.
            Err(p) => return Ok(Some(Output::Plugin(Box::new(plugin::run(*p)?)))),
        },
        other => (Some(other), None),
    };
    let Some(command) = command else {
        let mut config = Config::load()?;
        let tokens = token_chain(&mut config);
        return call.map(|a| plugin::call::call(&client(&config, &tokens)?, a)).transpose();
    };
    if let Commands::Log(a) = &command {
        if let Some(done) = a.local() {
            return done.map(Some);
        }
    }
    // These four need nothing from the file, and `explain` is where its error
    // sends the reader. Saving checks the file again, so it stays as it is.
    let mut config = match Config::load() {
        Ok(c) => c,
        Err(_) if matches!(command, Commands::Version | Commands::Explain { .. } | Commands::Schema { .. } | Commands::Probe { .. }) => Config::default(),
        Err(e) => return Err(e),
    };
    let tokens = token_chain(&mut config);
    let out = match command {
        Commands::Config(c) => match c.command {
            ConfigSubcommands::SetServer { url } => {
                config.server_url = Some(url.clone());
                config.save()?;
                Output::ConfigSaved { key: "server_url", value: url }
            }
            ConfigSubcommands::SetIssuer { url } => {
                let url = issuer::validate_issuer(&url, text!("the command line"))?;
                config.oidc_issuer = Some(url.clone());
                config.oidc_issuer_source = Some(issuer::SOURCE_MANUAL.to_string());
                config.save()?;
                Output::ConfigSaved { key: "oidc_issuer", value: url }
            }
            ConfigSubcommands::Show => {
                let env_issuer = std::env::var("KOVAL_OIDC_ISSUER").ok().filter(|v| !v.trim().is_empty());
                let (oidc_issuer, oidc_issuer_source) = match env_issuer {
                    Some(v) => (Some(v.trim().trim_end_matches('/').to_string()), Some(IssuerSource::Env.label().to_string())),
                    None => (config.oidc_issuer.clone(), config.oidc_issuer.as_ref().map(|_| config.oidc_issuer_source.clone().unwrap_or_else(|| issuer::SOURCE_MANUAL.to_string()))),
                };
                Output::Config {
                    path: Config::file_path().display().to_string(),
                    server_url: config.effective_server_url(),
                    token_set: tokens.token().is_ok(),
                    oidc_issuer,
                    oidc_issuer_source,
                }
            }
        },
        Commands::Token(t) => {
            let api = client(&config, &tokens)?;
            match t.command {
                TokenSubcommands::List => Output::Tokens(api.list_tokens()?),
                TokenSubcommands::Restore { id } => {
                    api.restore_token(id)?;
                    Output::TokenRestored { id }
                }
                TokenSubcommands::Delete { id } => {
                    api.delete_token(id)?;
                    Output::TokenDeleted { id }
                }
            }
        }
        Commands::Job(j) => {
            let all = j.command.all();
            let connect = || Ok(client(&config, &tokens)?.of_everybody(all));
            let api = connect()?;
            match j.command {
                JobSubcommands::List { .. } => Output::Jobs(api.list_jobs()?),
                JobSubcommands::Status { job_id, write_recipe: Some(path), recipe, pin, pin_dir, .. } => {
                    let earlier = recipe.as_deref().map(read_recipe).transpose()?;
                    let status = api.job_status(&job_id)?;
                    write_recipe(&job_id, &status, earlier.as_deref(), &path, pin.then_some(pin_dir.as_deref()))?
                }
                JobSubcommands::Status { job_id, .. } => {
                    let status = api.job_status(&job_id)?;
                    Output::JobStatus { named: Named { id: &job_id, all }.typed(), job: job_id, status }
                }
                JobSubcommands::Wait { job_id, timeout, interval, .. } => {
                    let named = Named { id: &job_id, all };
                    interrupt::watch(r.mode, interrupt::waiting(named));
                    job_wait(&connect, r, named, timeout, interval, &mut link::Link::default())?
                }
                JobSubcommands::Download { job_id, output, extract, max_size, max_entries, force, allow_unsigned, accept_blocked, .. } => {
                    let limits = archive::Limits { size_mib: max_size, entries: max_entries };
                    let unpack = if extract { download::Unpack::Required(limits) } else { download::Unpack::No };
                    download::run(r, &connect, Named { id: &job_id, all }, Expected::default(), &output, unpack, force, allow_unsigned, accept_blocked)?
                }
                JobSubcommands::Cancel { job_id, .. } => {
                    let a = api.cancel_job(&job_id)?;
                    Output::JobCancel { job: job_id, status: a.status }
                }
                JobSubcommands::Log { job_id, follow: false, raw, .. } => {
                    let text = api.job_log(&job_id)?;
                    if raw && !r.mode.json {
                        write_raw(&text)?;
                        return Ok(None);
                    }
                    Output::JobLog { text, job: job_id }
                }
                JobSubcommands::Log { job_id, follow: true, raw, .. } => {
                    let named = Named { id: &job_id, all };
                    interrupt::watch(r.mode, interrupt::waiting(named));
                    job_log_follow(&connect, r, named, raw)?
                }
            }
        }
        Commands::Unlock { read_only } => helper::unlock(&config, &unsigned(&config, &tokens)?, &client(&config, &tokens)?, agent, read_only).map_err(tty::pass_on_interrupt)?,
        Commands::Approve(a) => approve::approve(&config, &client(&config, &tokens)?, unsigned(&config, &tokens)?, agent, a).map_err(tty::pass_on_interrupt)?,
        Commands::Access(a) => access::run(&client(&config, &tokens)?, agent, a.command)?,
        Commands::Act(a) => approve::act(&client(&config, &tokens)?, &unsigned(&config, &tokens)?, a.command)?,
        Commands::Lock => helper::lock(&config, client(&config, &tokens).ok().as_ref())?,
        Commands::Computer(c) => computer::run(&config, &client(&config, &tokens)?, agent, c.command)?,
        Commands::Phone(p) => {
            // Setting up is for whoever has the one-time code, whatever part is
            // open or was closed; removing takes the open part.
            let api = if matches!(p.command, phone::PhoneCommand::Add) { unsigned(&config, &tokens)? } else { client(&config, &tokens)? };
            phone::run(&api, agent, p.command)?
        }
        Commands::InstallCode { project, git_ref, list, withdraw } => {
            let api = client(&config, &tokens)?;
            match (project, withdraw, list) {
                (_, Some(id), _) => {
                    api.withdraw_install_code(id)?;
                    Output::InstallWithdrawn { id }
                }
                (Some(project), None, false) => Output::InstallCode(api.create_install_code(&project, git_ref.as_deref())?),
                _ => Output::InstallCodes(api.list_install_codes()?),
            }
        }
        Commands::Webhook(w) => {
            let api = client(&config, &tokens)?;
            match w.command {
                WebhookSubcommands::Create { url, secret_file, secret } => Output::WebhookCreated(api.create_webhook(&url, &webhook_secret(secret_file.as_deref(), secret)?)?),
                WebhookSubcommands::List => Output::Webhooks(api.list_webhooks()?),
                WebhookSubcommands::Delete { id } => {
                    api.delete_webhook(id)?;
                    Output::WebhookDeleted { id }
                }
            }
        }
        Commands::Pgo(p) => {
            match p.command {
                PgoSubcommands::Instrument { project, git_ref, target, profile, cpu } => {
                    if cpu.is_some() {
                        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the option --cpu was removed: it never chose a processor"))
                            .with_hint(text!("Leave it out to build for this machine, or use --profile FILE (written by `koval probe --save FILE` on the target machine).")));
                    }
                    let saved = profile.as_deref().map(read_profile).transpose()?;
                    let api = client(&config, &tokens)?;
                    let hardware = match saved {
                        Some(p) => p,
                        None => probecmd::this_machine(r.mode)?,
                    };
                    let req = schema::JobRequest {
                        hardware,
                        project,
                        git_ref,
                        binary: None,
                        package: None,
                        target,
                        pgo_phase: Some("instrument".to_string()),
                        cmake_args: None,
                        options: Default::default(),
                    };
                    Output::PgoSubmitted { job: api.submit_job(&req)?.id }
                }
                PgoSubcommands::Upload { instrument_job_id, profiles_dir } => {
                    let api = client(&config, &tokens)?;
                    let files = read_profraw_dir(&profiles_dir)?;
                    if !r.mode.json {
                        eprintln!("{}", tr!("Uploading {count} .profraw files...", count = files.len()));
                    }
                    Output::PgoUploaded(api.upload_pgo_profiles(&instrument_job_id, files)?)
                }
            }
        }
        Commands::Plan(args) => {
            let profile = args.profile.clone();
            let hardware = match &profile {
                Some(path) => read_profile(path)?,
                None => Default::default(),
            };
            let recipe = args.recipe.as_deref().map(read_recipe).transpose()?;
            let mut req = args.into_request(hardware);
            req.options.recipe = recipe;
            let api = client(&config, &tokens)?;
            let mut plan = api.plan(&req).map_err(ref_hint).map_err(|e| {
                if e.http_status == Some(404) {
                    e.with_hint(text!("The server has no plan endpoint; it is older than this CLI."))
                } else {
                    e
                }
            })?;
            if !recipe_taken(req.options.recipe.as_deref(), plan.recipe.as_ref()) {
                return Err(KovalError::new(ErrorCode::BadResponse, text!("the server did not take the recipe: its plan is made without it"))
                    .with_hint(text!("The server is older than this program. The same can be said with options (--make-arg, --cmake-arg ...).")));
            }
            if profile.is_none() {
                plan.warnings.insert(0, "no --profile was given: the flags and the cache key of a build for a real machine will differ (`koval build` measures this machine; to plan that, use `koval probe --save FILE`, then --profile FILE)".to_string());
            }
            Output::Plan(Box::new(plan))
        }
        Commands::Admin(a) => match a.command {
            adminplugin::AdminSubcommands::Plugin(p) => adminplugin::run(client(&config, &tokens)?, p.command)?,
            adminplugin::AdminSubcommands::Access(a) => access::admin(&client(&config, &tokens)?, a.command)?,
            adminplugin::AdminSubcommands::Root { all } => return adminroot::run(&client(&config, &tokens)?, all, r),
            adminplugin::AdminSubcommands::Notices { command } => return notices::run(&client(&config, &tokens)?, &unsigned(&config, &tokens)?, command, r),
        },
        Commands::Guard(g) => guard::run(client(&config, &tokens)?, g.command)?.into(),
        Commands::Build { request, wait, output, log } => {
            let after = After { wait, output, log, here: request.profile.is_none(), name: project_name(&request.project) };
            build(&config, &tokens, r, request, after)?
        }
        Commands::Probe { level, read, cache, save } => {
            let profile = match read {
                Some(path) => read_profile(&path)?,
                None => probecmd::measure(&level, cache, r.mode.progress)?,
            };
            if let Some(path) = save {
                probecmd::save(&path, &profile)?;
            }
            Output::Profile(Box::new(profile))
        }
        Commands::Verify { artifact, bundle, job, all, keys, fetch_keys, project, commit } => verify(&config, &tokens, &artifact, bundle, job, all, keys, fetch_keys, project, commit)?,
        Commands::Schema { commands, errors, output } => {
            let section = if commands { meta::Section::Commands } else if errors { meta::Section::Errors } else { meta::Section::All };
            meta::schema(&Cli::command(), section, output.as_deref())?
        }
        Commands::Explain { code } => meta::explain(&code)?,
        Commands::Login { accept_new_issuer } => login(agent, &mut config, accept_new_issuer)?,
        Commands::Logout => {
            // While the sign-in still holds. What fails here does not keep it.
            helper::lock_all(&config, client(&config, &tokens).ok().as_ref());
            let had = oidc::logout(&oidc::http_client()?, &oidc::session_path())?;
            Output::LoggedOut { had_session: had }
        }
        Commands::Log(a) => eventlog::run(&config, &tokens, r, a)?,
        Commands::Version => Output::Version { cli: env!("CARGO_PKG_VERSION") },
        Commands::Plugin(_) => return Ok(None),
    };
    Ok(Some(out))
}

fn main() {
    if std::env::args_os().nth(1).is_some_and(|a| a == helper::NAME) {
        std::process::exit(helper::run());
    }
    let env = EnvSnapshot::capture();
    let stdout_tty = std::io::stdout().is_terminal();
    let stderr_tty = std::io::stderr().is_terminal();

    lang::set(lang::Lang::from_env());
    let parsed = help::localized(Cli::command()).try_get_matches().and_then(|m| Cli::from_arg_matches(&m));
    let cli = match parsed {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand) {
                e.exit();
            }
            // Parse failure: honour --json even though clap could not finish parsing.
            let wants_json = env.output_json || std::env::args().any(|a| a == "--json");
            let mode = Mode::resolve(wants_json, ColorArg::Auto, &env, stdout_tty, stderr_tty);
            let err = help::usage_error(&e);
            Renderer { mode }.emit_error(&err);
            std::process::exit(ExitCode::Usage.code());
        }
    };

    let mode = Mode::resolve(cli.json, cli.color, &env, stdout_tty, stderr_tty);
    let renderer = Renderer { mode };
    let result = run(cli, &renderer);
    // If Ctrl+C is being answered, its document is the only one.
    let _last = interrupt::hold();
    match result {
        Ok(Some(out)) => {
            renderer.emit(&out);
            eventlog::warn(&renderer);
            adminroot::warn(&renderer);
            notices::warn(&renderer);
            // `plugin check` ends with what it found.
            if let Output::Plugin(done) = &out {
                std::process::exit(done.exit_code());
            }
            // `guard check`: 5 when the policy would refuse.
            if let Output::Guard(said) = &out {
                std::process::exit(said.exit_code());
            }
            // Asked for is not done: 13, as for a job that is not finished.
            if let Output::ActAsked(_) = &out {
                std::process::exit(ExitCode::Pending.code());
            }
            if let Output::ActEnded(e) = &out {
                std::process::exit(e.exit.code());
            }
            if let Output::Log(done) = &out {
                std::process::exit(done.exit_code());
            }
        }
        Ok(None) => {
            adminroot::warn(&renderer);
            notices::warn(&renderer);
        }
        Err(e) => {
            // The provider does not renew the sign-in: nothing is signed for it.
            if e.code == ErrorCode::LoginRequired {
                let _ = Config::load().map(|c| helper::lock_all(&c, None));
            }
            renderer.emit_error(&e);
            adminroot::warn(&renderer);
            notices::warn(&renderer);
            std::process::exit(e.exit().code());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_name_is_a_plain_directory_name() {
        for (url, want) in [
            ("https://github.com/BurntSushi/ripgrep.git", "ripgrep"),
            ("https://example.invalid/a/b/", "b"),
            ("git@example.invalid:x.git", "x"),
            ("https://example.invalid/..", "build"),
            ("https://example.invalid/.git", "build"),
            ("https://example.invalid/-rf\u{1b}[2J", "rf2J"),
            ("", "build"),
        ] {
            assert_eq!(project_name(url), want, "{url}");
        }
    }

    /// A plugin cannot take the name of a command: `koval <plugin> ...` is
    /// planned.
    #[test]
    fn every_command_name_is_reserved_in_the_plugin_format() {
        let root = Cli::command();
        for c in root.get_subcommands() {
            for name in std::iter::once(c.get_name()).chain(c.get_all_aliases()) {
                assert!(koval_plugin_format::manifest::is_reserved(name), "add {name} to RESERVED_IDS");
            }
        }
    }

    #[test]
    fn build_takes_exactly_the_options_of_plan_plus_what_to_do_afterwards() {
        let ids = |name: &str| {
            let root = Cli::command();
            let c = root.find_subcommand(name).unwrap();
            let mut v: Vec<String> = c.get_arguments().map(|a| a.get_id().to_string()).collect();
            v.sort();
            v
        };
        let mut want = ids("plan");
        want.extend(["log", "output", "wait"].map(str::to_string));
        want.sort();
        assert_eq!(ids("build"), want);
    }
}
