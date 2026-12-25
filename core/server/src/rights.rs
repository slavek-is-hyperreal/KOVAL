//! What one request may do. Rights belong to the request: they are computed
//! from what was presented and travel with it as a [`Caller`]. A row of the
//! database says who somebody is, never what they may do.
//!
//! The actions, their scopes and the built-in bundles are the table of
//! [`crate::rolemap`]; there is no second list. Which route needs which action
//! is the table of [`crate::routes::table`].

use crate::rolemap::{action, Bundle, Decision, Scope, ACTIONS};
use std::collections::BTreeMap;

/// The one dangerous action that has a route today. Until KOVAL's own factor
/// and the approval of acts exist, it behaves as before; no other dangerous
/// action has a route (the server does not start with one).
pub const AS_TODAY: &str = "rights.grant";

/// Core actions with the scope each reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rights(BTreeMap<&'static str, Scope>);

impl Rights {
    /// A built-in bundle: what a break-glass token has.
    pub fn of_bundle(bundle: Bundle) -> Rights {
        let held = ACTIONS.iter().filter(|a| !a.dangerous || a.name == AS_TODAY);
        Rights(held.filter_map(|a| a.in_bundle(bundle).map(|s| (a.name, s))).collect())
    }

    /// What the mapping decided for a person or a service. `needs_factor` is
    /// not looked at yet: KOVAL's own factor does not exist.
    pub fn of_decision(decision: &Decision) -> Rights {
        Rights(decision.rights().iter().filter_map(|r| action(r.action()).map(|a| (a.name, r.scope()))).collect())
    }

    /// An install pass: its one build and what comes out of it.
    pub fn of_pass() -> Rights {
        Rights(["job.create", "job.read", "artifact.read"].into_iter().map(|a| (a, Scope::Own)).collect())
    }

    /// True if the action is held in this scope or a wider one.
    pub fn allows(&self, action: &str, scope: Scope) -> bool {
        self.0.get(action).is_some_and(|held| *held >= scope)
    }

    /// Every action with the word of its scope, for `GET /whoami`.
    pub fn words(&self) -> BTreeMap<&'static str, &'static str> {
        self.0.iter().map(|(name, scope)| (*name, scope.word())).collect()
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
    pub rights: Rights,
    /// This route shows or changes things of others to this request: the
    /// route's row in the table says so and the request has the scope `all`.
    pub others: bool,
    /// Until when the presented token holds.
    pub until: Option<u64>,
    pub pass: Option<crate::passes::Pass>,
}

impl Caller {
    /// A further action of a route that depends on what is asked for.
    #[allow(clippy::result_large_err)]
    pub fn require(&self, action: &str) -> Result<(), axum::response::Response> {
        if self.rights.allows(action, Scope::Own) {
            return Ok(());
        }
        Err(refused(action, Scope::Own))
    }
}

/// Whether something long-running that reached others' things still may at
/// `now`: not past the end of the token it was opened with.
pub fn others_until(others: bool, until: Option<u64>, now: i64) -> bool {
    others && until.is_none_or(|end| i64::try_from(end.saturating_add(crate::oidc::CLOCK_SKEW_S)).map_or(true, |end| now < end))
}

/// The 403 for a missing right, naming the built-in role that has it.
pub fn refused(name: &str, scope: Scope) -> axum::response::Response {
    let role = Bundle::ALL.into_iter().find(|b| action(name).and_then(|a| a.in_bundle(*b)).is_some_and(|s| s >= scope));
    let why = match role {
        Some(Bundle::Admin) | None => "Access denied: Admin privileges required".to_string(),
        Some(b) => format!("role {} is required", b.role()),
    };
    crate::auth::error_response(&crate::auth::AuthError::Refused(why))
}
