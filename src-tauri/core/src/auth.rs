//! Session state and the PKCE half of the device grant.
//!
//! No credential leaves this crate: the shell sees [`AuthStatus`], never a
//! token, device code or verifier.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore as _;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::models::{Client, User};

/// What to show while the browser half happens. The user code is meant to be
/// read aloud; nothing here can redeem the grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingLogin {
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    /// Seconds left.
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub signed_in: bool,
    pub pending: Option<PendingLogin>,
    pub user: Option<User>,
}

impl AuthStatus {
    /// Whether the webview needs telling. The countdown alone is not a change.
    pub fn differs(&self, other: &Self) -> bool {
        let code = |s: &Self| s.pending.as_ref().map(|p| p.user_code.clone());

        self.signed_in != other.signed_in || self.user != other.user || code(self) != code(other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PollStatus {
    Pending,
    SlowDown,
    Complete,
    Denied,
    Expired,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollResult {
    pub status: PollStatus,
    pub user: Option<User>,
}

pub(crate) struct Pending {
    pub public: PendingLogin,
    pub device_code: String,
    pub verifier: String,
    pub deadline: Instant,
}

#[derive(Clone)]
pub(crate) struct AccessToken {
    pub value: String,
    pub expires_at: Instant,
    /// The account the server issued it to. Requests that carry one account's
    /// data check this, not the cached profile.
    #[cfg_attr(not(feature = "app"), allow(dead_code))]
    pub owner: String,
}

impl AccessToken {
    pub fn new(value: String, expires_in: u64, owner: String) -> Self {
        Self {
            value,
            owner,
            expires_at: Instant::now() + Duration::from_secs(expires_in.min(86_400)),
        }
    }

    /// Treated as stale 60s early, so a request does not arrive expired.
    pub fn is_fresh(&self) -> bool {
        self.expires_at.saturating_duration_since(Instant::now()) > Duration::from_secs(60)
    }
}

#[derive(Default)]
pub(crate) struct AuthState {
    pub access: Option<AccessToken>,
    pub refresh: Option<String>,
    pub user: Option<User>,
    pub pending: Option<Pending>,
    /// Bumped whenever the session is replaced or dropped, so a reply that was
    /// already in flight cannot write into the next one.
    pub epoch: u64,
}

impl AuthState {
    pub fn status(&self) -> AuthStatus {
        let pending = self.pending.as_ref().and_then(|p| {
            let left = p.deadline.checked_duration_since(Instant::now())?;

            Some(PendingLogin {
                expires_in: left.as_secs(),
                ..p.public.clone()
            })
        });

        AuthStatus {
            signed_in: self.refresh.is_some(),
            pending,
            user: self.refresh.as_ref().and(self.user.clone()),
        }
    }
}

/// `(verifier, S256 challenge)`.
pub(crate) fn pkce() -> (String, String) {
    let mut bytes = [0u8; 64];
    rand::rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = challenge_for(&verifier);

    (verifier, challenge)
}

pub(crate) fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn platform() -> &'static str {
    match std::env::consts::OS {
        os @ ("linux" | "windows" | "macos" | "android" | "ios") => os,
        _ => "unknown",
    }
}

/// An untrusted label for a person to recognise on the approval screen.
/// `program` names a client other than the app (`twc`).
pub fn client_info(version: &str, program: Option<&str>) -> Client {
    let host = gethostname::gethostname().to_string_lossy().into_owned();

    Client {
        name: device_name(&host, program),
        platform: platform().to_string(),
        version: version.chars().take(32).collect(),
    }
}

fn device_name(host: &str, program: Option<&str>) -> String {
    let name: String = host
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string();

    // `localhost` is what a phone or an unconfigured machine reports.
    let unknown = name.is_empty() || name == "localhost";

    match program {
        Some(program) => {
            let host = if unknown { platform() } else { &name };
            format!("{program} on {host}").chars().take(64).collect()
        }
        None if unknown => format!("TekWorks Central on {}", platform()),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_is_s256_base64url() {
        // RFC 7636 appendix B.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );

        let (verifier, challenge) = pkce();
        assert!((43..=128).contains(&verifier.len()));
        assert_eq!(challenge, challenge_for(&verifier));
        assert_ne!(pkce().0, verifier);
    }

    #[test]
    fn device_names_fit_the_contract() {
        assert_eq!(device_name(&"x".repeat(200), None).len(), 64);
        assert_eq!(device_name("de\u{0}sk\n", None), "desk");
        assert!(device_name("", None).starts_with("TekWorks Central on "));
        assert_eq!(device_name("desk", Some("twc")), "twc on desk");
        assert_eq!(device_name(&"x".repeat(200), Some("twc")).len(), 64);
        assert!(device_name("localhost", Some("twc")).starts_with("twc on "));
    }
}
