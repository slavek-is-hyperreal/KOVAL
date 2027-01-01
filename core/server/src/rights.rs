//! What one request may do. Rights belong to the request: they are computed
//! from what was presented and travel with it as a [`Caller`]. A row of the
//! database says who somebody is, never what they may do.
//!
//! The actions, their scopes and the built-in bundles are the table of
//! [`crate::rolemap`]; there is no second list. Which route needs which action
//! is the table of [`crate::routes::table`].

use crate::rolemap::{action, Bundle, Decision, PluginActions, Scope, ACTIONS};
use std::collections::{BTreeMap, BTreeSet};

/// The one dangerous action that has a route today. Until KOVAL's own factor
/// and the approval of acts exist, it behaves as before; no other dangerous
/// action has a route (the server does not start with one).
pub const AS_TODAY: &str = "rights.grant";

/// Core actions with the scope each reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rights {
    held: BTreeMap<&'static str, Scope>,
    /// What the token names, but a newer one of the same person did not.
    outdated: BTreeSet<&'static str>,
    /// Dangerous acts a person may ask for, through whatever program: asking
    /// gives nothing. Doing one needs the action itself.
    asks: BTreeMap<&'static str, Scope>,
    /// Actions of enabled plugins that the request may use. Each holds one
    /// scope, which the plugin's manifest names.
    plugins: BTreeSet<String>,
    plugins_outdated: BTreeSet<String>,
}

impl Rights {
    /// A built-in bundle: what a break-glass token has.
    pub fn of_bundle(bundle: Bundle) -> Rights {
        let held = ACTIONS.iter().filter(|a| !a.dangerous || a.name == AS_TODAY);
        Rights { held: held.filter_map(|a| a.in_bundle(bundle).map(|s| (a.name, s))).collect(), ..Default::default() }
    }

    /// The same with what was granted to the bundle, or to one it contains, when
    /// a plugin was authorized.
    pub fn of_bundle_with(bundle: Bundle, plugins: &PluginActions) -> Rights {
        let granted = plugins.iter().filter(|(_, g)| g.iter().any(|g| *g <= bundle));
        Rights { plugins: granted.map(|(name, _)| name.clone()).collect(), ..Rights::of_bundle(bundle) }
    }

    /// What the mapping decided for a person or a service. `needs_factor` is
    /// not looked at yet: KOVAL's own factor does not exist. `newest`: a newer
    /// token of the same person brought only this ([`Decision::capped`]).
    pub fn of_decision(decision: &Decision, newest: Option<&str>) -> Rights {
        let mut out = Rights { asks: decision.asks(newest), ..Default::default() };
        for (name, r) in decision.rights().iter().filter_map(|r| action(r.action()).map(|a| (a.name, r))) {
            let scope = newest.map_or(Some(r.scope()), |n| decision.capped(r, n));
            if scope != Some(r.scope()) {
                out.outdated.insert(name);
            }
            if let Some(s) = scope {
                out.held.insert(name, s);
            }
        }
        for r in decision.rights().iter().filter(|r| action(r.action()).is_none()) {
            let current = newest.is_none_or(|n| decision.capped(r, n).is_some());
            if current { &mut out.plugins } else { &mut out.plugins_outdated }.insert(r.action().to_string());
        }
        out
    }

    /// These actions for things of everybody.
    #[cfg(test)]
    pub fn for_test(names: &[&str]) -> Rights {
        Rights { held: names.iter().map(|n| (action(n).expect("an action").name, Scope::All)).collect(), ..Default::default() }
    }

    /// An install pass: its one build and what comes out of it.
    pub fn of_pass() -> Rights {
        Rights { held: ["job.create", "job.read", "artifact.read"].into_iter().map(|a| (a, Scope::Own)).collect(), ..Default::default() }
    }

    /// True if the action is held in this scope or a wider one.
    pub fn allows(&self, action: &str, scope: Scope) -> bool {
        self.held.get(action).is_some_and(|held| *held >= scope)
    }

    /// True if the request may use this action of a plugin.
    pub fn allows_plugin(&self, action: &str) -> bool {
        self.plugins.contains(action)
    }

    /// Every action of a plugin that it may use, for `GET /whoami`.
    pub fn plugin_actions(&self) -> &BTreeSet<String> {
        &self.plugins
    }

    /// The 403 for an action of a plugin that is not held.
    pub fn refused_plugin(&self, name: &str) -> axum::response::Response {
        let why = if self.plugins_outdated.contains(name) {
            format!("a newer sign-in of yours came without the right {name}, or it was given only now; sign in again")
        } else {
            format!("the right {name} is missing: an administrator gives it to a role when they consent to the plugin")
        };
        crate::auth::error_response(&crate::auth::AuthError::Refused(why))
    }

    /// True if the person's roles have this dangerous action in the scope.
    pub fn may_ask(&self, action: &str, scope: Scope) -> bool {
        self.asks.get(action).is_some_and(|held| *held >= scope)
    }

    /// The 403 for a right that is not held.
    pub fn refused(&self, name: &str, scope: Scope) -> axum::response::Response {
        if self.outdated.contains(name) {
            let why = "a newer sign-in of yours came without this right; sign in again if you still have it";
            return crate::auth::error_response(&crate::auth::AuthError::Refused(why.into()));
        }
        refused(name, scope)
    }

    /// Every action with the word of its scope, for `GET /whoami`.
    pub fn words(&self) -> BTreeMap<&'static str, &'static str> {
        self.held.iter().map(|(name, scope)| (*name, scope.word())).collect()
    }

    /// Everything of a bundle that is not dangerous.
    pub fn holds_bundle(&self, bundle: Bundle) -> bool {
        ACTIONS.iter().filter(|a| !a.dangerous).all(|a| a.in_bundle(bundle).is_none_or(|s| self.allows(a.name, s)))
    }
}

/// The written kind of what came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Person,
    Service,
    BreakGlass,
    Pass,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Person => "person",
            Kind::Service => "service",
            Kind::BreakGlass => "break_glass",
            Kind::Pass => "pass",
        }
    }
}

/// The one a request was admitted for, put into the request by the gate of
/// its route. A handler gets it as `Extension<Caller>`; a route without a gate
/// has none, and the handler answers 500.
#[derive(Debug, Clone)]
pub struct Caller {
    /// The row that owns jobs, caches, webhooks and rate limits.
    pub id: i64,
    pub name: String,
    pub kind: Kind,
    /// The program's name in the role file; empty for break-glass and a pass.
    pub client: String,
    pub rights: Rights,
    /// This route shows or changes things of others: it stands under `/admin`
    /// and the request has the scope `all`.
    pub others: bool,
    /// Until when the presented token holds.
    pub until: Option<u64>,
    pub pass: Option<crate::passes::Pass>,
}

impl Caller {
    /// A further action of a route that depends on what is asked for.
    #[allow(clippy::result_large_err)]
    pub fn require(&self, action: &str) -> Result<(), axum::response::Response> {
        self.require_in(action, Scope::Own)
    }

    /// The same in this scope.
    #[allow(clippy::result_large_err)]
    pub fn require_in(&self, action: &str, scope: Scope) -> Result<(), axum::response::Response> {
        if self.rights.allows(action, scope) {
            return Ok(());
        }
        Err(self.rights.refused(action, scope))
    }
}

/// Whether something long-running that reached others' things still may at
/// `now`: not past the end of the token it was opened with.
pub fn others_until(others: bool, until: Option<u64>, now: i64) -> bool {
    others && until.is_none_or(|end| i64::try_from(end.saturating_add(crate::oidc::CLOCK_SKEW_S)).map_or(true, |end| now < end))
}

/// The 403 for a missing right, naming the built-in role that has it.
fn refused(name: &str, scope: Scope) -> axum::response::Response {
    if name == "guard.allow" {
        let (right, whom) = if scope == Scope::All { ("guard.allow:all", "for everybody") } else { ("guard.allow:own", "") };
        let why = format!("the right {right} is missing: without it nobody accepts an advisory {whom}").trim_end().to_string();
        return crate::apierr::err_code(axum::http::StatusCode::FORBIDDEN, "KV-G0003", why);
    }
    let role = Bundle::ALL.into_iter().find(|b| action(name).and_then(|a| a.in_bundle(*b)).is_some_and(|s| s >= scope));
    let why = match role {
        Some(Bundle::Admin) | None => "Access denied: Admin privileges required".to_string(),
        Some(b) => format!("role {} is required", b.role()),
    };
    crate::auth::error_response(&crate::auth::AuthError::Refused(why))
}
