//! Minisign verification in the forms `tauri signer` writes, shared by the tool
//! packages and the `twc` download.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};

pub struct TrustedKey(PublicKey);

impl TrustedKey {
    /// From the base64 of a minisign public key file.
    pub fn parse(raw: &str) -> Option<Self> {
        let text = crate::updater::public_key(Some(raw))?;
        let file = STANDARD.decode(text).ok()?;
        PublicKey::decode(std::str::from_utf8(&file).ok()?)
            .ok()
            .map(Self)
    }

    /// `signature` is the base64 of a minisign signature file. On success, the
    /// trusted comment, which the signature covers.
    pub fn verify(&self, bytes: &[u8], signature: &str) -> Option<String> {
        let compact: String = signature.chars().filter(|c| !c.is_whitespace()).collect();
        let file = STANDARD.decode(compact).ok()?;
        let signature = Signature::decode(std::str::from_utf8(&file).ok()?).ok()?;

        // Prehashed signatures only.
        self.0.verify(bytes, &signature, false).ok()?;

        Some(signature.trusted_comment().to_string())
    }
}
