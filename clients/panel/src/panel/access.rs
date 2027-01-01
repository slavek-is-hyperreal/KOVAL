//! Who asks for a role here, and the invitation passwords with which people may
//! ask (docs/roles.md, "Somebody asks for access"). Nothing here gives a role,
//! and the screens say so. The name and address in a request were typed by a
//! stranger; the number is shown whole or not at all, because a cut one would
//! be another person's.

use super::account::{Busy, Screen};
use super::page::{fields, lang, whole, In, Pages, Sheet, LINES, WIDTH};
use super::{By, Inner, Panel, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::access::{moment, refused, AccessRequest, AccessRequests, Invitation, NewInvitation};
use koval_client::lang::Text;
use koval_client::{text, ErrorCode};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Between two questions for the first screen: KOVAL counts them by the minute.
const COUNT_EVERY: Duration = Duration::from_secs(60);

#[derive(Default, Clone, Copy, PartialEq)]
enum Look {
    #[default]
    Requests,
    Request(i64),
    Invitations,
    Invitation(i64),
    /// The form for a new one.
    New,
}

/// What the first screen knows of requests that wait.
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Waiting {
    /// Nobody here may know.
    #[default]
    NotAsked,
    Count(usize),
    /// Asked, and no answer: that is not "nobody".
    Unknown,
}

#[derive(Default)]
pub(super) struct State {
    /// This person has `invite.write` for everybody.
    pub may: bool,
    pub waiting: Waiting,
    counted: Option<Instant>,
    look: Look,
    loading: bool,
    problem: Option<String>,
    requests: Option<AccessRequests>,
    invitations: Vec<Invitation>,
    pages: Pages,
    /// Putting away or withdrawing was pressed once.
    sure: bool,
    /// Its password is shown now. It leaves the memory with the screen.
    made: Option<NewInvitation>,
    said: Option<Text>,
}

impl State {
    /// Off the screen nothing of a password stays.
    pub fn leave(&mut self) {
        (self.made, self.sure) = (None, false);
    }

    fn request(&self) -> Option<&AccessRequest> {
        let Look::Request(id) = self.look else { return None };
        self.requests.iter().flat_map(|r| &r.requests).find(|r| r.id == id)
    }

    fn invitation(&self) -> Option<&Invitation> {
        let Look::Invitation(id) = self.look else { return None };
        self.invitations.iter().find(|i| i.id == id)
    }

    /// The text from its beginning, also in another language.
    pub fn again(&mut self, l: In) {
        self.pages = match self.request() {
            Some(r) => Pages::new(&told(r, self.requests.as_ref().is_some_and(|r| r.mail_server), l), LINES),
            None => Pages::default(),
        };
    }

    fn take(&mut self, r: AccessRequests) {
        (self.waiting, self.counted) = (Waiting::Count(r.requests.len()), Some(Instant::now()));
        self.requests = Some(r);
    }
}

/// The entry for the role file in lines that fit the page. `None`: it does not
/// fit, or is no entry as this panel knows them.
fn entry(r: &AccessRequest) -> Option<String> {
    let v: Value = serde_json::from_str(&r.role_entry).ok()?;
    let all = v.as_object().filter(|o| o.len() == 3 && o["subject"] == r.subject.as_str())?;
    let lines = [format!("  \"subject\": {},", all.get("subject")?), format!("  \"koval_roles\": {},", all.get("koval_roles")?), format!("  \"note\": {}", all.get("note")?)];
    let text = format!("{{\n{}\n}}", lines.join("\n"));
    (lines.iter().all(|l| l.is_ascii() && l.len() <= WIDTH)).then(|| whole(&text))?
}

fn told(r: &AccessRequest, mail_server: bool, l: In) -> String {
    let quoted = |s: &Option<String>| s.as_deref().map_or_else(|| l.say(text!("none")), |s| format!("\"{}\"", clean(&s.replace('"', "'"), 80)));
    let vouched = if r.email_verified { text!("the provider says that it checked the address") } else { text!("the address is NOT checked") };
    let label = r.invitation_label.as_deref().filter(|x| !x.is_empty()).map(|x| format!(" \"{}\"", clean(&x.replace('"', "'"), 80))).unwrap_or_default();
    // Alone in its line: the page for a phone breaks a longer word, and a number
    // of a provider such as Keycloak is as long as that line.
    let mut out = match entry(r) {
        Some(_) => vec![l.say(text!("Their number; the person you invited sees the same:\n{number}\n", number = &r.subject))],
        None => vec![],
    };
    out.push(match entry(r) {
        Some(e) => l.say(text!("For \"people\" in the role file; write a role into the empty brackets:\n{entry}", entry = e)),
        None => l.say(text!("! The line for the role file does not fit this page and is not shown in part, because a cut number is another person's. Whole: koval admin access requests")),
    });
    out.push(l.say(text!("\nKOVAL gives no role by itself. Root writes this into the role file on the server and loads it. A server without a role file takes roles from the identity provider: give it there.")));
    out.push(l.say(text!("\nSays to be: {name}, {email} ({vouched}). Anybody can type a name; compare the number.", name = quoted(&r.name), email = quoted(&r.email), vouched)));
    out.push(l.say(text!("Provider:   {issuer}", issuer = clean(&r.issuer, 200))));
    out.push(l.say(text!("Invitation: {invitation}{label}, made by account {by}", invitation = r.invitation, label, by = r.invited_by)));
    out.push(l.say(match (r.mail.as_deref(), mail_server) {
        (Some("sent"), _) => text!("Mail:       sent"),
        (Some("waiting"), _) => text!("Mail:       waits to be sent"),
        (Some("failed"), _) => text!("Mail:       could NOT be sent"),
        (_, false) => text!("Mail:       none, this server has no mail server"),
        _ => text!("Mail:       none yet"),
    }));
    out.join("\n")
}

fn state(i: &Invitation) -> (Text, &'static str) {
    match i.state.as_str() {
        "open" => (text!("open"), "s-queued"),
        "used" if i.note.as_deref() == Some("reused") => (text!("used TWICE"), "s-failed"),
        "used" => (text!("used"), "s-done"),
        "withdrawn" => (text!("withdrawn"), "c-dim"),
        "expired" => (text!("too old"), "c-dim"),
        other => (Text::verbatim(clean(other, 10)), "c-dim"),
    }
}

/// The line on the first screen, and a shorter one for a phone.
pub(super) fn attention(i: &Inner) -> Option<(Text, Text)> {
    match i.access.waiting {
        Waiting::Count(n) if n > 0 => Some((text!("People who ask for a role here: {count}. Look at it", count = n), text!("People ask for a role: {count}", count = n))),
        Waiting::Unknown => Some((text!("? Does somebody ask for a role here? NOT known: KOVAL did not answer"), text!("? Who asks for a role: not known"))),
        _ => None,
    }
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, a) = (lang(i), &i.access);
    let mut s = Sheet { can: vec![if a.look == Look::Requests { "server" } else { "back" }], ..Sheet::default() };
    if a.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &a.problem {
        s.bad = why.clone();
        s.can.push("refresh");
        return s;
    }
    if let Some(made) = &a.made {
        s.can = vec!["back"];
        s.head = l.say(text!("Invitation {id}, for one person, until {until}", id = made.id, until = moment(made.expires_at)));
        s.big = clean(&made.password, 40);
        s.text = l.say(text!("The password is shown only now. Give it to that one person and to nobody else."));
        s.note = l.say(text!("They sign in here in the panel, or with: koval access request. It works once and gives no right: it only lets them ask, and you see the request."));
        return s;
    }
    let said = a.said.as_ref().map(|t| l.say(t.clone()));
    match a.look {
        Look::Requests => {
            let Some(r) = &a.requests else { return s };
            s.table = "requests";
            s.rows = r.requests.iter().take(200).map(|r| json!({"id": r.id.to_string(), "cells": [{"t": clean(moment(r.made_at).get(5..16).unwrap_or(""), 11), "c": "c-dim"}, clean(&r.subject, 40), {"t": clean(r.invitation_label.as_deref().unwrap_or(""), 20), "c": "c-dim"}]})).collect();
            s.head = said.unwrap_or_else(|| l.say(if r.requests.is_empty() { text!("Nobody asks for a role here now") } else { text!("They are signed in, have no role here, and ask for one") }));
            if let Some(why) = &r.mail_trouble {
                s.bad = l.say(text!("A letter about a request could not be sent: {why}", why = clean(why, 120)));
            }
            s.note = l.say(text!("Whoever has an invitation password from an administrator can ask. KOVAL gives no role by itself: root writes the role file on the server, or the role is given at the identity provider."));
            s.can.extend(["invitations", "refresh"]);
        }
        Look::Request(id) => {
            let Some(r) = a.request() else { return s };
            s.at = id.to_string();
            s.head = l.say(text!("Request {id} of {when}", id, when = moment(r.made_at)));
            if a.sure {
                s.bad = l.say(text!("Put it away? It gives no role, and the person is not told. To ask again they need a new invitation."));
                s.can.push("yes");
                return s;
            }
            s.text = a.pages.text();
            s.note = a.pages.note(l);
            a.pages.buttons(&mut s.can);
            s.can.push("close");
        }
        Look::Invitations => {
            s.table = "invitations";
            s.rows = a
                .invitations
                .iter()
                .map(|i| {
                    let (word, class) = state(i);
                    json!({"id": i.id.to_string(), "cells": [{"t": l.say(word), "c": class}, i.id.to_string(), clean(&i.label, 34), {"t": clean(moment(i.expires_at).get(5..16).unwrap_or(""), 11), "c": "c-dim"}]})
                })
                .collect();
            s.head = said.unwrap_or_else(|| l.say(if a.invitations.is_empty() { text!("There are no invitations") } else { text!("The invitations of all administrators") }));
            s.note = l.say(text!("An invitation password lets one person ask, once, within seven days. It gives no right. Press one to see it."));
            s.can.extend(["invite", "refresh"]);
        }
        Look::Invitation(id) => {
            let Some(i) = a.invitation() else { return s };
            s.at = id.to_string();
            s.head = l.say(text!("Invitation {id}: {state}", id, state = state(i).0));
            if a.sure {
                s.bad = l.say(text!("Withdraw it? Its password works no more then. A request that was made with it stays."));
                s.can.push("yes");
                return s;
            }
            let mut lines = vec![
                l.say(text!("For whom:  {label}", label = if i.label.is_empty() { l.say(text!("nobody wrote it down")) } else { format!("\"{}\"", clean(&i.label.replace('"', "'"), 80)) })),
                l.say(text!("Made:      {when} by account {by}", when = moment(i.made_at), by = i.made_by)),
                l.say(text!("Good until {when}", when = moment(i.expires_at))),
            ];
            lines.extend(i.used_at.map(|at| l.say(text!("Used:      {when}", when = moment(at)))));
            if i.note.as_deref() == Some("reused") {
                lines.push(l.say(text!("\n! Somebody typed its password again after it was used, so others may know it. It did nothing. Ask the person you invited whether the request is theirs.")));
            }
            s.text = lines.join("\n");
            if i.state == "open" {
                s.can.push("withdraw");
            }
        }
        Look::New => {
            s.head = l.say(text!("A new invitation password, for one person"));
            s.text = l.say(text!("Write down for whom it is; the other administrators see it in the list."));
            s.can.extend(["f_label", "make"]);
        }
    }
    s
}

impl Panel {
    /// For the first screen. Unsigned: nobody pressed anything about it, and a
    /// signature would keep the administrator's part open.
    pub(super) async fn count_requests(&self, s: &Session) {
        {
            let i = s.inner.lock().unwrap();
            if !i.access.may || i.access.counted.is_some_and(|at| at.elapsed() < COUNT_EVERY) {
                return;
            }
        }
        let got = match self.token(s).await {
            Ok(token) => self.koval.get::<AccessRequests>("/admin/access/requests", Some(&token)).await,
            Err(e) => Err(e),
        };
        let a = &mut s.inner.lock().unwrap().access;
        a.counted = Some(Instant::now());
        a.waiting = got.map_or(Waiting::Unknown, |r| Waiting::Count(r.requests.len()));
    }

    async fn access_call<T: DeserializeOwned>(&self, s: &Session, method: Method, path: &str, body: Option<&Value>) -> Result<T, Refusal> {
        let (v, _) = self.act(s, By::Administrator, method, path, body).await?;
        serde_json::from_value(v).map_err(|_| Refusal::bad())
    }

    pub(super) async fn open_access(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        self.access_at(s, Look::Requests, None).await
    }

    /// Goes to a list and asks KOVAL anew.
    async fn access_at(self: &Arc<Self>, s: &Arc<Session>, look: Look, said: Option<Text>) -> Patch {
        {
            let a = &mut s.inner.lock().unwrap().access;
            if !a.may {
                return Patch::new();
            }
            *a = State { may: true, waiting: a.waiting, counted: a.counted, look, loading: true, said, ..State::default() };
        }
        if !self.open(s, Screen::Access, "access").await {
            return Patch::new();
        }
        let nav = s.nav();
        let (requests, invitations) = match look {
            Look::Invitations => (None, Some(self.access_call::<Vec<Invitation>>(s, Method::GET, "/admin/access/invitations", None).await)),
            _ => (Some(self.access_call::<AccessRequests>(s, Method::GET, "/admin/access/requests", None).await), None),
        };
        if s.nav() != nav {
            return Patch::new();
        }
        let no = {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let a = &mut i.access;
            a.loading = false;
            let no = match (requests, invitations) {
                (Some(Ok(r)), _) => {
                    a.take(r);
                    None
                }
                (_, Some(Ok(v))) => {
                    a.invitations = v;
                    None
                }
                (Some(Err(no)), _) | (_, Some(Err(no))) => Some(no),
                (None, None) => None,
            };
            a.problem = no.as_ref().map(|no| l.why(no));
            no
        };
        match no {
            Some(no) if no.e.http_status == Some(401) => self.failed(s, &no.e),
            _ => self.draw(s),
        }
    }

    /// Another look at what is known already.
    fn turn_to(&self, s: &Session, look: Look, sure: bool) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let a = &mut i.access;
            (a.look, a.sure, a.said, a.made) = (look, sure, None, None);
            if !sure {
                a.again(l);
            }
        }
        let mut p = self.draw(s);
        p.extend(fields());
        p
    }

    pub(super) async fn access(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        let (look, sure, shows) = {
            let i = s.inner.lock().unwrap();
            (i.access.look, i.access.sure, i.access.made.is_some())
        };
        // A press on an older picture was about another one.
        let same = |id: i64| given("x_at") == id.to_string();
        match (action, look) {
            ("x_refresh", Look::Invitations) => self.access_at(s, look, None).await,
            ("x_refresh", _) => self.open_access(s).await,
            ("x_invitations", _) => self.access_at(s, Look::Invitations, None).await,
            ("x_back", Look::Request(_) | Look::Invitation(_)) if sure => self.turn_to(s, look, false),
            ("x_back", Look::Request(_)) => self.turn_to(s, Look::Requests, false),
            ("x_back", Look::Invitation(_)) => self.turn_to(s, Look::Invitations, false),
            // The list has the new one.
            ("x_back", Look::New) if shows => self.access_at(s, Look::Invitations, None).await,
            ("x_back", Look::New) => self.turn_to(s, Look::Invitations, false),
            ("x_back", Look::Invitations) => self.open_access(s).await,
            ("x_invite_new", Look::Invitations) => self.turn_to(s, Look::New, false),
            ("x_make", Look::New) if !shows => self.make_invitation(s, given("x_label")).await,
            ("x_next" | "x_prev", Look::Request(_)) => {
                s.inner.lock().unwrap().access.pages.turn(action == "x_next");
                self.draw(s)
            }
            ("x_close", Look::Request(id)) | ("x_withdraw", Look::Invitation(id)) if same(id) => self.turn_to(s, look, true),
            ("x_yes", Look::Request(id)) if sure && same(id) => self.end_one(s, look, &format!("/admin/access/requests/{id}")).await,
            ("x_yes", Look::Invitation(id)) if sure && same(id) => self.end_one(s, look, &format!("/admin/access/invitations/{id}")).await,
            (a, Look::Requests | Look::Invitations) => {
                let Some(id) = a.strip_prefix("x_pick:").and_then(|id| id.parse().ok()) else { return Patch::new() };
                self.turn_to(s, if look == Look::Requests { Look::Request(id) } else { Look::Invitation(id) }, false)
            }
            _ => Patch::new(),
        }
    }

    async fn end_one(self: &Arc<Self>, s: &Arc<Session>, look: Look, path: &str) -> Patch {
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.act(s, By::Administrator, Method::DELETE, path, None).await
        };
        let request = matches!(look, Look::Request(_));
        let (list, done) = if request { (Look::Requests, text!("It is put away. Nobody has a role by that.")) } else { (Look::Invitations, text!("It is withdrawn: its password works no more.")) };
        let no = match got {
            Ok(_) if s.nav() == nav => return self.access_at(s, list, Some(done)).await,
            Ok(_) => return Patch::new(),
            Err(no) if no.e.http_status == Some(401) => return self.failed(s, &no.e),
            Err(no) => no,
        };
        let l = lang(&s.inner.lock().unwrap());
        // Another administrator was first, or it was used meanwhile.
        if no.e.code == ErrorCode::NotFound && s.nav() == nav {
            return self.access_at(s, list, Some(text!("It was not open any more, and nothing was done. This is the list now"))).await;
        }
        let why = l.why(&no);
        patch! { "error" => l.say(if request { text!("The request was NOT put away: {why}", why) } else { text!("The invitation was NOT withdrawn: {why}", why) }) }
    }

    async fn make_invitation(self: &Arc<Self>, s: &Arc<Session>, label: &str) -> Patch {
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.access_call::<NewInvitation>(s, Method::POST, "/admin/access/invitations", Some(&json!({"label": label}))).await
        };
        let here = s.nav() == nav;
        let l = lang(&s.inner.lock().unwrap());
        match got {
            Ok(made) if here => {
                s.inner.lock().unwrap().access.made = Some(made);
                let mut p = self.draw(s);
                p.extend(fields());
                p
            }
            // Nobody has seen its password, so it is of use to nobody.
            Ok(made) => match self.act(s, By::Administrator, Method::DELETE, &format!("/admin/access/invitations/{}", made.id), None).await {
                Ok(_) => Patch::new(),
                Err(_) => patch! { "error" => l.say(text!("Invitation {id} was made and nobody has seen its password. Withdraw it: More, Access, Invitations", id = made.id)) },
            },
            Err(no) if no.e.http_status == Some(401) => self.failed(s, &no.e),
            Err(no) => {
                let why = match refused(&no.reason) {
                    Some(t) => l.say(t),
                    None if matches!(no.e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) => l.say(text!("The answer was lost. Perhaps there is an invitation now whose password nobody has seen: look at the list, and withdraw it.")),
                    None => l.why(&no),
                };
                patch! { "error" => why }
            }
        }
    }
}
