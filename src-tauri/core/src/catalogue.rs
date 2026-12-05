//! The server's tool and article catalogue as it sends it. The app maps these
//! for its webview (`tools::catalogue`); the command line client prints them.
//! What it says is displayed; what gets installed is decided by the signed
//! package itself.

use serde::{Deserialize, Serialize};

use crate::api::ApiClient;
use crate::error::{AppError, AppResult};

pub(crate) const MAX_CURSOR: usize = 512;
const MAX_QUERY: usize = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    Free,
    Premium,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub version: String,
    pub min_app_version: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub released_at: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub author: String,
    pub access: Access,
    #[serde(default)]
    pub entitled: bool,
    #[serde(default)]
    pub addon_for: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub repo_url: Option<String>,
    pub latest: Version,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detail {
    #[serde(flatten)]
    pub summary: Summary,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub versions: Vec<Version>,
    /// Versions taken back after they were published. Absent: none.
    #[serde(default, rename = "withdrawnVersions")]
    pub withdrawn_versions: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List<T> {
    pub items: Vec<T>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// `^[a-z0-9][a-z0-9-]{1,47}$`: tool ids, data types and the like.
pub fn valid_id(id: &str) -> bool {
    (2..=48).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// An id the app accepts for a tool or an add-on.
pub fn valid_tool_id(id: &str) -> bool {
    valid_id(id) && id != "heartbeat"
}

pub(crate) fn check_cursor(cursor: Option<&str>) -> AppResult<()> {
    if cursor.is_some_and(|c| c.len() > MAX_CURSOR) {
        return Err(AppError::invalid("Bad page cursor."));
    }
    Ok(())
}

pub(crate) fn check_tool_id(id: &str) -> AppResult<()> {
    valid_tool_id(id)
        .then_some(())
        .ok_or_else(|| AppError::new("not_found", "No such tool."))
}

/// One page of published tools.
pub async fn tools(
    api: &ApiClient,
    cursor: Option<&str>,
    query: Option<&str>,
) -> AppResult<List<Summary>> {
    check_cursor(cursor)?;
    let query: Option<String> = query
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| q.chars().take(MAX_QUERY).collect());
    let mut params = Vec::new();
    if let Some(cursor) = cursor {
        params.push(("cursor", cursor));
    }
    if let Some(query) = &query {
        params.push(("q", query.as_str()));
    }
    let (mut list, _): (List<Summary>, _) = api.catalogue(&["tools"], &params).await?;
    list.items.retain(|t| valid_tool_id(&t.id));

    Ok(list)
}

/// The flag says whether `entitled` is about the signed-in member.
pub async fn tool(api: &ApiClient, id: &str) -> AppResult<(Detail, bool)> {
    check_tool_id(id)?;
    let (detail, signed): (Detail, _) = api.catalogue(&["tools", id], &[]).await?;
    if detail.summary.id != id {
        return Err(AppError::new("server_error", "Unexpected response."));
    }

    Ok((detail, signed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid_tool_id("port-check"));
        for bad in ["", "a", "-ab", "Ab", "a/b", "..", "heartbeat"] {
            assert!(!valid_tool_id(bad), "{bad}");
        }
    }
}
