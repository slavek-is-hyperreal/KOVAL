//! The table of core actions (design: permissions of people and tokens). It is
//! the only place that says which bundle has which action and which act is
//! dangerous. Actions of plugins are not in it and are never dangerous.

/// Whose things an action reaches. `Own` is less than `All`; `Global` (facts
/// about the server) is the only scope of the actions that have it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Global,
    Own,
    All,
}

impl Scope {
    pub fn from_word(word: &str) -> Option<Scope> {
        [Scope::Global, Scope::Own, Scope::All].into_iter().find(|s| s.word() == word)
    }

    pub fn word(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Own => "own",
            Scope::All => "all",
        }
    }
}

/// The three built-in bundles, each containing the one before. Also the only
/// names a ceiling knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bundle {
    Read,
    Build,
    Admin,
}

impl Bundle {
    pub const ALL: [Bundle; 3] = [Bundle::Read, Bundle::Build, Bundle::Admin];

    /// The name of the role, and of the ceiling.
    pub fn role(self) -> &'static str {
        match self {
            Bundle::Read => "koval-read",
            Bundle::Build => "koval-build",
            Bundle::Admin => "koval-admin",
        }
    }

    pub fn from_role(name: &str) -> Option<Bundle> {
        Bundle::ALL.into_iter().find(|b| b.role() == name)
    }
}

#[derive(Debug)]
pub struct Action {
    pub name: &'static str,
    /// The scopes the action has, narrowest first.
    pub scopes: &'static [Scope],
    /// What read, build and admin have of it.
    bundles: [Option<Scope>; 3],
    pub dangerous: bool,
}

impl Action {
    pub fn in_bundle(&self, b: Bundle) -> Option<Scope> {
        self.bundles[b as usize]
    }
}

const fn row(name: &'static str, scopes: &'static [Scope], bundles: [Option<Scope>; 3], dangerous: bool) -> Action {
    Action { name, scopes, bundles, dangerous }
}

const G: &[Scope] = &[Scope::Global];
const O: &[Scope] = &[Scope::Own];
const A: &[Scope] = &[Scope::All];
const OA: &[Scope] = &[Scope::Own, Scope::All];

const N: Option<Scope> = None;
const OWN: Option<Scope> = Some(Scope::Own);
const ALL: Option<Scope> = Some(Scope::All);
const GLOBAL: Option<Scope> = Some(Scope::Global);

/// read, build, admin
const EVERYBODY: [Option<Scope>; 3] = [OWN, OWN, OWN];
const BUILDERS: [Option<Scope>; 3] = [N, OWN, OWN];
const ADMIN_OWN: [Option<Scope>; 3] = [N, N, OWN];
const ADMIN_ALL: [Option<Scope>; 3] = [N, N, ALL];

pub const ACTIONS: &[Action] = &[
    row("self.read", O, EVERYBODY, false),
    row("job.read", OA, [OWN, OWN, ALL], false),
    row("artifact.read", OA, [OWN, OWN, ALL], false),
    row("job.plan", O, BUILDERS, false),
    row("job.create", O, BUILDERS, false),
    row("job.cancel", OA, [N, OWN, ALL], false),
    // To accept a known advisory for a time: for one's own builds, or for everybody.
    row("guard.allow", OA, ADMIN_ALL, false),
    row("pgo.read", O, EVERYBODY, false),
    row("pgo.write", O, BUILDERS, false),
    row("webhook.create", O, BUILDERS, false),
    row("webhook.read", O, EVERYBODY, false),
    row("webhook.delete", O, EVERYBODY, false),
    row("account.read", A, ADMIN_ALL, false),
    row("account.block", A, ADMIN_ALL, false),
    row("plugin.read", G, [GLOBAL, GLOBAL, GLOBAL], false),
    row("plugin.import", A, ADMIN_ALL, false),
    row("plugin.stop", A, ADMIN_ALL, false),
    row("cache.purge", O, BUILDERS, false),
    row("pair.create", O, BUILDERS, false),
    row("pair.revoke", O, BUILDERS, false),
    // The design marks admin without saying which of the two scopes: the lower.
    row("factor.read", OA, ADMIN_OWN, false),
    // Whoever may add one (`self.read`) may take it away.
    row("factor.remove", O, EVERYBODY, false),
    row("notice.write", O, ADMIN_OWN, false),
    row("invite.write", A, ADMIN_ALL, false),
    row("audit.read", A, ADMIN_ALL, false),
    row("plugin.authorize", A, ADMIN_ALL, true),
    row("plugin.remove", A, ADMIN_ALL, true),
    row("admin.lock", A, ADMIN_ALL, true),
    row("notice.lower", O, ADMIN_OWN, true),
    row("factor.enrol", OA, ADMIN_ALL, true),
    row("policy.write", A, ADMIN_ALL, true),
    row("rights.grant", A, ADMIN_ALL, true),
    row("key.revoke", A, ADMIN_ALL, true),
    row("data.purge", A, ADMIN_ALL, true),
];

pub fn action(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}

/// True when a name that is not in the table still belongs to the core: a
/// spelling mistake there, or a name no plugin may take.
pub(super) fn core_family(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or("");
    ["koval", "auth", "keycloak"].contains(&first) || ACTIONS.iter().any(|a| a.name.split('.').next() == Some(first))
}
