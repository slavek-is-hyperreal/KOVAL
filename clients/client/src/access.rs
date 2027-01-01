//! Asking for a role, and what administrators do about it (`docs/api.md`,
//! "Requests for access"). Nothing here gives a role: that does root in the
//! role file, or whoever runs the identity provider.

use crate::answer::LIST;
use crate::error::KovalError;
use crate::lang::Text;
use crate::text;
use crate::ApiClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// `GET /access/request`: what somebody may know who has no role yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MyAccess {
    pub issuer: String,
    /// The person's number at the identity provider.
    pub number: String,
    pub has_role: bool,
    /// Seconds since 1970.
    pub waiting_since: Option<i64>,
}

/// The request that was made, and the person's number at the provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskedAccess {
    pub id: i64,
    pub number: String,
}

/// A new invitation. The server says the password this one time. No `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub struct NewInvitation {
    pub id: i64,
    pub password: String,
    pub expires_at: i64,
}

impl std::fmt::Debug for NewInvitation {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "NewInvitation({})", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invitation {
    pub id: i64,
    /// `open`, `used`, `withdrawn` or `expired`.
    pub state: String,
    /// The number of the account that made it.
    pub made_by: i64,
    pub label: String,
    pub made_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    /// `reused`: somebody typed the password again after it was used.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRequests {
    pub mail_server: bool,
    /// Why a letter could not be sent, in English.
    pub mail_trouble: Option<String>,
    pub requests: Vec<AccessRequest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRequest {
    pub id: i64,
    pub issuer: String,
    /// The person's number: what the role file knows them by.
    pub subject: String,
    /// What a stranger typed at the provider. It proves nothing.
    pub name: Option<String>,
    pub email: Option<String>,
    pub email_verified: bool,
    pub invitation: i64,
    pub invitation_label: Option<String>,
    pub invited_by: i64,
    pub made_at: i64,
    /// The entry for `people` in the role file, with no role in it.
    pub role_entry: String,
    /// `waiting`, `sent`, `failed`, or `None`: no letter. Why there is none only
    /// `mail_server` says.
    pub mail: Option<String>,
}

/// Why a request for access or an invitation was refused, by the server's word
/// (`reason`), for a person. `None`: another reason.
pub fn refused(reason: &str) -> Option<Text> {
    Some(match reason {
        "wrong_password" => text!("This invitation password is not valid: mistyped, used already, withdrawn, or older than seven days. Ask the administrator who gave it to you for a new one."),
        "too_many_wrong" => text!("Too many wrong invitation passwords from your account. Now none is looked at, not even a good one. Try again tomorrow."),
        "address" => text!("Too many wrong invitation passwords from this address. Wait a minute; this one was not looked at."),
        "waiting" => text!("Your request waits for the administrators already. The password was not used."),
        "has_role" => text!("You have a role here already and need no request."),
        "unusual_number" => text!("Your number at the identity provider has an unusual form, so no request can be made. Tell an administrator."),
        "too_many_open" => text!("Twenty invitations of yours are open. Withdraw one first."),
        "role_lost" => text!("A newer sign-in of yours came without the right to invite. Sign in again."),
        _ => return None,
    })
}

impl ApiClient {
    pub fn my_access(&self) -> Result<MyAccess, KovalError> {
        self.get("/access/request", LIST)
    }

    /// Uses an invitation password up. Whatever the
    /// server answers, an error does not repeat the password.
    pub fn ask_for_access(&self, password: &str) -> Result<AskedAccess, KovalError> {
        let v = self.of_access(self.client.post(self.url("/access/request")).json(&json!({ "password": password })), text!("Your number, and whether a request of yours waits: koval access")).map_err(|e| e.without_secret(password))?;
        crate::client::read_as(v)
    }

    pub fn invite(&self, label: &str) -> Result<NewInvitation, KovalError> {
        let v = self.of_access(self.client.post(self.url("/admin/access/invitations")).json(&json!({ "label": label })), text!("The invitations that there are: koval admin access invitations"))?;
        crate::client::read_as(v)
    }

    pub fn invitations(&self) -> Result<Vec<Invitation>, KovalError> {
        self.get("/admin/access/invitations", LIST)
    }

    pub fn withdraw_invitation(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/admin/access/invitations/{id}"))
    }

    pub fn access_requests(&self) -> Result<AccessRequests, KovalError> {
        self.get("/admin/access/requests", LIST)
    }

    /// Dealt with. It gives nothing, and nobody is told.
    pub fn close_access_request(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/admin/access/requests/{id}"))
    }

    /// `next`: what to do when the server refuses for a reason of its own.
    fn of_access(&self, req: reqwest::blocking::RequestBuilder, next: Text) -> Result<Value, KovalError> {
        self.of_act(self.send(req)?)?.map_err(|(v, e)| {
            let reason = v["reason"].as_str().unwrap_or("");
            match refused(reason) {
                Some(t) => {
                    let mut e = e.shown_as(t).with_hint(next);
                    e.details = Some(json!({ "reason": reason }));
                    e
                }
                None => e,
            }
        })
    }
}

/// `2027-01-08 10:07 UTC` of seconds since 1970.
pub fn moment(seconds: i64) -> String {
    let t = koval_log::event::stamp(seconds.saturating_mul(1000));
    format!("{} UTC", t.get(..16).unwrap_or(&t).replace('T', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_reasons() {
        assert_eq!(moment(0), "1970-01-01 00:00 UTC");
        assert_eq!(moment(951_782_400 + 3_660), "2000-02-29 01:01 UTC");
        assert!(refused("new_word").is_none() && refused("").is_none());
    }

    /// An invitation in a log line or an error is its number.
    #[test]
    fn the_password_is_not_in_debug() {
        let i = NewInvitation { id: 7, password: "ABCDE-FGHJK".into(), expires_at: 0 };
        assert_eq!(format!("{i:?}"), "NewInvitation(7)");
    }
}
