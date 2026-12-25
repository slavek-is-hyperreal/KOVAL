//! What is accepted from an identity provider: addresses and the size of an
//! answer.
//!
//! The endpoints of a provider may live on other hosts than its issuer
//! (Google: `accounts.google.com` and `oauth2.googleapis.com`) and may have a
//! query (OpenID Connect Discovery 1.0, section 3), so an address is judged by
//! itself and never compared with the issuer's host.

use crate::error::{ErrorCode, KovalError};
use crate::lang::Text;
use crate::text;
use reqwest::blocking::Response;
use reqwest::Url;
use std::io::Read;
use std::time::{Duration, Instant};

/// Discovery documents and token answers have a few kilobytes.
const MAX_ANSWER: usize = 1 << 20;
/// For the whole body: the timeout of the client counts for each read.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// `url` if a request may go there or a person may be sent there: https, or
/// http on this computer when the issuer is http too. No user name, no
/// fragment, no white space or control characters.
pub(crate) fn acceptable(issuer: &str, url: &str) -> Option<Url> {
    // The parser would leave some of these out, or read `\\` as `/`, without a word.
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let u = Url::parse(url).ok()?;
    let scheme = match u.scheme() {
        "https" => true,
        "http" => issuer.starts_with("http://") && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")),
        _ => false,
    };
    // `https://@host` has no user name after parsing, so the text is asked too.
    let authority = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    (scheme && !authority.contains('@') && u.fragment().is_none()).then_some(u)
}

/// Checks an address that the provider at `issuer` named as `what`.
pub(crate) fn check(issuer: &str, what: &'static str, url: &str) -> Result<Url, KovalError> {
    acceptable(issuer, url).ok_or_else(|| {
        KovalError::new(ErrorCode::BadResponse, text!("the identity provider names an address that is not acceptable as {what}: '{url}' (must be https, or http on loopback)", what, url))
            .with_hint(text!("The address comes from the identity provider's own settings (with Keycloak: its hostname and proxy options)."))
    })
}

/// The whole body, if it is not larger than any real answer.
pub(crate) fn body(mut resp: Response) -> Result<Vec<u8>, KovalError> {
    let network = |why: Text| KovalError::new(ErrorCode::Network, why);
    let (begun, mut all, mut part) = (Instant::now(), Vec::new(), [0u8; 8192]);
    loop {
        let n = match resp.read(&mut part) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(network(text!("the answer broke off: {e}", e))),
        };
        if n == 0 {
            return Ok(all);
        }
        all.extend_from_slice(&part[..n]);
        if all.len() > MAX_ANSWER {
            return Err(KovalError::new(ErrorCode::BadResponse, text!("the answer is larger than {limit} KiB", limit = MAX_ANSWER >> 10)));
        }
        if begun.elapsed() > ANSWER_WITHIN {
            return Err(network(text!("the answer did not end within {seconds} s", seconds = ANSWER_WITHIN.as_secs())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_issuer_names_no_address_of_this_computer() {
        for issuer in ["https://idp.example/realms/k", "http://127.0.0.1:8180/realms/k"] {
            assert!(acceptable(issuer, "https://keys.example/token?p=a").is_some());
            assert!(acceptable(issuer, "http://keys.example/token").is_none());
            assert_eq!(acceptable(issuer, "http://127.0.0.1:8180/token").is_some(), issuer.starts_with("http:"), "{issuer}");
        }
        for bad in ["https://@idp.example/", "https:\\\\idp.example/", "https://idp.example\\@other.test/", "HTTP://idp.example/", "https:idp.example", "javascript:1"] {
            assert!(acceptable("https://idp.example", bad).is_none(), "{bad}");
        }
    }
}
