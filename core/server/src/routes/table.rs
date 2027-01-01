//! Every route of the server, in one table: what is asked for, which actions
//! it needs, what it does with things of others and when rights are looked at.
//! The router is built from the table and the gate of each row is what lets a
//! request through, so a route cannot be served without its row.

use axum::extract::{DefaultBodyLimit, RawPathParams, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{on, MethodFilter, MethodRouter};
use axum::{RequestExt, Router};

use super::*;
use super::Refusal;
use crate::auth;
use crate::passes::PASS_PREFIX;
use crate::rights::{Caller, Kind, Rights, AS_TODAY};
use crate::rolemap::{action, Scope};
use crate::parts::{FromPanel, NotSigned, Sender, Signed};
use koval_provenance::digest::sha384;
use koval_provenance::proof::{Level, Refusal as Refused, Request as Said, HEADER};
use koval_log::event::{By, Entry, Event, Scope as LogScope, Uid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Anybody, also without a bearer; the text says why that is right.
    Public(&'static str),
    /// A person the provider vouches for, also without any role: the handler
    /// checks the token itself (`auth::vouched_person`). The text says why.
    Vouched(&'static str),
    /// Every one of these, each in at least this scope.
    Needs(&'static [(&'static str, Scope)]),
}

/// What a route does with an object that belongs to somebody else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foreign {
    /// No object of a person is named.
    NoObject,
    /// The answer for a missing object, also with the scope `all`.
    NotFound,
    /// Objects of others are what the route is about: it needs the scope
    /// `all` and stands under [`ADMIN`].
    NeedsScopeAll,
}

/// When rights are looked at again after the request was admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Never: the request is answered at once.
    Nothing,
    /// The job it starts: when the worker takes it, whether the account is
    /// still active. A role taken away does not stop a job that waits.
    WhenTheJobStarts,
    /// A live log: every 15 seconds, whether the account is still active. The
    /// rights stay the opening request's; a log of somebody else's job ends
    /// with the token that opened it.
    WhileItStreams,
}

#[derive(Clone)]
pub struct Route {
    pub method: MethodFilter,
    pub path: &'static str,
    pub access: Access,
    pub foreign: Foreign,
    pub again: Again,
    /// The bytes of programs, job logs, profiles: written into the event log,
    /// refused to the read-only level ([`reads`]), and what notices will count.
    pub contents: bool,
    /// An install pass may come here. Its rights and account are looked at at
    /// every request.
    pub pass: bool,
    /// Only a person signed in at the identity provider: no service, no break-glass.
    pub people_only: bool,
    /// Counted in the bucket of cheap status polls.
    pub poll: bool,
    /// Not counted in the rate limit: a person has to get here although somebody
    /// else, who took their sign-in, sends all it holds. The handler has a limit
    /// of its own and its own lines in the log, or it costs no more than a refusal.
    pub uncounted: bool,
    /// The interface of a plugin. What an address gives and needs beyond the row
    /// stands in the plugin's manifest: [`plugin_api`] looks at it, refuses the
    /// read-only level what is about a build, writes the line of the log and
    /// says whose contents it gave ([`Read`]). Has room of its own in the rate limit.
    pub plugin: bool,
    /// Largest body, in bytes.
    pub body: usize,
    pub(crate) handler: fn(MethodFilter) -> MethodRouter<AppState>,
}

/// Where a row says nothing else: a build with its hardware profile, the raw
/// profiles of a program.
pub const MAX_BODY: usize = 50 * 1024 * 1024;

const fn route(
    method: MethodFilter,
    path: &'static str,
    access: Access,
    foreign: Foreign,
    handler: fn(MethodFilter) -> MethodRouter<AppState>,
) -> Route {
    Route { method, path, access, foreign, again: Again::Nothing, contents: false, pass: false, people_only: false, poll: false, uncounted: false, plugin: false, body: MAX_BODY, handler }
}

impl Route {
    const fn with_pass(mut self) -> Route {
        self.pass = true;
        self
    }
    const fn contents(mut self) -> Route {
        self.contents = true;
        self
    }
    const fn people_only(mut self) -> Route {
        self.people_only = true;
        self
    }
    const fn polled(mut self) -> Route {
        self.poll = true;
        self
    }
    const fn uncounted(mut self) -> Route {
        self.uncounted = true;
        self
    }
    const fn of_a_plugin(mut self) -> Route {
        self.plugin = true;
        self
    }
    const fn body(mut self, most: usize) -> Route {
        self.body = most;
        self
    }
    const fn again(mut self, again: Again) -> Route {
        self.again = again;
        self
    }
}

macro_rules! h {
    ($handler:path) => {
        |m| on(m, $handler)
    };
}

const GET: MethodFilter = MethodFilter::GET;
const POST: MethodFilter = MethodFilter::POST;
const DELETE: MethodFilter = MethodFilter::DELETE;
const OWN: Scope = Scope::Own;
const ALL: Scope = Scope::All;
use Access::{Needs, Public, Vouched};
use Foreign::{NeedsScopeAll, NoObject, NotFound};

/// Before every route that reaches things of others, and before no other one.
const ADMIN: &str = "/admin/";

async fn root() -> &'static str {
    "KOVAL server. The panel is the program koval-panel, the command line is koval.\n"
}

/// An ordinary route gives only the caller's own things, also to an
/// administrator; things of others have their own row under `/admin`, with
/// the scope `all` ([`check`]).
#[rustfmt::skip]
pub static ROUTES: &[Route] = &[
    route(GET, "/", Public("a greeting"), NoObject, h!(root)),
    route(GET, "/auth/config", Public("where to sign in"), NoObject, h!(auth_config::auth_config_handler)),
    route(GET, "/keys", Public("public keys, pinned by verifiers"), NoObject, h!(provenance::keys_handler)),
    route(GET, "/log/checkpoint", Public("a tree size and a root hash"), NoObject, h!(provenance::checkpoint_handler)),
    route(GET, "/install/:project", Public("the installer script, without a secret"), NoObject, h!(install::install_script_handler)),
    route(GET, "/probe/static/:arch", Public("the probe program"), NoObject, h!(install::static_probe_handler)),
    route(POST, "/install-pass", Public("the code in the body is the credential"), NoObject, h!(passes::exchange_handler)).body(4096),
    route(GET, "/whoami", Needs(&[("self.read", OWN)]), NoObject, h!(whoami::whoami_handler)),
    route(GET, "/jobs", Needs(&[("job.read", OWN)]), NoObject, h!(jobs::list_jobs_handler)),
    route(GET, "/build/:id/status", Needs(&[("job.read", OWN)]), NotFound, h!(status::status_handler)).with_pass().polled(),
    route(GET, "/build/:id/provenance", Needs(&[("job.read", OWN)]), NotFound, h!(provenance::bundle_handler)).with_pass(),
    route(GET, "/build/:id/log", Needs(&[("job.read", OWN)]), NotFound, h!(log::log_handler)).contents(),
    route(GET, "/build/:id/log/stream", Needs(&[("job.read", OWN)]), NotFound, h!(log::log_stream_handler)).contents().again(Again::WhileItStreams),
    route(GET, "/build/:id/binary", Needs(&[("artifact.read", OWN)]), NotFound, h!(binary::binary_handler)).contents().with_pass(),
    // With `pgo_phase` the handler asks for pgo.write as well.
    route(POST, "/build", Needs(&[("job.create", OWN)]), NoObject, h!(build::build_handler)).again(Again::WhenTheJobStarts),
    route(GET, "/guard/status", Needs(&[("job.read", OWN)]), NoObject, h!(guard::status_handler)),
    route(GET, "/guard/alerts", Needs(&[("job.read", OWN)]), NoObject, h!(guard::alerts_handler)),
    route(GET, "/guard/exceptions", Needs(&[("job.read", OWN)]), NoObject, h!(guard::exceptions_handler)),
    route(POST, "/guard/exceptions", Needs(&[("guard.allow", OWN)]), NoObject, h!(guard::allow_handler)),
    // To take back one's own needs no right of its own: it makes nothing weaker.
    route(DELETE, "/guard/exceptions/:id", Needs(&[("job.create", OWN)]), NotFound, h!(guard::end_handler)),
    route(GET, "/build/:id/guard", Needs(&[("job.read", OWN)]), NotFound, h!(guard::build_handler)),
    route(POST, "/plan", Needs(&[("job.plan", OWN)]), NoObject, h!(plan::plan_handler)),
    route(POST, "/forge/install", Needs(&[("job.create", OWN)]), NoObject, h!(install::forge_install_handler)).body(1024 * 1024).with_pass().again(Again::WhenTheJobStarts),
    route(POST, "/build/:id/cancel", Needs(&[("job.cancel", OWN)]), NotFound, h!(cancel::cancel_handler)),
    // Uploading profiles starts the optimized build.
    route(POST, "/pgo/profiles/:instrument_job_id", Needs(&[("pgo.write", OWN), ("job.create", OWN)]), NotFound, h!(pgo::upload_profiles_handler)).again(Again::WhenTheJobStarts),
    route(GET, "/pgo/profiles/:instrument_job_id/merged.profdata", Needs(&[("pgo.read", OWN)]), NotFound, h!(pgo::get_merged_profile_handler)).contents(),
    route(POST, "/webhooks", Needs(&[("webhook.create", OWN)]), NoObject, h!(webhooks::register_webhook_handler)).body(8192),
    route(GET, "/webhooks", Needs(&[("webhook.read", OWN)]), NoObject, h!(webhooks::list_webhooks_handler)),
    route(DELETE, "/webhooks/:id", Needs(&[("webhook.delete", OWN)]), NotFound, h!(webhooks::delete_webhook_handler)),
    // A code starts a build later, so both actions.
    route(POST, "/install-codes", Needs(&[("pair.create", OWN), ("job.create", OWN)]), NoObject, h!(passes::make_handler)).body(4096).people_only(),
    // Seeing and withdrawing one's own codes needs no more than signing in, as
    // before; the design's `pair.revoke` would take it from readers.
    route(GET, "/install-codes", Needs(&[("self.read", OWN)]), NoObject, h!(passes::list_handler)).people_only(),
    route(DELETE, "/install-codes/:id", Needs(&[("self.read", OWN)]), NotFound, h!(passes::withdraw_handler)).people_only(),
    // Somebody without a role tells their number and uses an invitation password up.
    route(GET, "/access/request", Vouched("one's own number"), NoObject, h!(access::mine_handler)),
    route(POST, "/access/request", Vouched("asks for a role and gives none"), NoObject, h!(access::ask_handler)).body(4096),
    // Dangerous acts: one's own wishes. The action itself stands in the body or
    // in the wish, so the handlers look at it, and at the proofs.
    route(POST, "/acts", Needs(&[("self.read", OWN)]), NoObject, h!(acts::ask_handler)).body(crate::acts::MAX_VALUES + 4096).people_only(),
    route(GET, "/acts", Needs(&[("self.read", OWN)]), NoObject, h!(acts::list_handler)).people_only(),
    route(GET, "/acts/:number", Needs(&[("self.read", OWN)]), NotFound, h!(acts::status_handler)).people_only().polled(),
    route(POST, "/acts/:number/show", Needs(&[("self.read", OWN)]), NotFound, h!(acts::show_handler)).body(64 * 1024).people_only(),
    route(POST, "/acts/:number/approve", Needs(&[("self.read", OWN)]), NotFound, h!(acts::approve_handler)).body(64 * 1024).people_only(),
    route(POST, "/acts/:number/refuse", Needs(&[("self.read", OWN)]), NotFound, h!(acts::refuse_handler)).body(64 * 1024).people_only(),
    route(POST, "/acts/:number/disown", Needs(&[("self.read", OWN)]), NotFound, h!(acts::disown_handler)).body(64 * 1024).people_only(),
    // One's own second factor.
    route(GET, "/factors", Needs(&[("self.read", OWN)]), NoObject, h!(factors::list_handler)).people_only().uncounted(),
    route(POST, "/factors/computers", Needs(&[("self.read", OWN)]), NoObject, h!(factors::add_computer_handler)).body(32 * 1024).people_only().uncounted(),
    route(POST, "/factors/phone", Needs(&[("self.read", OWN)]), NoObject, h!(factors::begin_phone_handler)).body(4096).people_only().uncounted(),
    route(POST, "/factors/phone/confirm", Needs(&[("self.read", OWN)]), NoObject, h!(factors::confirm_phone_handler)).body(4096).people_only().uncounted(),
    route(DELETE, "/factors/:id", Needs(&[("factor.remove", OWN)]), NotFound, h!(factors::remove_handler)).people_only(),
    // One's own notices. To get less of some is the act `notice.lower`.
    route(GET, "/notices", Needs(&[("notice.write", OWN)]), NoObject, h!(notices::list_handler)).people_only(),
    route(POST, "/notices/seen", Needs(&[("notice.write", OWN)]), NoObject, h!(notices::seen_handler)).body(16 * 1024).people_only(),
    route(GET, "/notices/choices", Needs(&[("notice.write", OWN)]), NoObject, h!(notices::choices_handler)).people_only(),
    route(POST, "/notices/choices", Needs(&[("notice.write", OWN)]), NoObject, h!(notices::choose_handler)).body(4096).people_only(),
    // Nothing is kept but what an added computer has signed.
    route(POST, "/parts", Needs(&[("self.read", OWN)]), NoObject, h!(factors::open_part_handler)).body(32 * 1024).people_only().uncounted(),
    route(DELETE, "/parts", Needs(&[("self.read", OWN)]), NoObject, h!(factors::close_part_handler)).people_only(),
    // Things of others.
    route(GET, "/admin/jobs", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(jobs::list_jobs_handler)),
    route(GET, "/admin/build/:id/status", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(status::status_handler)).polled(),
    route(GET, "/admin/build/:id/provenance", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(provenance::bundle_handler)),
    route(GET, "/admin/build/:id/log", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(log::log_handler)).contents(),
    route(GET, "/admin/build/:id/log/stream", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(log::log_stream_handler)).contents().again(Again::WhileItStreams),
    route(GET, "/admin/build/:id/binary", Needs(&[("artifact.read", ALL)]), NeedsScopeAll, h!(binary::binary_handler)).contents(),
    route(POST, "/admin/build/:id/cancel", Needs(&[("job.cancel", ALL)]), NeedsScopeAll, h!(cancel::cancel_handler)),
    route(GET, "/admin/build/:id/guard", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(guard::build_handler)),
    route(GET, "/admin/guard/alerts", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(guard::alerts_handler)),
    route(GET, "/admin/guard/exceptions", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(guard::exceptions_handler)),
    // An exception for everybody changes how the builds of others end.
    route(POST, "/admin/guard/exceptions", Needs(&[("guard.allow", ALL)]), NeedsScopeAll, h!(guard::allow_handler)),
    route(DELETE, "/admin/guard/exceptions/:id", Needs(&[("guard.allow", ALL)]), NeedsScopeAll, h!(guard::end_handler)),
    route(GET, "/admin/tokens", Needs(&[("account.read", ALL)]), NeedsScopeAll, h!(tokens::list_tokens_handler)),
    route(DELETE, "/admin/tokens/:id", Needs(&[("account.block", ALL)]), NeedsScopeAll, h!(tokens::delete_token_handler)),
    // Dangerous: as before until KOVAL's own factor is there; then only `POST /acts`.
    route(POST, "/admin/tokens/:id/restore", Needs(&[("rights.grant", ALL)]), NeedsScopeAll, h!(tokens::restore_token_handler)),
    route(POST, "/admin/access/invitations", Needs(&[("invite.write", ALL)]), NeedsScopeAll, h!(access::invite_handler)).body(4096).people_only(),
    route(GET, "/admin/access/invitations", Needs(&[("invite.write", ALL)]), NeedsScopeAll, h!(access::invitations_handler)),
    route(DELETE, "/admin/access/invitations/:id", Needs(&[("invite.write", ALL)]), NeedsScopeAll, h!(access::withdraw_handler)),
    route(GET, "/admin/access/requests", Needs(&[("invite.write", ALL)]), NeedsScopeAll, h!(access::requests_handler)),
    route(DELETE, "/admin/access/requests/:id", Needs(&[("invite.write", ALL)]), NeedsScopeAll, h!(access::close_handler)),
    // Plugins (task 6). Consent, block, removal, publishers and policy are
    // acts and have no route of their own.
    route(GET, "/plugins", Needs(&[("plugin.read", Scope::Global)]), NoObject, h!(plugins::enabled_handler)),
    route(GET, "/admin/plugins", Needs(&[("plugin.import", ALL)]), NeedsScopeAll, h!(plugins::list_handler)),
    route(POST, "/admin/plugins/import", Needs(&[("plugin.import", ALL)]), NeedsScopeAll, h!(plugins::import_handler)).body(4096),
    route(GET, "/admin/plugins/:plugin", Needs(&[("plugin.import", ALL)]), NeedsScopeAll, h!(plugins::show_handler)),
    route(DELETE, "/admin/plugins/:plugin", Needs(&[("plugin.import", ALL)]), NeedsScopeAll, h!(plugins::throw_away_handler)),
    route(POST, "/admin/plugins/:plugin/disable", Needs(&[("plugin.stop", ALL)]), NeedsScopeAll, h!(plugins::disable_handler)),
    // The interface of an enabled plugin, here named by its id. Under /admin only
    // what is about a build: whoever may see no builds of others gets nothing.
    route(GET, "/plugins/:plugin/api/*path", Needs(&[("plugin.read", Scope::Global)]), NotFound, h!(plugin_api::handler)).of_a_plugin(),
    route(POST, "/plugins/:plugin/api/*path", Needs(&[("plugin.read", Scope::Global)]), NotFound, h!(plugin_api::handler)).of_a_plugin().body(1024 * 1024),
    route(GET, "/admin/plugins/:plugin/api/*path", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(plugin_api::handler)).of_a_plugin(),
    route(POST, "/admin/plugins/:plugin/api/*path", Needs(&[("job.read", ALL)]), NeedsScopeAll, h!(plugin_api::handler)).of_a_plugin().body(1024 * 1024),
    // The event log.
    route(GET, "/events", Needs(&[("self.read", OWN)]), NoObject, h!(events::own_handler)).contents(),
    route(GET, "/build/:id/events", Needs(&[("job.read", OWN)]), NotFound, h!(events::build_handler)).contents(),
    route(GET, "/admin/events", Needs(&[("audit.read", ALL)]), NeedsScopeAll, h!(events::everybody_handler)).contents(),
    route(GET, "/admin/build/:id/events", Needs(&[("audit.read", ALL)]), NeedsScopeAll, h!(events::build_handler)).contents(),
    // What root did on the server, for each administrator until they have seen it.
    route(GET, "/admin/root-acts", Needs(&[("audit.read", ALL)]), NeedsScopeAll, h!(root_acts::list_handler)),
    route(POST, "/admin/root-acts/seen", Needs(&[("audit.read", ALL)]), NeedsScopeAll, h!(root_acts::seen_handler)).body(16 * 1024).people_only(),
];

/// What is wrong with a row, so that the server does not start with it.
pub fn check(route: &Route) -> Result<(), String> {
    let at = route.path;
    let needs = match route.access {
        Needs(needs) => needs,
        _ => &[],
    };
    // Every action, not only one of them: beside `all` an `own` would say
    // that the route is about the caller's own things too.
    if at.starts_with(ADMIN) {
        if needs.is_empty() || needs.iter().any(|n| n.1 != ALL) {
            return Err(format!("{at}: under {ADMIN} without the scope all"));
        }
        if route.foreign != NeedsScopeAll {
            return Err(format!("{at}: under {ADMIN} and says nothing of others"));
        }
    } else if route.foreign == NeedsScopeAll || needs.iter().any(|n| n.1 == ALL) {
        return Err(format!("{at}: things of others outside {ADMIN}"));
    }
    let Needs(needs) = route.access else {
        return if route.pass || route.people_only { Err(format!("{at}: a public route with conditions")) } else { Ok(()) };
    };
    if needs.is_empty() {
        return Err(format!("{at}: no action"));
    }
    for &(name, scope) in needs {
        let Some(a) = action(name) else { return Err(format!("{at}: {name} is not an action")) };
        if !a.scopes.contains(&scope) {
            return Err(format!("{at}: {name} has no scope {}", scope.word()));
        }
        if a.dangerous && name != AS_TODAY {
            return Err(format!("{at}: {name} is dangerous: it is an act that a person approves, not a route"));
        }
        if route.pass && !Rights::of_pass().allows(name, scope) {
            return Err(format!("{at}: a pass has no {name}"));
        }
    }
    Ok(())
}

/// Addresses of before `/admin`, with what stands below them.
const MOVED: [&str; 3] = ["/tokens", "/access/invitations", "/access/requests"];

/// What an address that is no route any more tells an older client.
pub fn moved(path: &str) -> Option<String> {
    let old = MOVED.into_iter().find(|old| path.strip_prefix(old).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))?;
    Some(moved_text(old, old))
}

/// The sentence of [`moved`]; an older `koval` shows it as it is.
pub fn moved_text(old: &str, now: &str) -> String {
    format!("{old} is now /admin{now}; this client is older than the server: update koval")
}

/// The routes of the table, each behind its gate.
pub fn router(state: &AppState) -> Router<AppState> {
    let mut router = Router::new();
    for row in ROUTES {
        if let Err(e) = check(row) {
            panic!("route table: {e}");
        }
        let mut handler = (row.handler)(row.method).layer(DefaultBodyLimit::max(row.body));
        if matches!(row.access, Needs(_)) {
            handler = handler.route_layer(axum::middleware::from_fn_with_state((state.clone(), row), gate));
        }
        router = router.route(row.path, handler);
    }
    router
}

/// All that a part opened for reading may do, now and in every later row: read
/// lists and states. And it may close itself.
fn reads(row: &Route) -> bool {
    row.method == GET && !row.contents || (row.method, row.path) == (DELETE, "/parts")
}

async fn gate(State((state, row)): State<(AppState, &'static Route)>, mut request: Request, next: Next) -> Response {
    let log = state.auth.signin.log.clone();
    let from = caller_address(request.headers(), request.extensions());
    // Nobody outside can put this into a request.
    let proven = request.extensions().get::<crate::acts::factor::Standing>().is_some_and(|s| s.place);
    // A proof is right in everything and new, or the request is refused.
    let signed = if request.headers().contains_key(HEADER) { Some(signature(&state, row, &mut request).await) } else { None };
    let proven = proven || matches!(signed, Some(Ok(_)));
    let room = match (proven, row.uncounted && signed.is_none()) {
        (_, true) => auth::Room::Free,
        _ if row.plugin => auth::Room::Plugin { proven },
        // Also where the route itself is not counted: each proof is remembered.
        (true, _) => auth::Room::Proven,
        _ => auth::Room::Client,
    };
    let caller = match admit(&state, row, request.headers(), room) {
        Ok(caller) => caller,
        Err(refusal) => {
            // A valid token without any role is nobody KOVAL knows (401 is
            // counted outside, for every route).
            if refusal.status() == StatusCode::FORBIDDEN && refusal.extensions().get::<NoRole>().is_some() {
                log.unknown(from);
            }
            return refusal;
        }
    };
    match signed {
        None => {}
        Some(Err(refusal)) => {
            // Also asked for something new after a start: that is no attack.
            if refusal.status() == StatusCode::FORBIDDEN {
                log.record(&crate::acts::by(caller.id), Event::FactorDenied { why: koval_log::event::Why::WrongProof });
            }
            return refusal;
        }
        // The place, and never an open part: that takes the person's factor.
        Some(Ok(Signed::Panel(key))) => {
            request.extensions_mut().insert(FromPanel(key));
            request.extensions_mut().insert(crate::acts::factor::Standing { place: true, part_open: false });
        }
        Some(Ok(Signed::Part(signed))) => {
            if signed.level == Level::ReadOnly && !reads(row) && !row.plugin {
                if let Needs(&[(name, scope), ..]) = row.access {
                    log.access(caller.id, name, if scope == ALL { LogScope::All } else { LogScope::Own }, false, None);
                }
                return factors::read_only();
            }
            request.extensions_mut().insert(signed);
            request.extensions_mut().insert(crate::acts::factor::Standing { place: true, part_open: signed.level == Level::Full });
        }
    }
    let job = job_of(row, &mut request).await;
    if caller.kind != Kind::Pass && log.signed_in(caller.id, caller.until, from) {
        tell_activity(&state, "sign_in", caller.id);
    }
    if row.poll {
        log.poll();
    }
    // Reading lists and states is not written: the panel does it all day.
    let changes = row.method != GET;
    if changes && !row.uncounted && !row.plugin || row.contents {
        if let Needs(needs) = row.access {
            for &(name, scope) in needs {
                let scope = if scope == ALL { LogScope::All } else { LogScope::Own };
                match &caller.pass {
                    None => log.access(caller.id, name, scope, true, job.as_deref()),
                    // Its own build, or a row that is about none.
                    Some(p) if !about_a_build(row) || job.is_some() && p.job_id == job => log.access_by_pass(p.id, Some(p.owner), name, job.as_deref()),
                    // The handler answers "not found".
                    Some(p) => log.access_by_pass(p.id, None, name, None),
                }
            }
        }
    }
    if row.method == POST && gives(row) && !log.may_give() {
        return log_down();
    }
    let by = caller.id;
    let pass = caller.pass.as_ref().map(|p| p.id);
    let who = (!row.poll).then(|| caller.clone());
    request.extensions_mut().insert(caller);
    let mut response = next.run(request).await;
    // After the handler: it may have marked some as seen.
    if let Some(who) = who {
        if let Some(n) = root_acts::waiting_for(&state, &who) {
            response.headers_mut().insert(root_acts::HEADER, n.into());
        }
        if let Some(n) = notices::waiting_for(&state, &who) {
            response.headers_mut().insert(notices::HEADER, n.into());
        }
    }
    // A right phone code was typed after wrong ones: the person has to hear it.
    if let Some(n) = state.auth.signin.factors.phones.take_wrong(by) {
        response.headers_mut().insert(factors::WRONG_CODES, u32::from(n).into());
    }
    // What the handler itself refused has its line too.
    if response.status() == StatusCode::FORBIDDEN && response.extensions().get::<Told>().is_none() {
        if let Needs(needs) = row.access {
            let (name, scope) = response.extensions().get::<Refusal>().map_or(needs[0], |r| (r.0, r.1));
            match pass {
                None => log.access(by, name, if scope == ALL { LogScope::All } else { LogScope::Own }, false, job.as_deref()),
                Some(pass) => log.access_by_pass(pass, None, name, None),
            }
        }
    }
    if row.foreign == NeedsScopeAll && response.status().is_success() {
        // The program and the log of one job are two contents; the live log is the log.
        let of_job = || Read { job: job.clone().unwrap_or_default(), what: row.path.ends_with("/binary").to_string() };
        let read = response.extensions().get::<Read>().cloned().or_else(|| READING.iter().any(|r| row.path.ends_with(r)).then(of_job));
        if let Some(Read { job, what }) = read {
            if is_of_another(&state, Some(&job), by) && state.auth.signin.notices.has_read(by, &format!("{job} {what}"), std::time::Instant::now()) {
                tell(&state, "reading", by);
            }
        }
    }
    if row.path.ends_with("/binary") && response.status().is_success() {
        tell_activity(&state, "download", by);
        let bytes = response.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        let entry = Entry { by: By::Person(by.max(0) as u64), job: job.as_deref().and_then(Uid::parse), pass: pass.map(|p| p.max(0) as u64), ..Entry::default() };
        log.record(&entry, Event::Download { bytes, sha384: None });
    }
    response
}

/// Looks at the proof of a request. The body is read only for an open part of
/// the token's person and program, and no further than the route reads.
#[allow(clippy::result_large_err)]
async fn signature(state: &AppState, row: &Route, request: &mut Request) -> Result<Signed, Response> {
    let mut proofs = request.headers().get_all(HEADER).iter();
    let (Some(text), None) = (proofs.next().and_then(|p| p.to_str().ok()), proofs.next()) else { return Err(factors::unsigned(NotSigned::Proof(Refused::Malformed))) };
    let token = request.headers().get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|s| s.strip_prefix("Bearer ")).unwrap_or("");
    let (who, panel) = {
        let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
        (auth::sender(&state.auth, &conn, token), crate::panel_key::read(&conn).unwrap_or_default())
    };
    // What is wrong with the token is said by `admit`.
    let (person, client) = who.ok_or_else(|| factors::unsigned(NotSigned::Part))?;
    let service = &state.auth.signin.factors;
    let begun = service.parts.begin(text, Sender { person, client: &client }, panel.as_ref(), crate::clock::unix_now()).map_err(factors::unsigned)?;
    let token = sha384(token.as_bytes());
    let body = std::mem::take(request.body_mut());
    let bytes = axum::body::to_bytes(body, row.body).await.map_err(|_| crate::apierr::err(StatusCode::PAYLOAD_TOO_LARGE, "The body is too large for this route, or broke off"))?;
    let said = Said {
        method: request.method().as_str(),
        path: request.uri().path_and_query().map_or("/", |p| p.as_str()),
        body: sha384(&bytes),
        token,
        server: service.name(),
    };
    let right = begun.finish(&said, crate::clock::unix_now()).map_err(factors::unsigned)?;
    *request.body_mut() = axum::body::Body::from(bytes);
    service.parts.take(&state.conn.lock().unwrap_or_else(|e| e.into_inner()), &right, service.name(), crate::clock::unix_now()).map_err(factors::unsigned)
}

/// Contents of others whose reading is counted for the notice `reading`.
const READING: [&str; 3] = ["/binary", "/log", "/log/stream"];

/// An administrator can open their own builds under `/admin/` too.
fn is_of_another(state: &AppState, job: Option<&str>, person: i64) -> bool {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    !conn.query_row("SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND token_id = ?2)", rusqlite::params![job, person], |r| r.get::<_, bool>(0)).unwrap_or(false)
}

/// For the notices. What cannot be noted holds nobody up; the log has its line.
fn tell(state: &AppState, kind: &str, person: i64) {
    if let Err(e) = crate::notices::note(&state.conn.lock().unwrap_or_else(|e| e.into_inner()), kind, Some(person), None, None) {
        tracing::warn!("notices: {e}");
    }
}

/// The same for what nobody hears of unless they have asked for it.
fn tell_activity(state: &AppState, kind: &str, person: i64) {
    let wanted = crate::notices::is_activity_wanted(&state.conn.lock().unwrap_or_else(|e| e.into_inner()));
    if wanted == Ok(true) {
        tell(state, kind, person);
    }
}

fn about_a_build(row: &Route) -> bool {
    row.path.trim_start_matches("/admin").starts_with("/build/:id/")
}

/// The job in the address, as the handler will read it: `%35` is `5`. A look
/// for one job in everybody's log is a look at that job.
async fn job_of(row: &Route, request: &mut Request) -> Option<String> {
    if row.path == "/admin/events" {
        let axum::extract::Query(asked) = request.extract_parts::<axum::extract::Query<Vec<(String, String)>>>().await.ok()?;
        return asked.into_iter().find(|(name, _)| name == "job").map(|(_, id)| id);
    }
    if !about_a_build(row) {
        return None;
    }
    let params = request.extract_parts::<RawPathParams>().await.ok()?;
    let id = params.iter().find(|(name, _)| *name == "id").map(|(_, id)| id.to_string());
    id
}

/// Routes whose POST gives a right, starts a job or brings a plugin in.
fn gives(row: &Route) -> bool {
    let Needs(needs) = row.access else { return false };
    needs.iter().any(|n| matches!(n.0, "job.create" | "guard.allow" | "pair.create" | "invite.write" | "rights.grant" | "plugin.import"))
}

/// The answer while the event log cannot be written.
pub(crate) fn log_down() -> Response {
    crate::apierr::err_code(StatusCode::SERVICE_UNAVAILABLE, "KV-L0001", "the event log cannot be written, so nothing new is started and no right is given; an administrator of the server can see why in its log")
}

/// Marks the refusal of a token that carries no role.
#[derive(Clone, Copy)]
struct NoRole;

/// Signs the request in and checks its row, before the body is read.
#[allow(clippy::result_large_err)]
fn admit(state: &AppState, row: &Route, headers: &HeaderMap, room: auth::Room) -> Result<Caller, Response> {
    let Needs(needs) = row.access else { return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()) };
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or_else(|| crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"))?;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut caller = if row.pass && raw.starts_with(PASS_PREFIX) {
        let pass = passes::pass_of(state, &conn, raw, row.poll)?;
        Caller { id: pass.owner, name: String::new(), kind: Kind::Pass, client: String::new(), rights: Rights::of_pass(), others: false, until: None, pass: Some(pass) }
    } else {
        let who = auth::authenticate_from(&state.auth, &conn, raw, crate::clock::now(), state.rate_limit_limit, row.poll, room).map_err(|e| {
            let mut response = auth::error_response(&e);
            if matches!(e, auth::AuthError::Forbidden(_)) {
                response.extensions_mut().insert(NoRole);
            }
            response
        })?;
        Caller { id: who.token.id, name: who.token.name, kind: who.kind, client: who.client, rights: who.rights, others: false, until: who.until, pass: None }
    };
    for &(name, scope) in needs {
        if !caller.rights.allows(name, scope) {
            let scope_word = if scope == ALL { LogScope::All } else { LogScope::Own };
            state.auth.signin.log.access(caller.id, name, scope_word, false, None);
            return Err(caller.rights.refused(name, scope));
        }
    }
    if row.people_only && caller.kind != Kind::Person {
        state.auth.signin.log.access(caller.id, needs[0].0, LogScope::Own, false, None);
        return Err(crate::apierr::err(StatusCode::FORBIDDEN, "This is only for a person signed in with their own account"));
    }
    // Every action of such a row was just found with the scope all.
    caller.others = row.foreign == NeedsScopeAll;
    Ok(caller)
}
