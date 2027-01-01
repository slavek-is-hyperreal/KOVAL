// Whoever runs the server reads `tracing` messages, cleaned in one place
// (src/messages.rs). What answers a command says so beside itself (`expect`);
// clippy.toml has the rest of this rule.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

use axum::{
    Router,
};
use std::net::SocketAddr;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

koval_lang::languages!("pl");

pub mod auth;
pub mod backend;
mod blocks;
pub mod buildid;
pub mod db;
#[expect(clippy::print_stderr, reason = "one message, of a variable that koval.toml may not set")]
pub mod forge;
pub mod hwdefaults;
pub mod queue;
pub mod recovery;
pub mod routes;
mod signin;
mod emergency;
mod phone_code;
mod phones;
pub mod webhook;
pub mod worker;
pub mod cache;
pub mod cachedefs;
pub mod ctarget;
pub mod targets;
pub mod pgo;
pub mod leftout;
pub mod unread;
pub mod options;
pub mod recipe;
pub mod outputs;
pub mod planning;
pub mod plugins;
pub mod plan_report;
pub mod sandbox;
pub mod said;
pub mod tool_words;
pub mod swarog;
pub mod swarog_hint;
pub mod isaguard;
pub mod submodules;
pub mod fetched;
mod suggest;
pub mod source;
pub mod timetravel;
pub mod extlink;
pub mod extlink_sites;
pub mod fetch;
pub mod hostgit;
pub mod room;
mod jwt;
pub mod oidc;
pub mod rolefile;
#[expect(clippy::print_stdout, clippy::print_stderr, clippy::disallowed_methods, reason = "the answers of `server admin` and `--check-config`")]
pub mod admin;
pub mod passes;
pub mod access_request;
pub mod mail;
pub mod notices;
pub mod provenance;
mod messages;
pub mod live;
pub mod apierr;
pub mod clock;
pub mod advisories;
pub mod guard;
mod rolemap;
#[allow(dead_code)]
pub mod event_log;
pub mod logbook;
pub mod rights;
pub mod factors;
pub mod parts;
pub mod panel_key;
pub mod acts;
#[cfg(test)]
mod oidc_tests;
#[cfg(test)]
mod tls_tests;
#[cfg(test)]
mod test_signer;
#[cfg(test)]
mod role_tests;
#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod pgo_tests;
#[cfg(test)]
mod hostgit_tests;
#[cfg(test)]
mod revoke_tests;
#[cfg(test)]
mod rights_tests;
#[cfg(test)]
mod factors_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod panel_key_tests;
#[cfg(test)]
mod approve_tests;
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod install_pass_tests;

use crate::queue::JobQueue;
use crate::routes::AppState;
use crate::worker::BuildWorker;

/// Writes a secret into a file that only its owner can read.
fn write_secret_file(path: &std::path::Path, secret: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // mode() only applies on creation; tighten a pre-existing file as well.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    writeln!(f, "{}", secret)?;
    f.sync_all()
}

/// The event log's own thread: the noted lines at once, the rest when due. Once
/// a second it ends the wishes for acts whose time is over.
fn write_the_log(log: logbook::Logbook, conn: Arc<Mutex<rusqlite::Connection>>, acts: Arc<acts::Engine>) {
    std::thread::spawn(move || {
        for turn in 0u64..=u64::MAX {
            // About every 10 seconds and every 5 minutes.
            if turn % 50 == 0 {
                log.keys(&conn, &provenance::keys_dir());
            }
            if turn % 1500 == 0 {
                log.learn_secrets();
                if turn > 0 {
                    log.still_here();
                }
            }
            log.tick(&conn);
            if turn % 5 == 0 {
                if let Err(e) = acts.tick(&conn) {
                    tracing::error!("acts: {e}");
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
}

/// SIGTERM and SIGINT end the server as before, after the log has its last
/// lines.
fn stop_on_signal(log: logbook::Logbook, conn: Arc<Mutex<rusqlite::Connection>>) {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM cannot be received");
    let mut int = signal(SignalKind::interrupt()).expect("SIGINT cannot be received");
    tokio::spawn(async move {
        let number = tokio::select! {
            _ = term.recv() => libc::SIGTERM,
            _ = int.recv() => libc::SIGINT,
        };
        let _ = tokio::task::spawn_blocking(move || log.stop(&conn)).await;
        // SAFETY: the default action of a signal that ends the process.
        unsafe {
            libc::signal(number, libc::SIG_DFL);
            libc::raise(number);
        }
    });
}

/// Why the server does not start, in the words of `--check-config`.
fn refuse(why: &str) -> ! {
    messages::report(tracing::Level::ERROR, why);
    std::process::exit(1);
}

/// Every route of the server (`routes::table`), with what stands in front of
/// them all.
fn router(state: AppState) -> Router {
    let routes = routes::table::router(&state);
    signin::guard(routes, &state)
        .fallback(apierr::not_found_fallback)
        .layer(axum::extract::DefaultBodyLimit::max(routes::table::MAX_BODY))
        .layer(axum::middleware::from_fn_with_state(state.clone(), routes::oidc_prefetch))
        .layer(axum::middleware::from_fn_with_state(state.clone(), routes::noted))
        .with_state(state)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Before everything that could say something.
    messages::start();
    // Before the runtime: under the child's memory limit its threads may not
    // start, and the child would hang instead of ending.
    // Child of the ISA scan (no configuration, no database, no network).
    if args.get(1).map(|s| s.as_str()) == Some(isaguard::SUBCOMMAND) {
        std::process::exit(isaguard::child_main(&args[2..]));
    }
    // Unpacks an archive of `[[fetch]]` inside the sandbox.
    if args.get(1).map(|s| s.as_str()) == Some(fetched::SUBCOMMAND) {
        std::process::exit(fetched::child_main(&args[2..]));
    }
    // The same with the sandbox around it, as a build starts it.
    if args.get(1).map(|s| s.as_str()) == Some("__unpack-apart") {
        std::process::exit(fetched::apart_main(&args[2..]));
    }
    // The same analysis as a scan runs it, child process included.
    if args.get(1).map(|s| s.as_str()) == Some("__isa-judge") {
        std::process::exit(isaguard::judge_main(&args[2..]));
    }
    // The updater of the advisories: another user, no settings, no database.
    if args.get(1).map(|s| s.as_str()) == Some(advisories::update::SUBCOMMAND) {
        std::process::exit(advisories::update::command(&args[2..]));
    }
    if args.get(1).map(|s| s.as_str()) == Some(guard::CHECK_LOCK) {
        std::process::exit(guard::check_lock_command(&args[2..]));
    }
    // Reads one plugin package for an import.
    if args.get(1).map(|s| s.as_str()) == Some(plugins::store::SUBCOMMAND) {
        std::process::exit(plugins::store::child_main(&args[2..]));
    }
    if args.get(1).map(|s| s.as_str()) == Some(plugins::look::SUBCOMMAND) {
        std::process::exit(plugins::look::child_main());
    }
    serve(args)
}

#[tokio::main]
async fn serve(args: Vec<String>) {
    // Local administration (no HTTP): `server admin break-glass ...`
    if args.get(1).map(|s| s.as_str()) == Some("admin") {
        std::process::exit(admin::run(&args[2..]));
    }
    // Would this program start with these settings? For installers.
    if args.get(1).map(|s| s.as_str()) == Some("--check-config") {
        std::process::exit(admin::check_config());
    }
    // From here on this is the server. A wrong setting of the messages is
    // refused with the others, in the next step.
    messages::serve(messages::Settings::from_lookup(&|k| std::env::var(k).ok()).unwrap_or_default());
    // Who may come in is read before anything is touched: a server that
    // refuses to start leaves the database as it was.
    let (oidc_cfg, warnings) = admin::read_settings(&|k| std::env::var(k).ok()).unwrap_or_else(|e| refuse(&e));
    warnings.iter().for_each(|w| messages::report(tracing::Level::WARN, w));
    tracing::info!("Starting Koval Server...");
    tracing::info!("Identity provider: {}", oidc_cfg.issuer);
    match provenance::load_active(&provenance::keys_dir()) {
        Ok(Some(_)) => {}
        Ok(None) => tracing::warn!(
            pl = "brak kluczy podpisu: wyniki NIE są podpisywane (server admin provenance-keys generate).",
            "no signing keys: build results are NOT signed (server admin provenance-keys generate)."
        ),
        Err(e) => tracing::error!(pl = format!("kluczy podpisu nie da się użyć: {e}"), "the signing keys cannot be used: {e}"),
    }
    if std::env::var_os("KOVAL_ADMIN_TOKEN").is_some() {
        tracing::warn!(pl = "KOVAL_ADMIN_TOKEN jest pomijane: tokenów API już nie ma.", "KOVAL_ADMIN_TOKEN is ignored: there are no API tokens any more.");
    }

    // 1. Load configuration from environment variables
    let db_path = std::env::var("KOVAL_DB").unwrap_or_else(|_| "koval.db".to_string());
    let queue_capacity = std::env::var("KOVAL_QUEUE_CAPACITY")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    let rate_limit = std::env::var("KOVAL_RATE_LIMIT")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(20);
    // Absolute: tar packages the results from another working directory.
    let artifacts_dir = std::path::absolute(std::env::var("KOVAL_ARTIFACTS_DIR").unwrap_or_else(|_| "artifacts".to_string()))
        .expect("KOVAL_ARTIFACTS_DIR must not be empty");
    let port = std::env::var("KOVAL_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(8080);

    // The cache key names the running executable: read it before anything can
    // replace it, and do not serve a cache without it.
    if let Err(e) = buildid::server() {
        refuse(&e.to_string());
    }

    if let Some(warning) = source::start_warning() {
        messages::report(tracing::Level::WARN, &warning);
    }

    let mailer = match mail::Settings::from_env() {
        Ok(settings) => settings.map(|s| Arc::new(mail::Mailer::new(s))),
        Err(e) => {
            let english = koval_lang::Lang::ENGLISH;
            refuse(&format!("{}\n{}", e.show(english), e.show(koval_lang::Lang::find("pl").unwrap_or(english))))
        }
    };

    // The copy of the advisories is read once now; a wrong setting ends the start.
    let guard = match advisories::check::Settings::from_env() {
        Ok(settings) => guard::share(guard::Guard::open(settings)),
        Err(e) => {
            refuse(&e.to_string())
        }
    };

    // One server per database: the queue and the running builds live in the
    // memory of one process. Held until the process ends.
    // A command of root may hold it for a moment.
    let _database_lock = match recovery::wait_for_database(std::path::Path::new(&db_path), std::time::Duration::from_secs(5)) {
        Ok(lock) => lock,
        Err(e) => {
            refuse(&e.to_string())
        }
    };

    // 2. Initialize Persistent Database
    let conn = db::init_db(&db_path).expect("Failed to initialize database");
    
    // Before anything below changes a right or a job, so that it is noted.
    let logbook = logbook::Settings::from_lookup(&|k| std::env::var(k).ok())
        .and_then(|s| logbook::Logbook::open(s.config(), &conn))
        .unwrap_or_else(|e| refuse(&e));

    // Codes made before the restart cannot be matched any more.
    passes::end_open_codes(&conn, clock::unix_now()).expect("Failed to end old install codes");

    // Rows of earlier versions hold a subject alone: they are people of the
    // issuer configured now.
    // Their subject is `sub`; where the role file takes the number from another
    // claim they are nobody of this provider and stay as they are.
    let by_sub = oidc_cfg.role_file.as_ref().is_none_or(|f| f.1.subject_at() == ["sub"]);
    let bound = if by_sub { db::bind_issuer(&conn, &oidc_cfg.issuer).expect("Failed to bind the accounts to the issuer") } else { 0 };
    if bound > 0 {
        tracing::info!(pl = format!("Konta z poprzedniej wersji ({bound}) należą teraz do {}.", oidc_cfg.issuer), "{bound} account(s) of an earlier version belong to {} now.", oidc_cfg.issuer);
    }
    // People of another provider cannot sign in any more.
    // With another number for everybody, nobody of before can.
    let subject_at = oidc_cfg.role_file.as_ref().map_or_else(|| "sub".to_string(), |f| f.1.subject_at().join("\n"));
    let renumbered = factors::Facts::read(&conn).expect("Failed to read what the last start wrote").is_some_and(|f| f.subject_at != subject_at);
    auth::end_grants_of_others(&conn, (!renumbered).then_some(oidc_cfg.issuer.as_str())).expect("Failed to end what people of another provider had open");
    acts::follow_file(&conn, &oidc_cfg.issuer, oidc_cfg.role_file.as_ref().map(|f| &f.1), renumbered).expect("Failed to look at who is an administrator");
    let built_in = || oidc::built_in(&oidc_cfg);
    guard::exceptions::follow_file(&conn, &oidc_cfg.role_file.as_ref().map_or_else(built_in, |f| f.1.clone())).expect("Failed to look at who may accept an advisory");

    // 3. API tokens of earlier versions stop working, before their waiting
    // jobs could be put back into the queue.
    let switched_off = db::deactivate_api_tokens(&conn).expect("Failed to switch off old API tokens");
    if switched_off > 0 {
        tracing::warn!(
            pl = format!("Wyłączono tokeny API z poprzedniej wersji ({switched_off}): ludzie i maszyny logują się teraz przez dostawcę tożsamości."),
            "Switched off {switched_off} API token(s) of an earlier version: people and machines sign in through the identity provider now."
        );
    }

    let shared_conn = Arc::new(Mutex::new(conn));

    // Bind the port now: a clash ends the start before any job is touched.
    // KOVAL_BIND: listen address (default 0.0.0.0 for containers; use
    // 127.0.0.1 behind a local TLS-terminating reverse proxy).
    let bind_ip: std::net::IpAddr = std::env::var("KOVAL_BIND")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap_or_else(|_| panic!("KOVAL_BIND is not an IP address: {}", s)))
        .unwrap_or(std::net::IpAddr::from([0, 0, 0, 0]));
    let addr = SocketAddr::new(bind_ip, port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|_| panic!("Failed to bind to {}", addr));
    // With KOVAL_PORT=0 the system chooses the port: say which.
    let addr = listener.local_addr().unwrap_or(addr);

    // KOVAL's own second factor: the address in its proofs, and its key.
    let (address, second_factor) = {
        let conn = shared_conn.lock().unwrap_or_else(|e| e.into_inner());
        let (facts, key) = factors::start(&conn, &provenance::keys_dir(), &oidc_cfg.issuer, &subject_at, addr.port(), &|k| std::env::var(k).ok())
            .expect("Failed to write what this server is");
        if let Err(why) = &key {
            messages::report(tracing::Level::ERROR, &rolefile::both(&koval_lang::text!("no code for a second factor can be made or used until this is put right: {why}", why = why.clone())));
        }
        let (phones, trouble) = phones::Phones::start(&conn, std::path::Path::new(&db_path), &|k| std::env::var(k).ok()).expect("Failed to write which key guards the phone codes");
        if let Some(why) = trouble {
            messages::report(tracing::Level::ERROR, &rolefile::both(&koval_lang::text!("no phone code works until this is put right: {why}", why)));
        }
        (facts.address.clone(), Arc::new(factors::Service::new(facts.name(), key).with_phones(phones).with_parts(parts::Parts::after(&conn).expect("Failed to read when the last proof was taken"))))
    };

    // The store of plugins, and what a stopped import left in it.
    let plugin_store = match plugins::store::Store::from_lookup(&|k| std::env::var(k).ok()) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            let why = match e {
                plugins::Refused::Failed(why) => why,
                e => e.said().en,
            };
            let setting = plugins::store::SETTING;
            refuse(&format!("koval-server: the folder of the plugins cannot be used ({setting}): {why}\nkoval-server: nie można użyć folderu wtyczek ({setting}): {why}"))
        }
    };
    if let Err(e) = emergency::stopped::remember(&shared_conn.lock().unwrap_or_else(|e| e.into_inner()), plugin_store.import_folder().parent().expect("it lies in the folder of the plugins"), &|k| std::env::var(k).ok()) {
        tracing::warn!(pl = format!("polecenia roota nie zadziałają przy zatrzymanym serwerze: {e}"), "commands of root will not work while the server is stopped: {e}");
    }
    if let Err(e) = plugin_store.clean(&shared_conn) {
        let said = e.said();
        tracing::warn!(pl = format!("magazyn wtyczek: {} Posprząta następny import.", said.pl), "plugin store: {} The next import cleans it.", said.en);
    }

    // Dangerous acts: any program asks, the person approves with KOVAL's own
    // factor.
    let panel = acts::panel_address(&|k| std::env::var(k).ok()).unwrap_or_else(|e| refuse(&e));
    let engine = acts::Engine::with_factors(&address, second_factor.clone()).with_panel(panel);
    let engine = Arc::new(engine.with_acts(acts::plugins::all(&plugin_store)));
    // After the event log was opened: it knows which acts were begun.
    engine.start(&shared_conn).expect("Failed to end the acts that waited");

    // 4. Initialize Job Dispatcher Queue
    let (queue, receiver) = JobQueue::new(queue_capacity);
    let shared_queue = Arc::new(queue);

    // Rebuild logs of older servers go into their job's log.
    let merged = worker::merge_old_rebuild_logs(&artifacts_dir);
    if merged > 0 {
        tracing::info!("Merged {merged} old rebuild log(s) into their job logs.");
    }

    // 5. Authentication settings. The provider is not asked yet: break-glass
    // works while it is down.
    let role_file = oidc_cfg.role_file.as_ref().map(|f| f.0.clone());
    let sha384 = oidc_cfg.role_digest.clone();
    let auth = auth::AuthSettings {
        oidc: Arc::new(oidc::OidcVerifier::new(oidc_cfg)),
        signin: Arc::new(signin::SignIn::with_mailer(mailer.clone()).logged(logbook.clone()).with_acts(engine.clone()).with_factors(second_factor)),
    };
    if role_file.is_some() {
        logbook.record(&Default::default(), koval_log::event::Event::RolesLoaded { sha384, gives: false });
    }
    // SIGHUP: read the role file again. Taken also without one, because the
    // signal would end the program, and systemd takes that for a wanted end.
    {
        if let Some(path) = &role_file {
            tracing::info!("Role file: {}", path.display());
        }
        let mut told = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()).expect("SIGHUP cannot be received");
        let (oidc, conn, log) = (auth.oidc.clone(), shared_conn.clone(), logbook.clone());
        tokio::spawn(async move {
            while told.recv().await.is_some() {
                let Some(path) = role_file.clone() else {
                    messages::report(tracing::Level::WARN, &rolefile::both(&rolefile::not_set()));
                    continue;
                };
                let (oidc, conn, log) = (oidc.clone(), conn.clone(), log.clone());
                let read = tokio::task::spawn_blocking(move || {
                    let issuer = std::env::var("KOVAL_OIDC_ISSUER").ok();
                    match rolefile::reload_logged(&path, rolefile::ROOT, issuer.as_deref(), &oidc, &conn, &log) {
                        Ok(said) => messages::report_roles(tracing::Level::WARN, &said),
                        Err(said) => messages::report_roles(tracing::Level::ERROR, &said),
                    }
                });
                if let Err(e) = read.await {
                    tracing::error!("role file: {e}");
                }
            }
        });
    }
    // 6. What the last run left behind: interrupted jobs end, waiting jobs go
    // back into the queue, their work directories are removed.
    let recovered = {
        let conn = shared_conn.lock().unwrap_or_else(|e| e.into_inner());
        let recovered = recovery::recover(&conn).expect("Failed to recover the jobs of the last run");
        let jobs_dir = sandbox::jobs_dir(std::env::var("KOVAL_FC_JOBS_DIR").ok());
        let swept = recovery::sweep(&conn, &std::env::temp_dir(), &jobs_dir);
        if swept > 0 {
            tracing::info!("Removed {swept} work directories of an earlier run.");
        }
        recovered
    };
    if recovered.ended > 0 || !recovered.backlog.is_empty() {
        tracing::info!("After the restart: {} job(s) failed, {} back in the queue.", recovered.ended, recovered.backlog.len());
    }
    for (payload, hooks) in recovered.notices {
        tokio::spawn(webhook::deliver(payload, hooks));
    }

    // 7. Spawn background compilation worker loop
    let worker = BuildWorker::new(shared_conn.clone(), receiver, artifacts_dir.clone()).logged(logbook.clone()).with_plugins(plugin_store.clone());
    worker.start(recovered.backlog);
    tracing::info!("Background build worker pipeline started successfully.");

    if let Some(m) = &mailer {
        tokio::spawn(m.clone().run(shared_conn.clone()));
    }

    {
        let (sandbox, languages) = (sandbox::Config::from_env().ok(), shared_conn.clone());
        let can_build = move || match &sandbox {
            None => false,
            Some(c) if c.mode == sandbox::Mode::HostUnsafeDev => true,
            Some(c) => plugins::build::offers(&languages, c.plugins.as_ref(), c.mem_mib).is_ok_and(|all| all.iter().any(|o| match &o.plugin {
                Ok(Some(_)) => true,
                // The server's own image, which has to be there.
                Ok(None) => [Some(&c.rootfs), c.rootfs_c.as_ref()].into_iter().flatten().any(|p| p.is_file()),
                Err(_) => false,
            })),
        };
        let probes = notices::Probes {
            log: logbook.clone(),
            artifacts: artifacts_dir.clone(),
            languages: Box::new(can_build),
            keys: Box::new(|| matches!(provenance::load_active(&provenance::keys_dir()), Ok(Some(_)))),
        };
        notices::run(shared_conn.clone(), mailer.clone(), auth.signin.notices.clone(), probes);
    }

    guard::alerts::watch(guard.clone(), shared_conn.clone());
    // Without a sandbox that is set up there is nothing to look at.
    let places = sandbox::Config::from_env().map(|c| guard::selfwatch::Places::of(&c)).unwrap_or_default();
    guard::selfwatch::watch(guard, places, shared_conn.clone());
    write_the_log(logbook.clone(), shared_conn.clone(), engine);
    stop_on_signal(logbook, shared_conn.clone());

    // 8. Build App State and Axum Router
    let served = emergency::serve::Served { conn: shared_conn.clone(), engine: auth.signin.acts.clone(), store: plugin_store.clone(), log: auth.signin.log.clone() };
    let state = AppState {
        conn: shared_conn,
        queue: shared_queue,
        artifacts_dir,
        rate_limit_limit: rate_limit,
        auth,
        streams: Default::default(),
        plans: Default::default(),
    };

    let app = router(state).layer(axum::Extension(plugin_store));

    // Last: root's command finds a server that is ready, or none.
    if let Err(e) = emergency::door::open(std::path::Path::new(&db_path), served, 0, Default::default()) {
        let path = emergency::door::beside(std::path::Path::new(&db_path));
        let path = path.display();
        tracing::error!(
            pl = format!("nie ma gniazda dla poleceń roota w {path}: {e}. Dopóki tego nie naprawisz, działają tylko przy zatrzymanym serwerze (docs/emergency.md)."),
            "no socket for commands of root at {path}: {e}. Until this is put right they work only while the server is stopped (docs/emergency.md)."
        );
    }

    tracing::info!("Koval API listening on http://{}...", addr);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .await.expect("Axum engine runtime failure");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{header, Request, StatusCode},
    };
    use tower::util::ServiceExt; // for oneshot
    use serde_json::Value;

    fn build_test_router() -> (Router, Arc<Mutex<rusqlite::Connection>>, Arc<JobQueue>, tokio::sync::mpsc::Receiver<crate::queue::Job>) {
        let conn = db::init_db(":memory:").unwrap();
        
        // Setup a test token
        auth::store_token(&conn, "test_bearer", "Test Client", &crate::clock::now_stored(), false).unwrap();

        let shared_conn = Arc::new(Mutex::new(conn));
        let (queue, rx) = JobQueue::new(5);
        let shared_queue = Arc::new(queue);
        let state = AppState {
            conn: shared_conn.clone(),
            queue: shared_queue.clone(),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 10,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };

        let app = crate::router(state);

        (app, shared_conn, shared_queue, rx)
    }

    #[tokio::test]
    async fn test_e2e_unauthorized_access() {
        let (app, _, _, _rx) = build_test_router();

        let payload = r#"{
            "project": "url",
            "git_ref": "main",
            "hardware": {
                "cpu": {
                    "flags": ["avx2"],
                    "cache_topology": "L1:32KB",
                    "core_count": 4
                },
                "memory": {
                    "total_bytes": 8589934592,
                    "available_bytes": 4294967296,
                    "bandwidth_mbs": 12000.0
                },
                "storage": {
                    "io_uring": false,
                    "o_direct": true,
                    "read_speed_mbs": 450.0,
                    "write_speed_mbs": 400.0
                },
                "gpu": {
                    "devices": []
                }
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling() {
        let (app, _conn, _, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {
                    "flags": ["avx2"],
                    "cache_topology": "L1:32KB",
                    "core_count": 4
                },
                "memory": {
                    "total_bytes": 8589934592,
                    "available_bytes": 4294967296,
                    "bandwidth_mbs": 12000.0
                },
                "storage": {
                    "io_uring": false,
                    "o_direct": true,
                    "read_speed_mbs": 450.0,
                    "write_speed_mbs": 400.0
                },
                "gpu": {
                    "devices": []
                }
            }
        }"#;

        // 1. Submit valid build request
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // Extract job ID from JSON response
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("Response should contain string ID");
        assert!(!job_id.is_empty());

        // 2. Query status for the newly queued job
        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.clone().oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);

        let status_bytes = axum::body::to_bytes(res_status.into_body(), usize::MAX).await.unwrap();
        let status_json: Value = serde_json::from_slice(&status_bytes).unwrap();
        assert_eq!(status_json["status"], "queued");
        assert_eq!(status_json["position"], 1); // first in line

        // 3. Fail on wrong/invalid job ID status query
        let req_not_found = Request::builder()
            .method("GET")
            .uri("/build/non-existent-id/status")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_not_found = app.oneshot(req_not_found).await.unwrap();
        assert_eq!(res_not_found.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling_without_binary_field() {
        let (app, _conn, _, _rx) = build_test_router();

        // Submit request without "binary" field (defaults to None)
        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_e2e_authorized_job_handling_with_binary_field() {
        let (app, _conn, _, _rx) = build_test_router();

        // Submit request with "binary" field
        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "mybinary",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let req_status = Request::builder()
            .method("GET")
            .uri(format!("/build/{}/status", job_id))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::empty())
            .unwrap();

        let res_status = app.oneshot(req_status).await.unwrap();
        assert_eq!(res_status.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_integration_case_21_invalid_binary_name() {
        let (app, _conn, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "-invalid",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_integration_case_22_valid_binary_name() {
        let (app, _conn, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/lib",
            "git_ref": "v1.0",
            "binary": "valid-name-123",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn test_e2e_build_never_returns_existing_job_id() {
        // The build cache is consulted by the worker after the ref has been
        // resolved to a commit. The /build route must always create a new job
        // owned by the caller and never hand out the id of an existing job.
        let (app, _conn_mutex, _queue, _rx) = build_test_router();

        let payload = r#"{
            "project": "https://github.com/example/cachetest",
            "git_ref": "v1.1",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let mut ids = Vec::new();
        for _ in 0..2 {
            let req = Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(payload))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::ACCEPTED);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let json: Value = serde_json::from_slice(&body).unwrap();
            ids.push(json["id"].as_str().unwrap().to_string());
        }
        assert_ne!(ids[0], ids[1]);
    }

    #[tokio::test]
    async fn test_integration_package_routes() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 22. POST /build without package field -> 202 (backward compatible)
        let payload_no_pkg = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_no_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 23. POST /build with "package": "server" -> 202, job_id returned
        let payload_with_pkg = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
            "package": "server",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_with_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("ID must be string");
        assert!(!job_id.is_empty());

        // 24. POST /build with "binary": "probe" and "package": "cli" -> 202 (both accepted)
        let payload_both = r#"{
            "project": "https://github.com/example/testproj",
            "git_ref": "main",
            "binary": "probe",
            "package": "cli",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_both))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 25. POST /build with invalid token -> 401
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer invalid_token")
            .body(Body::from(payload_with_pkg))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 26. Two identical POST /build requests -> two distinct jobs (cache is resolved in the worker)
        let payload_cache = r#"{
            "project": "https://github.com/example/cachepkg",
            "git_ref": "v2.0",
            "package": "core",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req1 = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_cache))
            .unwrap();
        let res1 = app.clone().oneshot(req1).await.unwrap();
        assert_eq!(res1.status(), StatusCode::ACCEPTED);
        let bytes1 = axum::body::to_bytes(res1.into_body(), usize::MAX).await.unwrap();
        let json1: Value = serde_json::from_slice(&bytes1).unwrap();
        let job_id1 = json1["id"].as_str().unwrap().to_string();

        // Create the temp archive to simulate build success
        let temp_dir = std::env::temp_dir().join("artifacts");
        std::fs::create_dir_all(&temp_dir).unwrap();
        let dummy_archive = temp_dir.join(format!("{}.tar.gz", job_id1));
        std::fs::write(&dummy_archive, b"dummy compiled binaries content").unwrap();

        // Register done state and artifact in DB
        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, &job_id1, "done", None, Some("2026-05-17T17:00:00Z"), None).unwrap();
            db::insert_artifact(&conn, &job_id1, &dummy_archive.to_string_lossy(), 100, "dummysha").unwrap();

        }

        // Send second identical request
        let req2 = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_cache))
            .unwrap();
        let res2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::ACCEPTED);
        let bytes2 = axum::body::to_bytes(res2.into_body(), usize::MAX).await.unwrap();
        let json2: Value = serde_json::from_slice(&bytes2).unwrap();
        let job_id2 = json2["id"].as_str().unwrap().to_string();

        assert_ne!(job_id1, job_id2); // the route never hands out an existing job id
        std::fs::remove_file(&dummy_archive).unwrap();
    }

    #[tokio::test]
    async fn test_build_log_route_auth_and_path_safety() {
        let (app, _conn, _queue, _rx) = build_test_router();
        let no_auth = Request::builder()
            .uri("/build/5361e122-9288-48fb-882c-a99b9aff6e5b/log")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(no_auth).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        for uri in ["/build/..%2F..%2Fetc%2Fpasswd/log", "/build/not-a-job/log", "/build/5361e122-9288-48fb-882c-a99b9aff6e5b/log"] {
            let req = Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::NOT_FOUND, "{}", uri);
        }
    }

    #[tokio::test]
    async fn test_build_target_validation() {
        let (app, _conn, _queue, _rx) = build_test_router();

        // 14. target: None -> returns 202
        let payload_none = r#"{
            "project": "https://github.com/example/target_none",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_none))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 15. target: Some("aarch64-unknown-linux-gnu") -> returns 202
        let payload_valid = r#"{
            "project": "https://github.com/example/target_valid",
            "git_ref": "v1.0",
            "target": "aarch64-unknown-linux-gnu",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_valid))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        // 16. target: Some("unsupported-target") -> returns 400
        let payload_invalid = r#"{
            "project": "https://github.com/example/target_invalid",
            "git_ref": "v1.0",
            "target": "unsupported-target",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_invalid))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 17. target: Some("") -> returns 400
        let payload_empty = r#"{
            "project": "https://github.com/example/target_empty",
            "git_ref": "v1.0",
            "target": "",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;
        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_empty))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_get_install_script() {
        let (app, _, _, _rx) = build_test_router();

        let req = Request::builder()
            .method("GET")
            .uri("/install/myapp?ref=v1.0.0")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        
        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_str = String::from_utf8(body_bytes.to_vec()).unwrap();
        // Values are rendered as single-quoted shell literals.
        assert!(body_str.contains("PROJECT='myapp'"));
        assert!(body_str.contains("REF='v1.0.0'"));
        // the script holds no secret
        assert!(body_str.contains("TOKEN=\"${KOVAL_TOKEN:-}\""));
    }

    #[tokio::test]
    async fn test_get_static_probe() {
        let (app, _, _, _rx) = build_test_router();

        let req = Request::builder()
            .method("GET")
            .uri("/probe/static/x86_64")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_post_forge_install() {
        let (app, conn_mutex, _, mut rx) = build_test_router();

        let payload = r#"{
            "cpu": {
                "flags": ["avx2"],
                "cache_topology": "L1d:32K",
                "core_count": 4,
                "cache_line_size": 64,
                "kernel_version": "Linux",
                "cpu_base_freq_mhz": 2000,
                "cpu_max_freq_mhz": 3000
            },
            "memory": {
                "total_bytes": 8589934592,
                "available_bytes": 4294967296,
                "bandwidth_mbs": 12000.0,
                "latency_ns_l1": 1.5,
                "latency_ns_l2": 3.5,
                "latency_ns_l3": 15.0,
                "latency_ns_ram": 75.0
            },
            "storage": {
                "io_uring": false,
                "o_direct": true,
                "read_speed_mbs": 450.0,
                "write_speed_mbs": 400.0
            },
            "gpu": {
                "devices": []
            }
        }"#;

        // Verify unauthorized requests fail!
        let req_unauth = Request::builder()
            .method("POST")
            .uri("/forge/install?project=myapp&ref=v1.0.0")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();

        let res_unauth = app.clone().oneshot(req_unauth).await.unwrap();
        assert_eq!(res_unauth.status(), StatusCode::UNAUTHORIZED);

        // Verify authorized request works
        let req = Request::builder()
            .method("POST")
            .uri("/forge/install?project=myapp&ref=v1.0.0")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        assert!(body_json.get("status").is_some());
        let job = rx.try_recv().expect("job queued");
        let restored = recovery::recover(&conn_mutex.lock().unwrap()).unwrap().backlog;
        assert_eq!(format!("{restored:?}"), format!("{:?}", [&job]));
    }

    #[tokio::test]
    async fn test_integration_pgo_build_phases() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 11. POST /build with pgo_phase: Some("instrument") -> 202 Accepted, job_type pgo_instrument in DB
        let payload_instrument = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "instrument",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_instrument))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().expect("ID must be string");
        
        {
            let conn = conn_mutex.lock().unwrap();
            let job_status = db::get_job_status(&conn, job_id).unwrap().expect("Job should exist");
            assert_eq!(job_status.job_type, "pgo_instrument");
        }

        // 12. POST /build with pgo_phase: Some("optimize") -> 400 Bad Request
        let payload_optimize = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "optimize",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_optimize))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 13. POST /build with pgo_phase: Some("invalid") -> 400 Bad Request
        let payload_invalid = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "pgo_phase": "invalid",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_invalid))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 14. POST /build with pgo_phase: Some("instrument") does NOT trigger build cache hit even when standard identical build exists
        // Setup standard build first in cache
        let payload_std = r#"{
            "project": "https://github.com/example/pgotest",
            "git_ref": "v1.0",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req_std = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_std))
            .unwrap();

        let res_std = app.clone().oneshot(req_std).await.unwrap();
        assert_eq!(res_std.status(), StatusCode::ACCEPTED);
        let bytes_std = axum::body::to_bytes(res_std.into_body(), usize::MAX).await.unwrap();
        let json_std: Value = serde_json::from_slice(&bytes_std).unwrap();
        let std_job_id = json_std["id"].as_str().unwrap().to_string();

        // Create standard artifact
        let temp_dir = std::env::temp_dir().join("artifacts");
        std::fs::create_dir_all(&temp_dir).unwrap();
        let dummy_archive = temp_dir.join(format!("{}.tar.gz", std_job_id));
        std::fs::write(&dummy_archive, b"compiled standard binary").unwrap();

        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, &std_job_id, "done", None, Some("2026-05-17T17:00:00Z"), None).unwrap();
            db::insert_artifact(&conn, &std_job_id, &dummy_archive.to_string_lossy(), 100, "dummysha").unwrap();

        }

        // Request instrumented build - must NOT hit cache
        let req_inst = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload_instrument))
            .unwrap();

        let res_inst = app.clone().oneshot(req_inst).await.unwrap();
        assert_eq!(res_inst.status(), StatusCode::ACCEPTED);
        let bytes_inst = axum::body::to_bytes(res_inst.into_body(), usize::MAX).await.unwrap();
        let json_inst: Value = serde_json::from_slice(&bytes_inst).unwrap();
        let inst_job_id = json_inst["id"].as_str().unwrap().to_string();

        assert_ne!(std_job_id, inst_job_id); // CACHE BYPASSED!
        std::fs::remove_file(&dummy_archive).unwrap();
    }

    #[tokio::test]
    async fn test_integration_pgo_profiles_errors() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        // 18. POST /pgo/profiles/non-existent -> 404
        let boundary = "------------------------1234567890";
        let body_content = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"profile1\"; filename=\"test.profraw\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n\
             dummy content\r\n\
             --{boundary}--\r\n"
        );
        let req = Request::builder()
            .method("POST")
            .uri("/pgo/profiles/non-existent-id")
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        // Create job but with standard type instead of pgo_instrument
        let job_std_id = "job-std-123";
        let hardware = schema::HardwareProfile { ..Default::default() };
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_std_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "standard",
                None,
            ).unwrap();
            db::update_job_status(&conn, job_std_id, "done", None, None, None).unwrap();
        }

        // Rejects because not pgo_instrument -> 400
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_std_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Create job with pgo_instrument type but status "queued"
        let job_queued_id = "job-queued-123";
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_queued_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "pgo_instrument",
                None,
            ).unwrap();
        }

        // 17. Rejects because not done -> 400 Bad Request
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_queued_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_content.clone()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // Update queued job to "done"
        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, job_queued_id, "done", None, None, None).unwrap();
        }

        // 16. Rejects non-.profraw files -> 400 Bad Request
        let body_invalid_file = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"profile1\"; filename=\"test.txt\"\r\n\
             Content-Type: text/plain\r\n\r\n\
             dummy content\r\n\
             --{boundary}--\r\n"
        );
        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_queued_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body_invalid_file))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_integration_case_23_invalid_project_url() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();

        let payload = r#"{
            "project": "file:///etc/passwd",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4},
                "memory": {"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0},
                "storage": {"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0},
                "gpu": {"devices": []}
            }
        }"#;

        let req = Request::builder()
            .method("POST")
            .uri("/build")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(payload))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let body_bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
        let job_id = body_json["id"].as_str().unwrap();

        let job = rx.recv().await.expect("Job should be queued");
        assert_eq!(job.id, job_id);

        let artifacts_dir = std::env::temp_dir();
        let res_process = crate::worker::process_job(&conn_mutex, job, &artifacts_dir);
        assert!(res_process.is_ok());

        let job_status = db::get_job_status(&conn_mutex.lock().unwrap(), job_id).unwrap().unwrap();
        assert_eq!(job_status.status, "failed");
        assert_eq!(job_status.error_msg.unwrap(), "Only https:// project URLs are permitted");

        // Both languages in the status: as stored by the worker, looked up for
        // a fixed sentence of an older job, and nothing for unknown words.
        let of = |message: Option<&str>| {
            if let Some(m) = message {
                conn_mutex.lock().unwrap().execute("UPDATE jobs SET error_msg = ?1, error_text_json = NULL", [m]).unwrap();
            }
            let uri = format!("/build/{job_id}/status");
            let req = Request::builder().uri(uri).header(header::AUTHORIZATION, "Bearer test_bearer").body(Body::empty()).unwrap();
            let app = app.clone();
            async move {
                let res = app.oneshot(req).await.unwrap();
                serde_json::from_slice::<Value>(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
            }
        };
        let stored: Option<String> = conn_mutex.lock().unwrap().query_row("SELECT error_text_json FROM jobs", [], |r| r.get(0)).unwrap();
        assert!(stored.is_some());
        for message in [None, Some(crate::worker::CANCELLED_MSG), Some(crate::recovery::INTERRUPTED)] {
            let v = of(message).await;
            assert_eq!(v["error_text"]["en"], v["error_msg"], "{v}");
            assert!(v["error_text"]["pl"].as_str().is_some_and(|pl| v["error_msg"] != pl), "{v}");
        }
        assert!(of(Some("words of a stranger")).await.get("error_text").is_none());
    }

    fn build_payload_with(cmake_args: &str) -> String {
        format!(
            r#"{{
            "project": "https://github.com/example/llama.cpp",
            "git_ref": "main",
            "cmake_args": {},
            "hardware": {{
                "cpu": {{"flags": ["avx"], "cache_topology": "L1:32KB", "core_count": 4}},
                "memory": {{"total_bytes": 8589934592, "available_bytes": 4294967296, "bandwidth_mbs": 12000.0}},
                "storage": {{"io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0}},
                "gpu": {{"devices": []}}
            }}
        }}"#,
            cmake_args
        )
    }

    #[tokio::test]
    async fn test_build_options_validated_and_carried() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();
        let post = |extra: Value| {
            let mut body: Value = serde_json::from_str(&build_payload_with("[]")).unwrap();
            for (k, v) in extra.as_object().unwrap() {
                body[k] = v.clone();
            }
            Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let bad = app.clone().oneshot(post(serde_json::json!({ "make_args": ["SHELL=/x"] }))).await.unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        assert!(rx.try_recv().is_err(), "an invalid request must not enqueue a job");

        let good = serde_json::json!({
            "configure_args": ["--enable-a"], "make_args": ["V=1"], "submodules": true,
            "binaries": ["a"], "swarog": { "enable": true },
            "package": "p", "target": "x86_64-unknown-linux-musl",
        });
        let res = app.clone().oneshot(post(good.clone())).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let job = rx.recv().await.expect("job queued");
        let expected: schema::BuildOptions = serde_json::from_value(good).unwrap();
        assert_eq!(job.options, expected);
        let conn = conn_mutex.lock().unwrap();
        assert_eq!(db::get_job_options(&conn, &job.id).unwrap(), expected);
        // A restart would queue exactly this job again.
        let restored = recovery::recover(&conn).unwrap().backlog;
        assert_eq!(format!("{restored:?}"), format!("{:?}", [&job]));
    }

    #[tokio::test]
    async fn test_build_cmake_args_validated_and_carried() {
        let (app, conn_mutex, _queue, mut rx) = build_test_router();
        let post = |body: String| {
            Request::builder()
                .method("POST")
                .uri("/build")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test_bearer")
                .body(Body::from(body))
                .unwrap()
        };

        for bad in [
            r#"["-DCMAKE_C_COMPILER=gcc"]"#,
            r#"["-DOK=1", "-DCMAKE_BUILD_TYPE=Debug"]"#,
            r#"["-DA=b c"]"#,
            r#"["-DA=1;2"]"#,
            r#"["-DA=$X"]"#,
            r#"["-DA=1", "-DA=2"]"#,
        ] {
            let res = app.clone().oneshot(post(build_payload_with(bad))).await.unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{}", bad);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            assert!(String::from_utf8_lossy(&body).contains("Invalid cmake_args"), "{}", bad);
        }
        let too_many: Vec<String> = (0..65).map(|i| format!("-DV{}=1", i)).collect();
        let res = app
            .clone()
            .oneshot(post(build_payload_with(&serde_json::to_string(&too_many).unwrap())))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(rx.try_recv().is_err(), "an invalid request must not enqueue a job");

        // Valid arguments are queued with the job and stored for PGO inheritance.
        let good = r#"["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL:BOOL=OFF"]"#;
        let res = app.clone().oneshot(post(build_payload_with(good))).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let job = rx.recv().await.expect("job queued");
        let expected = vec!["-DBUILD_SHARED_LIBS=OFF".to_string(), "-DLLAMA_OPENSSL:BOOL=OFF".to_string()];
        assert_eq!(job.cmake_args.as_deref(), Some(expected.as_slice()));
        {
            let conn = conn_mutex.lock().unwrap();
            assert_eq!(db::get_job_cmake_args(&conn, &job.id).unwrap(), Some(expected));
        }

        // null and an empty list both mean "none".
        for none in ["[]"] {
            let res = app.clone().oneshot(post(build_payload_with(none))).await.unwrap();
            assert_eq!(res.status(), StatusCode::ACCEPTED);
            assert_eq!(rx.recv().await.unwrap().cmake_args, None);
        }
    }

    #[tokio::test]
    async fn test_integration_pgo_upload_limits_case_31() {
        let (app, conn_mutex, _queue, _rx) = build_test_router();

        let job_id = "job-limit-123";
        let hardware = schema::HardwareProfile { ..Default::default() };
        {
            let conn = conn_mutex.lock().unwrap();
            db::insert_job(
                &conn,
                job_id,
                1,
                "https://github.com/example/pgotest",
                "v1.0",
                &hardware,
                "2026-05-17T17:00:00Z",
                "pgo_instrument",
                None,
            ).unwrap();
            db::update_job_status(&conn, job_id, "done", None, None, None).unwrap();
        }

        let boundary = "------------------------1234567890";
        let mut multipart_body = Vec::new();
        for i in 1..=33 {
            multipart_body.extend_from_slice(
                format!(
                    "--{boundary}\r\n\
                     Content-Disposition: form-data; name=\"profile{i}\"; filename=\"test{i}.profraw\"\r\n\
                     Content-Type: application/octet-stream\r\n\r\n\
                     dummy content\r\n"
                )
                .as_bytes(),
            );
        }
        multipart_body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

        let req = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(multipart_body))
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        let large_body = vec![0u8; 51 * 1024 * 1024];
        let req_large = Request::builder()
            .method("POST")
            .uri(format!("/pgo/profiles/{}", job_id))
            .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(large_body))
            .unwrap();

        let res_large = app.oneshot(req_large).await.unwrap();
        let status_large = res_large.status();
        assert!(
            status_large == StatusCode::BAD_REQUEST || status_large == StatusCode::PAYLOAD_TOO_LARGE,
            "Expected BAD_REQUEST or PAYLOAD_TOO_LARGE, got {:?}",
            status_large
        );
    }

    fn tokens_test_app(conn: rusqlite::Connection) -> Router {
        let (queue, _rx) = JobQueue::new(5);
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(queue),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 100,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };
        crate::router(state)
    }

    #[tokio::test]
    async fn whoami_reports_admin_flag_from_database() {
        let conn = db::init_db(":memory:").unwrap();
        let now = crate::clock::now_stored();
        let (_, admin) = auth::create_token(&conn, "admin", &now, true).unwrap();
        let (_, user) = auth::create_token(&conn, "user", &now, false).unwrap();
        let app = tokens_test_app(conn);
        for (token, expected) in [(admin, true), (user, false)] {
            let req = Request::builder()
                .uri("/whoami")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let json: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(json["is_admin"], Value::Bool(expected));
        }
        let req = Request::builder().uri("/whoami").body(Body::empty()).unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn non_admin_token_cannot_manage_tokens() {
        let conn = db::init_db(":memory:").unwrap();
        let (_, user_token) =
            auth::create_token(&conn, "regular user", &crate::clock::now_stored(), false).unwrap();
        let app = tokens_test_app(conn);
        let bearer = format!("Bearer {}", user_token);
        for (method, uri, body) in [
            ("GET", "/admin/tokens", ""),
            ("DELETE", "/admin/tokens/1", ""),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, bearer.as_str())
                .body(Body::from(body))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{} {} must require admin", method, uri);
        }
    }

    /// Also one that start-up has not switched off yet: the row is active.
    #[tokio::test]
    async fn an_active_old_token_gets_401_on_every_route() {
        const OLD: &str = "koval_0123456789abcdef_0123456789abcdef0123456789abcdef";
        let conn = db::init_db(":memory:").unwrap();
        let now = crate::clock::now_stored();
        db::insert_token_ex(&conn, &auth::hash_token_fast(OLD), "Default Admin Token", &now, Some(&auth::lookup_prefix(OLD)), true).unwrap();
        const J: &str = "00000000-0000-0000-0000-000000000001";
        db::insert_job(&conn, J, 1, "https://example.com/r", "main", &Default::default(), &now, "pgo_instrument", None).unwrap();
        let (queue, _rx) = JobQueue::new(5);
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(queue),
            artifacts_dir: PathBuf::from("/nonexistent"),
            rate_limit_limit: 1000,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };
        let json = ("application/json", "{}");
        let form = ("multipart/form-data; boundary=x", "--x--\r\n");
        let hardware = serde_json::to_string(&schema::HardwareProfile::default()).unwrap();
        let profile = ("application/json", hardware.as_str());
        let under = |p: &str| format!("/build/{J}/{p}");
        for (method, uri, (kind, body)) in [
            ("POST", "/build".to_string(), json),
            ("POST", "/plan".to_string(), json),
            ("GET", under("status"), json),
            ("GET", under("binary"), json),
            ("GET", under("log"), json),
            ("GET", under("log/stream"), json),
            ("POST", under("cancel"), json),
            ("GET", under("provenance"), json),
            ("POST", "/webhooks".to_string(), json),
            ("GET", "/webhooks".to_string(), json),
            ("DELETE", "/webhooks/1".to_string(), json),
            ("GET", "/admin/tokens".to_string(), json),
            ("DELETE", "/admin/tokens/1".to_string(), json),
            ("POST", "/admin/tokens/1/restore".to_string(), json),
            ("GET", "/admin/jobs".to_string(), json),
            ("GET", "/whoami".to_string(), json),
            // (its body is read before the sign-in, so it has to be a profile)
            ("POST", "/forge/install?project=https://example.com/r&ref=main".to_string(), profile),
            ("POST", format!("/pgo/profiles/{J}"), form),
            ("GET", format!("/pgo/profiles/{J}/merged.profdata"), json),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(&uri)
                .header(header::CONTENT_TYPE, kind)
                .header(header::AUTHORIZATION, format!("Bearer {OLD}"))
                .body(Body::from(body.to_string()))
                .unwrap();
            // Fewer requests than the limit of failed sign-ins: each is a 401.
            let res = router(state.clone()).oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{method} {uri}");
        }
        // Making one is gone.
        let req = Request::builder().method("POST").uri("/admin/tokens").header(header::AUTHORIZATION, format!("Bearer {OLD}")).body(Body::empty()).unwrap();
        assert_eq!(router(state).oneshot(req).await.unwrap().status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    async fn get_status(app: &Router, uri: &str, bearer: &str) -> StatusCode {
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", bearer))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(req).await.unwrap().status()
    }

    #[tokio::test]
    async fn status_and_binary_denied_for_other_token() {
        let conn = db::init_db(":memory:").unwrap();
        let ts = crate::clock::now_stored();
        let owner = auth::store_token(&conn, "owner_bearer", "Owner", &ts, false).unwrap();
        auth::store_token(&conn, "other_bearer", "Other", &ts, false).unwrap();
        auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
        let hw = schema::HardwareProfile { ..Default::default() };
        db::insert_job(&conn, "job-own-1", owner, "https://example.com/r", "main", &hw, &ts, "standard", None).unwrap();
        let artifact = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        db::insert_artifact(&conn, "job-own-1", &artifact, 1, "abc").unwrap();

        let (queue, _rx) = JobQueue::new(5);
        let state = AppState {
            conn: Arc::new(Mutex::new(conn)),
            queue: Arc::new(queue),
            artifacts_dir: PathBuf::from("/tmp/artifacts"),
            rate_limit_limit: 100,
            auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
        };
        let app = crate::router(state);

        // Foreign token: indistinguishable from a missing job.
        assert_eq!(get_status(&app, "/build/job-own-1/status", "other_bearer").await, StatusCode::NOT_FOUND);
        assert_eq!(get_status(&app, "/build/job-own-1/binary", "other_bearer").await, StatusCode::NOT_FOUND);
        // The owner has access, an administrator under /admin.
        assert_eq!(get_status(&app, "/build/job-own-1/status", "owner_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, "/build/job-own-1/binary", "owner_bearer").await, StatusCode::OK);
        for what in ["status", "binary"] {
            assert_eq!(get_status(&app, &format!("/build/job-own-1/{what}"), "admin_bearer").await, StatusCode::NOT_FOUND);
            assert_eq!(get_status(&app, &format!("/admin/build/job-own-1/{what}"), "admin_bearer").await, StatusCode::OK);
        }
    }

    /// The bundle follows the rule of status and binary: the owner, an
    /// administrator under /admin, and for anyone else the job looks missing.
    #[tokio::test]
    async fn provenance_bundle_denied_for_other_token() {
        const JOB: &str = "5361e122-9288-48fb-882c-a99b9aff6e5b";
        let conn = db::init_db(":memory:").unwrap();
        let ts = crate::clock::now_stored();
        let owner = auth::store_token(&conn, "owner_bearer", "Owner", &ts, false).unwrap();
        auth::store_token(&conn, "other_bearer", "Other", &ts, false).unwrap();
        auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
        db::insert_job(&conn, JOB, owner, "https://example.com/r", "main", &schema::HardwareProfile::default(), &ts, "standard", None).unwrap();
        let dir = std::env::temp_dir().join(format!("koval-prov-route-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(crate::provenance::bundle_path(&dir, JOB), b"{}").unwrap();
        let (queue, _rx) = JobQueue::new(5);
        let state = AppState { conn: Arc::new(Mutex::new(conn)), queue: Arc::new(queue), artifacts_dir: dir, rate_limit_limit: 100, auth: Default::default(), streams: Default::default(), plans: Default::default() };
        let app = crate::router(state);
        let uri = format!("/build/{JOB}/provenance");
        assert_eq!(get_status(&app, &uri, "other_bearer").await, StatusCode::NOT_FOUND);
        assert_eq!(get_status(&app, &uri, "unknown").await, StatusCode::UNAUTHORIZED);
        assert_eq!(get_status(&app, &uri, "owner_bearer").await, StatusCode::OK);
        assert_eq!(get_status(&app, &uri, "admin_bearer").await, StatusCode::NOT_FOUND);
        assert_eq!(get_status(&app, &format!("/admin{uri}"), "admin_bearer").await, StatusCode::OK);
    }

    const PROFILE: &str = r#"{"cpu":{"flags":["avx2"],"cache_topology":"L1:32KB","core_count":4},
        "memory":{"total_bytes":8589934592,"available_bytes":4294967296,"bandwidth_mbs":12000.0},
        "storage":{"io_uring":false,"o_direct":true,"read_speed_mbs":450.0,"write_speed_mbs":400.0},
        "gpu":{"devices":[]}}"#;

    async fn send_json(app: &Router, uri: &str, body: String) -> (StatusCode, String) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test_bearer")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// Refused at the door: nothing is stored or queued, and the answer does not repeat it.
    #[tokio::test]
    async fn test_project_url_with_credentials_or_inner_address_is_refused_at_request() {
        for url in [
            "https://someone:s3cretpw@github.com/x/y",
            "https://s3cretpw@github.com/x/y",
            "HTTPS://someone:s3cretpw@github.com/x/y",
            "http://someone:s3cretpw@github.com/x/y",
            "someone:s3cretpw@github.com/x/y",
            "https://someone:s3cret/pw@github.com/x/y",
            "https://10.0.0.1/x",
            "https://127.0.0.1:8443/x",
            "https://[::1]/x",
        ] {
            // A router each: the rate limit counts per token.
            let (app, conn, _queue, mut rx) = build_test_router();
            let body = format!(r#"{{"project":"{url}","git_ref":"main","hardware":{PROFILE}}}"#);
            let (status, answer) = send_json(&app, "/build", body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "/build {url}: {answer}");
            assert!(answer.contains("KV-U0004") && !answer.contains("s3cret"), "{answer}");
            let query = url.replace(':', "%3A").replace('/', "%2F").replace('@', "%40").replace('[', "%5B").replace(']', "%5D");
            let (status, answer) = send_json(&app, &format!("/forge/install?project={query}&ref=main"), PROFILE.to_string()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "/forge/install {url}: {answer}");
            let req = Request::builder().uri(format!("/install/{query}")).header(header::HOST, "koval.test").body(Body::empty()).unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST, "/install {url}");
            assert!(rx.try_recv().is_err(), "nothing may be queued for {url}");
            let jobs: i64 = conn.lock().unwrap().query_row("SELECT count(*) FROM jobs", [], |r| r.get(0)).unwrap();
            assert_eq!(jobs, 0, "nothing may be stored for {url}");
        }
    }

    /// A port on this machine that counts who connects, and hangs up.
    fn counting_listener() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                drop(c);
            }
        });
        (port, count)
    }

    #[test]
    fn test_fetch_does_not_connect_to_an_inner_address() {
        let (port, seen) = counting_listener();
        let dir = std::env::temp_dir().join(format!("koval_inner_{}", uuid::Uuid::new_v4()));
        for (n, url) in [
            // A name: only resolving it shows where it leads.
            format!("https://localhost:{port}/r"),
            format!("https://127.0.0.1:{port}/r"),
            format!("http://127.0.0.1:{port}/r"),
            format!("git://127.0.0.1:{port}/r"),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(crate::worker::fetch_source(&url, "main", &dir.join(n.to_string())).is_err());
            assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 0, "connected for {url}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_submodule_on_an_inner_address_is_refused() {
        for url in ["https://127.0.0.1/x", "https://10.0.0.1/x", "https://[fe80::1]/x"] {
            assert!(crate::submodules::validate_url(url).is_err(), "{url}");
        }
    }
}
