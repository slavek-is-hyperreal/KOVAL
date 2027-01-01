//! Sessions of the panel: one OxiTerm session, one login, one screen.
//!
//! Rules (docs/auth-keycloak.md, "Panel"): tokens live only here, keyed by the
//! session id, and never enter a state patch. An unknown session is logged
//! out; there is no fallback to another session.

mod access;
mod account;
mod acts;
mod allowed;
pub mod approve;
mod asking;
mod computers;
pub mod guard;
pub mod page;
mod notices;
mod plugins;
mod report;
mod root;
mod server;

use crate::api::{Koval, Oxiterm};
use crate::view::{self, patch, LogTail, Patch};
use koval_client::oidc::{self, DeviceAuthorization, DevicePoll, OidcSettings, StoredSession};
use koval_client::client::Signer;
use koval_client::{ErrorCode, JobStatusView, KovalError};
use schema::{AuthConfigResponse, JobSummary};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;

const LIST_EVERY: Duration = Duration::from_secs(10);
const STATUS_EVERY: Duration = Duration::from_secs(3);
const LOG_PUSH_EVERY: Duration = Duration::from_millis(300);
/// Without the stream endpoint (a server before it): the whole log again.
const LOG_POLL_EVERY: Duration = Duration::from_secs(6);
/// A session without a key press or click is logged out after this time.
const IDLE_LOGOUT: Duration = Duration::from_secs(8 * 3600);
/// The same for somebody who has no role here: they can only ask for one.
const OUTSIDE_LOGOUT: Duration = Duration::from_secs(30 * 60);
const MAX_SESSIONS: usize = 256;
/// Anybody can open the page with a number, so few are kept, and not for long:
/// an act waits 20 minutes at most.
const MAX_LINKS: usize = 1000;
const LINK_FOR: Duration = Duration::from_secs(20 * 60);

pub struct Config {
    pub client_id: String,
    pub client_secret: Option<String>,
    /// The only identity provider the panel talks to. `None`: the one that
    /// KOVAL names, which is possible only without a client secret.
    pub issuer: Option<String>,
}

impl Config {
    /// `issuer` is `KOVAL_OIDC_ISSUER`; empty means that it is not set.
    pub fn new(client_id: &str, client_secret: Option<String>, issuer: &str) -> Result<Self, String> {
        let issuer = match issuer.trim() {
            "" if client_secret.is_some() => return Err("set KOVAL_OIDC_ISSUER to the address of the identity provider: with a client secret the panel signs in only there (docs/panel.md)".into()),
            "" => None,
            i => Some(koval_client::issuer::validate_issuer(i, "KOVAL_OIDC_ISSUER").map_err(|e| e.to_string())?),
        };
        Ok(Config { client_id: client_id.into(), client_secret, issuer })
    }
}

pub struct Panel {
    pub cfg: Config,
    pub koval: Koval,
    pub oxiterm: Oxiterm,
    /// What proves to KOVAL that a request comes from this panel.
    key: Option<Arc<dyn approve::PanelKey>>,
    sessions: Mutex<HashMap<u64, Arc<Session>>>,
    /// The number of an act in the address that a session was opened with,
    /// before anybody has signed in there.
    links: Mutex<HashMap<u64, (String, Instant)>>,
}

enum Login {
    Out,
    /// Signed in at the identity provider.
    Account(OidcSettings, StoredSession),
}

/// Stops the task it holds when replaced or dropped.
#[derive(Default)]
struct Task(Option<JoinHandle<()>>);
impl Drop for Task {
    fn drop(&mut self) {
        if let Some(t) = &self.0 {
            t.abort();
        }
    }
}

/// Who is behind a request. KOVAL closes the administrator's part after 15
/// minutes without use, and each request signed with its key is a use.
#[derive(Clone, Copy, PartialEq)]
enum By {
    /// The panel asks again and again: never with the key of the part.
    Itself,
    /// A person pressed something about acts and factors: the part, else the
    /// panel's own key, which is a place.
    Person,
    /// The same under `/admin`, where the panel's own key opens nothing.
    Administrator,
}

struct Inner {
    last_event: Instant,
    login: Login,
    login_url: String,
    jobs: Vec<JobSummary>,
    /// The build on screen; `None` is the list.
    open: Option<JobSummary>,
    /// Its last status, for its words in the other language.
    facts: Option<(String, JobStatusView)>,
    /// Counts the user's actions: a late answer must not change a screen they have left.
    nav: u64,
    account: account::State,
    guard: guard::State,
    /// Signed in at the provider, and KOVAL has not let them in: only
    /// [`asking`] answers. It ends when `/whoami` has answered, never before.
    outside: bool,
    asking: asking::State,
    access: access::State,
    allowed: allowed::State,
    /// Who is signed in, for the screens that name them.
    who: String,
    /// The roles of this person have a dangerous act.
    asks: bool,
    /// What stands on the screen, as the page knows it.
    screen: String,
    acts: acts::State,
    approve: approve::State,
    root: root::State,
    notices: notices::State,
    plugins: plugins::State,
    computers: computers::State,
    report: report::State,
    /// Follows the login, then the screen. Only one of them exists at a time.
    task: Task,
}

struct Session {
    id: u64,
    inner: Arc<Mutex<Inner>>,
    /// Serialises token refreshes: a provider may take each refresh token
    /// only once, so two refreshes with the same one would end the login.
    refresh: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Deserialize)]
pub struct Event {
    pub action: String,
    #[serde(default)]
    pub state: HashMap<String, String>,
    pub session_id: u64,
}

type Res<T> = Result<T, KovalError>;

pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Runs a blocking call of koval-client's login code.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|_| Err(KovalError::new(ErrorCode::Infra, "internal error")))
}

/// Ends a login at the provider; a failure is only logged.
async fn revoke(set: OidcSettings, sess: StoredSession) {
    if let Err(e) = blocking(move || oidc::revoke_session(&oidc::http_client()?, &set, &sess)).await {
        log!("koval-panel: {e}");
    }
}

fn error_patch(e: &KovalError) -> Patch {
    let text = match e.code {
        ErrorCode::RateLimited => "Too many requests; the panel tries again in a moment.".to_string(),
        _ => view::clean(&format!("{} ({})", e.message, e.code.code()), 200),
    };
    patch! { "error" => text }
}

/// The login screen; also clears everything the user could see before.
pub(crate) fn logged_out(error: &str) -> Patch {
    let mut p = view::cleared();
    p.extend(account::empty());
    p.extend(view::builds(&[], 0, koval_client::lang::Lang::ENGLISH));
    p.extend(LogTail::default().patch());
    p.extend(patch! {
        "authed" => false, "screen" => "", "stage" => "", "title" => "hardware-aware builds", "who" => "",
        "user_code" => "", "login_url" => "", "d_proj" => "", "d_ref" => "", "d_info" => "", "d_recipe" => "", "d_st" => "", "d_title" => "", "d_error" => "",
        "att" => Vec::<String>::new(), "att_s" => Vec::<String>::new(), "att_note" => "", "serves" => false,
        "cancel" => "", "error" => error, "d_guard" => "", "d_guard_bad" => "",
    });
    p.extend(guard::empty());
    p
}

impl Panel {
    pub fn with_key(cfg: Config, koval: Koval, oxiterm: Oxiterm, key: Option<Arc<dyn approve::PanelKey>>) -> Arc<Self> {
        Arc::new(Panel { cfg, koval, oxiterm, key, sessions: Mutex::default(), links: Mutex::default() })
    }

    fn get(&self, id: u64) -> Option<Arc<Session>> {
        self.sessions.lock().unwrap().get(&id).cloned()
    }

    /// Forgets the session and its tokens.
    fn drop_session(&self, id: u64) -> Option<Arc<Session>> {
        self.sessions.lock().unwrap().remove(&id)
    }

    fn new_session(&self, id: u64) -> Option<Arc<Session>> {
        let mut all = self.sessions.lock().unwrap();
        if all.len() >= MAX_SESSIONS && !all.contains_key(&id) {
            return None;
        }
        let inner = Inner { last_event: Instant::now(), login: Login::Out, login_url: String::new(), jobs: vec![], open: None, facts: None, nav: 0, account: Default::default(), guard: Default::default(), outside: false, asking: Default::default(), access: Default::default(), allowed: Default::default(), who: String::new(), asks: false, screen: String::new(), acts: Default::default(), approve: Default::default(), root: Default::default(), notices: Default::default(), plugins: Default::default(), computers: Default::default(), report: Default::default(), task: Task::default() };
        let s = Arc::new(Session { id, inner: Arc::new(Mutex::new(inner)), refresh: Default::default() });
        all.insert(id, s.clone());
        Some(s)
    }

    /// The key that signs a request of this session (docs/api.md, "The panel's
    /// own key"). `None` for a panel without a key, or whose key nobody has
    /// entered at the server: it asks only what every program may ask.
    fn signer(&self, s: &Session, by: By) -> Option<Arc<dyn Signer>> {
        let mut i = s.inner.lock().unwrap();
        let server = i.approve.server.clone()?;
        let own = || self.key.as_ref().map(|k| k.signer(&server));
        match by {
            By::Itself => own(),
            By::Person => i.approve.use_part(&server).or_else(own),
            By::Administrator => i.approve.use_part(&server),
        }
    }

    /// Whether KOVAL tells this session what waits, as far as is known here.
    fn placed(&self, s: &Session) -> bool {
        self.key.is_some() && s.inner.lock().unwrap().approve.server.is_some()
    }

    /// The number of an act from the address of the page. It is kept until
    /// somebody has signed in, and starts nothing.
    fn linked(&self, session: u64, number: &str) {
        if !acts::is_number(number) {
            return;
        }
        let mut all = self.links.lock().unwrap();
        all.retain(|_, (_, at)| at.elapsed() < LINK_FOR);
        if all.len() < MAX_LINKS {
            all.insert(session, (number.to_string(), Instant::now()));
        }
    }

    /// Answers one click. `None`: nothing to change on the screen.
    pub async fn event(self: &Arc<Self>, ev: Event) -> Option<Patch> {
        let session = ev.session_id;
        let p = self.answer(ev).await?;
        if let (Some(s), Some(name)) = (self.get(session), p.get("screen").and_then(|v| v.as_str())) {
            s.inner.lock().unwrap().screen = name.to_string();
        }
        let mut parts = view::parts(&p);
        let last = parts.pop();
        for part in &parts {
            self.oxiterm.push(session, part).await;
        }
        last
    }

    async fn answer(self: &Arc<Self>, mut ev: Event) -> Option<Patch> {
        if ev.action == "opened" {
            self.linked(ev.session_id, ev.state.get("act").map_or("", String::as_str));
            return None;
        }
        if ev.action == "login" {
            let Some(s) = self.new_session(ev.session_id) else {
                return Some(patch! { "error" => "The panel is full, try again later." });
            };
            return Some(self.begin_login(&s).await.unwrap_or_else(|e| {
                self.drop_session(s.id);
                error_patch(&e)
            }));
        }
        let known = matches!(ev.action.as_str(), "open_login" | "login_stop" | "logout" | "builds" | "refresh" | "cancel" | "cancel_yes" | "cancel_no")
            || ev.action.starts_with("open_build:")
            || guard::is_action(&ev.action)
            || page::is_action(&ev.action)
            || account::is_action(&ev.action);
        if !known {
            return None;
        }
        let Some(s) = self.get(ev.session_id) else {
            return Some(logged_out("The panel was restarted or the login ended. Please log in again."));
        };
        {
            let mut i = s.inner.lock().unwrap();
            i.last_event = Instant::now();
            // One button for all screens; these two have a way of their own.
            if ev.action == "lang" {
                match i.screen.as_str() {
                    "guard" => ev.action = "gd_lang".into(),
                    "events" => ev.action = "ev_lang".into(),
                    _ => {}
                }
            }
            // no second change while one is still being answered
            if i.account.busy && (account::changes(&ev.action) || guard::changes(&ev.action) || page::changes(&ev.action)) {
                return None;
            }
            // Another language is the same look at the same screen.
            if ev.action != "lang" {
                i.nav += 1;
            }
            // What is on the way out: a secret of a phone does not outlive its screen.
            if i.account.screen != account::Screen::Computers || !ev.action.starts_with("x_") && ev.action != "lang" {
                i.computers.leave();
            }
            if i.account.screen != account::Screen::Access || !ev.action.starts_with("x_") && ev.action != "lang" {
                i.access.leave();
            }
            if !guard::is_action(&ev.action) {
                i.guard.leave();
            }
        }
        let out = match ev.action.as_str() {
            "open_login" => Ok(patch! { "open_url" => s.inner.lock().unwrap().login_url }),
            "login_stop" | "logout" => {
                self.logout(s.id);
                Ok(logged_out(""))
            }
            // from here on only with a login
            _ if matches!(s.inner.lock().unwrap().login, Login::Out) => Ok(logged_out("Please log in.")),
            // No other door for whoever has no role.
            a if s.inner.lock().unwrap().outside => return Some(self.asking(&s, a, &ev.state).await),
            "builds" => {
                s.inner.lock().unwrap().open = None;
                self.show_list(&s, true).await
            }
            "refresh" => self.show_list(&s, true).await,
            "cancel" => Ok(patch! { "cancel" => "sure" }),
            "cancel_no" => Ok(patch! { "cancel" => "ask" }),
            "cancel_yes" => self.cancel(&s).await,
            "lang" => Ok(self.other_language(&s)),
            a if page::is_action(a) => self.more(&s, a, &ev.state).await,
            a if guard::is_action(a) => self.guard(&s, a, &ev.state).await,
            a if account::is_action(a) => self.account(&s, a, &ev.state).await,
            a => self.open_build(&s, a).await,
        };
        let mut out = out.unwrap_or_else(|e| self.failed(&s, &e));
        account::tell_unwritten(&s, &mut out);
        if ev.action.ends_with("lang") {
            out.insert("pl".into(), page::lang(&s.inner.lock().unwrap()).polish().into());
        }
        Some(out)
    }

    fn other_language(&self, s: &Session) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            i.account.other_language();
            let l = page::lang(&i);
            i.root.again(l);
            i.notices.again(l);
            i.approve.again(l);
            i.report.again(l);
            i.access.again(l);
        }
        self.plugins_pages(s);
        let mut p = self.draw(s);
        // The words in the list of builds are values, not labels of the page.
        let i = s.inner.lock().unwrap();
        p.extend(view::builds(&i.jobs, now(), i.account.lang()));
        p.extend(acts::attention(&i));
        if let Some((_, st)) = i.facts.as_ref().filter(|(job, _)| i.open.as_ref().is_some_and(|o| o.id == *job)) {
            p.extend(patch! { "d_error" => view::error(st, i.account.lang()) });
            p.extend(guard::facts(st, i.account.lang()));
        }
        p
    }

    /// An error on screen; a login that KOVAL or the provider refuses is over.
    fn failed(&self, s: &Session, e: &KovalError) -> Patch {
        if matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) {
            let logged_in = !matches!(s.inner.lock().unwrap().login, Login::Out);
            if logged_in {
                self.drop_session(s.id);
                return logged_out("Your login ended. Please log in again.");
            }
        }
        error_patch(e)
    }

    // ---- login ----

    async fn begin_login(self: &Arc<Self>, s: &Arc<Session>) -> Res<Patch> {
        let c: AuthConfigResponse = self.koval.get("/auth/config", None).await?;
        let Some(issuer) = c.issuer else {
            return Err(KovalError::new(ErrorCode::BadResponse, "the server names no identity provider"));
        };
        if !schema::issuer_url_is_acceptable(&issuer) {
            return Err(KovalError::new(ErrorCode::BadResponse, "the server names an identity provider without https"));
        }
        // the whole address: another realm is another provider
        if self.cfg.issuer.as_deref().is_some_and(|ours| ours != issuer.trim_end_matches('/')) {
            return Err(KovalError::new(ErrorCode::IssuerChanged, "KOVAL names another identity provider than the panel's KOVAL_OIDC_ISSUER"));
        }
        let set = OidcSettings { client_id: self.cfg.client_id.clone(), client_secret: self.cfg.client_secret.clone(), ..OidcSettings::for_issuer(&issuer) };
        let set2 = set.clone();
        let (device, endpoint) = blocking(move || {
            let http = oidc::http_client()?;
            Ok((oidc::start_device_authorization(&http, &set2)?, oidc::discover(&http, &set2.issuer)?.token_endpoint))
        })
        .await?;
        // koval-client has checked both addresses and that they are of one site
        let url = device.verification_uri_complete.clone().unwrap_or_else(|| device.verification_uri.clone());
        let p = patch! {
            "stage" => "device", "user_code" => view::clean(&device.user_code, 20), "login_url" => view::clean(&device.verification_uri, 74),
            "error" => "",
        };
        let task = tokio::spawn(self.clone().wait_for_approval(s.clone(), set, endpoint, device));
        let mut i = s.inner.lock().unwrap();
        i.login_url = url;
        i.task = Task(Some(task));
        Ok(p)
    }

    async fn wait_for_approval(self: Arc<Self>, s: Arc<Session>, set: OidcSettings, endpoint: String, device: DeviceAuthorization) {
        let until = Instant::now() + Duration::from_secs(device.expires_in.min(1800));
        let mut every = device.interval;
        let result = loop {
            tokio::time::sleep(Duration::from_secs(every)).await;
            if Instant::now() > until {
                break Err(KovalError::new(ErrorCode::DeviceCodeExpired, "the login code expired before it was approved"));
            }
            let (set, endpoint, device) = (set.clone(), endpoint.clone(), device.clone());
            match blocking(move || oidc::poll_device_once(&oidc::http_client()?, &set, &endpoint, &device)).await {
                Ok(DevicePoll::Approved(t)) => break Ok(t),
                Ok(DevicePoll::SlowDown) => every += oidc::SLOW_DOWN_STEP_S,
                Ok(DevicePoll::Pending) => {}
                Err(e) if e.code == ErrorCode::Network => {}
                Err(e) => break Err(e),
            }
        };
        let p = match result {
            Ok(t) => self.enter(&s, Login::Account(set, t)).await,
            Err(e) => Err(e),
        };
        let p = p.unwrap_or_else(|e| {
            self.drop_session(s.id);
            let text = error_patch(&e);
            logged_out(text["error"].as_str().unwrap_or(""))
        });
        if !self.oxiterm.push(s.id, &p).await {
            self.drop_session(s.id);
        }
    }

    /// A login is complete: check it with KOVAL and show the builds.
    async fn enter(self: &Arc<Self>, s: &Arc<Session>, login: Login) -> Res<Patch> {
        s.inner.lock().unwrap().login = login;
        self.come_in(s).await
    }

    async fn come_in(self: &Arc<Self>, s: &Arc<Session>) -> Res<Patch> {
        #[derive(Deserialize)]
        struct Whoami {
            name: String,
            #[serde(default)]
            is_admin: bool,
            #[serde(default)]
            rights: HashMap<String, String>,
        }
        let me: Whoami = match self.koval.get("/whoami", Some(&self.token(s).await?)).await {
            Ok(me) => me,
            Err(e) if e.http_status == Some(403) => return self.outside(s, e).await,
            Err(e) => return Err(e),
        };
        let was_outside;
        let audits = me.rights.get("audit.read").is_some_and(|scope| scope == "all");
        {
            let mut i = s.inner.lock().unwrap();
            let spoken = i.account.lang();
            i.account = account::State::new(me.is_admin).auditing(audits).speaking(spoken);
            was_outside = std::mem::take(&mut i.outside);
            i.guard = guard::State::new(&me.rights);
            i.who = view::clean(me.name.strip_prefix("oidc:").unwrap_or(&me.name), 40);
            // KOVAL names only what they have; `notice.lower` is about oneself.
            let has = |a: &str| me.rights.get(a).is_some_and(|scope| scope != "none");
            i.asks = acts::ACTS.iter().any(|a| has(a));
            i.notices.may = has("notice.write");
            i.access.may = me.rights.get("invite.write").is_some_and(|scope| scope == "all");
        }
        self.take_place(s).await;
        // At once: what waits stands on the first look at the first screen.
        self.look_at_wishes(s).await;
        let mut p = logged_out("");
        match self.show_list(s, true).await {
            Ok(list) => p.extend(list),
            // They are in, and their screen of before is gone: the list comes later.
            Err(e) if was_outside && e.http_status != Some(401) => {
                p.extend(self.show_list(s, false).await?);
                p.extend(error_patch(&e));
            }
            Err(e) => return Err(e),
        }
        let link = self.links.lock().unwrap().remove(&s.id).filter(|(_, at)| at.elapsed() < LINK_FOR);
        if let Some((number, _)) = link {
            self.note_link(s, &number).await;
            s.inner.lock().unwrap().account.screen = account::Screen::Acts;
            p.extend(self.draw(s));
            p.extend(patch! { "screen" => "acts", "x_view" => "on" });
            s.inner.lock().unwrap().screen = "acts".into();
            self.follow(s, self.clone().follow_wishes(s.clone()));
        }
        p.extend(patch! { "is_admin" => me.is_admin, "audits" => audits, "serves" => audits || me.is_admin, "pl" => page::lang(&s.inner.lock().unwrap()).polish(), "authed" => true, "who" => view::clean(me.name.strip_prefix("oidc:").unwrap_or(&me.name), 24) });
        Ok(p)
    }

    /// Ends the login here and at the provider.
    fn logout(&self, id: u64) {
        let Some(s) = self.drop_session(id) else { return };
        let mut i = s.inner.lock().unwrap();
        i.task = Task::default();
        if let Login::Account(set, sess) = std::mem::replace(&mut i.login, Login::Out) {
            tokio::spawn(revoke(set, sess));
        }
    }

    /// The session's access token, refreshed when it is about to expire. A
    /// refresh runs to its end and is kept also when the caller goes away
    /// (the user leaves the screen): the old refresh token may be used up.
    async fn token(&self, s: &Session) -> Res<String> {
        self.token_of(s, false).await
    }

    /// A new one, also when the old one is good for a while.
    async fn renewed(&self, s: &Session) -> Res<String> {
        self.token_of(s, true).await
    }

    async fn token_of(&self, s: &Session, new: bool) -> Res<String> {
        let one = s.refresh.clone().lock_owned().await;
        let (set, old) = match &s.inner.lock().unwrap().login {
            Login::Out => return Err(KovalError::new(ErrorCode::LoginRequired, "not logged in")),
            Login::Account(set, sess) => match oidc::fresh_access_token(sess) {
                Some(t) if !new => return Ok(t.to_string()),
                _ => (set.clone(), sess.clone()),
            },
        };
        let inner = s.inner.clone();
        let refresh = tokio::spawn(async move {
            let _one = one;
            let set2 = set.clone();
            let new = blocking(move || oidc::refresh_session(&oidc::http_client()?, &set2, &old)).await?;
            let token = new.access_token.clone().unwrap_or_default();
            {
                let mut i = inner.lock().unwrap();
                if !matches!(i.login, Login::Out) {
                    i.login = Login::Account(set, new);
                    return Ok(token);
                }
            }
            // a logout during the refresh wins
            revoke(set, new).await;
            Err(KovalError::new(ErrorCode::LoginRequired, "not logged in"))
        });
        refresh.await.unwrap_or_else(|_| Err(KovalError::new(ErrorCode::Infra, "internal error")))
    }

    // ---- screens ----

    /// Never names the screen: a refresh on its way when the user opens a build
    /// must not bring the list back.
    fn list_patch(s: &Session) -> Patch {
        let i = s.inner.lock().unwrap();
        let mut p = view::builds(&i.jobs, now(), i.account.lang());
        p.extend(acts::attention(&i));
        p.extend(patch! { "error" => "" });
        p
    }

    async fn load_jobs(&self, s: &Session) -> Res<()> {
        let (jobs, unseen, acts) = self.koval.jobs(&self.token(s).await?).await?;
        let mut i = s.inner.lock().unwrap();
        (i.jobs, i.root.unseen, i.notices.unseen) = (jobs, unseen, acts);
        Ok(())
    }

    async fn show_list(self: &Arc<Self>, s: &Arc<Session>, load: bool) -> Res<Patch> {
        let nav = s.inner.lock().unwrap().nav;
        let loaded = if load {
            self.count_requests(s).await;
            self.load_jobs(s).await
        } else {
            Ok(())
        };
        // Neither the list nor its error belongs on another screen.
        if s.inner.lock().unwrap().nav != nav {
            return Ok(Patch::new());
        }
        loaded?;
        s.inner.lock().unwrap().account.leave();
        self.follow(s, self.clone().follow_list(s.clone()));
        let mut p = view::cleared();
        p.extend(Self::list_patch(s));
        p.extend(patch! { "screen" => "builds", "cancel" => "" });
        Ok(p)
    }

    /// Replaces the task that keeps the screen current. The old one may be the
    /// caller (the login), so it is stopped only after it has answered.
    fn follow(&self, s: &Session, f: impl std::future::Future<Output = ()> + Send + 'static) {
        let new = Task(Some(tokio::spawn(f)));
        let mut old = std::mem::replace(&mut s.inner.lock().unwrap().task, new);
        if old.0.as_ref().is_some_and(|t| tokio::task::try_id() == Some(t.id())) {
            old.0 = None;
        }
    }

    /// Pushes; false when the task must end because the session is over.
    async fn push(&self, s: &Session, p: &Patch) -> bool {
        if let Some(name) = p.get("screen").and_then(|v| v.as_str()) {
            s.inner.lock().unwrap().screen = name.to_string();
        }
        let over = {
            let i = s.inner.lock().unwrap();
            i.last_event.elapsed() > if i.outside { OUTSIDE_LOGOUT } else { IDLE_LOGOUT }
        };
        if over {
            self.oxiterm.push(s.id, &logged_out("Logged out after a long time without use.")).await;
            self.logout(s.id);
            return false;
        }
        if !self.oxiterm.push(s.id, p).await {
            self.logout(s.id);
            return false;
        }
        true
    }

    async fn follow_list(self: Arc<Self>, s: Arc<Session>) {
        loop {
            tokio::time::sleep(LIST_EVERY).await;
            self.look_at_wishes(&s).await;
            let p = match self.load_jobs(&s).await {
                Ok(()) => Self::list_patch(&s),
                Err(e) => self.failed(&s, &e),
            };
            if !self.push(&s, &p).await || self.get(s.id).is_none() {
                return;
            }
        }
    }

    async fn open_build(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Res<Patch> {
        // only a build of this user's own list
        let id = action.strip_prefix("open_build:").unwrap_or("");
        let job = s.inner.lock().unwrap().jobs.iter().find(|j| !id.is_empty() && j.id == id).cloned();
        let Some(job) = job else { return Ok(Patch::new()) };
        let nav = s.inner.lock().unwrap().nav;
        s.inner.lock().unwrap().account.leave();
        let mut p = view::cleared();
        p.extend(LogTail::default().patch());
        p.extend(patch! { "screen" => "build", "log_note" => "Loading..." });
        let status = self.status_patch(s, &job).await;
        if s.inner.lock().unwrap().nav != nav {
            return Ok(Patch::new());
        }
        p.extend(status?.0);
        s.inner.lock().unwrap().open = Some(job.clone());
        // pushed and not returned: the log pushes of the new task must come after it
        if self.push(s, &p).await {
            self.follow(s, self.clone().follow_build(s.clone(), job));
        }
        Ok(Patch::new())
    }

    async fn status_patch(&self, s: &Session, job: &JobSummary) -> Res<(Patch, bool)> {
        let st = self.koval.status(&job.id, &self.token(s).await?).await?;
        let l = s.inner.lock().unwrap().account.lang();
        let mut p = view::build(job, &st, now(), l);
        p.extend(guard::facts(&st, l));
        let done = view::is_final(&st.status.status);
        s.inner.lock().unwrap().facts = Some((job.id.clone(), st));
        if done {
            p.extend(patch! { "cancel" => "" });
        } else {
            // "sure" stays until the user answers; a new build starts with "ask"
            let fresh = s.inner.lock().unwrap().open.as_ref().map(|o| &o.id) != Some(&job.id);
            if fresh {
                p.extend(patch! { "cancel" => "ask" });
            }
        }
        Ok((p, done))
    }

    /// Keeps one build on screen current: facts every few seconds, the log as
    /// it arrives.
    async fn follow_build(self: Arc<Self>, s: Arc<Session>, job: JobSummary) {
        let log = self.follow_log(&s, &job);
        let facts = async {
            loop {
                let (p, done) = match self.status_patch(&s, &job).await {
                    Ok(x) => x,
                    Err(e) => (self.failed(&s, &e), false),
                };
                if !self.push(&s, &p).await || self.get(s.id).is_none() {
                    return false;
                }
                if done {
                    return true;
                }
                tokio::time::sleep(STATUS_EVERY).await;
            }
        };
        tokio::pin!(log, facts);
        let alive = tokio::select! {
            alive = &mut facts => { if alive { log.await; } alive }
            _ = &mut log => facts.await,
        };
        if alive {
            self.clone().keep_alive(s.clone()).await;
        }
    }

    /// For a screen with nothing to follow: keeps noticing that the session is gone or unused.
    async fn keep_alive(self: Arc<Self>, s: Arc<Session>) {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if !self.push(&s, &patch! { "authed" => true }).await {
                return;
            }
        }
    }

    async fn follow_log(&self, s: &Session, job: &JobSummary) {
        #[derive(Deserialize)]
        struct Lines {
            lines: Vec<String>,
        }
        let mut tail = LogTail::default();
        let stream = match self.token(s).await {
            Ok(t) => self.koval.log_stream(&job.id, &t).await,
            Err(e) => Err(e),
        };
        let Ok(mut stream) = stream else { return self.poll_log(s, job).await };
        let mut dirty = false;
        let mut tick = tokio::time::interval(LOG_PUSH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            // EventStream::next keeps partial data in itself, so dropping the future is safe
            tokio::select! {
                ev = stream.next() => match ev {
                    Ok(Some(e)) if e.name == "log" => if let Ok(l) = serde_json::from_str::<Lines>(&e.data) {
                        l.lines.iter().for_each(|l| tail.push(l));
                        dirty = true;
                    },
                    // a second build starts, or the stored log replaces an incomplete live view
                    Ok(Some(e)) if e.name == "reset" => {
                        tail = LogTail::default();
                        dirty = true;
                    }
                    Ok(Some(e)) if e.name == "gap" => {
                        tail.push("[some lines were skipped here; koval job log has all of them]");
                        dirty = true;
                    }
                    Ok(Some(e)) if e.name == "end" => break,
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => return self.poll_log(s, job).await,
                },
                _ = tick.tick(), if dirty => {
                    dirty = false;
                    if !self.push(s, &tail.patch()).await {
                        return;
                    }
                }
            }
        }
        tail.ended = true;
        self.push(s, &tail.patch()).await;
    }

    async fn poll_log(&self, s: &Session, job: &JobSummary) {
        let mut seen = None;
        loop {
            // status first: a log read after the end is complete
            let done = matches!(self.status_patch(s, job).await, Ok((_, true)));
            let log = match self.token(s).await {
                Ok(t) => self.koval.log(&job.id, &t).await,
                Err(e) => Err(e),
            };
            if let Ok(text) = log {
                if seen != Some((text.len(), done)) {
                    seen = Some((text.len(), done));
                    let mut tail = LogTail::default();
                    tail.ended = done;
                    text.lines().for_each(|l| tail.push(l));
                    if !self.push(s, &tail.patch()).await {
                        return;
                    }
                }
                if done {
                    return;
                }
            }
            tokio::time::sleep(LOG_POLL_EVERY).await;
        }
    }

    async fn cancel(self: &Arc<Self>, s: &Arc<Session>) -> Res<Patch> {
        let Some(job) = s.inner.lock().unwrap().open.clone() else { return Ok(Patch::new()) };
        if !self.koval.cancel(&job.id, &self.token(s).await?).await? {
            s.inner.lock().unwrap().account.unwritten = true;
        }
        let (mut p, _) = self.status_patch(s, &job).await?;
        p.insert("cancel".into(), "".into());
        Ok(p)
    }
}
