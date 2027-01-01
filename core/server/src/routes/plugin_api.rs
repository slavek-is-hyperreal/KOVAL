//! `/plugins/{id}/api/…` and `/admin/plugins/{id}/api/…`: the interface of an
//! enabled plugin, the same for every plugin.
//!
//! The order is the security of it: who it is and whether they may see plugins
//! (the gate) → the enabled version and its route → the plugin's own actions →
//! the right to the build → **the build itself** → only then the data. So a
//! foreign build is "not found" before anything of the plugin is opened.
//! Nothing of the request but the address and the question reaches what
//! follows, and no code of a plugin runs.

use std::sync::Arc;

use axum::extract::{Extension, Query, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use koval_log::event::{Action, By, Digest, Entry, Event, Ident, Plugin, Scope as LogScope, Uid};
use koval_plugin_format::manifest::{Answer, Manifest, Route};
use koval_provenance::proof::Level;
use serde_json::{json, Value};

use super::{factors, log::is_job_id, passes, AppState, Read, Told};
use crate::apierr;
use crate::db;
use crate::parts::PartKey;
use crate::plugins::api::{self, Asked, Missing, Wrong};
use crate::plugins::{locked, run, store::Store, tables, Refused};
use crate::rights::Caller;
use crate::rolemap::Scope;

/// One answer for every address that is none now: no such plugin, one that
/// waits, is off, blocked, removed or replaced, no such route.
fn nowhere() -> Response {
    apierr::err(StatusCode::NOT_FOUND, "No plugin in use has this address")
}

const NO_JOB: &str = "Job not found";

/// The plugin's part of the answer cannot be given.
fn broken(m: &Manifest, why: &str) -> Response {
    tracing::warn!("plugin {} {}: an address of its interface has no answer: {why}", m.id, m.version);
    let body = json!({"schema": 1, "code": "KV-X0001", "message": format!("the plugin {} has no answer here that can be given: {why}", m.id), "plugin": m.id});
    (StatusCode::BAD_GATEWAY, Json(body)).into_response()
}

/// The id and the rest of the address, as it came. Nothing is decoded, here or
/// later: no name of a plugin, a route or a job needs it, so what is coded fits
/// none of them.
fn address(path: &str, others: bool) -> Option<(&str, &str)> {
    let path = if others { path.strip_prefix("/admin")? } else { path };
    let (id, rest) = path.strip_prefix("/plugins/")?.split_once("/api")?;
    (!id.contains('/')).then_some((id, rest))
}

pub async fn handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Extension(store): Extension<Arc<Store>>, part: Option<Extension<PartKey>>, method: Method, uri: Uri) -> Response {
    let read_only = part.is_some_and(|p| p.level == Level::ReadOnly);
    // Signatures, a file of some megabytes: not on the thread of the others.
    let work = move || call(&state, &caller, &store, read_only, &method, &uri).unwrap_or_else(|refused| refused);
    match tokio::task::spawn_blocking(work).await {
        Ok(response) => response,
        Err(e) => apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("interface of a plugin: {e}")),
    }
}

/// One call: who asks, through which version, for which route.
struct Call<'a> {
    state: &'a AppState,
    caller: &'a Caller,
    digest: &'a str,
    m: &'a Manifest,
    route: &'a Route,
    job: Option<&'a str>,
}

impl Call<'_> {
    /// Who called what. Written before the data are looked at, as for the
    /// other contents: "allowed" and a foreign job means "not found".
    fn log(&self, allowed: bool) {
        let plugin = Ident::new(&self.m.id).zip(Ident::new(&self.m.version)).zip(Digest::parse(self.digest));
        let entry = Entry {
            by: By::Person(self.caller.id.max(0) as u64),
            job: self.job.and_then(Uid::parse),
            plugin: plugin.map(|((id, version), digest)| Plugin { id, version, digest }),
            ..Entry::default()
        };
        let scope = if self.caller.others { LogScope::All } else { LogScope::Own };
        self.state.auth.signin.log.record(&entry, Event::Access { action: Action::Plugin, scope, allowed, role: None, what: Ident::new(&self.route.id) });
    }

    fn refused(&self, mut response: Response) -> Response {
        self.log(false);
        response.extensions_mut().insert(Told);
        response
    }

    /// The person's right to the route, before anything is said about a build.
    #[allow(clippy::result_large_err)]
    fn allowed(&self, read_only: bool) -> Result<(), Response> {
        let rights = &self.caller.rights;
        if let Some(missing) = self.route.needs.iter().find(|n| !rights.allows_plugin(n)) {
            return Err(self.refused(rights.refused_plugin(missing)));
        }
        if let Some(j) = &self.route.job_access {
            let scope = if self.caller.others { Scope::All } else { Scope::Own };
            self.caller.require_in(&j.action, scope).map_err(|r| self.refused(r))?;
        }
        // A report may hold anything its scanner has read: contents.
        if read_only && self.route.answer != Answer::File {
            return Err(self.refused(factors::read_only()));
        }
        Ok(())
    }

    /// What the plugin returned for a build, as it was recorded.
    #[allow(clippy::result_large_err)]
    fn result(&self, job: &str) -> Result<(Value, bool), Response> {
        let none = |why: String| apierr::err(StatusCode::NOT_FOUND, why);
        let metadata = db::get_job_build_metadata(&locked(&self.state.conn), job).map_err(|e| apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {e}")))?;
        let metadata: Value = metadata.and_then(|m| serde_json::from_str(&m).ok()).unwrap_or(Value::Null);
        api::recorded(&metadata, self.digest).map_err(|missing| match missing {
            Missing::Nothing => none(format!("There is no result of {} for this build: it is not finished, or the plugin read nothing in it", self.m.id)),
            Missing::Version(v) => none(format!("This build was read by {} {v}, which is not in use; build it again for a result of {}", self.m.id, self.m.version)),
        })
    }
}

#[allow(clippy::result_large_err)]
fn call(state: &AppState, caller: &Caller, store: &Store, read_only: bool, method: &Method, uri: &Uri) -> Result<Response, Response> {
    let (id, path) = address(uri.path(), caller.others).ok_or_else(nowhere)?;
    let (digest, m) = in_use(state, id)?;
    // HEAD is GET without the body, as everywhere.
    let method = if method == Method::HEAD { "GET" } else { method.as_str() };
    let (route, job) = api::find(&m, method, path, caller.others).ok_or_else(nowhere)?;
    let call = Call { state, caller, digest: &digest, m: &m, route, job };
    call.allowed(read_only)?;
    call.log(true);
    if let Some(job) = job {
        if !is_job_id(job) {
            return Err(apierr::err(StatusCode::NOT_FOUND, NO_JOB));
        }
        passes::may_read_job(state, caller, job, NO_JOB)?;
    }
    let pairs = Query::<Vec<(String, String)>>::try_from_uri(uri).map_err(|_| apierr::err(StatusCode::BAD_REQUEST, "what stands behind the ? cannot be read"))?.0;
    let wrong = |w: Wrong| match w {
        Wrong::Request(why) => apierr::err(StatusCode::BAD_REQUEST, why),
        Wrong::Data(why) => broken(&m, why),
    };
    let asked = Asked::read(pairs).map_err(wrong)?;
    let (data, whole) = match (route.answer, job) {
        (Answer::File, _) => (file(state, store, &digest, &m, route)?, None),
        (Answer::Result, Some(job)) => {
            let (doc, whole) = call.result(job)?;
            let part = route.select.as_deref().map_or(Some(&doc), |s| doc.pointer(s)).cloned();
            (part.ok_or_else(|| broken(&m, "the recorded result has no such part"))?, Some(whole))
        }
        _ => {
            let body = json!({"schema": 1, "code": "KV-X0002", "message": "This address runs the plugin for one question. This version of KOVAL does not do that yet.", "plugin": m.id});
            return Err((StatusCode::NOT_IMPLEMENTED, Json(body)).into_response());
        }
    };
    let words = api::answer(api::clean(data), &asked, &api::askable(&m, route), route.limits.as_ref()).map_err(wrong)?;
    // KOVAL's own words, and whose the others are; a name of the plugin's
    // cannot take the place of one of them.
    let mut body = json!({"schema": 1, "type": "plugin_answer", "plugin": {"id": m.id, "version": m.version, "digest": digest}, "route": route.id});
    if let Some(job) = job {
        body["job"] = json!(job);
    }
    if let Some(whole) = whole {
        body["complete"] = json!(whole);
    }
    for (name, v) in words {
        body[name] = v;
    }
    let mut response = (FIXED, body.to_string()).into_response();
    if let (Some(job), Answer::Result) = (job, route.answer) {
        response.extensions_mut().insert(Read { job: job.to_string(), what: format!("plugin {}", m.id) });
    }
    Ok(response)
}

/// Said by KOVAL, whatever the plugin's data look like: data, never a page.
const FIXED: [(HeaderName, HeaderValue); 4] = [
    (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
    (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; sandbox")),
    (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
];

/// The enabled version of `id`, its signatures and keys checked now.
#[allow(clippy::result_large_err)]
fn in_use(state: &AppState, id: &str) -> Result<(String, Manifest), Response> {
    let conn = locked(&state.conn);
    let row = tables::in_use(&conn, id).map_err(|e| apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {e}")))?.ok_or_else(nowhere)?;
    match run::allowed(&conn, &row.digest) {
        Ok(m) => Ok((row.digest, m)),
        Err(Refused::Failed(why)) => Err(apierr::err(StatusCode::INTERNAL_SERVER_ERROR, why)),
        Err(_) => Err(nowhere()),
    }
}

/// A data file of the package. One that is not the signed one switches the
/// plugin off, as everywhere; then it has no address any more.
#[allow(clippy::result_large_err)]
fn file(state: &AppState, store: &Store, digest: &str, m: &Manifest, route: &Route) -> Result<Value, Response> {
    let (index, entry) = api::data_file(m, route).ok_or_else(|| broken(m, "the package has no such file"))?;
    if entry.bytes > api::MAX_DATA {
        return Err(broken(m, "its file is larger than 4 MiB"));
    }
    let bytes = match run::data(&state.conn, store, digest, entry, index) {
        Ok(bytes) => bytes,
        Err(Refused::Failed(why)) => return Err(apierr::err(StatusCode::INTERNAL_SERVER_ERROR, why)),
        Err(_) => return Err(nowhere()),
    };
    serde_json::from_slice(&bytes).map_err(|_| broken(m, "its file is no JSON"))
}
