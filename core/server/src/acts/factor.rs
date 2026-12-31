//! KOVAL's own factor, as far as acts need it. The keys of added computers are
//! `crate::factors`, the phone codes `crate::phones`. With [`NoFactors`] no act
//! can be approved.

use koval_log::event::Factor;
use rusqlite::Connection;
use zeroize::Zeroizing;

/// What a person sends as proof.
pub enum Proof {
    Phone(Zeroizing<String>),
    /// The text of an act proof (`koval_provenance::proof`).
    Computer(String),
}

/// What a proof is to say. For the key of a computer each is signed as what it
/// is; the server fills the fields from what it has stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose<'a> {
    /// Opens this one text and nothing else.
    Show,
    /// `digest` is empty when no text was shown yet: then no signature fits.
    Approve { digest: &'a str, en: &'a str, pl: &'a str },
    Refuse,
    /// "I did not ask for this".
    Disown,
}

pub struct Confirm<'a> {
    /// The row of the person, and their pair at the provider.
    pub person: i64,
    pub issuer: &'a str,
    pub subject: &'a str,
    /// The number of the wish.
    pub wish: &'a str,
    pub purpose: Purpose<'a>,
}

/// A proof that was right, and is used up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub factor: Factor,
    /// Different for every proof ("phone 3, step 58887360"); no secret.
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoProof {
    /// This person has no factor, or this server none at all.
    NoFactor,
    /// Wrong or used before.
    Wrong,
    /// The phone code is off after ten wrong ones.
    PhoneOff,
    /// The server has no key for phone codes, or a wrong one.
    Unavailable,
    /// This act takes only the key of a computer.
    NeedsComputer,
    /// Not now; a new one in so many seconds.
    Wait(u32),
    /// The computer's clock minus the server's, in seconds.
    Clock { ahead: i64 },
}

pub trait Factors: Send + Sync {
    /// Checks a proof and marks it as used, inside the engine's write
    /// transaction. That is committed also after a refusal, so that a wrong
    /// code is counted.
    fn confirm(&self, tx: &Connection, what: &Confirm, proof: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error>;

    /// Whether the person has a factor that works. When in doubt: no.
    fn works(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error>;

    /// Whether the person has used a factor that works lately. Only for the
    /// question who else is there when an administrator goes: a "no" keeps
    /// somebody in, and takes nothing from the one it is said of.
    fn in_use(&self, conn: &Connection, person: i64) -> Result<bool, rusqlite::Error> {
        self.works(conn, person)
    }

    /// The account was blocked just now: what it has open ends.
    fn blocked(&self, _person: i64) {}
}

/// A server without KOVAL's own factor: every act is refused.
pub struct NoFactors;

impl Factors for NoFactors {
    fn confirm(&self, _: &Connection, _: &Confirm, _: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        Ok(Err(NoProof::NoFactor))
    }

    fn works(&self, _: &Connection, _: i64) -> Result<bool, rusqlite::Error> {
        Ok(false)
    }
}

/// What a request has proven beside its sign-in. The gate of task 6e puts it
/// into the request after it has checked the request's own proof; without it
/// nothing is proven. A client's name proves nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Standing {
    /// Sent by the panel's key or the key of an added computer.
    pub place: bool,
    /// The administrator's part of this person is open.
    pub part_open: bool,
}
