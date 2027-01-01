//! The acts about people: giving a blocked account its rights back, and
//! blocking an administrator.

use super::act::{quoted, After, Approval, Asked, Asker, DangerousAct, Line, Named, Snapshot, Stop};
use super::factor::Factors;
use crate::db;
use crate::rights::Kind;
use crate::rolemap::{action, Bundle, Scope};
use koval_lang::{text, Text};
use koval_log::event::ForeignKey;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::sync::Arc;

pub fn all(factors: Arc<dyn Factors>) -> Vec<Box<dyn DangerousAct>> {
    vec![Box::new(RightsGrant), Box::new(AdminLock { factors })]
}

/// The object of both: the number of an account, written in one way.
fn number(object: &str) -> Option<i64> {
    object.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == object)
}

fn form(object: &str, values: &Value) -> Result<(), Line> {
    if number(object).is_none() {
        return Err(text!("The object must be the number of an account.").into());
    }
    if values.as_object().is_none_or(|v| !v.is_empty()) {
        return Err(text!("This act takes no values.").into());
    }
    Ok(())
}

struct Account {
    id: i64,
    name: String,
    issuer: String,
    subject: String,
    active: bool,
    /// A program without a person: it has no second factor.
    service: bool,
    /// What the roles gave at the newest sign-in, from the token and from the
    /// role file. `None`: not known since this server keeps it.
    rights: Option<String>,
    /// The newest sign-in came with `koval-admin`.
    admin: bool,
}

fn account(tx: &Connection, id: i64) -> Result<Option<Account>, rusqlite::Error> {
    tx.query_row(
        "SELECT id, name, issuer, subject, is_active, rights, IFNULL(admin, 0), kind = 'service'
         FROM tokens LEFT JOIN act_people ON person = id WHERE id = ?1 AND issuer IS NOT NULL AND subject IS NOT NULL",
        [id],
        |r| {
            Ok(Account {
                id: r.get(0)?,
                name: crate::passes::clean_name(&r.get::<_, String>(1)?),
                issuer: r.get(2)?,
                subject: r.get(3)?,
                active: r.get(4)?,
                rights: r.get(5)?,
                admin: r.get(6)?,
                service: r.get::<_, Option<bool>>(7)?.unwrap_or(false),
            })
        },
    )
    .optional()
}

fn found(tx: &Connection, asked: &Asked) -> Result<Account, Stop> {
    let id = number(&asked.object).ok_or_else(|| Stop::Failed("not the form that was checked".into()))?;
    account(tx, id)?.ok_or_else(|| Stop::Impossible(text!("There is no account {id} of a person or a program of the identity provider.", id).into()))
}

impl Account {
    fn who(&self) -> Line {
        let (id, name, subject, issuer) = (self.id, quoted(&self.name), quoted(&self.subject), quoted(&self.issuer));
        text!("Account {id}: {name}, number {subject} at {issuer}.", id, name, subject, issuer).into()
    }

    /// Whether the roles give more than the bundle for building.
    fn beyond_building(&self) -> bool {
        self.rights.as_deref().unwrap_or_default().split(' ').filter_map(|r| r.rsplit_once(':')).any(|(name, scope)| {
            let build = action(name).and_then(|a| a.in_bundle(Bundle::Build));
            action(name).is_some() && Scope::from_word(scope) > build
        })
    }

    /// Never the name: that the person chose.
    fn word(&self) -> String {
        format!("account {}", self.id)
    }

    fn named(&self) -> Named {
        Named { target: u64::try_from(self.id).ok(), words: vec![(ForeignKey::Account, self.name.clone())], ..Named::default() }
    }

    fn facts(&self) -> Value {
        json!({"id": self.id, "name": self.name, "issuer": self.issuer, "subject": self.subject, "active": self.active, "service": self.service, "rights": self.rights, "admin": self.admin})
    }
}

/// `rights.grant`: a blocked account works again.
pub struct RightsGrant;

impl DangerousAct for RightsGrant {
    fn action(&self) -> &'static str {
        "rights.grant"
    }

    fn sentence(&self) -> Text {
        text!("Giving a blocked account its rights back must be approved by you in KOVAL.")
    }

    fn form(&self, object: &str, values: &Value) -> Result<(), Line> {
        form(object, values)
    }

    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let a = found(tx, asked)?;
        if a.active {
            return Err(Stop::Impossible(text!("This account is not blocked.").into()));
        }
        let mut lines = vec![text!("This blocked account can sign in and work again.").into(), a.who()];
        if a.service {
            lines.push(text!("This is a PROGRAM without a person: it works with its roles alone, no second factor stands before them.").into());
        }
        if a.beyond_building() {
            lines.push(text!("Its roles go beyond building: they reach things of others or the server itself.").into());
        }
        if a.admin {
            lines.push(text!("Its last sign-in came with the role of an ADMINISTRATOR.").into());
        }
        lines.push(match a.rights.as_deref() {
            None => text!("Which rights it will have is NOT KNOWN here: it has not signed in since the server keeps them.").into(),
            Some("") => text!("Its roles gave it no rights at its last sign-in.").into(),
            Some(rights) => text!("Rights its roles gave it at its last sign-in: {rights}.", rights = rights.replace(' ', ", ")).into(),
        });
        lines.push(text!("If its roles were changed since then, at the identity provider or in the role file, the new ones count.").into());
        lines.push(text!("Its earlier jobs, webhooks, codes and invitations stay ended.").into());
        lines.push(text!("Way back: block the account again.").into());
        Ok(Snapshot { facts: a.facts(), name: a.word(), lines, moment: Vec::new(), named: a.named() })
    }

    fn apply(&self, tx: &Connection, approval: &Approval) -> Result<After, String> {
        let id = number(&approval.asked.object).ok_or("no account")?;
        let by = match approval.asked.by {
            Asker::Person(id) => db::principal_subject(tx, id).map_err(|e| e.to_string())?,
            Asker::Root => "root".to_string(),
        };
        match db::restore_in(tx, id, &by, &crate::clock::now_stored()).map_err(|e| e.to_string())? {
            db::RestoreOutcome::Restored => Ok(After::default()),
            other => Err(format!("{other:?}")),
        }
    }
}

/// `admin.lock`: blocks an administrator, never the last one. (Removing a
/// factor of somebody else is the same action; it comes with the factors.)
/// Root blocks every account with it, the last administrator's too: whoever
/// comes this way has no other one.
pub struct AdminLock {
    factors: Arc<dyn Factors>,
}

/// Whether the account is an administrator for the core: the newest sign-in
/// came with `koval-admin`, and there is a factor that works.
pub fn is_administrator(tx: &Connection, factors: &dyn Factors, id: i64) -> Result<bool, rusqlite::Error> {
    let noted: bool = tx.query_row("SELECT COUNT(*) > 0 FROM act_people WHERE person = ?1 AND admin = 1", [id], |r| r.get(0))?;
    Ok(noted && factors.works(tx, id)?)
}

/// Why `DELETE /admin/tokens/{id}` does not block this account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotHere {
    /// It is the act `admin.lock`.
    Act,
    /// The last administrator: only root, with break-glass.
    Last,
    /// A program does not block administrators.
    Program,
}

/// Whether an account may be blocked without the act `admin.lock`: `None` when
/// it may. An administrator without a computer is blocked in the ordinary way,
/// or nobody could stop a stolen account of theirs, but never the last one.
/// Break-glass is root's own way and blocks everybody.
pub fn not_here(tx: &Connection, factors: &dyn Factors, id: i64, by: Kind) -> Result<Option<NotHere>, rusqlite::Error> {
    let Some(a) = account(tx, id)?.filter(|a| by != Kind::BreakGlass && a.active && a.admin && !a.service) else { return Ok(None) };
    Ok(if by != Kind::Person {
        Some(NotHere::Program)
    } else if is_administrator(tx, factors, id)? {
        Some(NotHere::Act)
    } else if remaining(tx, &a.issuer, id, &|_, _| Ok(true))?.is_empty() {
        Some(NotHere::Last)
    } else {
        None
    })
}

/// Whether an account counts as one that remains.
type Works<'a> = &'a dyn Fn(&Connection, i64) -> Result<bool, rusqlite::Error>;

/// The administrators that remain without this account. Only of the same
/// provider: people of another one cannot sign in.
pub fn remaining(tx: &Connection, issuer: &str, without: i64, works: Works) -> Result<Vec<i64>, rusqlite::Error> {
    let others: Vec<i64> = tx
        .prepare("SELECT id FROM tokens WHERE is_active = 1 AND kind = 'person' AND issuer = ?1 AND id <> ?2 AND id IN (SELECT person FROM act_people WHERE admin = 1) ORDER BY id")?
        .query_map(rusqlite::params![issuer, without], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut remain = Vec::new();
    for id in others {
        if works(tx, id)? {
            remain.push(id);
        }
    }
    Ok(remain)
}

impl DangerousAct for AdminLock {
    fn action(&self) -> &'static str {
        "admin.lock"
    }

    fn sentence(&self) -> Text {
        text!("Blocking an administrator must be approved by you in KOVAL.")
    }

    fn form(&self, object: &str, values: &Value) -> Result<(), Line> {
        form(object, values)
    }

    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let a = found(tx, asked)?;
        if !a.active {
            return Err(Stop::Impossible(text!("This account is blocked already.").into()));
        }
        let by_root = asked.by == Asker::Root;
        let admin = is_administrator(tx, &*self.factors, a.id)?;
        if !admin && !by_root {
            return Err(Stop::Impossible(text!("This account is no administrator with a working factor: block it in the ordinary way.").into()));
        }
        let mut remain = Vec::new();
        for id in remaining(tx, &a.issuer, a.id, &|tx, id| self.factors.in_use(tx, id))? {
            remain.extend(account(tx, id)?);
        }
        if remain.is_empty() && !by_root {
            return Err(Stop::Impossible(text!("This is the last administrator who has used a second factor here in the last 30 days: only root on the server can block them.").into()));
        }
        // Names and rights change with each sign-in: whoever is to be blocked
        // could put it off for ever. They are shown, and are no difference.
        let ids = remain.iter().map(|r| r.id.to_string()).collect::<Vec<_>>().join(", ");
        let names = [&a].into_iter().chain(&remain).map(|r| format!("{} {}", r.id, quoted(&r.name))).collect::<Vec<_>>().join(", ");
        let (id, subject, issuer) = (a.id, quoted(&a.subject), quoted(&a.issuer));
        let mut lines: Vec<Line> = vec![
            if admin || a.admin {
                text!("This ADMINISTRATOR is blocked and can do nothing any more.").into()
            } else {
                text!("This account is blocked and can do nothing any more.").into()
            },
            text!("Account {id}: number {subject} at {issuer}.", id, subject, issuer).into(),
        ];
        if asked.by == Asker::Person(a.id) {
            lines.push(text!("This is YOUR OWN account.").into());
        }
        lines.push(text!("Their waiting and running jobs end, their webhooks, codes, passes and invitations too. That is not brought back.").into());
        if remain.is_empty() {
            // Only root comes here.
            lines.push(text!("NO ADMINISTRATOR REMAINS who has used a second factor here in the last 30 days.").into());
            lines.push(text!("Way back: only root on the server gives the account its rights back.").into());
        } else {
            lines.push(text!("Administrators that remain: accounts {ids}.", ids).into());
            lines.push(text!("Way back: one of them gives the account its rights back.").into());
        }
        let running: i64 = tx.query_row("SELECT COUNT(*) FROM jobs WHERE token_id = ?1 AND status IN ('queued', 'building')", [a.id], |r| r.get(0))?;
        Ok(Snapshot {
            facts: json!({"id": a.id, "issuer": a.issuer, "subject": a.subject, "admin": admin || a.admin, "remain": remain.iter().map(|r| r.id).collect::<Vec<_>>()}),
            name: a.word(),
            lines,
            moment: vec![text!("Names of these accounts now: {names}.", names).into(), text!("Jobs that end now: {running}.", running).into()],
            named: a.named(),
        })
    }

    fn apply(&self, tx: &Connection, approval: &Approval) -> Result<After, String> {
        let id = number(&approval.asked.object).ok_or("no account")?;
        let running = db::revoke_in(tx, id).map_err(|e| e.to_string())?;
        // Under the same lock, so that no job starts or ends in between. After
        // a crash the start ends the jobs that ran.
        let factors = self.factors.clone();
        let at_once = move |conn: &Connection| {
            factors.blocked(id);
            stop_jobs(conn, running);
        };
        Ok(After { at_once: Some(Box::new(at_once)), later: None })
    }
}

/// Tells the running jobs of a blocked account to stop.
fn stop_jobs(conn: &Connection, running: Vec<String>) {
    for job in running {
        match crate::live::get(&job) {
            // A job that is already signing its result finishes.
            Some(live) => {
                live.request_cancel_because(crate::worker::OWNER_REVOKED_MSG);
            }
            None => {
                if let Err(e) = db::finish_job(conn, &job, "cancelled", &crate::clock::now_stored(), Some(crate::worker::OWNER_REVOKED_MSG)) {
                    tracing::error!(job = %job, "{e}");
                }
            }
        }
    }
}
