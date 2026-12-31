//! No request of this crate follows a redirect: tokens, secrets and the
//! documents that decide whom to trust stay at the configured address. A 3xx
//! answer is an error that says what to change.

use crate::error::{ErrorCode, KovalError};
use crate::lang::Text;
use crate::text;
use reqwest::blocking::{ClientBuilder, Response};
use reqwest::Url;

/// Which configured address the request was made from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Setting {
    Server,
    Issuer,
}

/// The builder every HTTP client of this crate starts from.
pub(crate) fn client() -> ClientBuilder {
    reqwest::blocking::Client::builder().use_preconfigured_tls(koval_tls::config()).redirect(reqwest::redirect::Policy::none())
}

/// Refuses a redirect. To be called before the status or the body is read.
pub(crate) fn refuse(resp: Response, setting: Setting) -> Result<Response, KovalError> {
    if !resp.status().is_redirection() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let from = resp.url();
    let to = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).and_then(|v| from.join(v).ok());
    let (message, hint) = texts(status, from, to.as_ref(), setting);
    // The hint of the code is about something else.
    let mut e = KovalError::new(ErrorCode::BadResponse, message).with_hint(hint);
    // With the status it is not taken for a passing fault.
    e.http_status = Some(status);
    Err(e)
}

/// The message and the hint. Only the origins are named: a path or a query may
/// hold something private.
fn texts(status: u16, from: &Url, to: Option<&Url>, setting: Setting) -> (Text, Text) {
    let origin = from.origin().ascii_serialization();
    let stays = text!("The configured address must be one that answers itself.");
    let Some(to) = to else {
        return (text!("{origin} answered with a redirect (HTTP {status}) without a usable address. Redirects are not followed, so that tokens and secrets stay at the configured address.", origin, status), stays);
    };
    let target = to.origin().ascii_serialization();
    if from.scheme() == "http" && to.scheme() == "https" && from.host_str() == to.host_str() {
        let message = text!("{origin} answered with a redirect (HTTP {status}) from http to https ({target}). Redirects are not followed, so that tokens and secrets stay at the configured address.", origin, status, target);
        let hint = match setting {
            Setting::Server => text!("Change http to https in the server address (for the koval command: KOVAL_SERVER or `koval config set-server`)."),
            Setting::Issuer => text!("Change http to https in the identity provider address (KOVAL_OIDC_ISSUER or `koval config set-issuer`, and the public address set in the identity provider)."),
        };
        return (message, hint);
    }
    (text!("{origin} answered with a redirect (HTTP {status}) to {target}. Redirects are not followed, so that tokens and secrets stay at the configured address.", origin, status, target), stays)
}
