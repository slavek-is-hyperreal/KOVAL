//! `POST /plan`: what `POST /build` with the same body would do, without
//! building. Synchronous, with its own concurrency limit and one deadline.
//! Nothing is stored: no job, webhook, cache entry or provenance.

use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use schema::JobRequest;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::live::{JobLive, StreamSlots};
use crate::planning::{self, PlanError};
use crate::plugins::store::Store;
use crate::queue::Job;
use crate::rights::Caller;
use crate::routes::AppState;

/// Limits of the plan endpoint.
pub struct PlanSettings {
    /// Plans running at once: per principal and in total.
    pub slots: Arc<StreamSlots>,
    /// Deadline of one plan, fetch included.
    pub timeout: Duration,
    /// Where the temporary checkouts are made.
    pub dir: PathBuf,
    /// Sandbox configuration; `None` reads the environment, as the worker does.
    pub sandbox: Option<crate::sandbox::Config>,
}

impl Default for PlanSettings {
    /// `KOVAL_MAX_CONCURRENT_PLANS` (default 2, one per principal) and
    /// `KOVAL_PLAN_TIMEOUT_SECS` (default 120, at most 600).
    fn default() -> Self {
        let n = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| *n >= 1).unwrap_or(d);
        PlanSettings {
            slots: Arc::new(StreamSlots::new(1, n("KOVAL_MAX_CONCURRENT_PLANS", 2) as usize)),
            timeout: Duration::from_secs(n("KOVAL_PLAN_TIMEOUT_SECS", 120).min(600)),
            dir: std::env::temp_dir(),
            sandbox: None,
        }
    }
}

/// Cancels the commands of a plan when the handler ends, also when the client
/// disconnects and the handler's future is dropped.
struct CancelOnDrop(Arc<JobLive>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.request_cancel();
    }
}

/// The checkout of one plan, removed when dropped.
struct PlanDir(PathBuf);

impl Drop for PlanDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

pub async fn plan_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, plugins: Option<Extension<Arc<Store>>>, body: axum::body::Bytes) -> Response {
    // The same checks as a build.
    let payload: JobRequest = match super::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let (job_type, cmake_args) = match super::build::validate_request(&payload) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = super::guard::check_request(&state, &caller, &payload.options) {
        return r;
    }
    let Some(slot) = state.plans.slots.acquire(caller.id) else {
        return crate::apierr::err_retry(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many plans are running (one per user); try again shortly",
            crate::auth::RETRY_AFTER_S,
        );
    };
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        token_id: caller.id,
        project: payload.project,
        git_ref: payload.git_ref,
        hardware: payload.hardware,
        binary: payload.binary,
        package: payload.package,
        target: payload.target,
        job_type: job_type.to_string(),
        pgo_source_job_id: None,
        cmake_args,
        options: payload.options,
    };

    let live = Arc::new(JobLive::new());
    let _cancel = CancelOnDrop(live.clone());
    let timeout = state.plans.timeout;
    let task = tokio::task::spawn_blocking(move || {
        // Dropped in reverse order: the checkout is removed before the slot is free.
        let _slot = slot;
        // `run_with_timeout` on this thread watches the cancel flag of `live`.
        let _registration = crate::live::enter(&job.id, live);
        let dir = PlanDir(state.plans.dir.join(format!("koval_plan_{}", job.id)));
        run(&state, &job, &dir.0, plugins.map(|Extension(p)| p))
    });
    match tokio::time::timeout(timeout, task).await {
        Ok(Ok(Ok(plan))) => Json(plan).into_response(),
        Ok(Ok(Err(e))) => error_response(&e),
        Ok(Err(e)) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("plan task failed: {e}")),
        Err(_) => crate::apierr::err_code(
            StatusCode::GATEWAY_TIMEOUT,
            "KV-I0004",
            format!("the plan took longer than {} s and was stopped", timeout.as_secs()),
        ),
    }
}

fn run(state: &AppState, job: &Job, dir: &std::path::Path, plugins: Option<Arc<Store>>) -> Result<schema::plan::BuildPlan, PlanError> {
    let checkout = planning::checkout(job, dir)?;
    let context = planning::Context {
        conn: &state.conn,
        build_dir: dir,
        artifacts_dir: &state.artifacts_dir,
        run_project_toolchain: false,
    };
    let sandbox = || {
        let config = match &state.plans.sandbox {
            Some(c) => c.clone(),
            None => crate::sandbox::Config::from_env()?,
        };
        Ok(crate::sandbox::Config { plugins, ..config })
    };
    let plan = planning::plan(job, checkout, &context, sandbox)?;
    // Looked up only now, after the caller's own fetch succeeded. Only
    // whether there is an entry leaves the server, never whose or since when.
    let stored = match (&plan.cache_key, plan.cacheable) {
        (Some(key), true) => {
            let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
            crate::worker::lookup_cached_artifact(&conn, job.token_id, key).is_some()
        }
        _ => false,
    };
    let cache = crate::plan_report::cache_answer(&job.job_type, plan.cache_key.as_deref(), stored);
    let job = &crate::queue::Job { target: plan.target.clone(), ..job.clone() };
    let parts = crate::guard::Parts { root: dir, backend: plan.backend, submodules: &plan.submodules, fetched: &plan.fetch, commit: &plan.resolved_sha };
    let guard = crate::guard::judge_plan(&state.conn, job, &parts).map_err(|e| PlanError::Project(e.into()))?;
    let mut said = crate::plan_report::describe(job, &plan, dir, cache).map_err(|e| PlanError::Project(e.into()))?;
    said.guard = Some(guard);
    Ok(said)
}

/// The leading `KV-Bnnnn` code of a job error message.
fn build_code(message: &str) -> &str {
    match message.get(..8) {
        Some(c) if c.starts_with("KV-B") && c[4..].bytes().all(|b| b.is_ascii_digit()) => c,
        _ => "KV-B0001",
    }
}

fn error_response(e: &PlanError) -> Response {
    match e {
        PlanError::Request(m) => crate::apierr::err(StatusCode::BAD_REQUEST, &**m),
        // The build would fail: the message is what the job's `error_msg` would say.
        PlanError::Project(m) => crate::apierr::err_code(StatusCode::UNPROCESSABLE_ENTITY, build_code(m), &**m),
        // Logged, and replaced by a reference id (it may name host paths).
        PlanError::Server(m) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, &**m),
    }
}
