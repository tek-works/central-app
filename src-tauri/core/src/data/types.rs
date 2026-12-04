//! What a tool declares, and the shapes the data layer hands out.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{AppError, AppResult};

/// Reserved data type id: delivering a tool's alerts through the website.
pub const ALERTS: &str = "alerts";
const ALERTS_NAME: &str = "Alerts";
const ALERTS_DESCRIPTION: &str = "The title, message, severity and time of each alert this tool \
     raises, so TekWorks can show it on the website and may email you.";

pub const DEFAULT_RETENTION_DAYS: u32 = 30;
pub const MAX_RETENTION_DAYS: u32 = 3650;

pub const MAX_SERIES: usize = 120;
pub const MAX_RECORD_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataType {
    pub id: String,
    pub name: String,
    /// Says in plain words exactly what is sent.
    pub description: String,
    /// Whether it can be synced to the web at all.
    pub syncable: bool,
}

/// What a tool tells the app about itself. The installable tool system feeds
/// these to [`super::Hub::register`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Declaration {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Raised whenever what the tool sends changes.
    pub declaration_version: u32,
    pub data_types: Vec<DataType>,
    /// Whether its alerts can also be delivered through the website.
    pub web_alerts: bool,
    /// Ask the website to say so when this tool goes silent.
    pub heartbeat_sec: Option<u32>,
    /// A development stand-in, not a real tool.
    #[serde(default)]
    pub sample: bool,
}

/// A data type as the server and the consent prompt see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebType {
    pub id: String,
    pub name: String,
    pub description: String,
}

/// Exactly what a member consented to, kept so that later requests never
/// describe anything else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub tool_name: String,
    pub declaration_version: u32,
    pub data_types: Vec<WebType>,
    pub heartbeat_sec: Option<u32>,
}

/// `^[a-z0-9][a-z0-9-]{1,47}$`
pub fn valid_id(id: &str) -> bool {
    (2..=48).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn within(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

impl Declaration {
    pub fn validate(&self) -> AppResult<()> {
        let bad = |what: &str| {
            Err(AppError::invalid(format!(
                "Tool declaration {:?}: {what}.",
                self.id
            )))
        };

        // `heartbeat` is a route of its own on the server.
        if !valid_id(&self.id) || self.id == "heartbeat" {
            return bad("bad tool id");
        }
        if !within(&self.name, 60) || !within(&self.description, 300) {
            return bad("bad name or description");
        }
        if self.declaration_version == 0 {
            return bad("declarationVersion starts at 1");
        }

        for (i, t) in self.data_types.iter().enumerate() {
            if !valid_id(&t.id) || t.id == ALERTS {
                return bad("bad or reserved data type id");
            }
            if !within(&t.name, 60) || !within(&t.description, 300) {
                return bad("bad data type name or description");
            }
            if self.data_types[..i].iter().any(|o| o.id == t.id) {
                return bad("duplicate data type");
            }
        }

        if self.web_types().len() > 20 {
            return bad("more than 20 syncable data types");
        }

        match self.heartbeat_sec {
            Some(s) if !(60..=86_400).contains(&s) => bad("heartbeatSec is 60..86400"),
            Some(_) if self.web_types().is_empty() => bad("a heartbeat needs web support"),
            _ => Ok(()),
        }
    }

    /// What could be sent. Empty means the tool does not support the web.
    pub fn web_types(&self) -> Vec<WebType> {
        let mut types: Vec<WebType> = self
            .data_types
            .iter()
            .filter(|t| t.syncable)
            .map(|t| WebType {
                id: t.id.clone(),
                name: t.name.clone(),
                description: t.description.clone(),
            })
            .collect();

        if self.web_alerts {
            types.push(WebType {
                id: ALERTS.to_string(),
                name: ALERTS_NAME.to_string(),
                description: ALERTS_DESCRIPTION.to_string(),
            });
        }

        types
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            tool_name: self.name.clone(),
            declaration_version: self.declaration_version,
            data_types: self.web_types(),
            heartbeat_sec: self.heartbeat_sec,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "critical" => Self::Critical,
            "warning" => Self::Warning,
            _ => Self::Info,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: String,
    pub series: String,
    /// Unix milliseconds.
    pub time: i64,
    pub data: serde_json::Value,
}

pub fn iso(ms: i64) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

pub fn parse_iso(text: &str) -> Option<i64> {
    let t = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

// ------------------------------------------------------------------ Overview

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WebState {
    /// Not asked yet.
    Unknown,
    Available,
    /// The server has no sync routes.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    Unsupported,
    Off,
    On,
    NeedsConsent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Heartbeat {
    None,
    On,
    /// Turned off by signing out; the member turns it back on.
    Paused,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncInfo {
    pub status: SyncStatus,
    pub enabled: Vec<String>,
    pub consented_at: Option<String>,
    pub reason: Option<String>,
    pub queued: u64,
    pub heartbeat: Heartbeat,
    /// As last reported by the server.
    pub web_record_count: Option<u64>,
    pub has_web_copy: bool,
    /// Turned off here, and the server has not been told yet.
    pub pending_off: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub syncable: bool,
    /// `None` for alerts, which are not records.
    pub local_count: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Gap {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Coverage {
    /// Since when, within the last day, the tool is known to have been watching.
    /// `None`: it never reported in that time.
    pub since: Option<String>,
    pub gaps: Vec<Gap>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolData {
    pub id: String,
    pub name: String,
    pub description: String,
    pub installed: bool,
    pub sample: bool,
    pub muted: bool,
    pub data_types: Vec<TypeInfo>,
    pub record_count: u64,
    pub oldest_at: Option<String>,
    pub retention_days: u32,
    pub web_support: bool,
    pub sync: SyncInfo,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub device_id: String,
    pub device_name: String,
    pub account_id: Option<String>,
    pub web: WebState,
    pub server_retention_days: Option<u32>,
    pub web_muted: bool,
    pub tools: Vec<ToolData>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentPrompt {
    pub tool_id: String,
    pub tool_name: String,
    pub declaration_version: u32,
    pub account_id: String,
    pub device_name: String,
    pub data_types: Vec<WebType>,
    /// How long TekWorks keeps what is sent.
    pub retention_days: u32,
    pub heartbeat_sec: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    /// `local:<id>` or `web:<id>`.
    pub id: String,
    pub source: &'static str,
    pub created_at: String,
    pub category: String,
    pub severity: Severity,
    pub title: String,
    pub body: String,
    pub tool_id: Option<String>,
    pub tool_name: Option<String>,
    /// Has a page on the website. The path itself stays in Rust.
    pub can_open: bool,
    pub read: bool,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotificationList {
    pub items: Vec<Notification>,
    /// Unread, not counting muted ones.
    pub unread: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip() {
        assert_eq!(parse_iso(&iso(1_700_000_000_123)), Some(1_700_000_000_123));
        assert_eq!(
            parse_iso("2026-12-03T10:00:00.000Z"),
            parse_iso("2026-12-03T10:00:00Z")
        );
        assert_eq!(parse_iso("yesterday"), None);
    }

    #[test]
    fn ids_follow_the_contract() {
        for good in ["ab", "a-b", "9tool", &"x".repeat(48)] {
            assert!(valid_id(good), "{good}");
        }
        for bad in ["a", "-ab", "Ab", "a_b", "a.b", &"x".repeat(49)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }
}
