//! Reading and approving an act in the panel itself, for a panel with a key of
//! its own (docs/api.md, "The panel's own key") and a person with a phone code.
//! The way recommended first stays `koval approve`: there the text does not pass
//! through this program. The text is shown as KOVAL sent it, whole or not at
//! all; the word and a new code count only after its last page was there. No
//! code is kept: it goes into one request and leaves the page.

use super::acts::Stands;
use super::account::Busy;
use super::page::{fields, lang, moment, whole, In, Pages, Sheet, WIDTH};
use super::{By, Inner, Panel, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::client::{ShownAct, Signer};
use koval_client::lang::Text;
use koval_client::{text, ErrorCode, KovalError};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The key of the panel. `server`: the server's name as proofs hold it.
pub trait PanelKey: Send + Sync {
    /// Proves that a request comes from this panel, and nothing more.
    fn signer(&self, server: &str) -> Arc<dyn Signer>;
    /// A fresh key for one session, in memory only.
    fn session(&self) -> Result<Arc<dyn SessionKey>, KovalError>;
}

pub trait SessionKey: Send + Sync {
    fn public_key(&self) -> Vec<u8>;
    fn signer(&self, server: &str) -> Arc<dyn Signer>;
}

/// The panel's own key and that of one session, as koval-client makes them.
pub struct Held<K>(pub Arc<K>);

impl PanelKey for Held<koval_client::panel_key::PanelKey> {
    fn signer(&self, server: &str) -> Arc<dyn Signer> {
        self.0.signer(server)
    }
    fn session(&self) -> Result<Arc<dyn SessionKey>, KovalError> {
        Ok(Arc::new(Held(koval_client::panel_key::Session::new()?)))
    }
}

impl SessionKey for Held<koval_client::panel_key::Session> {
    fn public_key(&self) -> Vec<u8> {
        self.0.public_key().to_vec()
    }
    fn signer(&self, server: &str) -> Arc<dyn Signer> {
        self.0.signer(server)
    }
}

/// Lines of the text of an act: under it stand the word and the code.
const TEXT: usize = 7;

#[derive(Default)]
pub(super) struct State {
    /// The server's name; without it nothing can be signed.
    pub server: Option<String>,
    /// The administrator's part of this session is open with this key.
    pub part: Option<Arc<dyn SessionKey>>,
    /// When a person last did something with it.
    used: Option<Instant>,
    /// When KOVAL last took its key.
    taken: Option<Instant>,
    reading: Option<Reading>,
    /// A no was pressed without a code: the field for it is there.
    asks_code: bool,
    /// Wrong codes that somebody typed before the last right one.
    wrong: u64,
}

struct Reading {
    shown: ShownAct,
    pages: Pages,
    /// The text in the reader's language cannot be shown whole.
    hidden: bool,
}

impl Reading {
    fn new(shown: ShownAct, l: In) -> Reading {
        let text = whole(l.of(&shown.text));
        Reading { hidden: text.is_none() || shown.snapshot.is_empty(), pages: Pages::new(&text.unwrap_or_default(), TEXT), shown }
    }

    fn at(&self) -> String {
        format!("{} {}", self.shown.number, self.shown.snapshot)
    }
}

/// As KOVAL counts it.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// So long nobody asks KOVAL whether the part is open still.
const SURE: Duration = Duration::from_secs(60);

impl State {
    /// Forgets a part that KOVAL has closed by now.
    pub fn expire(&mut self) {
        if self.part.is_some() && self.used.is_none_or(|at| at.elapsed() >= IDLE) {
            self.part = None;
        }
    }

    /// The key of the open part, for something that a person does.
    pub fn use_part(&mut self, server: &str) -> Option<Arc<dyn Signer>> {
        self.expire();
        let key = self.part.as_ref()?.signer(server);
        self.used = Some(Instant::now());
        Some(key)
    }

    /// KOVAL took the key of the part a moment ago.
    pub fn is_sure(&self) -> bool {
        self.part.is_some() && self.taken.is_some_and(|at| at.elapsed() < SURE)
    }

    pub fn reads(&self) -> bool {
        self.reading.is_some()
    }

    pub fn stop(&mut self) {
        (self.reading, self.asks_code) = (None, false);
    }

    /// The other language is another text: it is read from its beginning.
    pub fn again(&mut self, l: In) {
        if let Some(r) = self.reading.take() {
            self.reading = Some(Reading::new(r.shown, l));
        }
    }

    pub fn were_they_yours(&self, l: In) -> Option<String> {
        (self.wrong > 0).then(|| l.say(text!("! {count} wrong codes were typed before this one. Were they yours? If not, somebody else is signed in as you: sign out everywhere at your identity provider.", count = self.wrong)))
    }
}

/// As the server compares it.
fn same_word(typed: &str, word: &str) -> bool {
    typed.split_whitespace().collect::<Vec<_>>().join(" ").eq_ignore_ascii_case(word)
}

/// Why KOVAL refused, and what to do. For each word of the server its own sentence.
fn refused(no: &Refusal, number: &str, l: In) -> String {
    let t = match no.reason.as_str() {
        "place" => text!("KOVAL does not take this panel's key (any more). Its administrator has to enter it again. Until then: koval approve {number}", number),
        "part" => text!("The administrator's part has closed. Open it again with a new code."),
        "needs_computer" => text!("Here a phone code is not enough, only the key of a computer counts: koval approve {number}", number),
        "no_factor" => text!("You have no phone code in KOVAL. On a computer that you have added: koval approve {number}", number),
        "wrong_proof" => text!("The code is wrong, or it was used already. Wait until your phone shows the next one."),
        "phone_off" => text!("Your phone code is switched off after ten wrong ones, and has to be set up again. Were they not yours? Then somebody else is signed in as you. On a computer: koval approve {number}", number),
        // Without a number it is about the act and not about the signature.
        "wait" if no.body["wait"].is_null() => text!("Not now. Wait half a minute and take a new code."),
        "word" => text!("The word does not fit. Nothing was done. The next try needs a new code."),
        "right" => text!("Your roles do not have this act."),
        "not_found" => text!("This act is not yours, or it is over."),
        "impossible" => match &no.text {
            Some(both) => text!("KOVAL cannot do it now: {why}", why = clean(l.of(both), 600)),
            None => text!("KOVAL cannot do it now."),
        },
        "failed" => text!("It was approved, but it failed. Nothing was changed; ask for it again."),
        _ => Text::verbatim(l.why(no)),
    };
    l.say(t)
}

/// What stands on the page while an act is read.
pub(super) fn sheet(i: &Inner, l: In) -> Option<Sheet> {
    let (r, a) = (i.approve.reading.as_ref()?, &i.approve);
    let number = &r.shown.number;
    let mut s = Sheet { at: r.at(), can: vec!["acts"], head: l.say(text!("! Act {number}: NOTHING HAS HAPPENED YET. Read it to the end", number)), ..Sheet::default() };
    if r.hidden {
        s.bad = l.say(text!("The text holds signs that this panel cannot show, so it shows nothing of it and takes no approval. Something may be hidden there on purpose."));
        s.text = l.say(text!("koval shows more of them, or says the same:"));
        s.big = format!("koval approve {number}");
        s.can.extend(["refuse", "f_code"]);
        return Some(s);
    }
    s.bad = a.were_they_yours(l).unwrap_or_default();
    s.text = r.pages.text();
    r.pages.buttons(&mut s.can);
    s.can.push("refuse");
    s.can.push("not_mine");
    let from = if r.shown.address.is_empty() { String::new() } else { l.say(text!("The request came from the address {address}.", address = clean(&r.shown.address, 60))) };
    if r.pages.read() {
        s.can.extend(["f_word", "f_code", "approve"]);
        s.big = clean(&r.shown.word, WIDTH - 4);
        s.note = l.say(text!("To approve, type this word and a NEW code; the one that opened the text does not count. {from}", from));
    } else {
        if a.asks_code {
            s.can.push("f_code");
        }
        s.note = [r.pages.note(l), from].join(" ");
    }
    Some(s)
}

impl Panel {
    /// The session has a place at KOVAL: its requests are signed.
    pub(super) async fn take_place(&self, s: &Session) {
        if self.key.is_none() {
            return;
        }
        // Without a signature: KOVAL knows a person from their first request on.
        let got = self.factors(s).await;
        s.inner.lock().unwrap().approve.server = got.ok().map(|f| f.server());
    }

    /// A key that KOVAL does not take (any more): a part that has ended, or a
    /// panel's key that nobody has entered there. It is forgotten, so that the
    /// next request goes without it. False: there was none.
    fn forget_key(&self, s: &Session, by: By) -> bool {
        let mut i = s.inner.lock().unwrap();
        by != By::Itself && i.approve.part.take().is_some() || i.approve.server.take().is_some()
    }

    /// A call that needs no key, but is signed while there is one. A refused key
    /// means that nothing was done, so it is asked again with the next one.
    /// Also given: whether it was signed.
    pub(super) async fn act(&self, s: &Session, by: By, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<(Value, bool), Refusal> {
        loop {
            let token = self.token(s).await?;
            let signer = self.signer(s, by);
            match self.koval.act(signer.as_deref(), &token, method.clone(), path, body).await {
                Ok((v, unwritten)) => {
                    let mut i = s.inner.lock().unwrap();
                    i.account.unwritten |= unwritten;
                    if by != By::Itself {
                        i.approve.taken = Some(Instant::now());
                    }
                    return Ok((v, signer.is_some()));
                }
                Err(no) if signer.is_some() && matches!(no.reason.as_str(), "part" | "place") && self.forget_key(s, by) => {
                    // What waits is told to nobody without a key, and the
                    // question would be a refusal in the event log.
                    if path == "/acts" && body.is_none() && !self.placed(s) {
                        return Err(no);
                    }
                }
                Err(no) => return Err(no),
            }
        }
    }

    /// One signed call. A part that KOVAL has closed is forgotten here too.
    pub(super) async fn signed(&self, s: &Session, path: &str, body: &Value) -> Result<Value, Refusal> {
        let token = self.token(s).await?;
        let got = self.koval.call(self.signer(s, By::Person).as_deref(), &token, reqwest::Method::POST, path, Some(body)).await;
        let mut i = s.inner.lock().unwrap();
        match got {
            Ok(did) => {
                i.account.unwritten |= did.unwritten;
                i.approve.wrong = did.wrong_codes;
                Ok(did.answer)
            }
            Err(no) => {
                if no.reason == "part" {
                    i.approve.part = None;
                }
                i.approve.wrong = no.wrong_codes;
                Err(no)
            }
        }
    }

    /// The text of the act on the screen: with the open part, or with a code
    /// that opens just this text.
    pub(super) async fn read_act(self: &Arc<Self>, s: &Arc<Session>, number: &str, code: &str) -> Patch {
        let (l, open) = {
            let i = s.inner.lock().unwrap();
            (lang(&i), i.approve.part.is_some())
        };
        if !self.placed(s) {
            return Patch::new();
        }
        let body = match (open, is_code(code)) {
            (true, _) => json!({}),
            (false, true) => json!({"proof": {"phone": code}}),
            (false, false) => return patch! { "x_code" => "", "error" => l.say(text!("A code has six digits.")) },
        };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.signed(s, &format!("/acts/{number}/show"), &body).await
        };
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(v) => match serde_json::from_value::<ShownAct>(v) {
                Ok(shown) if shown.number == number => {
                    s.inner.lock().unwrap().approve.reading = Some(Reading::new(shown, l));
                    self.redraw(s)
                }
                _ => patch! { "x_code" => "", "error" => l.trouble(&Refusal::bad().e) },
            },
            Err(no) => self.not_done(s, &no, number, l),
        }
    }

    /// The fields are empty after every try.
    fn redraw(&self, s: &Session) -> Patch {
        let mut p = self.draw(s);
        p.extend(fields());
        p
    }

    fn not_done(&self, s: &Session, no: &Refusal, number: &str, l: In) -> Patch {
        if no.e.http_status == Some(401) {
            return self.failed(s, &no.e);
        }
        if no.reason == "over" {
            let ended = Stands::of(no.body["status"].as_str().unwrap_or(""));
            let mut i = s.inner.lock().unwrap();
            i.approve.stop();
            i.acts.ended(number, ended);
            drop(i);
            return self.redraw(s);
        }
        let mut p = self.redraw(s);
        p.insert("error".into(), refused(no, number, l).into());
        p
    }

    /// The buttons of the text. `at`: what the page showed when it was pressed.
    pub(super) async fn decide(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        let (l, number, snapshot, word, ready) = {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let Some(r) = i.approve.reading.as_mut() else { return Patch::new() };
            match action {
                "x_next" | "x_prev" => {
                    r.pages.turn(action == "x_next");
                    drop(i);
                    return self.draw(s);
                }
                // Another tab, an older text: that press was about something else.
                _ if given("x_at") != r.at() => return Patch::new(),
                _ => {}
            }
            (l, r.shown.number.clone(), r.shown.snapshot.clone(), r.shown.word.clone(), r.pages.read() && !r.hidden)
        };
        let code = given("x_code").to_string();
        let open = s.inner.lock().unwrap().approve.part.is_some();
        let (path, body, end) = match action {
            "x_approve" if !ready => return Patch::new(),
            "x_approve" => {
                // Said here, because a code with a wrong word is used up.
                if !same_word(given("x_word"), &word) {
                    return patch! { "error" => l.say(text!("This is not the word. Nothing was sent; the code is still good.")) };
                }
                if !is_code(&code) {
                    return patch! { "x_code" => "", "error" => l.say(text!("A code has six digits.")) };
                }
                ("approve", json!({"snapshot": snapshot, "word": given("x_word"), "proof": {"phone": code}}), Stands::Approved)
            }
            "x_refuse" | "x_not_mine" => {
                let body = match (open, is_code(&code)) {
                    (true, _) => json!({}),
                    (false, true) => json!({"proof": {"phone": code}}),
                    (false, false) => {
                        // The field is there only after the last page.
                        s.inner.lock().unwrap().approve.asks_code = true;
                        let mut p = self.draw(s);
                        p.insert("error".into(), l.say(text!("Saying no takes a new code too, so that nobody else can do it in your name. Type it and press again.")).into());
                        return p;
                    }
                };
                (if action == "x_refuse" { "refuse" } else { "disown" }, body, Stands::Refused)
            }
            _ => return Patch::new(),
        };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.signed(s, &format!("/acts/{number}/{path}"), &body).await
        };
        let here = s.nav() == nav;
        match got {
            Ok(v) => {
                let mut i = s.inner.lock().unwrap();
                i.approve.stop();
                i.acts.ended(&number, end);
                if path == "disown" {
                    i.acts.disowned(v["ended"].as_u64().unwrap_or(1), v["stopped"] == true);
                }
                drop(i);
                if here { self.redraw(s) } else { Patch::new() }
            }
            Err(no) if no.reason == "changed" => {
                let Ok(now) = serde_json::from_value::<ShownAct>(*no.body.clone()) else { return patch! { "error" => l.trouble(&Refusal::bad().e) } };
                s.inner.lock().unwrap().approve.reading = Some(Reading::new(now, l));
                if !here {
                    return Patch::new();
                }
                let mut p = self.redraw(s);
                p.insert("error".into(), l.say(text!("Something changed meanwhile. NOTHING WAS DONE. This is the text now; read it anew.")).into());
                p
            }
            // An answer that was lost says nothing about what KOVAL did.
            Err(no) if matches!(no.e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) => {
                let said = l.say(text!("Act {number}: the answer was lost. IT IS NOT KNOWN whether it was done. The event log says what happened.", number = &number));
                let mut i = s.inner.lock().unwrap();
                i.approve.stop();
                drop(i);
                let mut p = if here { self.redraw(s) } else { Patch::new() };
                p.insert("error".into(), said.into());
                p
            }
            Err(no) if here => self.not_done(s, &no, &number, l),
            // Silence would read as done.
            Err(no) => patch! { "error" => format!("{number}: {}", refused(&no, &number, l)) },
        }
    }

    /// Opens the administrator's part of this session with a phone code.
    pub(super) async fn open_part(self: &Arc<Self>, s: &Arc<Session>, code: &str) -> Patch {
        use base64::Engine as _;
        let l = lang(&s.inner.lock().unwrap());
        let Some(key) = self.key.clone().filter(|_| self.placed(s)) else { return Patch::new() };
        if !is_code(code) {
            return patch! { "x_code" => "", "error" => l.say(text!("A code has six digits.")) };
        }
        let fresh = match key.session() {
            Ok(k) => k,
            Err(e) => return patch! { "x_code" => "", "error" => l.trouble(&e) },
        };
        let nav = s.nav();
        let body = json!({"key": base64::engine::general_purpose::STANDARD.encode(fresh.public_key()), "level": "full", "phone": code});
        // Signed by the panel's own key, also when an older part is open.
        s.inner.lock().unwrap().approve.part = None;
        let got = {
            let _busy = Busy::new(s);
            self.signed(s, "/parts", &body).await
        };
        if got.is_ok() {
            let mut i = s.inner.lock().unwrap();
            (i.approve.part, i.approve.used, i.approve.taken) = (Some(fresh), Some(Instant::now()), Some(Instant::now()));
        }
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(v) => {
                let until = moment(v["until"].as_str().unwrap_or(""));
                let mut p = self.redraw(s);
                p.insert("x_note".into(), l.say(text!("The administrator's part is open, until {until} at the latest. It ends after 15 minutes without use, and with your sign-in. It approves nothing.", until)).into());
                p
            }
            Err(no) => self.not_done(s, &no, "", l),
        }
    }
}

pub(super) fn is_code(c: &str) -> bool {
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit())
}
