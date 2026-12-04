//! The activity log behind Settings: a record of what the app did on the user's
//! behalf. One JSON object per line. `tracing` carries developer diagnostics.
//!
//! Never write a token, device code or verifier into it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    /// Sign-ins, update installs and the like. Written even with logging off.
    Security,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub time: String,
    pub level: LogLevel,
    pub message: String,
}

/// Rotate to `<file>.1` past this size.
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_READ: usize = 2000;
const MAX_MESSAGE: usize = 1000;

pub fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

pub struct Audit {
    path: PathBuf,
    /// Serialises access to the files; the value is whether non-security entries are kept.
    verbose: Mutex<bool>,
}

impl Audit {
    pub fn new(path: PathBuf, verbose: bool) -> Self {
        Self {
            path,
            verbose: Mutex::new(verbose),
        }
    }

    pub fn set_verbose(&self, on: bool) {
        *self.verbose.lock().unwrap_or_else(|e| e.into_inner()) = on;
    }

    fn rotated(&self) -> PathBuf {
        let mut p = self.path.as_os_str().to_owned();
        p.push(".1");
        p.into()
    }

    pub fn info(&self, message: impl AsRef<str>) {
        self.write(LogLevel::Info, message.as_ref());
    }

    pub fn warn(&self, message: impl AsRef<str>) {
        self.write(LogLevel::Warn, message.as_ref());
    }

    pub fn error(&self, message: impl AsRef<str>) {
        self.write(LogLevel::Error, message.as_ref());
    }

    pub fn security(&self, message: impl AsRef<str>) {
        self.write(LogLevel::Security, message.as_ref());
    }

    /// Best effort: logging must never fail the thing being logged.
    pub fn write(&self, level: LogLevel, message: &str) {
        let verbose = self.verbose.lock().unwrap_or_else(|e| e.into_inner());

        if !*verbose && level != LogLevel::Security {
            return;
        }

        let entry = LogEntry {
            time: now_rfc3339(),
            level,
            message: message
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(MAX_MESSAGE)
                .collect(),
        };

        if let Err(e) = self.append(&entry) {
            tracing::warn!("activity log write failed: {e}");
        }
    }

    fn append(&self, entry: &LogEntry) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }

        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_BYTES) {
            std::fs::rename(&self.path, self.rotated())?;
        }

        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');

        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        options.open(&self.path)?.write_all(&line)
    }

    /// Newest first.
    pub fn read(&self, limit: usize) -> Vec<LogEntry> {
        let _guard = self.verbose.lock().unwrap_or_else(|e| e.into_inner());
        let limit = limit.min(MAX_READ);
        let mut out = Vec::new();

        for path in [self.path.clone(), self.rotated()] {
            if out.len() >= limit {
                break;
            }

            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };

            let wanted = limit - out.len();
            out.extend(
                text.lines()
                    .rev()
                    .filter_map(|l| serde_json::from_str::<LogEntry>(l).ok())
                    .take(wanted),
            );
        }

        out
    }

    pub fn clear(&self) -> std::io::Result<()> {
        let _guard = self.verbose.lock().unwrap_or_else(|e| e.into_inner());

        for path in [self.path.clone(), self.rotated()] {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(verbose: bool) -> (tempfile::TempDir, Audit) {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path().join("logs/activity.log"), verbose);
        (dir, audit)
    }

    #[test]
    fn newest_first_bounded_and_clearable() {
        let (_dir, audit) = log(true);

        audit.info("one");
        audit.warn("two\nlines");
        audit.error("three");

        let two = audit.read(2);
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].message, "three");
        assert_eq!(two[1].message, "two lines");

        audit.clear().unwrap();
        assert!(audit.read(10).is_empty());
        audit.clear().unwrap();
    }

    #[test]
    fn switching_logging_off_keeps_security_entries() {
        let (_dir, audit) = log(false);

        audit.info("quiet");
        audit.error("quiet");
        audit.security("signed in");

        let entries = audit.read(10);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, LogLevel::Security);
    }

    #[test]
    fn rotation_keeps_recent_entries_readable() {
        let (_dir, audit) = log(true);
        let long = "x".repeat(MAX_MESSAGE);

        for _ in 0..1100 {
            audit.info(&long);
        }
        audit.info("last");

        assert!(audit.rotated().exists());
        assert_eq!(audit.read(1500).len(), 1101);
        assert_eq!(audit.read(1)[0].message, "last");
    }
}
