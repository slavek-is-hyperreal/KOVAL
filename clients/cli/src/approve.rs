//! Dangerous acts: `koval approve` for the person, `koval act` for whoever
//! asks (`docs/frontends.md`).
//!
//! `approve` takes the text from the server itself, whoever sent the person
//! here, and signs exactly what it has shown. The key is opened for this one
//! command; the part of `koval unlock` cannot approve anything.

use crate::render::Output;
use crate::tty::Terminal;
use clap::{Args, Subcommand};
use koval_client::client::{ApprovedAct, AskedAct, Opened, ShownAct, Signer, WaitingAct};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text::one_line;
use koval_client::{text, tr, ApiClient, Config, ExitCode};
use koval_provenance::proof::{Act, FactorKey, Level, Person, Request, RequestSigner};
use std::time::{Duration, Instant};

#[derive(Args, Debug)]
pub struct ApproveArgs {
    /// The number of the act; without it, what waits for you is listed
    pub number: Option<String>,
    /// Say no to it
    #[arg(long, requires = "number")]
    pub refuse: bool,
    /// You did not ask for it: everything its program asked for ends, and it cannot ask you again for a day
    #[arg(long, requires = "number", conflicts_with = "refuse")]
    pub not_mine: bool,
}

#[derive(Args, Debug)]
pub struct ActArgs {
    #[command(subcommand)]
    pub command: ActCommand,
}

#[derive(Subcommand, Debug)]
pub enum ActCommand {
    /// Ask for a dangerous act. Nothing happens until you approve it: koval approve
    Ask {
        /// Its name, such as rights.grant (docs/frontends.md)
        act: String,
        /// What it is about, such as the number of an account
        object: String,
        /// Further values, a JSON object
        #[arg(long, value_name = "JSON")]
        values: Option<String>,
    },
    /// Wait until an act that was asked for is approved, refused or over
    Wait {
        number: String,
        /// Seconds
        #[arg(long, default_value_t = 1200)]
        timeout: u64,
    },
}

/// What became of an act.
#[derive(Debug, Clone)]
pub struct Ended {
    pub number: String,
    /// A word of the server: `approved`, `refused`, `expired`, `failed`, `waiting`.
    pub status: String,
    pub exit: ExitCode,
}

impl Ended {
    fn done(number: &str, status: &str) -> Output {
        Output::ActEnded(Ended { number: number.into(), status: status.into(), exit: ExitCode::Ok })
    }

    pub fn to_human(&self) -> String {
        let number = one_line(&self.number);
        match self.status.as_str() {
            "approved" => tr!("{number}: approved, and it is done.\n", number),
            "refused" => tr!("{number}: refused. Nothing has happened.\n", number),
            "expired" => tr!("{number}: its time is over. Nothing has happened.\n", number),
            "failed" => tr!("{number}: approved, but it failed. Nothing was changed; ask for it anew.\n", number),
            _ => tr!("{number}: nothing was done, it still waits.\n", number),
        }
    }
}

fn is_number(number: &str) -> Result<(), KovalError> {
    if number.len() == 6 && number.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    Err(KovalError::new(ErrorCode::UsageGeneric, text!("the number of an act has six digits")))
}

/// The key of a part that this process opened for itself.
struct Own {
    signer: RequestSigner,
    server: String,
}

impl Signer for Own {
    fn sign(&self, method: &str, path: &str, body: [u8; 48], token: [u8; 48]) -> Result<Option<String>, KovalError> {
        self.signer
            .sign(&Request { method, path, body, token, server: &self.server }, crate::computer::now())
            .map(Some)
            .map_err(|_| KovalError::new(ErrorCode::LocalIo, text!("the key of the open part gave no proof")))
    }
}

/// `signed`: with the part of `koval unlock`, if one is open. `bare`: without.
pub fn approve(config: &Config, signed: &ApiClient, bare: ApiClient, agent: bool, a: ApproveArgs) -> Result<Output, KovalError> {
    if let Some(n) = &a.number {
        is_number(n)?;
    } else if let Some(all) = signed.waiting_acts()? {
        return Ok(Output::Acts(all));
    }
    let (mut person, locked, view) = crate::helper::ready(config, &bare, agent)?;
    let password = person.ask(&tr!("Password of the key on this computer:"), true)?;
    let key = locked.unlock(&password)?;
    drop(password);
    let me = Person { issuer: &view.person.issuer, subject: &view.person.subject };
    let server = &view.server();
    let api = open(bare, &mut person, &key, me, server)?;
    let done = match &a.number {
        None => api.waiting_acts().map(|all| Output::Acts(all.unwrap_or_default())),
        Some(n) if a.refuse || a.not_mine => api.end_act(n, a.not_mine).map(|()| Ended::done(n, "refused")),
        Some(n) => decide(&api, &mut person, &key, me, server, n),
    };
    // It would end by itself; what went wrong before is what counts.
    let _ = api.close_part();
    done
}

/// Opens a part for this command alone.
fn open(bare: ApiClient, person: &mut Terminal, key: &FactorKey, me: Person, server: &str) -> Result<ApiClient, KovalError> {
    let mut waits = 0;
    loop {
        let (signer, proof) = FactorKey::from_seed(key.seed())
            .open_part(me, Level::Full, server, crate::computer::now())
            .map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))?;
        match bare.open_part(signer.public_key(), "full", &proof)? {
            Opened::Yes(_) => return Ok(bare.signed_by(std::sync::Arc::new(Own { signer, server: server.to_string() }))),
            Opened::Wait(s) if waits < 3 => {
                waits += 1;
                person.say(&tr!("The server has just started; trying again in {s} s.", s));
                std::thread::sleep(Duration::from_secs(s.min(60)));
            }
            other => return Err(crate::helper::not_opened(other)),
        }
    }
}

/// How often a text or a word may come out differently.
const TRIES: usize = 5;

fn decide(api: &ApiClient, person: &mut Terminal, key: &FactorKey, me: Person, server: &str, number: &str) -> Result<Output, KovalError> {
    let mut shown = api.show_act(number)?;
    let mut new = true;
    for _ in 0..TRIES {
        let (lang, text) = read_in(&shown);
        if new {
            show(person, &shown, text)?;
        }
        let typed = person.ask(&tr!("Type {word} to approve this. Enter alone does nothing:", word = one_line(&shown.word)), false)?;
        if typed.trim().is_empty() {
            person.say(&tr!("To refuse it: koval approve {number} --refuse. If you did not ask for it: koval approve {number} --not-mine", number));
            return Ok(Ended::done(number, "waiting"));
        }
        // Said here, because a proof with a wrong word is used up.
        if !same_word(&typed, &shown.word) {
            person.say(&tr!("This is not the word."));
            new = false;
            continue;
        }
        let snapshot = shown.snapshot.strip_prefix("sha384:").and_then(koval_provenance::unhex).and_then(|b| b.try_into().ok());
        let snapshot = snapshot.ok_or_else(|| KovalError::new(ErrorCode::BadResponse, text!("the server sent no digest of the text")))?;
        // The text as it was received and shown, and nothing that was not.
        let act = Act::Approve { wish: number, person: me, snapshot, lang, text };
        let proof = key.sign_act(&act, server, crate::computer::now()).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))?;
        match api.approve_act(number, &shown, &typed, &proof)? {
            ApprovedAct::Done => return Ok(Ended::done(number, "approved")),
            ApprovedAct::Changed(now) => {
                person.say(&tr!("Something changed meanwhile. Nothing was done; this is the text now:"));
                shown = *now;
                new = true;
            }
        }
    }
    Err(KovalError::new(ErrorCode::UsageGeneric, text!("nothing was done; ask again: koval approve {number}", number)))
}

/// As the server compares it.
fn same_word(typed: &str, word: &str) -> bool {
    typed.split_whitespace().collect::<Vec<_>>().join(" ").eq_ignore_ascii_case(word)
}

/// The language in which this person reads, and the text in it.
fn read_in(shown: &ShownAct) -> (&'static str, &str) {
    if koval_client::lang::current().code() == "pl" { ("pl", &shown.text.pl) } else { ("en", &shown.text.en) }
}

/// Shows the text as it is, or not at all: what is signed is what was seen.
fn show(person: &mut Terminal, shown: &ShownAct, text: &str) -> Result<(), KovalError> {
    if text.is_empty() || !koval_client::lang::plain::is_seen_whole(text) {
        return Err(KovalError::new(ErrorCode::BadResponse, text!("the server's text holds characters that cannot be seen, or is empty. Nothing was signed and nothing was done; tell the server's administrator")));
    }
    person.say("");
    person.say(text);
    person.say("");
    if !shown.address.is_empty() {
        person.say(&tr!("The request came from the address {address}.", address = one_line(&shown.address)));
    }
    Ok(())
}

/// `signed` and `bare` as for [`approve`].
pub fn act(signed: &ApiClient, bare: &ApiClient, command: ActCommand) -> Result<Output, KovalError> {
    match command {
        ActCommand::Ask { act, object, values } => {
            let values: serde_json::Value = match values {
                None => serde_json::json!({}),
                Some(v) => serde_json::from_str(&v).map_err(|e| KovalError::new(ErrorCode::UsageGeneric, text!("--values is no JSON: {why}", why = e)))?,
            };
            Ok(Output::ActAsked(signed.ask_act(&act, &object, &values)?))
        }
        ActCommand::Wait { number, timeout } => {
            is_number(&number)?;
            let end = Instant::now() + Duration::from_secs(timeout);
            loop {
                // A wish asked for with an open part is told only to one, and
                // the other way round.
                let status = match signed.act_status(&number) {
                    Err(e) if e.code == ErrorCode::NotFound => bare.act_status(&number),
                    other => other,
                };
                let exit = match status {
                    Err(e) if e.code == ErrorCode::RateLimited || e.is_temporary() => None,
                    Err(e) => return Err(e),
                    Ok(s) => match s.as_str() {
                        "waiting" => None,
                        "approved" => Some((s, ExitCode::Ok)),
                        "refused" => Some((s, ExitCode::Policy)),
                        "expired" => Some((s, ExitCode::Timeout)),
                        _ => Some((s, ExitCode::BuildFailed)),
                    },
                };
                if let Some((status, exit)) = exit {
                    return Ok(Output::ActEnded(Ended { number, status, exit }));
                }
                if Instant::now() >= end {
                    return Ok(Output::ActEnded(Ended { number, status: "waiting".into(), exit: ExitCode::Pending }));
                }
                std::thread::sleep(Duration::from_millis(2500));
            }
        }
    }
}

pub fn asked_human(a: &AskedAct) -> String {
    let text = if koval_client::lang::current().code() == "pl" { &a.text.pl } else { &a.text.en };
    let (number, until) = (one_line(&a.number), one_line(&a.until));
    let mut out = tr!("NOTHING HAS HAPPENED YET. Approve it before {until}: koval approve {number}\n", until, number) + &one_line(text) + "\n";
    if let Some(link) = &a.link {
        out += &tr!("Or in the panel: {link}\n", link = one_line(link));
    }
    out
}

pub fn row(a: &WaitingAct) -> Vec<String> {
    let client = if a.proven { one_line(&a.client) } else { format!("{} ?", one_line(&a.client)) };
    vec![one_line(&a.number), one_line(&a.act), client, one_line(&a.address), one_line(&a.asked_at)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn only_a_text_that_is_seen_whole_is_shown_and_signed() {
        let shown = |en: &str| serde_json::from_value::<ShownAct>(serde_json::json!({"number": "482913", "snapshot": "sha384:", "word": "w", "text": {"en": en, "pl": "Tekst."}, "address": "", "until": ""})).unwrap();
        let path = std::env::temp_dir().join(format!("koval-approve-{}", std::process::id()));
        let mut person = Terminal::into_file(std::fs::File::create(&path).unwrap());
        let mut say = |en: &str| show(&mut person, &shown(en), en).is_ok();
        assert!(say("Block \"\u{2068}\u{5d0} 12\u{2069}\"."));
        for bad in ["", "Remove\u{200b} it.", "\u{1b}[2JAuthorize", "\u{5d0} 12"] {
            assert!(!say(bad), "{bad:?}");
        }
        let said = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(said.contains("\u{2068}\u{5d0} 12\u{2069}"), "the text is shown as it was signed");
        let both = shown("Text.");
        assert_eq!(read_in(&both), ("en", "Text."));
    }

    #[test]
    fn a_word_is_compared_as_the_server_does() {
        assert!(same_word(" account  17 7k2m ", "account 17 7K2M"));
        assert!(!same_word("account 17 7K2", "account 17 7K2M") && !same_word("", "x"));
        assert!(is_number("482913").is_ok());
        for bad in ["", "48291", "4829133", "48291x", "../../"] {
            assert!(is_number(bad).is_err(), "{bad}");
        }
    }
}
