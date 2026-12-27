//! From the claims of a token that is already verified (signature, issuer,
//! audience, time) to who it is and what it may do. Whatever is not exactly as
//! the mapping says gives nothing.

use super::actions::{action, Bundle, Scope, ACTIONS};
use super::file::{Allow, PluginActions, RoleMap, Service, TokenKind, MAX_SUBJECT};
use super::json::{shown, unwanted};
use koval_lang::{text, Text};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// More roles than this in one token and none is read.
const MAX_TOKEN_ROLES: usize = 4096;
const MAX_CLIENT: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Person,
    /// A program without a person, named in `services`.
    Service,
}

/// The line of the mapping that gave a role.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum By {
    /// The line of `map` for this role of the provider.
    Map(String),
    People,
    Service,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source {
    /// The KOVAL role that has the action.
    pub role: String,
    pub by: By,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Right {
    action: String,
    scope: Scope,
    from: Vec<Source>,
    needs_factor: bool,
}

impl Right {
    pub fn action(&self) -> &str {
        &self.action
    }
    pub fn scope(&self) -> Scope {
        self.scope
    }
    /// The roles that give the right in this scope.
    pub fn from(&self) -> &[Source] {
        &self.from
    }
    /// Beyond the build bundle: a person needs KOVAL's own factor for it, once
    /// that exists. Never set for a service.
    pub fn needs_factor(&self) -> bool {
        self.needs_factor
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    issuer: String,
    subject: String,
    kind: Kind,
    client: String,
    protected_place: bool,
    koval_roles: Vec<String>,
    rights: Vec<Right>,
    /// What the roles give before the ceiling of the program: those that the
    /// token brings (`map`), and those the file gives by itself.
    from_token: BTreeMap<String, Scope>,
    from_file: BTreeMap<String, Scope>,
    askable: BTreeSet<&'static str>,
    admin_by_token: bool,
    roles_missing: bool,
}

impl Decision {
    /// Who somebody is: this pair, never the subject alone.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }
    pub fn subject(&self) -> &str {
        &self.subject
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    /// The program's name in the mapping.
    pub fn client(&self) -> &str {
        &self.client
    }
    /// One of the places that prepare and confirm dangerous acts.
    pub fn protected_place(&self) -> bool {
        self.protected_place
    }
    /// The KOVAL roles, before the ceiling.
    pub fn koval_roles(&self) -> &[String] {
        &self.koval_roles
    }
    /// What this request may do: the union of the roles, cut by the ceiling.
    pub fn rights(&self) -> &[Right] {
        &self.rights
    }
    /// False: signed in, but nobody gave a role here (403; no row is made).
    pub fn has_any(&self) -> bool {
        !self.rights.is_empty()
    }
    pub fn allows(&self, action: &str, scope: Scope) -> bool {
        self.rights.iter().any(|r| r.action == action && r.scope >= scope)
    }
    /// Whether the person has the right at all, through whatever program: what
    /// decides that something they made earlier ends with a role.
    pub fn roles_give(&self, action: &str, scope: Scope) -> bool {
        self.from_token.get(action).is_some_and(|s| *s >= scope) || self.file_gives(action, scope)
    }
    /// The same for the roles of `people` and `services` alone. They are as
    /// new as the file: how old the token is does not matter to them.
    pub fn file_gives(&self, action: &str, scope: Scope) -> bool {
        self.from_file.get(action).is_some_and(|s| *s >= scope)
    }
    /// What the token itself brings, as one line to keep.
    pub fn brought(&self) -> String {
        self.from_token.iter().map(|(name, scope)| format!("{name}:{}", scope.word())).collect::<Vec<_>>().join(" ")
    }
    /// What all roles give together, as one line, before any ceiling.
    pub fn gives(&self) -> String {
        let mut all = self.from_token.clone();
        for (name, scope) in &self.from_file {
            let held = all.entry(name.clone()).or_insert(*scope);
            *held = (*held).max(*scope);
        }
        all.iter().map(|(name, scope)| format!("{name}:{}", scope.word())).collect::<Vec<_>>().join(" ")
    }
    /// What this request may do when a newer token of the same person brought
    /// only `newest` ([`Self::brought`]): no more than that and what the file
    /// gives, and in any case one's own things to read. `None`: nothing.
    pub fn capped(&self, right: &Right, newest: &str) -> Option<Scope> {
        let brought = newest.split(' ').filter_map(|r| r.rsplit_once(':')).find(|r| r.0 == right.action).and_then(|r| Scope::from_word(r.1));
        let own = action(&right.action).and_then(|a| a.in_bundle(Bundle::Read));
        let cap = [brought, self.from_file.get(&right.action).copied(), own].into_iter().flatten().max()?;
        Some(right.scope.min(cap))
    }
    /// Everything of a bundle that is not dangerous.
    pub fn holds_bundle(&self, bundle: Bundle) -> bool {
        ACTIONS.iter().filter(|a| !a.dangerous).all(|a| a.in_bundle(bundle).is_none_or(|s| self.allows(a.name, s)))
    }
    /// A person may ask for a dangerous act their roles have, through any
    /// program of the mapping: asking gives nothing.
    pub fn may_ask(&self, action: &str) -> bool {
        self.askable.contains(action)
    }
    /// Whether the token itself brings `koval-admin`, not only the file.
    pub fn admin_by_token(&self) -> bool {
        self.admin_by_token
    }
    /// The dangerous acts the person may ask for in the scope each needs, when
    /// a newer token of theirs brought only `newest` ([`Self::brought`]).
    pub fn asks(&self, newest: Option<&str>) -> BTreeMap<&'static str, Scope> {
        let of = |line: &str, name: &str| line.split(' ').filter_map(|r| r.rsplit_once(':')).find(|r| r.0 == name).and_then(|r| Scope::from_word(r.1));
        let scope = |name: &'static str| {
            let token = self.from_token.get(name).copied();
            let token = newest.map_or(token, |n| token.min(of(n, name)));
            token.max(self.from_file.get(name).copied())
        };
        self.askable.iter().filter_map(|name| scope(name).map(|s| (*name, s))).collect()
    }
    /// Nothing that can be read as a list of roles stood at `roles_at`: for the log.
    pub fn roles_missing(&self) -> bool {
        self.roles_missing
    }
}

/// Why a token is refused. The text names the place in the token, never its
/// content; the reason is the short English one that a client is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    text: Text,
    reason: &'static str,
}

impl Refused {
    pub fn reason(&self) -> &'static str {
        self.reason
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text.show(koval_lang::current()))
    }
}

impl std::error::Error for Refused {}

fn no<T>(why: Text) -> Result<T, Refused> {
    told("invalid token", why)
}

fn told<T>(reason: &'static str, text: Text) -> Result<T, Refused> {
    Err(Refused { text, reason })
}

/// Walks objects by literal names; a dot in a name is part of the name.
fn walk<'a>(claims: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(claims, |v, step| v.as_object()?.get(step))
}

/// One text at `path`: not empty, bounded, nothing that hides on a screen.
fn one_text<'a>(claims: &'a Value, path: &[String], limit: usize) -> Result<&'a str, Refused> {
    match walk(claims, path).and_then(Value::as_str) {
        Some(s) if !s.is_empty() && s.len() <= limit && !s.chars().any(unwanted) => Ok(s),
        _ => no(text!("the token has no usable text at {place}", place = shown(&path.join(" / ")))),
    }
}

/// Whether the provider says that a program stands behind the token and no
/// person. `client_id` says nothing: every access token of RFC 9068 has it.
fn signs_in_for_itself(claims: &Value, client: &str) -> bool {
    let text = |name: &str| claims.get(name).and_then(Value::as_str);
    // RFC 9068, 2.2: without a person `sub` is the program; Auth0 adds a word.
    let sub = text("sub").is_some_and(|s| s == client || s.strip_suffix("@clients") == Some(client));
    // Keycloak: the account of the program, and the marks of its client scope.
    let account = text("preferred_username").and_then(|n| n.strip_prefix("service-account-")).is_some_and(|n| n.eq_ignore_ascii_case(client));
    let marks = ["clientHost", "clientAddress"].iter().any(|n| claims.get(n).is_some());
    sub || account || marks || text("gty") == Some("client-credentials")
}

/// A list of texts, all of them, or nothing.
fn role_names<'a>(claims: &'a Value, path: &[String]) -> Option<Vec<&'a str>> {
    let list = walk(claims, path)?.as_array()?;
    if list.len() > MAX_TOKEN_ROLES {
        return None;
    }
    list.iter().map(Value::as_str).collect()
}

type Scoped = BTreeMap<String, (Scope, BTreeSet<Source>)>;

fn put(out: &mut Scoped, action: &str, scope: Scope, from: &Source) {
    let entry = out.entry(action.to_string()).or_insert_with(|| (scope, BTreeSet::new()));
    if scope > entry.0 {
        *entry = (scope, BTreeSet::new());
    }
    if scope == entry.0 {
        entry.1.insert(from.clone());
    }
}

/// How a request is limited: the ceiling of its program.
pub(super) struct Limit<'a> {
    pub ceiling: &'a BTreeSet<Bundle>,
    pub protected: bool,
}

impl RoleMap {
    fn give(&self, roles: Vec<Source>, action: &str, scope: Scope) -> bool {
        self.union(&roles, &PluginActions::new()).get(action).is_some_and(|(held, _)| *held >= scope)
    }

    /// Whether the line of this person or program in `people` or `services`
    /// gives the action. A service that is known by its client alone may be any.
    pub fn file_gives(&self, subject: &str, action: &str, scope: Scope) -> bool {
        let services = self.provider.services.iter().filter(|s| s.subject.as_deref().is_none_or(|own| own == subject));
        let roles = self.provider.people.get(subject).into_iter().flatten().map(|r| (r, By::People)).chain(services.flat_map(|s| s.roles.iter().map(|r| (r, By::Service))));
        self.give(roles.map(|(role, by)| Source { role: role.clone(), by }).collect(), action, scope)
    }

    /// Whether any role in a token can give the action.
    pub fn token_can_give(&self, action: &str, scope: Scope) -> bool {
        self.give(self.provider.map.values().flatten().map(|role| Source { role: role.clone(), by: By::People }).collect(), action, scope)
    }

    /// The union of the rights of the roles, without any ceiling.
    fn union(&self, roles: &[Source], plugins: &PluginActions) -> Scoped {
        let mut out = Scoped::new();
        for from in roles {
            if let Some(bundle) = Bundle::from_role(&from.role) {
                for a in ACTIONS {
                    if let Some(scope) = a.in_bundle(bundle) {
                        put(&mut out, a.name, scope, from);
                    }
                }
                // Build and admin inherit what read was granted.
                for (name, granted) in plugins {
                    if action(name).is_none() && granted.iter().any(|g| *g <= bundle) {
                        put(&mut out, name, Scope::Global, from);
                    }
                }
            }
            for allow in self.roles.get(&from.role).into_iter().flatten() {
                match allow {
                    Allow::Core(name, scope) => put(&mut out, name, *scope, from),
                    Allow::Plugin(name) if plugins.contains_key(name) => put(&mut out, name, Scope::Global, from),
                    Allow::Plugin(_) => {}
                }
            }
        }
        out
    }

    /// The rights of `roles` behind a ceiling; `limit` None: no program yet, so
    /// nothing is cut (for listing a line of the file).
    pub(super) fn rights_of(&self, roles: &[Source], kind: Kind, limit: Option<Limit>, plugins: &PluginActions) -> Vec<Right> {
        let mut out = Vec::new();
        for (name, (mut scope, from)) in self.union(roles, plugins) {
            let core = action(&name);
            if let Some(l) = &limit {
                // The ceiling koval-admin is no limit.
                if !l.ceiling.contains(&Bundle::Admin) {
                    let cap = match core {
                        Some(a) => l.ceiling.iter().filter_map(|b| a.in_bundle(*b)).max(),
                        None => plugins.get(&name).filter(|g| l.ceiling.iter().any(|b| g.iter().any(|g| g <= b))).map(|_| Scope::Global),
                    };
                    let Some(cap) = cap else { continue };
                    scope = scope.min(cap);
                }
                // Only a person at a protected place does a dangerous act.
                if core.is_some_and(|a| a.dangerous) && (kind == Kind::Service || !l.protected) {
                    continue;
                }
            }
            let needs_factor = kind == Kind::Person
                && match core {
                    Some(a) => a.in_bundle(Bundle::Build).is_none_or(|s| s < scope),
                    None => !plugins.get(&name).is_some_and(|g| g.iter().any(|g| *g <= Bundle::Build)),
                };
            out.push(Right { action: name, scope, from: from.into_iter().collect(), needs_factor });
        }
        out
    }

    /// Who the verified `claims` name and what they may do.
    ///
    /// `header_typ` is the `typ` of the token's header. `server_address` is the
    /// address root set for this server, which a service of an ID-token
    /// provider uses as audience; without it that way is closed.
    pub fn decide(&self, claims: &Value, header_typ: Option<&str>, server_address: Option<&str>, plugins: &PluginActions) -> Result<Decision, Refused> {
        let p = &self.provider;
        if !claims.is_object() {
            return no(text!("the token holds no claims"));
        }
        // Each kind has marks of its own (body: Keycloak; header: RFC 9068, 4).
        let (body, headers): (&str, &[&str]) = match p.token {
            TokenKind::Access => ("Bearer", &["JWT", "at+jwt", "application/at+jwt"]),
            TokenKind::Id => ("ID", &["JWT"]),
        };
        let other_kind = claims.get("typ").is_some_and(|t| !t.as_str().is_some_and(|t| t.eq_ignore_ascii_case(body)));
        // OpenID Connect Core 1.0, 3.1.3.6 and 3.3.2.11: only an ID token has these.
        let of_id_token = ["at_hash", "c_hash"].iter().any(|n| claims.get(n).is_some());
        match p.token {
            TokenKind::Access if other_kind || of_id_token => return told("not an access token", text!("not an access token")),
            TokenKind::Id if other_kind => return told("not an ID token", text!("not an ID token")),
            _ => {}
        }
        if header_typ.is_some_and(|t| !headers.iter().any(|h| t.eq_ignore_ascii_case(h))) {
            return no(text!("the header says the token is of another type"));
        }
        // The verifier has checked both; a mistake there must not be enough.
        if claims.get("iss").and_then(Value::as_str) != Some(p.issuer.as_str()) {
            return told("wrong issuer", text!("wrong issuer"));
        }
        if let Some(tenant) = &p.microsoft_tenant {
            if claims.get("tid").and_then(Value::as_str) != Some(tenant.as_str()) {
                return no(text!("the token is of another tenant"));
            }
        }
        let aud: Vec<&str> = match claims.get("aud") {
            Some(Value::String(s)) => vec![s],
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let subject = one_text(claims, &p.subject_at, MAX_SUBJECT)?;
        let azp = claims.get("azp");

        // The program, and whether it is a service.
        let (client, service): (&str, Option<&Service>) = match p.token {
            TokenKind::Access => {
                if !p.audience.as_deref().is_some_and(|a| aud.contains(&a)) {
                    return told("wrong audience", text!("wrong audience"));
                }
                let client = one_text(claims, &p.client_at, MAX_CLIENT).map_err(|r| {
                    let reason = if p.client_at == ["azp"] { "missing azp" } else { "missing client" };
                    Refused { reason, ..r }
                })?;
                let mine = |s: &&Service| s.client == client;
                let service = p.services.iter().filter(mine).find(|s| s.subject.as_deref().is_none_or(|x| x == subject));
                if service.is_none() && p.services.iter().any(|s| s.client == client) {
                    return told("client not allowed", text!("a person's token through the program of a service"));
                }
                (client, service)
            }
            TokenKind::Id => {
                // One audience, as one text.
                let [one] = aud.as_slice() else { return told("wrong audience", text!("wrong audience")) };
                if claims.get("aud").and_then(Value::as_array).is_some_and(|a| a.len() != 1) {
                    return told("wrong audience", text!("wrong audience"));
                }
                if p.clients.iter().any(|c| c.id == *one) {
                    if azp.is_some_and(|a| a.as_str() != Some(one)) {
                        return no(text!("\"azp\" names another program than the audience"));
                    }
                    (one, None)
                } else {
                    let azp = azp.and_then(Value::as_str);
                    let found = p.services.iter().find(|s| Some(subject) == s.subject.as_deref() && azp == Some(subject));
                    match found {
                        Some(s) if server_address == Some(one) => (s.client.as_str(), Some(s)),
                        _ => return told("wrong audience", text!("wrong audience")),
                    }
                }
            }
        };

        // Microsoft marks both kinds, and the mark must agree.
        if p.microsoft_tenant.is_some() {
            let idtyp = claims.get("idtyp").map(Value::as_str);
            let scp = claims.get("scp");
            let agrees = match service {
                Some(_) => idtyp == Some(Some("app")) && scp.is_none(),
                None => matches!(idtyp, None | Some(Some("user"))) && scp.and_then(Value::as_str).is_some_and(|s| !s.is_empty()),
            };
            if !agrees {
                return no(text!("the marks \"idtyp\" and \"scp\" do not fit a person or a service"));
            }
        }

        if service.is_none() && signs_in_for_itself(claims, client) {
            return told("client not allowed", text!("the program signed in for itself, without a person, and is not listed in \"services\""));
        }
        let (kind, ceiling, protected, name) = match service {
            Some(s) => (Kind::Service, &s.ceiling, false, s.client.as_str()),
            None => match p.clients.iter().find(|c| c.id == client) {
                Some(c) => (Kind::Person, &c.ceiling, c.protected, c.name.as_str()),
                None => return told("client not allowed", text!("the program named at {place} is not in the mapping", place = shown(&p.client_at.join(" / ")))),
            },
        };

        let token_roles = role_names(claims, &p.roles_at);
        let mut roles: Vec<Source> = Vec::new();
        for theirs in token_roles.iter().flatten().copied().collect::<BTreeSet<_>>() {
            for role in p.map.get(theirs).into_iter().flatten() {
                roles.push(Source { role: role.clone(), by: By::Map(theirs.to_string()) });
            }
        }
        match service {
            Some(s) => roles.extend(s.roles.iter().map(|r| Source { role: r.clone(), by: By::Service })),
            None => roles.extend(p.people.get(subject).into_iter().flatten().map(|r| Source { role: r.clone(), by: By::People })),
        }

        let part = |of_token: bool| -> BTreeMap<String, Scope> {
            let roles: Vec<Source> = roles.iter().filter(|r| matches!(r.by, By::Map(_)) == of_token).cloned().collect();
            self.union(&roles, plugins).into_iter().map(|(name, (scope, _))| (name, scope)).collect()
        };
        let (from_token, from_file) = (part(true), part(false));
        let askable = match kind {
            Kind::Service => BTreeSet::new(),
            Kind::Person => from_token.keys().chain(from_file.keys()).filter_map(|n| action(n)).filter(|a| a.dangerous).map(|a| a.name).collect(),
        };
        let rights = self.rights_of(&roles, kind, Some(Limit { ceiling, protected }), plugins);
        let koval_roles: BTreeSet<&str> = roles.iter().map(|s| s.role.as_str()).collect();
        Ok(Decision {
            issuer: p.issuer.clone(),
            subject: subject.to_string(),
            kind,
            client: name.to_string(),
            protected_place: protected,
            koval_roles: koval_roles.into_iter().map(String::from).collect(),
            rights,
            from_token,
            from_file,
            askable,
            admin_by_token: roles.iter().any(|r| matches!(r.by, By::Map(_)) && r.role == Bundle::Admin.role()),
            roles_missing: token_roles.is_none(),
        })
    }
}
