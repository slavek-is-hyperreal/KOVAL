//! The file itself: reading it strictly, checking it, and the mapping that
//! stands in when there is none.

use super::actions::{action, core_family, Bundle, Scope};
use super::json::{self, join, shown, unwanted, Node, Refusal, Value};
use koval_lang::{text, Text};
use std::collections::{BTreeMap, BTreeSet};

/// The largest file that is read.
pub const MAX_FILE: usize = 256 * 1024;
const MAX_ENTRIES: usize = 1000;
const MAX_TEXT: usize = 2048;
/// A person's number (Google: up to 255 characters).
pub(super) const MAX_SUBJECT: usize = 255;
const MAX_ROLE_NAME: usize = 64;

/// The actions that enabled plugins declare, each with the bundles it was
/// granted to when the plugin was authorized; none: only roles of the file's own
/// can give it.
pub type PluginActions = BTreeMap<String, Vec<Bundle>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Es384,
    /// Accepted only when the file says so for the provider: weaker.
    Rs256,
}

impl Algorithm {
    pub fn name(self) -> &'static str {
        match self {
            Algorithm::Es384 => "ES384",
            Algorithm::Rs256 => "RS256",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Access,
    Id,
}

/// A file that was read: every name once. Nothing about its meaning is known.
pub struct Unchecked {
    root: Node,
}

pub struct Checks<'a> {
    /// `KOVAL_OIDC_ISSUER`, where it is still set.
    pub env_issuer: Option<&'a str>,
    /// Takes a mapping that names no administrator. No server does.
    pub allow_no_admin: bool,
    pub plugins: &'a PluginActions,
}

/// Today's settings, from which the built-in mapping is made.
#[derive(Clone, Copy)]
pub struct Today<'a> {
    pub issuer: &'a str,
    pub audience: &'a str,
    pub role_client: &'a str,
    pub cli_client_id: &'a str,
    pub allowed_clients: &'a [&'a str],
    pub service_clients: &'a [&'a str],
}

/// One entry of a role: an action with its scope, or an action of a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Allow {
    Core(&'static str, Scope),
    Plugin(String),
}

#[derive(Debug, Clone)]
pub(super) struct Client {
    /// The name in the file, and what the token calls this program.
    pub name: String,
    pub id: String,
    pub ceiling: BTreeSet<Bundle>,
    pub protected: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Service {
    pub client: String,
    /// None only in the built-in mapping: today a service is known by its client alone.
    pub subject: Option<String>,
    pub ceiling: BTreeSet<Bundle>,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Provider {
    pub issuer: String,
    pub audience: Option<String>,
    pub algorithm: Algorithm,
    pub token: TokenKind,
    pub roles_at: Vec<String>,
    pub client_at: Vec<String>,
    pub subject_at: Vec<String>,
    /// Role of the provider -> KOVAL roles.
    pub map: BTreeMap<String, Vec<String>>,
    /// Subject -> KOVAL roles.
    pub people: BTreeMap<String, Vec<String>>,
    pub clients: Vec<Client>,
    pub services: Vec<Service>,
    pub microsoft_tenant: Option<String>,
}

/// A checked mapping: from a good file, or the built-in one.
#[derive(Debug, Clone)]
pub struct RoleMap {
    /// The roles of the file's own `roles`; the three built-in ones are in [`super::ACTIONS`].
    pub(super) roles: BTreeMap<String, Vec<Allow>>,
    pub(super) provider: Provider,
    warnings: Vec<Text>,
}

impl RoleMap {
    pub fn issuer(&self) -> &str {
        &self.provider.issuer
    }
    /// None for ID tokens: there the audience is one of the clients.
    pub fn audience(&self) -> Option<&str> {
        self.provider.audience.as_deref()
    }
    pub fn algorithm(&self) -> Algorithm {
        self.provider.algorithm
    }
    pub fn token_kind(&self) -> TokenKind {
        self.provider.token
    }
    /// What the provider calls `koval`, for `GET /auth/config`.
    pub fn cli_client(&self) -> Option<&str> {
        self.provider.clients.iter().find(|c| c.name == "koval-cli").map(|c| c.id.as_str())
    }
    /// Whether anybody can get a role from the token itself.
    pub fn reads_roles(&self) -> bool {
        !self.provider.map.is_empty()
    }
    /// Whether a role in a token can give `koval-admin`.
    pub fn gives_admin_by_token(&self) -> bool {
        self.provider.map.values().any(|roles| roles.iter().any(|r| r == Bundle::Admin.role()))
    }
    /// Whether the line of this person in `people` gives `koval-admin`.
    pub fn is_admin_by_file(&self, subject: &str) -> bool {
        self.provider.people.get(subject).is_some_and(|roles| roles.iter().any(|r| r == Bundle::Admin.role()))
    }
    /// Whether a service has to name this server's own address as audience.
    pub fn services_need_address(&self) -> bool {
        self.provider.token == TokenKind::Id && !self.provider.services.is_empty()
    }
    /// Where a person's number stands in the token. Another place, other persons.
    pub fn subject_at(&self) -> &[String] {
        &self.provider.subject_at
    }
    pub fn warnings(&self) -> &[Text] {
        &self.warnings
    }

    /// The mapping without a file: today's three names with today's effect for
    /// `koval-cli` and `koval-panel`, the two protected places. Every other
    /// client of today's list gets the build ceiling.
    pub fn built_in(today: &Today) -> RoleMap {
        let mut clients: Vec<Client> = Vec::new();
        for &id in today.allowed_clients {
            if clients.iter().any(|c| c.id == id) {
                continue;
            }
            let name = match id {
                _ if id == today.cli_client_id => "koval-cli",
                // Another program has the CLI's usual name: it is not the CLI.
                "koval-cli" => "koval-cli (other)",
                _ => id,
            };
            let ours = (name == "koval-cli" || name == "koval-panel") && !today.service_clients.contains(&id);
            clients.push(Client {
                name: name.into(),
                id: id.into(),
                ceiling: BTreeSet::from([if ours { Bundle::Admin } else { Bundle::Build }]),
                protected: ours,
            });
        }
        let services = today
            .service_clients
            .iter()
            .map(|&c| Service { client: c.into(), subject: None, ceiling: BTreeSet::from([Bundle::Build]), roles: Vec::new() })
            .collect();
        clients.retain(|c| !today.service_clients.contains(&c.id.as_str()));
        RoleMap {
            roles: BTreeMap::new(),
            provider: Provider {
                issuer: today.issuer.into(),
                audience: Some(today.audience.into()),
                algorithm: Algorithm::Es384,
                token: TokenKind::Access,
                roles_at: vec!["resource_access".into(), today.role_client.into(), "roles".into()],
                client_at: vec!["azp".into()],
                subject_at: vec!["sub".into()],
                map: Bundle::ALL.iter().map(|b| (b.role().to_string(), vec![b.role().to_string()])).collect(),
                people: BTreeMap::new(),
                clients,
                services,
                microsoft_tenant: None,
            },
            warnings: Vec::new(),
        }
    }
}

/// Reads a file: its size, that it is JSON and that no name stands twice.
pub fn read(bytes: &[u8]) -> Result<Unchecked, Refusal> {
    if bytes.len() > MAX_FILE {
        return Err(Refusal::new(1, "", text!("the file is larger than {limit} bytes", limit = MAX_FILE)));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Refusal::new(1, "", text!("the file is not UTF-8")))?;
    Ok(Unchecked { root: json::parse(text)? })
}

/// A value of the file with the way to it, for messages.
#[derive(Clone)]
struct At<'a> {
    node: &'a Node,
    path: String,
}

impl<'a> At<'a> {
    fn no<T>(&self, why: Text) -> Result<T, Refusal> {
        Err(Refusal::new(self.node.line, self.path.clone(), why))
    }

    /// The fields of an object that knows exactly the names in `known`.
    fn object(&self, known: &[&str]) -> Result<Fields<'a>, Refusal> {
        let fields = self.entries()?;
        for (name, v) in &fields {
            if !known.contains(&name.as_str()) {
                return v.no(text!("unknown field"));
            }
        }
        Ok(Fields { at: self.clone(), fields })
    }

    /// The fields of an object whose names are free.
    fn entries(&self) -> Result<Vec<(&'a String, At<'a>)>, Refusal> {
        let Value::Object(fields) = &self.node.value else { return self.no(text!("an object is needed here")) };
        if fields.len() > MAX_ENTRIES {
            return self.no(text!("too many entries"));
        }
        Ok(fields.iter().map(|(n, v)| (n, At { node: v, path: join(&self.path, n) })).collect())
    }

    fn list(&self) -> Result<Vec<At<'a>>, Refusal> {
        let Value::List(list) = &self.node.value else { return self.no(text!("a list is needed here")) };
        if list.len() > MAX_ENTRIES {
            return self.no(text!("too many entries"));
        }
        Ok(list.iter().enumerate().map(|(i, v)| At { node: v, path: format!("{}[{i}]", self.path) }).collect())
    }

    /// A text that is not empty and safe to show.
    fn string(&self) -> Result<&'a str, Refusal> {
        let Value::Text(s) = &self.node.value else { return self.no(text!("a text is needed here")) };
        self.safe(s, MAX_TEXT)?;
        Ok(s)
    }

    /// A text that is compared letter by letter: a blank at an end is a slip
    /// that nobody sees.
    fn exact(&self) -> Result<&'a str, Refusal> {
        let s = self.string()?;
        self.no_blank_ends(s)?;
        Ok(s)
    }

    fn no_blank_ends(&self, s: &str) -> Result<(), Refusal> {
        if s.trim() != s {
            return self.no(text!("a blank at the beginning or the end"));
        }
        Ok(())
    }

    fn safe(&self, s: &str, limit: usize) -> Result<(), Refusal> {
        if s.is_empty() {
            return self.no(text!("the text is empty"));
        }
        if s.len() > limit {
            return self.no(text!("the text is too long"));
        }
        if s.chars().any(unwanted) {
            return self.no(text!("control or direction characters are not allowed"));
        }
        Ok(())
    }

    fn boolean(&self) -> Result<bool, Refusal> {
        match self.node.value {
            Value::Bool(b) => Ok(b),
            _ => self.no(text!("true or false is needed here")),
        }
    }
}

struct Fields<'a> {
    at: At<'a>,
    fields: Vec<(&'a String, At<'a>)>,
}

impl<'a> Fields<'a> {
    fn get(&self, name: &str) -> Option<At<'a>> {
        self.fields.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
    }

    fn need(&self, name: &str) -> Result<At<'a>, Refusal> {
        match self.get(name) {
            Some(v) => Ok(v),
            None => Err(Refusal::new(self.at.node.line, join(&self.at.path, name), text!("the field is missing"))),
        }
    }
}

/// `roles_at`, `client_at`, `subject_at`: 1 to 5 names, one per step.
fn steps(f: &Fields, name: &str, without: &[&str]) -> Result<Vec<String>, Refusal> {
    let Some(at) = f.get(name) else { return Ok(without.iter().map(|s| s.to_string()).collect()) };
    let list = at.list()?;
    if !(1..=5).contains(&list.len()) {
        return at.no(text!("a list of 1 to 5 names is needed, one name per step"));
    }
    list.iter().map(|x| x.exact().map(String::from)).collect()
}

/// A list of KOVAL roles: not empty, each known and once.
fn role_list(at: &At, own: &BTreeMap<String, Vec<Allow>>) -> Result<Vec<String>, Refusal> {
    let list = at.list()?;
    if list.is_empty() {
        return at.no(text!("the list of roles is empty"));
    }
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let name = item.string()?;
        if Bundle::from_role(name).is_none() && !own.contains_key(name) {
            return Err(Refusal::new(item.node.line, at.path.clone(), text!("unknown KOVAL role {name}", name = shown(name))));
        }
        if out.iter().any(|r| r == name) {
            return Err(Refusal::new(item.node.line, at.path.clone(), text!("the role {name} stands twice", name = shown(name))));
        }
        out.push(name.to_string());
    }
    Ok(out)
}

fn ceiling(f: &Fields) -> Result<BTreeSet<Bundle>, Refusal> {
    let Some(at) = f.get("ceiling") else { return Ok(BTreeSet::from([Bundle::Build])) };
    let mut out = BTreeSet::new();
    for item in at.list()? {
        let name = item.string()?;
        let Some(b) = Bundle::from_role(name) else { return item.no(text!("a ceiling names only koval-read, koval-build and koval-admin")) };
        if !out.insert(b) {
            return item.no(text!("the role {name} stands twice", name = shown(name)));
        }
    }
    if out.is_empty() {
        return at.no(text!("the list of roles is empty"));
    }
    if out.contains(&Bundle::Admin) && out.len() > 1 {
        return at.no(text!("koval-admin means no limit and stands alone"));
    }
    Ok(out)
}

/// One line of the `allow` of a role: `job.read:all`, `audit.read`.
fn allow(at: &At, plugins: &PluginActions, warnings: &mut Vec<Text>) -> Result<Allow, Refusal> {
    let written = at.string()?;
    let (name, scope) = match written.split_once(':') {
        Some((n, s)) => (n, Some(s)),
        None => (written, None),
    };
    if let Some(a) = action(name) {
        let found = match scope {
            // Without a suffix only where there is one scope to mean.
            None if a.scopes.len() == 1 => Some(a.scopes[0]),
            None => None,
            Some(s) => a.scopes.iter().copied().find(|x| x.word() == s && *x != Scope::Global),
        };
        let Some(scope) = found else { return at.no(text!("{action}: this action does not have that scope; write :own or :all where it has both", action = shown(written))) };
        return Ok(Allow::Core(a.name, scope));
    }
    let part = |p: &str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_');
    if scope.is_some() || core_family(name) || !name.contains('.') || !name.split('.').all(part) {
        return at.no(text!("unknown action {action}", action = shown(written)));
    }
    if !plugins.contains_key(name) {
        let (line, action) = (at.node.line, shown(name));
        warnings.push(text!("line {line}: {action} is no action of KOVAL itself. It counts only while a plugin that has it is enabled", line, action));
    }
    Ok(Allow::Plugin(name.to_string()))
}

fn own_roles(at: At, plugins: &PluginActions, warnings: &mut Vec<Text>) -> Result<BTreeMap<String, Vec<Allow>>, Refusal> {
    let mut out = BTreeMap::new();
    for (name, role) in at.entries()? {
        if Bundle::from_role(name).is_some() {
            return role.no(text!("a built-in role cannot be defined again"));
        }
        let good = name.len() <= MAX_ROLE_NAME && !name.is_empty() && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
        if !good {
            return role.no(text!("the name of a role is made of a-z, 0-9 and -"));
        }
        let f = role.object(&["description", "allow"])?;
        if let Some(d) = f.get("description") {
            d.string()?;
        }
        let mut list: Vec<Allow> = Vec::new();
        for item in f.need("allow")?.list()? {
            let a = allow(&item, plugins, warnings)?;
            let twice = list.iter().any(|x| match (x, &a) {
                (Allow::Core(n, _), Allow::Core(m, _)) => n == m,
                _ => *x == a,
            });
            if twice {
                return item.no(text!("{action} stands twice", action = shown(item.string()?)));
            }
            list.push(a);
        }
        out.insert(name.clone(), list);
    }
    Ok(out)
}

/// `Some(tenant)` for Microsoft, `None` for others. A Microsoft host in any
/// other form is refused: it would pass as an ordinary provider and skip the
/// checks of tenant, `oid` and the service marks.
fn microsoft(at: &At, issuer: &str) -> Result<Option<String>, Refusal> {
    let host = issuer.split_once("://").map_or("", |x| x.1).split(['/', ':']).next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    let theirs = ["microsoftonline.com", "microsoftonline.us", "windows.net", "microsoft.com", "microsoftonline.cn", "chinacloudapi.cn", "ciamlogin.com", "b2clogin.com"];
    if !theirs.iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))) {
        return Ok(None);
    }
    let guid = |s: &str| {
        s.len() == 36 && s.bytes().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(&c) })
    };
    let tenant = issuer.strip_prefix("https://login.microsoftonline.com/").and_then(|r| r.strip_suffix("/v2.0"));
    match tenant {
        Some(t) if guid(t) && t != "9188040d-6c67-4c5b-b112-36a304b66dad" => Ok(Some(t.to_string())),
        _ => at.no(text!("Microsoft's issuer is only https://login.microsoftonline.com/TENANT-GUID/v2.0 of your own tenant")),
    }
}

/// Claims that a person or an administrator changes, or that go to somebody
/// else one day: a row of `people` and everything a person owns would go along.
const CHANGEABLE: &[&str] = &[
    "email", "mail", "preferred_username", "username", "user_name", "login", "upn", "unique_name", "name", "nickname", "given_name", "family_name",
    "phone_number", "verified_primary_email", "verified_secondary_email", "samaccountname", "onprem_sam_account_name",
];

/// OpenID Connect Core 1.0, 5.7: only `sub` with the issuer is sure to be one
/// person for ever. For another claim the file has to say so.
fn subject_is_permanent(f: &Fields, subject_at: &[String], microsoft: bool) -> Result<(), Refusal> {
    let said = f.get("subject_never_reused");
    if microsoft || subject_at == ["sub"] {
        return match said {
            Some(s) => s.no(text!("this field stands only beside a \"subject_at\" other than the provider's own number")),
            None => Ok(()),
        };
    }
    let name = subject_at.last().map(String::as_str).unwrap_or_default();
    let at = f.need("subject_at")?;
    if CHANGEABLE.contains(&name.to_ascii_lowercase().as_str()) {
        return at.no(text!("{name} can change or get another owner, and whoever has it then would be this person here; leave \"subject_at\" out and use \"sub\"", name = shown(name)));
    }
    match said {
        Some(s) if s.boolean()? => Ok(()),
        _ => Err(Refusal::new(at.node.line, join(&f.at.path, "subject_never_reused"), text!("only \"sub\" is sure to be one person for ever. If your provider promises the same for {name}, write \"subject_never_reused\": true", name = shown(name)))),
    }
}

fn provider(at: At, own: &BTreeMap<String, Vec<Allow>>, checks: &Checks) -> Result<Provider, Refusal> {
    let f = at.object(&["issuer", "audience", "sign_in_algs", "token", "roles_at", "client_at", "subject_at", "subject_never_reused", "map", "people", "clients", "services"])?;

    let issuer_at = f.need("issuer")?;
    let issuer = issuer_at.string()?;
    if !schema::issuer_url_is_acceptable(issuer) {
        return issuer_at.no(text!("the issuer must be https (plain http only for loopback)"));
    }
    // The setting loses its last slash today, the file is taken as written.
    let env = checks.env_issuer.map(str::trim).filter(|e| !e.is_empty());
    if env.is_some_and(|e| e != issuer && e.trim_end_matches('/') != issuer) {
        return issuer_at.no(text!("KOVAL_OIDC_ISSUER names another issuer; remove the setting or make them equal"));
    }
    let microsoft_tenant = microsoft(&issuer_at, issuer)?;

    let token = match f.get("token") {
        None => TokenKind::Access,
        Some(t) => match t.string()? {
            "access" => TokenKind::Access,
            "id" if microsoft_tenant.is_some() => return t.no(text!("Microsoft's API tokens are access tokens: leave \"token\" out")),
            "id" => TokenKind::Id,
            _ => return t.no(text!("the token is \"access\" or \"id\"")),
        },
    };
    if token == TokenKind::Id {
        for name in ["audience", "client_at"] {
            if let Some(x) = f.get(name) {
                return x.no(text!("with \"token\": \"id\" this field cannot stand: the audience is the client"));
            }
        }
    }
    let audience = match token {
        TokenKind::Access => Some(f.need("audience")?.exact()?.to_string()),
        TokenKind::Id => None,
    };

    let algorithm = match f.get("sign_in_algs") {
        None => Algorithm::Es384,
        Some(a) => {
            let only = || text!("one of ES384 and RS256, one per provider");
            let list = a.list()?;
            let [one] = list.as_slice() else { return a.no(only()) };
            match &one.node.value {
                Value::Text(s) if s == "ES384" => Algorithm::Es384,
                Value::Text(s) if s == "RS256" => Algorithm::Rs256,
                _ => return Err(Refusal::new(one.node.line, a.path.clone(), only())),
            }
        }
    };

    let roles_at = steps(&f, "roles_at", &["resource_access", "koval-api", "roles"])?;
    let client_at = steps(&f, "client_at", &["azp"])?;
    let subject_at = steps(&f, "subject_at", &["sub"])?;
    if microsoft_tenant.is_some() && subject_at != ["oid"] {
        let at = f.get("subject_at").unwrap_or(issuer_at);
        return Err(Refusal::new(at.node.line, join(&f.at.path, "subject_at"), text!("at Microsoft \"subject_at\": [\"oid\"] is required")));
    }

    subject_is_permanent(&f, &subject_at, microsoft_tenant.is_some())?;

    let mut map = BTreeMap::new();
    for item in f.get("map").map(|m| m.list()).transpose()?.unwrap_or_default() {
        let e = item.object(&["provider_role", "koval_roles"])?;
        let role_at = e.need("provider_role")?;
        let roles = role_list(&e.need("koval_roles")?, own)?;
        if map.insert(role_at.exact()?.to_string(), roles).is_some() {
            return role_at.no(text!("this role of the provider has a line already"));
        }
    }

    let mut people = BTreeMap::new();
    for item in f.get("people").map(|m| m.list()).transpose()?.unwrap_or_default() {
        let e = item.object(&["subject", "koval_roles", "note"])?;
        let subject_at = e.need("subject")?;
        let subject = subject_at.exact()?;
        subject_at.safe(subject, MAX_SUBJECT)?;
        let roles = role_list(&e.need("koval_roles")?, own)?;
        if let Some(n) = e.get("note") {
            n.string()?;
        }
        if people.insert(subject.to_string(), roles).is_some() {
            return item.no(text!("this person has an entry already"));
        }
    }

    // What the token calls each program: every such name once.
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut clients = Vec::new();
    for (name, c) in f.need("clients")?.entries()? {
        c.safe(name, MAX_TEXT)?;
        c.no_blank_ends(name)?;
        let e = c.object(&["id", "ceiling", "protected_place"])?;
        let ours = name == "koval-cli" || name == "koval-panel";
        let id = match e.get("id") {
            Some(id) if !ours => return id.no(text!("only koval-cli and koval-panel may have another name at the provider")),
            Some(id) => id.exact()?.to_string(),
            None => name.clone(),
        };
        let ceiling = ceiling(&e)?;
        let protected = e.get("protected_place").map(|p| p.boolean()).transpose()?.unwrap_or(false);
        if !ours && (protected || ceiling.contains(&Bundle::Admin)) {
            return c.no(text!("a protected place and a ceiling above koval-build are only for koval-cli and koval-panel (not in this version)"));
        }
        if !ids.insert(id.clone()) {
            return c.no(text!("two programs have the name {name} at the provider", name = shown(&id)));
        }
        names.insert(name.clone());
        clients.push(Client { name: name.clone(), id, ceiling, protected });
    }

    let mut services: Vec<Service> = Vec::new();
    for item in f.get("services").map(|m| m.list()).transpose()?.unwrap_or_default() {
        let e = item.object(&["client", "subject", "ceiling", "koval_roles"])?;
        let client_at = e.need("client")?;
        let client = client_at.exact()?;
        let who = e.need("subject")?;
        let subject = who.exact()?;
        who.safe(subject, MAX_SUBJECT)?;
        if ids.contains(client) || names.contains(client) || client == "koval-cli" || client == "koval-panel" {
            return client_at.no(text!("{name} is a program of people and cannot be a service", name = shown(client)));
        }
        if services.iter().any(|s| s.client == client && s.subject.as_deref() == Some(subject)) {
            return item.no(text!("this service has an entry already"));
        }
        if people.contains_key(subject) {
            return who.no(text!("{name} stands in \"people\" and in \"services\"", name = shown(subject)));
        }
        let roles = e.get("koval_roles").map(|r| role_list(&r, own)).transpose()?.unwrap_or_default();
        services.push(Service { client: client.to_string(), subject: Some(subject.to_string()), ceiling: ceiling(&e)?, roles });
    }

    if let Some(a) = &audience {
        if ids.contains(a) || names.contains(a) || services.iter().any(|s| s.client == *a) {
            let at = f.need("audience")?;
            return at.no(text!("the audience is the name of a program: an ID token made for it would pass"));
        }
    }

    Ok(Provider { issuer: issuer.to_string(), audience, algorithm, token, roles_at, client_at, subject_at, map, people, clients, services, microsoft_tenant })
}

impl Unchecked {
    /// The meaning of the file. Never a default instead of what is wrong.
    pub fn check(&self, checks: &Checks) -> Result<RoleMap, Refusal> {
        let root = At { node: &self.root, path: String::new() };
        let f = root.object(&["schema", "roles", "providers"])?;
        let schema = f.need("schema")?;
        if !matches!(&schema.node.value, Value::Number(n) if n == "1") {
            return schema.no(text!("this version reads \"schema\": 1"));
        }
        let mut warnings = Vec::new();
        let roles = f.get("roles").map(|r| own_roles(r, checks.plugins, &mut warnings)).transpose()?.unwrap_or_default();

        let providers_at = f.need("providers")?;
        let mut found: Vec<Provider> = Vec::new();
        for (i, p) in providers_at.list()?.into_iter().enumerate() {
            let checked = provider(p.clone(), &roles, checks);
            if found.iter().any(|x| checked.as_ref().is_ok_and(|c| c.issuer == x.issuer)) {
                return Err(Refusal::new(p.node.line, join(&p.path, "issuer"), text!("the same issuer stands twice")));
            }
            if i > 0 {
                return p.no(text!("several providers: not in this version"));
            }
            found.push(checked?);
        }
        let Some(provider) = found.pop() else { return providers_at.no(text!("no provider is listed")) };

        let admin = Bundle::Admin.role();
        // Google puts no roles into its tokens.
        let read_from_token = provider.issuer != "https://accounts.google.com";
        let leads = provider.map.values().filter(|_| read_from_token).chain(provider.people.values()).any(|r| r.iter().any(|x| x == admin));
        if !leads && !checks.allow_no_admin {
            return providers_at.no(text!("nobody could administer the server: no line of \"map\" or \"people\" gives koval-admin. Add your own number to \"people\" with \"koval_roles\": [\"koval-admin\"], or the role of your administrators to \"map\" (docs/roles.md)"));
        }
        if !provider.clients.iter().any(|c| c.ceiling.contains(&Bundle::Admin)) && !checks.allow_no_admin {
            return providers_at.no(text!("nobody could administer the server: in \"clients\" neither koval-cli nor koval-panel has \"ceiling\": [\"koval-admin\"], and without a ceiling a program may only build"));
        }
        if !provider.clients.iter().any(|c| c.protected) {
            warnings.push(text!("no program in \"clients\" has \"protected_place\": true: nobody can do a dangerous act, such as unblocking an account"));
        }
        if provider.microsoft_tenant.is_none() && provider.subject_at != ["sub"] {
            warnings.push(text!("people are known by {place} instead of \"sub\", because the file says it is never given to another person; if it is, that person gets the roles and the jobs", place = shown(&provider.subject_at.join(" / "))));
        }
        for s in provider.services.iter().filter(|s| s.roles.is_empty() && (provider.map.is_empty() || !read_from_token)) {
            warnings.push(text!("the service {name} has no \"koval_roles\" and its token brings none: it may do nothing", name = shown(&s.client)));
        }
        if provider.algorithm == Algorithm::Rs256 {
            warnings.push(text!("sign-in tokens are signed with RS256: a weaker signature than ES384"));
        }
        if !provider.clients.iter().any(|c| c.name == "koval-cli") {
            warnings.push(text!("koval-cli is not in \"clients\": nobody can sign in with koval login"));
        }
        Ok(RoleMap { roles, provider, warnings })
    }
}
