//! Where the refresh token lives. The access token is never persisted.
//!
//! Desktop: the OS credential store (Keychain, Credential Manager, Secret
//! Service). Where there is none (a bare window manager, mobile, tests) an
//! owner-only file in the app's data directory.
//!
//! Entries are keyed on the API base, so a dev build never reads, overwrites or
//! sends the production session.

use std::path::{Path, PathBuf};

use crate::error::AppResult;
use crate::fsx::write_private;

// Never in this crate's own tests: a workspace-wide `cargo test` unifies the
// feature on, and tests have no business in a developer's keychain.
#[cfg(all(
    feature = "os-keyring",
    not(test),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
mod os {
    pub fn get(service: &str, account: &str) -> Option<String> {
        match keyring::Entry::new(service, account).and_then(|e| e.get_password()) {
            Ok(value) => Some(value),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                tracing::warn!("credential store read: {e}");
                None
            }
        }
    }

    pub fn set(service: &str, account: &str, value: &str) -> bool {
        match keyring::Entry::new(service, account).and_then(|e| e.set_password(value)) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("credential store write: {e}");
                false
            }
        }
    }

    pub fn delete(service: &str, account: &str) {
        if let Ok(entry) = keyring::Entry::new(service, account) {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(not(all(
    feature = "os-keyring",
    not(test),
    any(target_os = "windows", target_os = "macos", target_os = "linux")
)))]
mod os {
    pub fn get(_service: &str, _account: &str) -> Option<String> {
        None
    }

    pub fn set(_service: &str, _account: &str, _value: &str) -> bool {
        false
    }

    pub fn delete(_service: &str, _account: &str) {}
}

/// The desktop app's credential store service: its bundle identifier.
pub const APP_SERVICE: &str = "net.tekworks.desktop";

/// What is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Refresh,
    /// Only kept by a client that runs one process per command.
    Access,
}

pub struct SecureStore {
    service: &'static str,
    account: String,
    fallback: PathBuf,
}

impl SecureStore {
    /// The desktop app's refresh token.
    pub fn new(data_dir: &Path, base: &str) -> Self {
        Self::slot(APP_SERVICE, Slot::Refresh, data_dir, base)
    }

    pub fn slot(service: &'static str, slot: Slot, data_dir: &Path, base: &str) -> Self {
        let (account, file) = match slot {
            Slot::Refresh => ("refresh-token", "credentials"),
            Slot::Access => ("access-token", "access"),
        };
        let (account, file) = match crate::base::scope(base) {
            Some(scope) => (format!("{account}@{scope}"), format!("{file}-{scope}.bin")),
            None => (account.to_string(), format!("{file}.bin")),
        };

        Self {
            service,
            account,
            fallback: data_dir.join(file),
        }
    }

    /// The file is read first: it only exists when the last write could not
    /// reach the credential store, so it is the newer of the two. Presenting an
    /// older, already-rotated token would revoke the whole session.
    pub fn load(&self) -> Option<String> {
        std::fs::read_to_string(&self.fallback)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| os::get(self.service, &self.account))
    }

    pub fn save(&self, token: &str) -> AppResult<()> {
        if os::set(self.service, &self.account, token) {
            let _ = std::fs::remove_file(&self.fallback);
            return Ok(());
        }

        write_private(&self.fallback, token.as_bytes())?;
        os::delete(self.service, &self.account);

        Ok(())
    }

    pub fn clear(&self) {
        os::delete(self.service, &self.account);
        let _ = std::fs::remove_file(&self.fallback);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_clear_and_bases_do_not_share() {
        let dir = tempfile::tempdir().unwrap();
        let prod = SecureStore::new(dir.path(), crate::base::DEFAULT_BASE);
        let dev = SecureStore::new(dir.path(), "http://localhost:3000");

        prod.save("p").unwrap();
        assert_eq!(prod.load().as_deref(), Some("p"));
        assert_eq!(dev.load(), None);

        dev.save("d").unwrap();
        prod.clear();
        assert_eq!(prod.load(), None);
        assert_eq!(dev.load().as_deref(), Some("d"));
    }
}
