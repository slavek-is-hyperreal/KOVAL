//! `koval admin root`: what root has done on the server itself, past the
//! administrators (`docs/emergency.md`). Each administrator is told after every
//! command until that person has read it here.

use crate::render::{Output, Painter, Renderer};
use koval_client::error::KovalError;
use koval_client::text::one_line;
use koval_client::{tr, word, ApiClient, RootAct};
use serde_json::{json, Value};
use std::io::IsTerminal as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// How many the server's last answer spoke of.
pub static UNSEEN: LazyLock<Arc<AtomicU64>> = LazyLock::new(Default::default);

#[derive(Debug, Clone)]
pub struct Read {
    pub acts: Vec<RootAct>,
}

/// `all`: also what was seen before.
pub fn run(api: &ApiClient, all: bool, r: &Renderer) -> Result<Option<Output>, KovalError> {
    let read = Read { acts: api.root_acts(all)? };
    let ids: Vec<i64> = read.acts.iter().map(|a| a.id).collect();
    let out = Output::RootActs(read);
    // A program that reads it has shown it to nobody.
    if all || r.mode.json || !std::io::stdout().is_terminal() {
        return Ok(Some(out));
    }
    r.emit(&out);
    seen(api, &ids, r);
    Ok(None)
}

/// After the acts were printed: this person has seen them.
fn seen(api: &ApiClient, ids: &[i64], r: &Renderer) {
    if ids.is_empty() {
        return;
    }
    match api.root_acts_seen(ids) {
        Ok(Some(left)) => UNSEEN.store(left, Ordering::Relaxed),
        Ok(None) => {
            eprintln!("{} {}", r.painter().yellow(word!("Note:")), tr!("this is shown again until you read it with the administrator's part open: koval unlock, then koval admin root. So nobody who only has your sign-in can hide it from you."));
            // Said just now.
            UNSEEN.store(0, Ordering::Relaxed);
        }
        // It goes on being told.
        Err(_) => {}
    }
}

/// After a command, for people, on stderr.
pub fn warn(r: &Renderer) {
    let count = UNSEEN.load(Ordering::Relaxed);
    if count > 0 && !r.mode.json {
        eprintln!("{} {}", r.painter().red(word!("ATTENTION:")), tr!("root has acted on the server past the administrators ({count}), and you have not seen it yet: koval admin root", count));
    }
}

impl Read {
    pub fn to_json(&self) -> Value {
        json!({"count": self.acts.len(), "acts": self.acts})
    }

    pub fn to_human(&self, p: Painter) -> String {
        if self.acts.is_empty() {
            return tr!("Root has done nothing here that you have not seen. All of it: koval admin root --all\n");
        }
        let polish = koval_client::lang::current().code() == "pl";
        let mut out = String::new();
        let mut acts = self.acts.iter().peekable();
        while let Some(a) = acts.next() {
            let at = one_line(&a.at);
            // What came with one release stands in one line.
            if let Some(release) = &a.release {
                let mut names = vec![one_line(&a.name)];
                while let Some(b) = acts.next_if(|b| b.release.as_ref() == Some(release)) {
                    names.push(one_line(&b.name));
                }
                out += &tr!("{at}  by the list of the release {release}: {names}\n", at, release = one_line(release), names = names.join(", "));
                continue;
            }
            let (act, name) = (one_line(&a.act), one_line(&a.name));
            let head = match &a.sudo_claims {
                Some(sudo) => tr!("{at}  {act}  {name}, by ROOT ON THE SERVER; sudo says {sudo} (a claim)", at, act, name, sudo = one_line(sudo)),
                None => tr!("{at}  {act}  {name}, by ROOT ON THE SERVER", at, act, name),
            };
            out += &format!("{}\n", p.red(&head));
            for line in if polish { &a.text.pl } else { &a.text.en }.split('\n').filter(|l| !l.trim().is_empty()) {
                out += &format!("    {}\n", one_line(line));
            }
        }
        out
    }
}
