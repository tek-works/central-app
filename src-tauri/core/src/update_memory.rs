//! What the app remembers about its own updates, across restarts: the version
//! whose notice was closed, the version an automatic install already tried, and
//! how the window was when the app restarted itself.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::updater::is_newer;

/// A restart marker older than this was left by a restart that never happened.
const RESTART_VALID_MS: i64 = 10 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Visible,
    Minimized,
    Hidden,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Restart {
    visibility: Visibility,
    at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    last_version: Option<String>,
    dismissed: Option<String>,
    /// An automatic install of this version was started. Until the app comes up
    /// as it (or something newer), it is not tried again.
    attempted: Option<String>,
    restart: Option<Restart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// This run is a newer version than the last one.
    pub updated_to: Option<String>,
    /// Come back like this: the app restarted itself.
    pub visibility: Option<Visibility>,
}

pub struct UpdateMemory {
    path: PathBuf,
    current: Mutex<Memory>,
}

impl UpdateMemory {
    pub fn load(path: PathBuf) -> Self {
        let current = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();

        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// False when it could not be written: nothing that depends on remembering
    /// may then go ahead.
    fn change(&self, edit: impl FnOnce(&mut Memory)) -> bool {
        let mut memory = self.current.lock().unwrap_or_else(|e| e.into_inner());
        edit(&mut memory);
        let saved = serde_json::to_vec(&*memory)
            .map_err(std::io::Error::other)
            .and_then(|bytes| crate::fsx::write_private(&self.path, &bytes));

        if let Err(e) = &saved {
            tracing::warn!("could not save the update memory: {e}");
        }

        saved.is_ok()
    }

    fn read<T>(&self, get: impl FnOnce(&Memory) -> T) -> T {
        get(&self.current.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Call once at start-up with the running version and the time.
    pub fn launched(&self, version: &str, now_ms: i64) -> Launch {
        let mut out = Launch {
            updated_to: None,
            visibility: None,
        };

        self.change(|m| {
            if m.last_version
                .as_deref()
                .is_some_and(|last| is_newer(version, last))
            {
                out.updated_to = Some(version.to_string());
            }
            out.visibility = m
                .restart
                .take()
                .filter(|r| (0..RESTART_VALID_MS).contains(&(now_ms - r.at)))
                .map(|r| r.visibility);
            // It took effect, so the attempt needs no remembering.
            if m.attempted
                .as_deref()
                .is_some_and(|a| a == version || is_newer(version, a))
            {
                m.attempted = None;
            }
            m.last_version = Some(version.to_string());
        });

        out
    }

    pub fn dismiss(&self, version: &str) {
        self.change(|m| m.dismissed = Some(version.to_string()));
    }

    pub fn is_dismissed(&self, version: &str) -> bool {
        self.read(|m| m.dismissed.as_deref() == Some(version))
    }

    pub fn was_attempted(&self, version: &str) -> bool {
        self.read(|m| m.attempted.as_deref() == Some(version))
    }

    /// Record an automatic attempt before making it. False: do not make it.
    pub fn attempting(&self, version: &str) -> bool {
        self.change(|m| m.attempted = Some(version.to_string()))
    }

    pub fn restarting(&self, visibility: Visibility, now_ms: i64) {
        self.change(|m| {
            m.restart = Some(Restart {
                visibility,
                at: now_ms,
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_that_did_not_take_effect_is_not_retried() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update.json");
        let memory = UpdateMemory::load(path.clone());
        assert_eq!(memory.launched("0.1.0", 0).updated_to, None);

        assert!(memory.attempting("0.2.0"));
        memory.restarting(Visibility::Hidden, 1000);

        // Came back as the old version.
        let memory = UpdateMemory::load(path.clone());
        let launch = memory.launched("0.1.0", 2000);
        assert_eq!(launch.updated_to, None);
        assert_eq!(launch.visibility, Some(Visibility::Hidden));
        assert!(memory.was_attempted("0.2.0"));
        assert!(!memory.was_attempted("0.3.0"), "a newer one may be tried");

        // The marker is used once.
        assert_eq!(memory.launched("0.1.0", 3000).visibility, None);

        // Installed by hand in the end.
        let launch = memory.launched("0.2.0", 4000);
        assert_eq!(launch.updated_to.as_deref(), Some("0.2.0"));
        assert!(!memory.was_attempted("0.2.0"));
    }

    #[test]
    fn dismissal_is_per_version_and_a_stale_marker_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update.json");
        let memory = UpdateMemory::load(path.clone());
        memory.dismiss("0.2.0");
        memory.restarting(Visibility::Minimized, 0);

        let memory = UpdateMemory::load(path);
        assert!(memory.is_dismissed("0.2.0"));
        assert!(!memory.is_dismissed("0.3.0"));
        assert_eq!(
            memory.launched("0.1.0", RESTART_VALID_MS + 1).visibility,
            None
        );
    }
}
