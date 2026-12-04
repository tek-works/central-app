//! Wire types of the app API. Deserialising into these drops anything extra the
//! server might send, so only the fields in the contract reach the webview.

use serde::{Deserialize, Serialize};

/// Self-reported identity shown on the browser's approval screen.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Client {
    pub name: String,
    pub platform: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub name: Option<String>,
    pub username: Option<String>,
    pub email: Option<String>,
    pub avatar: Option<String>,
    pub role: String,
}

impl User {
    /// Keep an avatar only if it is https or on Central's own origin.
    pub fn sanitised(mut self, base: &str) -> Self {
        self.avatar = self.avatar.filter(|a| match url::Url::parse(a) {
            Ok(u) => u.scheme() == "https" || u.origin().ascii_serialization() == base,
            Err(_) => false,
        });
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub user: User,
    pub balance_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingPage {
    pub items: Vec<Holding>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Holding {
    pub id: String,
    pub created_at: String,
    pub module_name: String,
    pub product_name: String,
    pub plan_name: String,
    pub granted: bool,
    pub status: String,
    pub paid_through: Option<String>,
    pub term_unit: Option<String>,
    pub term_count: Option<i64>,
    pub auto_renew: bool,
    pub renewal_price_cents: Option<i64>,
    pub tier: Option<String>,
    pub seats: Option<i64>,
    pub key_hint: Option<String>,
    pub last_renewal_error: Option<String>,
    #[serde(default)]
    pub activations: Vec<Activation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activation {
    pub id: String,
    pub hostname: Option<String>,
    pub client_version: Option<String>,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked: bool,
}

/// A website notification, as the server sends it. `path` is site-relative and
/// is only ever opened through `site::site_path_url`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebNotification {
    pub id: String,
    pub created_at: String,
    pub category: String,
    pub severity: String,
    pub title: String,
    pub body: String,
    pub path: Option<String>,
    pub read_at: Option<String>,
}

/// Newest first.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPage {
    pub items: Vec<WebNotification>,
    #[serde(default)]
    pub unread: u64,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

/// No `Debug`: this holds both tokens.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: u64,
    pub user: User,
}
