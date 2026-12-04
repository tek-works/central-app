use serde::Serialize;

/// The one error type that crosses the IPC boundary, as `{ code, message }`.
///
/// API errors keep the server's code. Local failures use `network`,
/// `invalid_request`, `unauthorized`, `not_found` or `internal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub code: String,
    pub message: String,
}

impl AppError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unauthorized() -> Self {
        Self::new("unauthorized", "You are not signed in.")
    }

    pub fn account_changed() -> Self {
        Self::new("unauthorized", "You are not signed in to that account.")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_request", message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new("network", message)
    }

    /// The detail goes to the diagnostic log; the webview gets a fixed sentence.
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        tracing::error!("internal error: {detail}");
        Self::new(
            "internal",
            "Something went wrong. Check the activity log for details.",
        )
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        Self::internal(format!("io: {e}"))
    }
}

#[cfg(feature = "app")]
impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        Self::internal(format!("database: {e}"))
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        Self::internal(format!("json: {e}"))
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        tracing::warn!("request failed: {}", e.without_url());
        Self::network("Could not reach TekWorks. Check your connection.")
    }
}

pub type AppResult<T> = Result<T, AppError>;
