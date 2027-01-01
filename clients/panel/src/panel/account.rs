//! The webhook and account screens: what a click there does. KOVAL decides who may do what; the panel asks
//! it through koval-client and keeps no webhook secret.

use super::{blocking, By, Panel, Res, Session};
use crate::api::Refusal;
use crate::view::{self, clean, patch, Patch};
use koval_client::client::Signer;
use koval_client::{ApiClient, ErrorCode, KovalError, StaticToken};
use schema::{TokenRecord, WebhookRecord};
use std::collections::HashMap;
use std::sync::Arc;

const NOT_ADMIN: &str = "Only an administrator can manage accounts.";
const NONE: [&str; 0] = [];
/// On every screen, whose own words are English.
const UNWRITTEN: &str = "Done, but KOVAL could not write it into its event log: tell an administrator. / Zrobione, ale KOVAL nie zapisał tego w dzienniku zdarzeń: powiedz administratorowi.";

mod events;
mod pairing;

/// A table row of plain cells.
fn plain_row(id: i64, cells: &[String]) -> serde_json::Value {
    serde_json::json!({ "id": id.to_string(), "cells": cells })
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Screen {
    #[default]
    Builds,
    Webhooks,
    Tokens,
    Install,
    Events,
    Server,
    Acts,
    Root,
    Notices,
    Plugins,
    Computers,
    Report,
    Asking,
    Access,
    Allowed,
    Others,
    Said,
}

/// What the panel remembers of these screens for one session.
#[derive(Default)]
pub(super) struct State {
    pub screen: Screen,
    pub admin: bool,
    /// May read everybody's event log.
    audits: bool,
    log: events::Shown,
    /// Something was done that KOVAL could not write into its event log; told with the next answer.
    pub unwritten: bool,
    /// It stands on the page.
    pub warned: bool,
    hooks: Vec<WebhookRecord>,
    tokens: Vec<TokenRecord>,
    grants: Vec<koval_client::InstallGrant>,
    /// The row that is open, and whether its removal was asked for.
    picked: Option<i64>,
    sure: bool,
    /// A change is on its way to KOVAL.
    pub busy: bool,
    /// The account that only an act can block, with its name.
    needs_act: Option<(i64, String)>,
    /// How a change ended after the user had left; told again on the account list.
    notice: Option<String>,
}

impl State {
    pub fn new(admin: bool) -> Self {
        State { admin, ..State::default() }
    }

    pub fn auditing(mut self, audits: bool) -> Self {
        self.audits = audits;
        self
    }

    /// The language that was chosen before.
    pub fn speaking(mut self, l: koval_client::lang::Lang) -> Self {
        self.log.speak(l);
        self
    }

    pub fn audits(&self) -> bool {
        self.audits
    }

    /// The language of the screens that have two.
    pub fn lang(&self) -> koval_client::lang::Lang {
        self.log.lang()
    }

    pub fn other_language(&mut self) {
        self.log.other_language();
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
    let mut p = pairing::empty();
    p.extend(events::empty());
    p.extend(patch! {
        "is_admin" => false, "webhooks" => NONE, "wh_view" => "", "wh_note" => "",
        "tokens" => NONE, "tk_view" => "", "tk_note" => "",
    });
    p
}

pub(super) fn is_action(a: &str) -> bool {
    matches!(a, "webhooks" | "wh_new" | "wh_add" | "wh_back" | "wh_delete" | "wh_delete_yes"
        | "tokens" | "tk_back" | "tk_revoke" | "tk_revoke_yes" | "tk_restore" | "tk_ask"
        | "install" | "ic_here" | "ic_make" | "ic_back" | "ic_withdraw" | "ic_withdraw_yes")
        || a.starts_with("ic_pick:")
        || events::is_action(a)
        || a.starts_with("wh_pick:")
        || a.starts_with("tk_pick:")
}

/// Actions that change something in KOVAL: one at a time, so that a second press neither repeats one nor
/// hides the answer to the first.
pub(super) fn changes(a: &str) -> bool {
    matches!(a, "wh_add" | "wh_delete_yes" | "tk_revoke_yes" | "tk_restore" | "tk_ask" | "ic_here" | "ic_make" | "ic_withdraw_yes")
}

/// Marks a change in progress until dropped, also when the request is given up.
pub(super) struct Busy<'a>(&'a Session);
impl<'a> Busy<'a> {
    pub(super) fn new(s: &'a Session) -> Self {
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

/// The warning stays until the next click.
pub(super) fn tell_unwritten(s: &Session, p: &mut Patch) {
    let mut i = s.inner.lock().unwrap();
    let now = std::mem::take(&mut i.account.unwritten);
    if now || i.account.warned {
        p.insert("log_warn".into(), if now { UNWRITTEN } else { "" }.into());
    }
    i.account.warned = now;
}

/// koval-client names the server's address in network errors; users do not get to see it.
pub(super) fn plain(e: KovalError) -> KovalError {
    match e.code {
        ErrorCode::Network | ErrorCode::Timeout => KovalError::new(e.code, "KOVAL does not answer"),
        ErrorCode::BadResponse => KovalError::new(e.code, "unexpected answer from KOVAL"),
        _ => e,
    }
}

impl Session {
    pub(super) fn nav(&self) -> u64 {
        self.inner.lock().unwrap().nav
    }
}

impl Panel {
    /// One call of koval-client with this session's own token.
    pub(super) async fn ask<T: Send + 'static>(&self, s: &Session, f: impl Fn(&ApiClient) -> Res<T> + Send + Sync + 'static) -> Res<T> {
        // Only with the open part. KOVAL refuses everything signed with one that
        // has ended, so it is asked first, for nothing; not when it has just taken
        // the key, because it counts requests by the minute.
        let sure = s.inner.lock().unwrap().approve.is_sure();
        self.sure_of_part(s).await?;
        let (f, signer) = (Arc::new(f), self.signer(s, By::Administrator));
        let signed = signer.is_some();
        let got = self.ask_with(s, signer, f.clone()).await;
        if signed && sure && got.as_ref().is_err_and(|e| e.code == ErrorCode::Forbidden) {
            self.look_at_part(s).await?;
            // It has ended since. Nothing was done, so it is asked again without.
            if s.inner.lock().unwrap().approve.part.is_none() {
                return self.ask_with(s, None, f).await;
            }
        }
        got
    }

    /// Before something is signed by other means than [`Panel::act`]: a part
    /// that has ended is forgotten. An error: the sign-in is over.
    pub(super) async fn sure_of_part(&self, s: &Session) -> Res<()> {
        let (open, sure) = {
            let mut i = s.inner.lock().unwrap();
            i.approve.expire();
            (i.approve.part.is_some(), i.approve.is_sure())
        };
        if open && !sure { self.look_at_part(s).await } else { Ok(()) }
    }

    /// Asks KOVAL for nothing with the key of the part, which is forgotten when it
    /// has ended. An error: the sign-in is over.
    pub(super) async fn look_at_part(&self, s: &Session) -> Res<()> {
        match self.act(s, By::Person, reqwest::Method::GET, "/acts", None).await {
            Err(no) if no.e.http_status == Some(401) => Err(*no.e),
            _ => Ok(()),
        }
    }

    async fn ask_with<T: Send + 'static>(&self, s: &Session, signer: Option<Arc<dyn Signer>>, f: Arc<impl Fn(&ApiClient) -> Res<T> + Send + Sync + 'static>) -> Res<T> {
        let token = self.token(s).await?;
        let url = self.koval.base().to_string();
        let unwritten = Arc::<std::sync::atomic::AtomicBool>::default();
        let flag = unwritten.clone();
        let got = blocking(move || {
            let c = ApiClient::new(Some(url), &StaticToken(Some(token)))?.noting(flag);
            f(&if let Some(key) = signer { c.signed_by(key) } else { c })
        })
        .await
        .map_err(plain);
        if unwritten.load(std::sync::atomic::Ordering::Relaxed) {
            s.inner.lock().unwrap().account.unwritten = true;
        }
        got
    }

    /// One's own second factors: never signed, because it takes no part, and
    /// unsigned KOVAL does not count it.
    pub(super) async fn factors(&self, s: &Session) -> Res<koval_client::client::FactorsView> {
        let (token, url) = (self.token(s).await?, self.koval.base().to_string());
        blocking(move || ApiClient::new(Some(url), &StaticToken(Some(token)))?.factors()).await.map_err(plain)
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
            a if events::is_action(a) => self.events(s, a, typed("ev_filter")).await,
            a if a == "install" || a.starts_with("ic_") => self.pairing(s, a, typed("ic_project"), typed("ic_ref")).await,
            a if a.starts_with("wh_") && screen != Screen::Webhooks => Ok(Patch::new()),
            a if a.starts_with("tk_") && screen != Screen::Tokens => Ok(Patch::new()),
            a if a.starts_with("tk_") && !admin => Ok(Self::denied(s)),
            "wh_new" => Ok(Self::view_of(s, "wh_view", "add")),
            "wh_back" => Ok(Self::view_of(s, "wh_view", "list")),
            "wh_add" => Ok(self.add_webhook(s, typed("wh_url").trim(), typed("wh_secret")).await),
            "wh_delete" => Ok(Self::make_sure(s, "wh_view")),
            "wh_delete_yes" => Ok(self.delete_webhook(s).await),
            "tk_back" => Ok(Self::view_of(s, "tk_view", "list")),
            "tk_revoke" => Ok(Self::make_sure(s, "tk_view")),
            "tk_revoke_yes" => Ok(self.change_token(s, false).await),
            "tk_restore" => Ok(self.change_token(s, true).await),
            "tk_ask" => {
                let Some((id, name)) = s.inner.lock().unwrap().account.needs_act.take() else { return Ok(Patch::new()) };
                Ok(self.ask_act(s, "admin.lock", &id.to_string(), serde_json::json!({}), format!("{name} (id {id})")).await)
            }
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
            "Blocked: this account cannot use KOVAL."
        } else if t.oidc {
            "Revoking blocks this account. You can restore it later."
        } else {
            "Revoking ends this break-glass token for good."
        };
        let kind = if t.oidc { "Account" } else { "Break-glass token" };
        let mut p = view::cleared();
        p.extend(patch! { "tk_view" => "one", "tk_sel" => format!("{kind} {} (id {})", clean(&t.name, 40), t.id), "tk_can" => can, "tk_warn" => warn });
        p
    }

    /// Enters a screen: everything typed or shown before is gone, the page says "Loading..." and the
    /// session is watched instead of the build list. False: the session no longer exists.
    pub(super) async fn enter_screen(self: &Arc<Self>, s: &Arc<Session>, screen: Screen, mut p: Patch) -> bool {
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
            Err(e) => {
                // whatever answered must not be able to put the secret on screen
                let e = e.without_secret(secret);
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
    pub(super) fn late(&self, s: &Session, what: &str, e: &KovalError) -> Patch {
        if e.code == ErrorCode::Unauthorized {
            return self.failed(s, e);
        }
        // Room for a refusal that names the command to use instead.
        patch! { "error" => clean(&format!("{what}: {} ({})", e.message, e.code.code()), 300) }
    }

    /// No account screen for this login: the entry goes too.
    fn denied(s: &Session) -> Patch {
        s.inner.lock().unwrap().account.admin = false;
        let mut p = view::cleared();
        p.extend(patch! { "screen" => "tokens", "tk_view" => "denied", "tk_note" => "", "tokens" => NONE, "is_admin" => false, "error" => NOT_ADMIN });
        p
    }

    async fn open_tokens(self: &Arc<Self>, s: &Arc<Session>, done: &str) -> Patch {
        let nav = s.nav();
        let (admin, notice) = {
            let mut i = s.inner.lock().unwrap();
            (i.account.admin, i.account.notice.take())
        };
        let done = notice.unwrap_or_else(|| done.to_string());
        let first = patch! { "screen" => "tokens", "tk_view" => "list", "tk_note" => "Loading...", "tokens" => NONE, "tk_info" => done };
        if !self.enter_screen(s, Screen::Tokens, first).await {
            return Patch::new();
        }
        if !admin {
            return Self::denied(s);
        }
        let got = self.ask(s, |c| c.list_tokens()).await;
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

    /// Revoke (after the confirmation) or restore the open row.
    async fn change_token(self: &Arc<Self>, s: &Arc<Session>, restore: bool) -> Patch {
        let id = if restore {
            // only a blocked account can come back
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
            if restore { self.ask(s, move |c| c.restore_token(id)).await.map_err(Refusal::from) } else { self.block(s, id).await }
        };
        if s.nav() != nav {
            let Err(Refusal { e, .. }) = got else { return Patch::new() };
            let what = if restore { "The account was not restored" } else { "The account was NOT blocked" };
            s.inner.lock().unwrap().account.notice = Some(format!("{what}: {}", clean(&e.message, 250)));
            return self.late(s, what, &e);
        }
        match got {
            Ok(()) => self.open_tokens(s, if restore { "Restored: the account can use KOVAL again." } else { "Revoked." }).await,
            Err(no) if no.e.code == ErrorCode::Forbidden => Self::denied(s),
            Err(Refusal { e, reason, .. }) => {
                let mut p = view::cleared();
                p.extend(self.failed(s, &e));
                p.entry("tk_view").or_insert_with(|| "list".into());
                // The server names the act that does it; asking gives nothing yet.
                if reason == "admin_lock" {
                    let mut i = s.inner.lock().unwrap();
                    let name = i.account.tokens.iter().find(|t| t.id == id).map(|t| clean(&t.name, 40)).unwrap_or_default();
                    i.account.needs_act = Some((id, name));
                    p.insert("tk_can".into(), "ask".into());
                }
                p
            }
        }
    }

    async fn block(&self, s: &Session, id: i64) -> Result<(), Refusal> {
        self.act(s, By::Administrator, reqwest::Method::DELETE, &format!("/admin/tokens/{id}"), None).await.map(drop).map_err(|no| Refusal { e: Box::new(plain(*no.e)), ..no })
    }
}
