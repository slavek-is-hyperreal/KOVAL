//! `koval access`: somebody who is signed in and has no role here sees their
//! number and asks for one. `koval admin access`: what administrators do about
//! it (`docs/roles.md`). None of it gives a role. Names and addresses in a
//! request were typed by a stranger.

use crate::render::{table, Output, Painter};
use crate::tty::{self, Terminal};
use clap::{Args, Subcommand};
use koval_client::access::{AccessRequest, AccessRequests, Invitation, MyAccess, NewInvitation};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text::one_line;
use koval_client::{lang, text, tr, word, ApiClient};
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// Longer than any password with its dashes.
const LONGEST: u64 = 200;

#[derive(Args, Debug)]
pub struct AccessArgs {
    #[command(subcommand)]
    pub command: Option<AccessCommand>,
}

#[derive(Subcommand, Debug)]
pub enum AccessCommand {
    /// Ask for a role with the invitation password that an administrator gave you. It is asked for at the terminal and works once
    Request {
        /// File that holds the password (one line); - reads it from standard input
        #[arg(long, value_name = "FILE")]
        password_file: Option<String>,
    },
}

#[derive(Args, Debug)]
pub struct AdminAccessArgs {
    #[command(subcommand)]
    pub command: AdminAccessCommand,
}

#[derive(Subcommand, Debug)]
pub enum AdminAccessCommand {
    /// Who asks for a role, each with the line for the role file. KOVAL gives no role by itself
    Requests {
        /// In --json also the name and the address, which a stranger typed
        #[arg(long)]
        foreign: bool,
    },
    /// Put a request away. It gives nothing, and the person is not told
    Close { id: i64 },
    /// Make an invitation password for one person, good once within seven days. It is shown this one time
    Invite {
        /// Whom it is for; the other administrators see it
        #[arg(long, value_name = "TEXT", default_value = "")]
        label: String,
    },
    /// The invitations of everybody, without their passwords
    Invitations,
    /// End an open invitation: its password works no more
    Withdraw { id: i64 },
}

#[derive(Debug, Clone)]
pub enum Said {
    Mine(MyAccess),
    Asked { id: i64, number: String },
    Requests(AccessRequests, bool),
    Closed(i64),
    Invited(NewInvitation),
    Invitations(Vec<Invitation>),
    Withdrawn(i64),
}

impl From<Said> for Output {
    fn from(s: Said) -> Output {
        Output::Access(Box::new(s))
    }
}

pub fn run(api: &ApiClient, agent: bool, command: Option<AccessCommand>) -> Result<Output, KovalError> {
    let Some(AccessCommand::Request { password_file }) = command else { return Ok(Said::Mine(api.my_access()?).into()) };
    let password = match password_file.as_deref() {
        Some(file) => {
            let line = crate::line_of(file, LONGEST).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot read the invitation password from {file}: {io}", file, io = lang::io(&e))))?;
            Zeroizing::new(line.ok_or_else(|| KovalError::new(ErrorCode::LocalIo, text!("{file} does not hold an invitation password: one line of text", file)))?)
        }
        None => at_the_terminal(api, agent).map_err(tty::pass_on_interrupt)?,
    };
    // Five wrong ones close the door for a day, so nothing empty is sent.
    if password.trim().is_empty() {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("no invitation password was given; nothing was sent")));
    }
    let id = api.ask_for_access(password.trim()).map_err(|e| {
        // An answer that was lost says nothing about what the server did.
        if matches!(e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) { e.with_hint(text!("It is not known whether the request was made. Look before you try again: koval access")) } else { e }
    })?;
    Ok(Said::Asked { id, number: api.my_access().map(|m| m.number).unwrap_or_default() }.into())
}

fn at_the_terminal(api: &ApiClient, agent: bool) -> Result<Zeroizing<String>, KovalError> {
    let mut person = Terminal::open(agent)?;
    let mine = api.my_access()?;
    // Said before a password is typed, so that none is used up for nothing.
    for why in [mine.has_role.then_some("has_role"), mine.waiting_since.map(|_| "waiting")].into_iter().flatten() {
        if let Some(t) = koval_client::access::refused(why) {
            return Err(KovalError::new(ErrorCode::BadRequest, t).with_hint(text!("Your number, and whether a request of yours waits: koval access")));
        }
    }
    person.say(&tr!("Your number here: {number}", number = one_line(&mine.number)));
    person.say(&tr!("The password comes from an administrator of this server and works once. It gives no right: the administrators see your request and decide."));
    person.ask(&tr!("Invitation password:"), false)
}

pub fn admin(api: &ApiClient, command: AdminAccessCommand) -> Result<Output, KovalError> {
    use AdminAccessCommand::*;
    Ok(match command {
        Requests { foreign } => Said::Requests(api.access_requests()?, foreign),
        Close { id } => {
            api.close_access_request(id).map_err(|e| not_open(e, text!("there is no open request with the number {id}", id), text!("The open ones: koval admin access requests")))?;
            Said::Closed(id)
        }
        Invite { label } => Said::Invited(api.invite(&label).map_err(|e| {
            if matches!(e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) { e.with_hint(text!("Perhaps it was made and nobody has seen its password. Look, and withdraw it: koval admin access invitations")) } else { e }
        })?),
        Invitations => Said::Invitations(api.invitations()?),
        Withdraw { id } => {
            api.withdraw_invitation(id).map_err(|e| not_open(e, text!("there is no open invitation with the number {id}", id), text!("All of them: koval admin access invitations")))?;
            Said::Withdrawn(id)
        }
    }
    .into())
}

fn not_open(e: KovalError, what: lang::Text, look: lang::Text) -> KovalError {
    if e.code == ErrorCode::NotFound { e.with_message(what).with_hint(look) } else { e }
}

/// `2027-01-08 10:07 UTC`
fn when(seconds: i64) -> String {
    koval_client::access::moment(seconds)
}

fn state(i: &Invitation) -> &str {
    match i.state.as_str() {
        "open" => word!("open"),
        "used" => word!("used"),
        "withdrawn" => word!("withdrawn"),
        "expired" => word!("too old"),
        other => other,
    }
}

impl Said {
    pub fn kind(&self) -> &'static str {
        match self {
            Said::Mine(_) => "access",
            Said::Asked { .. } => "access_requested",
            Said::Requests(..) => "access_requests",
            Said::Closed(_) => "access_request_closed",
            Said::Invited(_) => "invitation",
            Said::Invitations(_) => "invitations",
            Said::Withdrawn(_) => "invitation_withdrawn",
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Said::Mine(m) => json!(m),
            Said::Asked { id, number } => json!({ "id": id, "number": number }),
            Said::Requests(r, foreign) => {
                let mut all = json!(r.requests);
                // Words of a stranger only for whoever asks for them.
                for one in all.as_array_mut().into_iter().flatten().filter(|_| !foreign).filter_map(Value::as_object_mut) {
                    one.remove("name");
                    one.remove("email");
                }
                json!({ "count": r.requests.len(), "mail_server": r.mail_server, "mail_trouble": r.mail_trouble, "requests": all })
            }
            Said::Closed(id) | Said::Withdrawn(id) => json!({ "id": id }),
            Said::Invited(i) => json!(i),
            Said::Invitations(v) => json!({ "count": v.len(), "invitations": v }),
        }
    }

    pub fn to_human(&self, p: Painter) -> String {
        match self {
            Said::Mine(m) => mine(m),
            Said::Asked { .. } => tr!("Your request waits for the administrators; the password is used up. KOVAL does not tell you how they decide.\nLater: koval login, then koval access\n"),
            Said::Requests(r, _) => requests(r, p),
            Said::Closed(id) => tr!("Request {id} is put away. It gave no role, and the person was not told. Whoever has none yet needs a new invitation to ask again.\n", id),
            Said::Invited(i) => tr!("Invitation {id}, for one person, until {until}:\n\n    {password}\n\nIt is shown only now. Give it to that person and to nobody else. They sign in here, in the panel or with: koval access request\nIt gives no right: it only lets them ask, and you see the request.\n", id = i.id, until = when(i.expires_at), password = p.bold(&one_line(&i.password))),
            Said::Invitations(v) if v.is_empty() => tr!("There are no invitations. Make one: koval admin access invite --label NAME\n"),
            Said::Invitations(v) => {
                let rows = v
                    .iter()
                    .map(|i| {
                        let note = if i.note.as_deref() == Some("reused") { word!("typed again after it was used: others may know it").to_string() } else { i.used_at.map_or_else(String::new, |at| tr!("used {when}", when = when(at))) };
                        vec![i.id.to_string(), state(i).to_string(), i.label.clone(), i.made_by.to_string(), when(i.expires_at), note]
                    })
                    .collect();
                table(&["ID", word!("STATE"), word!("FOR WHOM"), word!("BY ACCOUNT"), word!("UNTIL"), word!("NOTE")], rows, &[0, 0, 40, 0, 0, 0], p, |_, c| c.to_string())
            }
            Said::Withdrawn(id) => tr!("Invitation {id} is withdrawn: its password works no more.\n", id),
        }
    }
}

fn mine(m: &MyAccess) -> String {
    let mut out = tr!("Your number: {number}\nProvider:    {issuer}\n", number = one_line(&m.number), issuer = one_line(&m.issuer));
    out += &match (m.has_role, m.waiting_since) {
        (true, _) => tr!("You have a role here. What you may do: see your administrator, or just try.\n"),
        (false, Some(at)) => tr!("You have no role here. Your request of {when} waits for the administrators.\n", when = when(at)),
        (false, None) => tr!("You have no role here, and no request of yours waits.\nThe number is what an administrator needs to give you one; it is no secret.\nDo you have an invitation password? Then: koval access request\n"),
    };
    out
}

/// What no request says by itself.
fn giving(p: Painter) -> String {
    format!("{} {}\n", p.yellow(word!("Note:")), tr!("KOVAL gives no role by itself. Root writes the line with a role into the role file on the server and loads it (docs/roles.md). A server without a role file takes roles from the identity provider: give it there."))
}

fn requests(r: &AccessRequests, p: Painter) -> String {
    let mut out = if r.requests.is_empty() { tr!("Nobody asks for access.\n") } else { r.requests.iter().map(|x| one(x, r.mail_server, p)).collect() };
    if let Some(why) = &r.mail_trouble {
        out += &format!("{} {}\n", p.yellow(word!("Warning:")), tr!("a letter about a request could not be sent: {why}", why = one_line(why)));
    }
    if !r.requests.is_empty() {
        out += &giving(p);
    }
    out
}

fn one(x: &AccessRequest, mail_server: bool, p: Painter) -> String {
    let quoted = |s: &Option<String>| s.as_deref().map_or_else(|| word!("none").to_string(), |s| format!("\"{}\"", one_line(&s.replace('"', "'"))));
    let mut out = format!("{}\n", p.bold(&tr!("Request {id}, {when}", id = x.id, when = when(x.made_at))));
    out += &tr!("  Number:     {number}\n  Provider:   {issuer}\n", number = one_line(&x.subject), issuer = one_line(&x.issuer));
    let vouched = if x.email_verified { word!("the provider says that it checked the address") } else { word!("the address is NOT checked") };
    out += &tr!("  Says to be: {name}, {email} ({vouched}). Anybody can type a name.\n", name = quoted(&x.name), email = quoted(&x.email), vouched);
    let label = x.invitation_label.as_deref().filter(|l| !l.is_empty()).map(|l| format!(" \"{}\"", one_line(&l.replace('"', "'")))).unwrap_or_default();
    out += &tr!("  Invitation: {invitation}{label}, made by account {by}\n", invitation = x.invitation, label, by = x.invited_by);
    out += &match (x.mail.as_deref(), mail_server) {
        (Some("sent"), _) => tr!("  Mail:       sent\n"),
        (Some("waiting"), _) => tr!("  Mail:       waits to be sent\n"),
        (Some("failed"), _) => tr!("  Mail:       could NOT be sent\n"),
        (_, false) => tr!("  Mail:       none, this server has no mail server\n"),
        _ => tr!("  Mail:       none yet\n"),
    };
    // Whole and in one line, so that it can be copied: a cut number is another person's.
    out + &tr!("  For \"people\" in the role file; write a role into the empty brackets:\n    {entry}\n  Dealt with: koval admin access close {id}\n\n", entry = one_line(&x.role_entry), id = x.id)
}
