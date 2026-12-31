//! What root did on the server past the administrators (docs/emergency.md),
//! until just this person has looked. One act at a time and whole; what came
//! with one release is one entry. Only what stood on the page to its end is
//! told to KOVAL as seen, and only when the person says so.

use super::account::{Busy, Screen};
use super::page::{lang, moment, In, Pages, whole, Sheet, LINES};
use super::{Inner, Panel, Session};
use crate::view::{clean, patch, Patch};
use koval_client::{text, RootAct};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct State {
    /// As the server's newest answer says.
    pub unseen: u64,
    /// Each entry: one act, or all of one release that stand together.
    entries: Vec<Vec<RootAct>>,
    at: usize,
    pages: Pages,
    /// Everything, also what was seen: newest first.
    all: bool,
    loading: bool,
    problem: Option<koval_client::KovalError>,
    /// KOVAL keeps showing it: it wants the administrator's part open.
    part: bool,
}

fn entries(acts: Vec<RootAct>) -> Vec<Vec<RootAct>> {
    let mut out: Vec<Vec<RootAct>> = Vec::new();
    for a in acts {
        match out.last_mut() {
            Some(last) if a.release.is_some() && last[0].release == a.release => last.push(a),
            _ => out.push(vec![a]),
        }
    }
    out
}

fn told(entry: &[RootAct], l: In) -> String {
    let a = &entry[0];
    if let Some(release) = &a.release {
        let names = entry.iter().map(|a| clean(&a.name, 80)).collect::<Vec<_>>().join(", ");
        return l.say(text!(
            "The list of the release {release} let these in, and no person read their texts:\n{names}\n\nThat is usual after an installation or an update. Was there none? Then ask who has root on the server.",
            release = clean(release, 40), names
        ));
    }
    let sudo = match &a.sudo_claims {
        Some(name) => l.say(text!("sudo gave the name {name}; that is a claim, because root can write any name there.", name = clean(name, 60))),
        None => l.say(text!("sudo gave no name.")),
    };
    let body = whole(l.of(&a.text)).unwrap_or_else(|| l.say(text!("! The text holds signs that this panel cannot show, so nothing of it is shown here. Look at it with: koval admin root")));
    format!("{sudo}\n\n{body}")
}

impl State {
    /// The entry at `at`, from its first page.
    fn show(&mut self, l: In) {
        self.pages = self.entries.get(self.at).map(|e| Pages::new(&told(e, l), LINES)).unwrap_or_default();
    }

    /// Another language: the same act, from its beginning.
    pub fn again(&mut self, l: In) {
        self.show(l);
    }
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, r) = (lang(i), &i.root);
    let mut s = Sheet { can: vec!["server"], ..Sheet::default() };
    if r.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(e) = &r.problem {
        s.head = l.say(text!("What root did on the server"));
        s.bad = l.trouble(e);
        s.can.push("refresh");
        return s;
    }
    let Some(entry) = r.entries.get(r.at) else {
        s.head = l.say(if r.all { text!("Root has done nothing on this server past the administrators.") } else { text!("Root has done nothing here that you have not seen.") });
        s.note = l.say(text!("Root is whoever has all rights on the server itself. Root can do dangerous acts without the approval of a person; each one is told to every administrator, also when the panel was not running."));
        if !r.all {
            s.can.push("history");
        }
        return s;
    };
    let a = &entry[0];
    let place = l.say(text!("{number} of {all}", number = r.at + 1, all = r.entries.len()));
    let head = match (&a.release, entry.len()) {
        (Some(_), n) => l.say(text!("{when}  by the list of a release: {count}", when = moment(&a.at), count = n)),
        (None, _) => l.say(text!("! {when}  ROOT ON THE SERVER: {act}  {name}", when = moment(&a.at), act = clean(&a.act, 24), name = clean(&a.name, 40))),
    };
    if a.release.is_some() { s.head = head } else { s.bad = head }
    if r.part && i.approve.part.is_none() {
        s.note = l.needs_part(i, "koval admin root");
        s.can.push("refresh");
        if i.approve.server.is_some() {
            s.can.extend(["f_code", "open"]);
        }
        return s;
    }
    s.text = r.pages.text();
    r.pages.buttons(&mut s.can);
    if r.at > 0 {
        s.can.push("before");
    }
    if r.at + 1 < r.entries.len() {
        s.can.push("after");
    }
    let mut note = vec![place, r.pages.note(l)];
    if !r.all {
        if r.pages.read() {
            s.can.push("seen");
        } else {
            note.push(l.say(text!("Read it to the end; then you can put it away.")));
        }
    }
    s.note = note.into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join("  ");
    s.at = a.id.to_string();
    s
}

impl Panel {
    pub(super) async fn open_root(self: &Arc<Self>, s: &Arc<Session>, all: bool) -> Patch {
        let nav = s.nav();
        {
            let mut i = s.inner.lock().unwrap();
            i.root = State { unseen: i.root.unseen, all, loading: true, ..State::default() };
        }
        if !self.open(s, Screen::Root, "root").await {
            return Patch::new();
        }
        let got = self.ask(s, move |c| c.root_acts(all)).await;
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(e) = &got {
            if e.code == koval_client::ErrorCode::Unauthorized {
                return self.failed(s, e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.root.loading = false;
            match got {
                Ok(acts) => {
                    if !all {
                        i.root.unseen = acts.len() as u64;
                    }
                    i.root.entries = entries(acts);
                    i.root.show(l);
                }
                Err(e) => i.root.problem = Some(e),
            }
        }
        self.draw(s)
    }

    pub(super) async fn root(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        match action {
            "x_refresh" => {
                let all = s.inner.lock().unwrap().root.all;
                return self.open_root(s, all).await;
            }
            "x_history" => return self.open_root(s, true).await,
            "x_seen" => return self.root_seen(s, given("x_at")).await,
            "x_open" => return self.open_part(s, given("x_code")).await,
            _ => {}
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let r = &mut i.root;
            match action {
                "x_next" => r.pages.turn(true),
                "x_prev" => r.pages.turn(false),
                "x_after" if r.at + 1 < r.entries.len() => {
                    r.at += 1;
                    r.show(l);
                }
                "x_before" if r.at > 0 => {
                    r.at -= 1;
                    r.show(l);
                }
                _ => return Patch::new(),
            }
        }
        self.draw(s)
    }

    /// `at`: the act that the page showed when the button was pressed.
    async fn root_seen(self: &Arc<Self>, s: &Arc<Session>, at: &str) -> Patch {
        let nav = s.nav();
        let ids: Vec<i64> = {
            let i = s.inner.lock().unwrap();
            match i.root.entries.get(i.root.at) {
                Some(e) if !i.root.all && i.root.pages.read() && e[0].id.to_string() == at => e.iter().map(|a| a.id).collect(),
                _ => return Patch::new(),
            }
        };
        let got = {
            let _busy = Busy::new(s);
            self.ask(s, move |c| c.root_acts_seen(&ids)).await
        };
        if s.nav() != nav {
            // It goes on being told, so nothing is hidden by silence.
            return Patch::new();
        }
        if matches!(got, Ok(None)) {
            // The part may have ended without a word.
            if let Err(e) = self.look_at_part(s).await {
                return self.failed(s, &e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            match got {
                Ok(Some(left)) => {
                    let r = &mut i.root;
                    r.unseen = left;
                    r.entries.remove(r.at);
                    r.at = r.at.min(r.entries.len().saturating_sub(1));
                    r.show(l);
                }
                Ok(None) => i.root.part = true,
                Err(e) if e.code == koval_client::ErrorCode::Unauthorized => {
                    drop(i);
                    return self.failed(s, &e);
                }
                Err(e) => {
                    let said = l.say(text!("Not put away: {why}", why = l.trouble(&e)));
                    return patch! { "error" => said };
                }
            }
        }
        self.draw(s)
    }
}
