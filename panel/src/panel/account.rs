//! The webhook and token screens: what a click there does. KOVAL decides who may do what; the panel asks
//! it through koval-core and keeps neither a webhook secret nor a new token.

use super::{blocking, Panel, Res, Session};
use crate::view::{self, clean, patch, Patch};
use koval_core::{ApiClient, ConfigToken, ErrorCode, KovalError};
use schema::{TokenRecord, WebhookRecord};
use std::collections::HashMap;
use std::sync::Arc;

const NOT_ADMIN: &str = "Only an administrator can manage API tokens.";
const NONE: [&str; 0] = [];

/// The label of the button that adds Keycloak users to the token list.
fn toggle(on: bool) -> &'static str {
    if on {
        "Hide Keycloak"
    } else {
        "Show Keycloak"
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Screen {
    #[default]
    Builds,
    Webhooks,
    Tokens,
}

/// What the panel remembers of these screens for one session.
#[derive(Default)]
pub(super) struct State {
    screen: Screen,
    admin: bool,
    /// `sub` of `GET /whoami`: `legacy:<id>` for an API token login.
    sub: String,
    hooks: Vec<WebhookRecord>,
    tokens: Vec<TokenRecord>,
    keycloak_too: bool,
    /// The row that is open, and whether its removal was asked for.
    picked: Option<i64>,
    sure: bool,
    /// A change is on its way to KOVAL.
    pub busy: bool,
    /// Something about a token the user left before reading; told again on the token list.
    notice: Option<String>,
}

impl State {
    pub fn new(admin: bool, sub: String) -> Self {
        State { admin, sub, ..State::default() }
    }

    /// Back to the builds.
    pub fn leave(&mut self) {
        self.screen = Screen::Builds;
        self.picked = None;
        self.sure = false;
    }
}

/// These screens of a session without a login.
pub(super) fn empty() -> Patch {
    patch! {
        "is_admin" => false, "webhooks" => NONE, "wh_view" => "", "wh_note" => "",
        "tokens" => NONE, "tk_view" => "", "tk_note" => "", "tk_toggle" => toggle(false),
    }
}

pub(super) fn is_action(a: &str) -> bool {
    matches!(a, "webhooks" | "wh_new" | "wh_add" | "wh_back" | "wh_delete" | "wh_delete_yes"
        | "tokens" | "tk_keycloak" | "tk_new" | "tk_create" | "tk_done" | "tk_back" | "tk_revoke" | "tk_revoke_yes" | "tk_restore")
        || a.starts_with("wh_pick:")
        || a.starts_with("tk_pick:")
}

/// Actions that change something in KOVAL: one at a time, so that a second press neither repeats one nor
/// hides the answer to the first.
pub(super) fn changes(a: &str) -> bool {
    matches!(a, "wh_add" | "wh_delete_yes" | "tk_create" | "tk_revoke_yes" | "tk_restore")
}

/// Marks a change in progress until dropped, also when the request is given up.
struct Busy<'a>(&'a Session);
impl<'a> Busy<'a> {
    fn new(s: &'a Session) -> Self {
        s.inner.lock().unwrap().account.busy = true;
        Busy(s)
    }
}
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        if let Ok(mut i) = self.0.inner.lock() {
            i.account.busy = false;
        }
    }
}

/// koval-core names the server's address in network errors; users do not get to see it.
fn plain(e: KovalError) -> KovalError {
    match e.code {
        ErrorCode::Network | ErrorCode::Timeout => KovalError::new(e.code, "KOVAL does not answer"),
        ErrorCode::BadResponse => KovalError::new(e.code, "unexpected answer from KOVAL"),
        _ => e,
    }
}

impl Session {
    fn nav(&self) -> u64 {
        self.inner.lock().unwrap().nav
    }
}

impl Panel {
    /// One call of koval-core with this session's own token.
    async fn ask<T: Send + 'static>(&self, s: &Session, f: impl FnOnce(&ApiClient) -> Res<T> + Send + 'static) -> Res<T> {
        let token = self.token(s).await?;
        let url = self.koval.base().to_string();
        blocking(move || f(&ApiClient::without_redirects(Some(url), &ConfigToken(Some(token)))?)).await.map_err(plain)
    }

    pub(super) async fn account(self: &Arc<Self>, s: &Arc<Session>, action: &str, state: &HashMap<String, String>) -> Res<Patch> {
        let typed = |k: &str| state.get(k).map(String::as_str).unwrap_or("");
        let (screen, admin) = {
            let i = s.inner.lock().unwrap();
            (i.account.screen, i.account.admin)
        };
        match action {
            "webhooks" => Ok(self.open_webhooks(s, "").await),
            "tokens" => Ok(self.open_tokens(s, "").await),
            a if a.starts_with("wh_") && screen != Screen::Webhooks => Ok(Patch::new()),
            a if a.starts_with("tk_") && screen != Screen::Tokens => Ok(Patch::new()),
            a if a.starts_with("tk_") && !admin => Ok(Self::denied(s)),
            "wh_new" => Ok(Self::view_of(s, "wh_view", "add")),
            "wh_back" => Ok(Self::view_of(s, "wh_view", "list")),
            "wh_add" => Ok(self.add_webhook(s, typed("wh_url").trim(), typed("wh_secret")).await),
            "wh_delete" => Ok(Self::make_sure(s, "wh_view")),
            "wh_delete_yes" => Ok(self.delete_webhook(s).await),
            "tk_keycloak" => {
                {
                    let mut i = s.inner.lock().unwrap();
                    i.account.keycloak_too = !i.account.keycloak_too;
                }
                Ok(self.open_tokens(s, "").await)
            }
            "tk_new" => Ok(Self::view_of(s, "tk_view", "create")),
            "tk_back" => Ok(Self::view_of(s, "tk_view", "list")),
            "tk_done" => Ok(self.open_tokens(s, "").await),
            "tk_create" => Ok(self.create_token(s, typed("tk_name").trim()).await),
            "tk_revoke" => Ok(Self::make_sure(s, "tk_view")),
            "tk_revoke_yes" => Ok(self.change_token(s, false).await),
            "tk_restore" => Ok(self.change_token(s, true).await),
            a => Ok(match (a.split_once(':'), a.starts_with("wh_")) {
                (Some((_, id)), true) => Self::pick_webhook(s, id),
                (Some((_, id)), false) => Self::pick_token(s, id),
                (None, _) => Patch::new(),
            }),
        }
    }

    /// Another part of the same screen; no call to KOVAL.
    fn view_of(s: &Session, key: &str, view: &str) -> Patch {
        let mut i = s.inner.lock().unwrap();
        i.account.picked = None;
        i.account.sure = false;
        let mut p = view::cleared();
        p.insert(key.into(), view.into());
        p
    }

    fn make_sure(s: &Session, key: &str) -> Patch {
        let mut i = s.inner.lock().unwrap();
        if i.account.picked.is_none() {
            return Patch::new();
        }
        i.account.sure = true;
        // the buttons of the open row give way to the question
        let mut p = patch! { "tk_can" => "" };
        p.insert(key.into(), "sure".into());
        p
    }

    /// The confirmed row; asked for once.
    fn confirmed(s: &Session) -> Option<i64> {
        let mut i = s.inner.lock().unwrap();
        if !std::mem::take(&mut i.account.sure) {
            return None;
        }
        i.account.picked.take()
    }

    fn pick_webhook(s: &Session, id: &str) -> Patch {
        let mut i = s.inner.lock().unwrap();
        let Some(w) = i.account.hooks.iter().find(|w| w.id.to_string() == id) else { return Patch::new() };
        let (id, url) = (w.id, clean(&w.url, 300));
        i.account.picked = Some(id);
        i.account.sure = false;
        let mut p = view::cleared();
        p.extend(patch! { "wh_view" => "one", "wh_sel" => url });
        p
    }

    fn pick_token(s: &Session, id: &str) -> Patch {
        let mut i = s.inner.lock().unwrap();
        let Some(t) = i.account.tokens.iter().find(|t| t.id.to_string() == id).cloned() else { return Patch::new() };
        i.account.picked = Some(t.id);
        i.account.sure = false;
        let can = match (t.active, t.oidc) {
            (true, _) => "revoke",
            (false, true) => "restore",
            (false, false) => "",
        };
        let warn = if !t.active {
            "Blocked: this Keycloak user cannot use KOVAL."
        } else if i.account.sub == format!("legacy:{}", t.id) {
            "This is the token you are logged in with: revoking it logs you out, for good."
        } else if t.oidc {
            "Revoking blocks this Keycloak user. You can restore the user later."
        } else {
            "Revoking cannot be undone: a new token has to be created."
        };
        let kind = if t.oidc { "Keycloak user" } else { "API token" };
        let mut p = view::cleared();
        p.extend(patch! { "tk_view" => "one", "tk_sel" => format!("{kind} {} (id {})", clean(&t.name, 40), t.id), "tk_can" => can, "tk_warn" => warn });
        p
    }

    /// Enters a screen: everything typed or shown before is gone, the page says "Loading..." and the
    /// session is watched instead of the build list. False: the session no longer exists.
    async fn enter_screen(self: &Arc<Self>, s: &Arc<Session>, screen: Screen, mut p: Patch) -> bool {
        {
            let mut i = s.inner.lock().unwrap();
            i.account.screen = screen;
            i.account.picked = None;
            i.account.sure = false;
            i.open = None;
        }
        self.follow(s, self.clone().keep_alive(s.clone()));
        // pushed and not returned: it has to be on screen while KOVAL is asked
        let mut all = view::cleared();
        all.append(&mut p);
        self.push(s, &all).await
    }

    /// `done` says what has just happened; it stays also when the list cannot be loaded.
    async fn open_webhooks(self: &Arc<Self>, s: &Arc<Session>, done: &str) -> Patch {
        let nav = s.nav();
        let first = patch! { "screen" => "webhooks", "wh_view" => "list", "wh_note" => "Loading...", "webhooks" => NONE, "wh_info" => done };
        if !self.enter_screen(s, Screen::Webhooks, first).await {
            return Patch::new();
        }
        let got = self.ask(s, |c| c.list_webhooks()).await;
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(list) => {
                let mut p = view::webhooks(&list);
                p.insert("wh_info".into(), done.into());
                s.inner.lock().unwrap().account.hooks = list;
                p
            }
            Err(e) => {
                let mut p = self.failed(s, &e);
                p.entry("wh_note").or_insert_with(|| "The list could not be loaded. Press Refresh.".into());
                p
            }
        }
    }

    async fn add_webhook(self: &Arc<Self>, s: &Arc<Session>, url: &str, secret: &str) -> Patch {
        // the secret leaves the page after every try
        if url.is_empty() || secret.is_empty() {
            return patch! { "error" => "Give the address and the secret.", "wh_secret" => "" };
        }
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            let (url, secret) = (url.to_string(), secret.to_string());
            self.ask(s, move |c| c.create_webhook(&url, &secret)).await
        };
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(_) => self.open_webhooks(s, "Webhook added. The secret is not shown again.").await,
            Err(mut e) => {
                // whatever answered must not be able to put the secret on screen
                e.message = e.message.replace(secret, "***");
                let mut p = if e.code == ErrorCode::Forbidden {
                    patch! { "error" => "Your login may look, not change webhooks: adding one needs the build role." }
                } else {
                    self.failed(s, &e)
                };
                p.insert("wh_secret".into(), "".into());
                p
            }
        }
    }

    async fn delete_webhook(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let Some(id) = Self::confirmed(s) else { return Patch::new() };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.ask(s, move |c| c.delete_webhook(id)).await
        };
        if s.nav() != nav {
            return match got {
                Ok(()) => Patch::new(),
                Err(e) => self.late(s, "The webhook was not deleted", &e),
            };
        }
        match got {
            Ok(()) => self.open_webhooks(s, "Webhook deleted.").await,
            Err(e) => {
                let mut p = view::cleared();
                p.extend(self.failed(s, &e));
                p.entry("wh_view").or_insert_with(|| "list".into());
                p
            }
        }
    }

    /// A change failed after the user had moved on: silence would read as success.
    fn late(&self, s: &Session, what: &str, e: &KovalError) -> Patch {
        if e.code == ErrorCode::Unauthorized {
            return self.failed(s, e);
        }
        patch! { "error" => clean(&format!("{what}: {} ({})", e.message, e.code.code()), 200) }
    }

    /// No token screen for this login: the entry goes too.
    fn denied(s: &Session) -> Patch {
        s.inner.lock().unwrap().account.admin = false;
        let mut p = view::cleared();
        p.extend(patch! { "screen" => "tokens", "tk_view" => "denied", "tk_note" => "", "tokens" => NONE, "is_admin" => false, "error" => NOT_ADMIN });
        p
    }

    async fn open_tokens(self: &Arc<Self>, s: &Arc<Session>, done: &str) -> Patch {
        let nav = s.nav();
        let (admin, keycloak_too, notice) = {
            let mut i = s.inner.lock().unwrap();
            (i.account.admin, i.account.keycloak_too, i.account.notice.take())
        };
        let done = notice.unwrap_or_else(|| done.to_string());
        let first = patch! {
            "screen" => "tokens", "tk_view" => "list", "tk_note" => "Loading...", "tokens" => NONE, "tk_info" => done,
            "tk_toggle" => toggle(keycloak_too),
        };
        if !self.enter_screen(s, Screen::Tokens, first).await {
            return Patch::new();
        }
        if !admin {
            return Self::denied(s);
        }
        let got = self.ask(s, move |c| c.list_tokens(keycloak_too)).await;
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(list) => {
                let mut p = view::tokens(&list);
                p.insert("tk_info".into(), done.into());
                s.inner.lock().unwrap().account.tokens = list;
                p
            }
            Err(e) if e.code == ErrorCode::Forbidden => Self::denied(s),
            Err(e) => {
                let mut p = self.failed(s, &e);
                p.entry("tk_note").or_insert_with(|| "The list could not be loaded. Press Refresh.".into());
                p
            }
        }
    }

    /// The new token goes into the answer to this click and nowhere else.
    async fn create_token(self: &Arc<Self>, s: &Arc<Session>, name: &str) -> Patch {
        let name = clean(name, 40);
        if name.is_empty() {
            return patch! { "error" => "Give the token a name." };
        }
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            let name = name.clone();
            self.ask(s, move |c| c.create_token(&name)).await
        };
        let left = s.nav() != nav;
        let note = |text: String| s.inner.lock().unwrap().account.notice = Some(text);
        match got {
            Ok(_) if left => {
                note(format!("\"{name}\" was created but never shown: revoke it and create a new one."));
                patch! { "error" => format!("Token \"{name}\" was created but not shown, because you left the screen. Revoke it.") }
            }
            Ok(t) => patch! {
                "tk_view" => "new", "tk_new" => clean(&t.plaintext_token, 200), "tk_sel" => clean(&t.name, 40),
                "tk_name" => "", "tk_info" => "", "error" => "",
            },
            // the request may have arrived: a token nobody has seen may exist
            Err(e) if matches!(e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) => {
                note(format!("If \"{name}\" is in this list, revoke it: it was never shown."));
                patch! { "error" => format!("{} ({}). If \"{name}\" is in the token list, revoke it: it cannot be shown.", e.message, e.code.code()) }
            }
            Err(e) if left => self.late(s, "The token was not created", &e),
            Err(e) if e.code == ErrorCode::Forbidden => Self::denied(s),
            Err(e) => self.failed(s, &e),
        }
    }

    /// Revoke (after the confirmation) or restore the open row.
    async fn change_token(self: &Arc<Self>, s: &Arc<Session>, restore: bool) -> Patch {
        let id = if restore {
            // only a blocked Keycloak user can come back
            let mut i = s.inner.lock().unwrap();
            let id = i.account.picked.filter(|id| i.account.tokens.iter().any(|t| t.id == *id && t.oidc && !t.active));
            if id.is_some() {
                i.account.picked = None;
            }
            id
        } else {
            Self::confirmed(s)
        };
        let Some(id) = id else { return Patch::new() };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.ask(s, move |c| if restore { c.restore_token(id) } else { c.delete_token(id) }).await
        };
        if s.nav() != nav {
            let Err(e) = got else { return Patch::new() };
            let what = if restore { "The user was not restored" } else { "The token was NOT revoked" };
            s.inner.lock().unwrap().account.notice = Some(format!("{what}: {}", clean(&e.message, 100)));
            return self.late(s, what, &e);
        }
        match got {
            Ok(()) => self.open_tokens(s, if restore { "Restored: the user can use KOVAL again." } else { "Revoked." }).await,
            Err(e) if e.code == ErrorCode::Forbidden => Self::denied(s),
            Err(e) => {
                let mut p = view::cleared();
                p.extend(self.failed(s, &e));
                p.entry("tk_view").or_insert_with(|| "list".into());
                p
            }
        }
    }
}
