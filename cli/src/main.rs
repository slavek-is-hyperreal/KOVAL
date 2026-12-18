use clap::{Args, CommandFactory, Parser, Subcommand};
use koval_core::error::{ErrorCode, ExitCode, KovalError};
use koval_core::oidc::{self, OidcSettings};
use koval_core::token::{ChainTokenSource, ConfigToken, DeviceFlow, EnvToken, ServiceAccount, TokenSource};
use koval_core::{ApiClient, Config};
use std::io::IsTerminal;
use std::time::{Duration, Instant};

mod meta;
mod mode;
mod render;

use mode::{ColorArg, EnvSnapshot, Mode};
use render::{Output, Renderer};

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
    /// Administrative Developer Token management
    Token(TokenArgs),
    /// Track and inspect compilation job histories
    Job(JobArgs),
    /// Manage active webhook notification endpoints
    Webhook(WebhookArgs),
    /// Profile-Guided Optimization (PGO) operations
    Pgo(PgoArgs),
    /// Dry-run a build and show what would happen (not yet: needs server plan endpoint)
    Plan {
        /// Project git URL
        project: String,
        /// Git reference (branch, tag, or commit SHA)
        #[arg(long = "ref", alias = "git-ref", default_value = "main")]
        git_ref: String,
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
    /// Sign in with Keycloak (device flow). Never waits in agent mode (--json or --no-input)
    Login,
    /// Revoke the stored Keycloak login and delete it
    Logout,
    /// Print CLI and output-contract versions
    Version,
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
    /// Save the developer/admin Bearer token
    SetToken { token: String },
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
    /// Create a new developer Bearer token
    Create {
        #[arg(long)]
        name: String,
    },
    /// List all currently active tokens (Admin only)
    List,
    /// Revoke/Deactivate a token by ID
    Delete { id: i64 },
}

#[derive(Args, Debug)]
struct JobArgs {
    #[command(subcommand)]
    command: JobSubcommands,
}

#[derive(Subcommand, Debug)]
enum JobSubcommands {
    /// List last 50 jobs for the active developer token
    List,
    /// Inspect the detailed status of a specific job
    Status { job_id: String },
    /// Wait until a job finishes (NDJSON events with --json). Exit 0 done, 1 failed, 12 timeout
    Wait {
        job_id: String,
        /// Give up after this many seconds (job keeps running on the server)
        #[arg(long, default_value_t = 1800)]
        timeout: u64,
        /// Poll interval in seconds
        #[arg(long, default_value_t = 2)]
        interval: u64,
    },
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
        #[arg(long)]
        secret: String,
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
        /// Git reference (branch, tag, or commit SHA)
        #[arg(long, default_value = "main")]
        git_ref: String,
        /// target architecture target triple
        #[arg(long)]
        target: Option<String>,
        /// cpu profile flag (e.g. native, x86-64-v3)
        #[arg(long, default_value = "native")]
        cpu: String,
    },
    /// Upload profraw files and trigger optimization phase
    Upload {
        /// Instrumented job ID
        instrument_job_id: String,
        /// Directory containing .profraw files
        profiles_dir: String,
    },
}

fn token_chain(config: &Config) -> ChainTokenSource {
    // Environment first (CI/agents), then an OIDC service account, a stored
    // OIDC login, and finally the config file.
    ChainTokenSource(vec![
        Box::new(EnvToken::new()),
        Box::new(ServiceAccount::from_env()),
        Box::new(DeviceFlow::from_env()),
        Box::new(ConfigToken(config.token.clone())),
    ])
}

fn client(config: &Config, tokens: &dyn TokenSource) -> Result<ApiClient, KovalError> {
    ApiClient::new(config.effective_server_url(), tokens)
}

fn read_profraw_dir(dir: &str) -> Result<Vec<(String, Vec<u8>)>, KovalError> {
    let io = |m: String| KovalError::new(ErrorCode::LocalIo, m);
    let path = std::path::Path::new(dir);
    if !path.is_dir() {
        return Err(io(format!("directory '{dir}' does not exist or is not a directory")));
    }
    let entries = std::fs::read_dir(path).map_err(|e| io(format!("failed to read directory '{dir}': {e}")))?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("profraw") {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            let content = std::fs::read(&p).map_err(|e| io(format!("failed to read file '{}': {e}", p.display())))?;
            files.push((name, content));
        }
    }
    if files.is_empty() {
        return Err(io(format!("no .profraw files found in directory '{dir}'")));
    }
    Ok(files)
}

/// Poll a job until it reaches a terminal state. Intermediate changes are
/// emitted as events; the final state is returned as the command result.
fn job_wait(api: &ApiClient, r: &Renderer, job: &str, timeout: u64, interval: u64) -> Result<Output, KovalError> {
    let start = Instant::now();
    let spinner = if r.mode.progress {
        let pb = indicatif::ProgressBar::new_spinner();
        pb.enable_steady_tick(Duration::from_millis(120));
        Some(pb)
    } else {
        None
    };
    let mut last: Option<(String, Option<usize>)> = None;
    let finish = |pb: &Option<indicatif::ProgressBar>| {
        if let Some(pb) = pb {
            pb.finish_and_clear();
        }
    };
    loop {
        let view = match api.job_status(job) {
            Ok(v) => v,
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
                let msg = view.status.error_msg.clone().unwrap_or_else(|| "build failed".to_string());
                return Err(KovalError::new(ErrorCode::BuildFailed, format!("job {job} failed: {msg}")));
            }
            "cancelled" => {
                finish(&spinner);
                return Err(KovalError::new(ErrorCode::Cancelled, format!("job {job} was cancelled")));
            }
            _ => {}
        }
        if start.elapsed() >= Duration::from_secs(timeout) {
            finish(&spinner);
            return Err(KovalError::new(ErrorCode::Timeout, format!("job {job} still '{st}' after {timeout}s"))
                .with_hint(format!("The job keeps running. Resume with: koval job wait {job}")));
        }
        std::thread::sleep(Duration::from_secs(interval.max(1)));
    }
}

/// `koval login`. Human mode runs the device flow and prints the URL and code
/// on stderr. Agent mode (`--json`, `--no-input`) never waits for a person: it
/// succeeds only through a non-interactive source (service account).
fn login(agent: bool) -> Result<Output, KovalError> {
    let settings = OidcSettings::from_env()
        .ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, "KOVAL_OIDC_ISSUER is not set").with_hint("Set it to the realm URL, e.g. http://127.0.0.1:8180/realms/koval"))?;
    let sa = ServiceAccount::from_env();
    if sa.is_configured() {
        sa.token()?;
        return Ok(Output::LoggedIn { source: "service account", issuer: settings.issuer });
    }
    if agent {
        return Err(KovalError::new(ErrorCode::TokenSourceUnavailable, "device login needs a human and is disabled in agent mode")
            .with_hint("Set KOVAL_OIDC_CLIENT_ID and KOVAL_OIDC_CLIENT_SECRET_FILE for a service account, or run `koval login` in a terminal."));
    }
    let http = oidc::http_client()?;
    let auth = oidc::start_device_authorization(&http, &settings)?;
    match &auth.verification_uri_complete {
        Some(u) => eprintln!("To sign in, open:\n  {u}\nand confirm the code {}.", auth.user_code),
        None => eprintln!("To sign in, open:\n  {}\nand enter the code {}.", auth.verification_uri, auth.user_code),
    }
    eprintln!("Waiting for approval (the code expires in {} s)...", auth.expires_in);
    let sess = oidc::poll_device_token(&http, &settings, &auth, &mut std::thread::sleep)?;
    oidc::save_session(&oidc::session_path(), &sess)?;
    Ok(Output::LoggedIn { source: "device flow", issuer: settings.issuer })
}

fn run(cli: Cli, r: &Renderer) -> Result<Option<Output>, KovalError> {
    let agent = cli.no_input || r.mode.json;
    let mut config = Config::load();
    let tokens = token_chain(&config);
    let out = match cli.command {
        Commands::Config(c) => match c.command {
            ConfigSubcommands::SetServer { url } => {
                config.server_url = Some(url.clone());
                config.save()?;
                Output::ConfigSaved { key: "server_url", value: url }
            }
            ConfigSubcommands::SetToken { token } => {
                config.token = Some(token);
                config.save()?;
                Output::ConfigSaved { key: "token", value: "********".to_string() }
            }
            ConfigSubcommands::Show => Output::Config {
                path: Config::file_path().display().to_string(),
                server_url: config.effective_server_url(),
                token_set: tokens.token().is_ok(),
            },
        },
        Commands::Token(t) => {
            let api = client(&config, &tokens)?;
            match t.command {
                TokenSubcommands::Create { name } => Output::TokenCreated(api.create_token(&name)?),
                TokenSubcommands::List => Output::Tokens(api.list_tokens()?),
                TokenSubcommands::Delete { id } => {
                    api.delete_token(id)?;
                    Output::TokenDeleted { id }
                }
            }
        }
        Commands::Job(j) => {
            let api = client(&config, &tokens)?;
            match j.command {
                JobSubcommands::List => Output::Jobs(api.list_jobs()?),
                JobSubcommands::Status { job_id } => {
                    let status = api.job_status(&job_id)?;
                    Output::JobStatus { job: job_id, status }
                }
                JobSubcommands::Wait { job_id, timeout, interval } => job_wait(&api, r, &job_id, timeout, interval)?,
            }
        }
        Commands::Webhook(w) => {
            let api = client(&config, &tokens)?;
            match w.command {
                WebhookSubcommands::Create { url, secret } => Output::WebhookCreated(api.create_webhook(&url, &secret)?),
                WebhookSubcommands::List => Output::Webhooks(api.list_webhooks()?),
                WebhookSubcommands::Delete { id } => {
                    api.delete_webhook(id)?;
                    Output::WebhookDeleted { id }
                }
            }
        }
        Commands::Pgo(p) => {
            let api = client(&config, &tokens)?;
            match p.command {
                PgoSubcommands::Instrument { project, git_ref, target, cpu } => {
                    let hardware = schema::HardwareProfile {
                        cpu: schema::CpuProfile { flags: vec![cpu], ..Default::default() },
                        ..Default::default()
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
                    };
                    Output::PgoSubmitted { job: api.submit_job(&req)?.id }
                }
                PgoSubcommands::Upload { instrument_job_id, profiles_dir } => {
                    let files = read_profraw_dir(&profiles_dir)?;
                    if !r.mode.json {
                        eprintln!("Uploading {} .profraw files...", files.len());
                    }
                    Output::PgoUploaded(api.upload_pgo_profiles(&instrument_job_id, files)?)
                }
            }
        }
        Commands::Plan { .. } => {
            return Err(KovalError::new(ErrorCode::NotYetImplemented, "koval plan: not yet: needs server plan endpoint")
                .with_hint("The server has no dry-run endpoint yet. Use `koval pgo instrument` or the HTTP API to submit builds."));
        }
        Commands::Schema { commands, errors, output } => {
            let section = if commands { meta::Section::Commands } else if errors { meta::Section::Errors } else { meta::Section::All };
            meta::schema(&Cli::command(), section, output.as_deref())?
        }
        Commands::Explain { code } => meta::explain(&code)?,
        Commands::Login => login(agent)?,
        Commands::Logout => {
            let settings = OidcSettings::from_env()
                .ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, "KOVAL_OIDC_ISSUER is not set"))?;
            let had = oidc::logout(&oidc::http_client()?, &settings, &oidc::session_path())?;
            Output::LoggedOut { had_session: had }
        }
        Commands::Version => Output::Version { cli: env!("CARGO_PKG_VERSION") },
    };
    Ok(Some(out))
}

fn main() {
    let env = EnvSnapshot::capture();
    let stdout_tty = std::io::stdout().is_terminal();
    let stderr_tty = std::io::stderr().is_terminal();

    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand) {
                e.exit();
            }
            // Parse failure: honour --json even though clap could not finish parsing.
            let wants_json = env.output_json || std::env::args().any(|a| a == "--json");
            let mode = Mode::resolve(wants_json, ColorArg::Auto, &env, stdout_tty, stderr_tty);
            let err = render::usage_error(&e.render().to_string());
            Renderer { mode }.emit_error(&err);
            std::process::exit(ExitCode::Usage.code());
        }
    };

    let mode = Mode::resolve(cli.json, cli.color, &env, stdout_tty, stderr_tty);
    let renderer = Renderer { mode };
    match run(cli, &renderer) {
        Ok(Some(out)) => renderer.emit(&out),
        Ok(None) => {}
        Err(e) => {
            renderer.emit_error(&e);
            std::process::exit(e.exit().code());
        }
    }
}
