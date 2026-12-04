//! The only thing in the app that talks to Central.
//!
//! Tokens are attached, rotated and stored here. Refresh tokens rotate and
//! reuse revokes the whole family, so every path that changes the session goes
//! through `session_lock`: one refresh at a time, and a sign-out cannot be
//! undone by a refresh that was already in flight.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::auth::{
    AccessToken, AuthState, AuthStatus, Pending, PendingLogin, PollResult, PollStatus, client_info,
    pkce,
};
use crate::error::{AppError, AppResult};
use crate::models::{DeviceStart, HoldingPage, Me, TokenResponse, User};
use crate::secure::SecureStore;

const PREFIX: &str = "/api/app/v1";
const MAX_CURSOR: usize = 512;
/// The server answers `slow_down` to polls under about 4s apart.
const MIN_POLL_GAP: Duration = Duration::from_millis(4500);

pub struct ApiClient {
    http: reqwest::Client,
    base: String,
    version: String,
    store: SecureStore,
    /// Cached profile, so the signed-in user shows before any network call.
    user_file: PathBuf,
    state: Mutex<AuthState>,
    session_lock: tokio::sync::Mutex<()>,
    /// One poll at a time: a timer and a deep link can fire together, and the
    /// server lets only one of them claim the grant.
    /// Holds when the last poll was sent.
    poll_lock: tokio::sync::Mutex<Option<Instant>>,
    poll_gap: Duration,
}

/// An HTTP client that never follows redirects: following one would resend the
/// request, and its credentials, wherever it points.
pub fn http_client(version: &str) -> AppResult<reqwest::Client> {
    // Name the TLS provider rather than rely on there being exactly one. `ring`
    // is what the updater plugin builds with; it is deprecated for lacking
    // post-quantum key exchange, and the alternative (aws-lc) needs a C and
    // CMake toolchain on every target.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    reqwest::Client::builder()
        .user_agent(format!("TekWorks-App/{version}"))
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::internal(format!("http client: {e}")))
}

impl ApiClient {
    /// `base` must come from [`crate::base`]. Restores the stored session
    /// without touching the network.
    pub fn new(base: &str, version: &str, data_dir: &Path) -> AppResult<Self> {
        let store = SecureStore::new(data_dir, base);
        let user_file = data_dir.join(match crate::base::scope(base) {
            Some(scope) => format!("user-{scope}.json"),
            None => "user.json".to_string(),
        });

        let refresh = store.load();
        let user = refresh
            .as_ref()
            .and_then(|_| serde_json::from_str(&std::fs::read_to_string(&user_file).ok()?).ok());

        Ok(Self {
            http: http_client(version)?,
            base: base.to_string(),
            version: version.to_string(),
            store,
            user_file,
            state: Mutex::new(AuthState {
                refresh,
                user,
                ..Default::default()
            }),
            session_lock: Default::default(),
            poll_lock: Default::default(),
            poll_gap: MIN_POLL_GAP,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn state(&self) -> MutexGuard<'_, AuthState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> AuthStatus {
        self.state().status()
    }

    // ----------------------------------------------------------- Device flow

    /// Start a login, discarding any earlier one.
    pub async fn login_start(&self) -> AppResult<PendingLogin> {
        self.state().pending = None;

        let (verifier, challenge) = pkce();
        let body = json!({
            "codeChallenge": challenge,
            "client": client_info(&self.version),
        });
        let start: DeviceStart = self.post("/auth/device", &body).await?;

        // The system browser is pointed at these, so they are checked.
        let complete = self.check_verification_url(&start.verification_uri_complete)?;
        self.check_verification_url(&start.verification_uri)?;

        let expires_in = start.expires_in.clamp(1, 3600);
        let public = PendingLogin {
            user_code: start.user_code,
            verification_uri: start.verification_uri,
            verification_uri_complete: complete,
            expires_in,
            interval: start.interval.clamp(1, 60),
        };

        self.state().pending = Some(Pending {
            public: public.clone(),
            device_code: start.device_code,
            verifier,
            deadline: Instant::now() + Duration::from_secs(expires_in),
        });

        Ok(public)
    }

    /// https, or Central's own origin (which covers a local dev server).
    fn check_verification_url(&self, raw: &str) -> AppResult<String> {
        let url = Url::parse(raw)
            .map_err(|_| AppError::new("server_error", "The sign-in address is not valid."))?;

        if url.scheme() == "https" || url.origin().ascii_serialization() == self.base {
            Ok(url.to_string())
        } else {
            Err(AppError::new(
                "server_error",
                "The sign-in address is not secure.",
            ))
        }
    }

    /// The address to reopen for the pending login.
    pub fn verification_url(&self) -> AppResult<String> {
        self.status()
            .pending
            .map(|p| p.verification_uri_complete)
            .ok_or_else(|| AppError::invalid("No sign-in is in progress."))
    }

    pub fn login_cancel(&self) {
        self.state().pending = None;
    }

    pub async fn login_poll(&self) -> AppResult<PollResult> {
        let mut last_poll = self.poll_lock.lock().await;

        // A wake-up right after a timed poll waits its turn.
        if let Some(sent) = *last_poll
            && self.pending_pair().is_some()
        {
            tokio::time::sleep(self.poll_gap.saturating_sub(sent.elapsed())).await;
        }

        let Some((device_code, verifier)) = self.pending_pair() else {
            return Ok(self.settled());
        };

        let body = json!({ "deviceCode": device_code, "codeVerifier": verifier });
        *last_poll = Some(Instant::now());
        let outcome: AppResult<TokenResponse> = self.post("/auth/token", &body).await;
        let still_wanted = || {
            self.pending_pair()
                .is_some_and(|(code, _)| code == device_code)
        };

        let tokens = match outcome {
            Ok(tokens) => tokens,
            Err(e) => {
                let status = match e.code.as_str() {
                    "authorization_pending" => PollStatus::Pending,
                    "slow_down" | "rate_limited" => PollStatus::SlowDown,
                    "access_denied" => PollStatus::Denied,
                    "expired_token" => PollStatus::Expired,
                    // Transient: keep the grant and let the caller try again.
                    "network" | "server_error" => return Err(e),
                    _ => {
                        if still_wanted() {
                            self.login_cancel();
                        }
                        return Err(e);
                    }
                };

                if matches!(status, PollStatus::Denied | PollStatus::Expired) && still_wanted() {
                    self.login_cancel();
                }

                return Ok(PollResult { status, user: None });
            }
        };

        let _session = self.session_lock.lock().await;

        // Cancelled or restarted while the request was in flight: the user no
        // longer wants this session, so give it back.
        if !still_wanted() {
            self.revoke(&tokens.refresh_token).await;

            return Ok(PollResult {
                status: PollStatus::Expired,
                user: None,
            });
        }

        let previous = self.state().refresh.clone();
        self.state().epoch += 1;
        let user = self.adopt(tokens);
        self.state().pending = None;

        if let Some(previous) = previous {
            self.revoke(&previous).await;
        }

        Ok(PollResult {
            status: PollStatus::Complete,
            user: Some(user),
        })
    }

    fn pending_pair(&self) -> Option<(String, String)> {
        let state = self.state();
        let p = state.pending.as_ref()?;

        (Instant::now() < p.deadline).then(|| (p.device_code.clone(), p.verifier.clone()))
    }

    /// The answer when there is nothing to poll: a second poll arriving after
    /// the one that completed must not read as a failure.
    fn settled(&self) -> PollResult {
        let had_pending = self.state().pending.take().is_some();
        let status = self.status();

        if status.signed_in && !had_pending {
            PollResult {
                status: PollStatus::Complete,
                user: status.user,
            }
        } else {
            PollResult {
                status: PollStatus::Expired,
                user: None,
            }
        }
    }

    // --------------------------------------------------------------- Session

    /// Take a freshly issued pair. Caller holds `session_lock`.
    fn adopt(&self, tokens: TokenResponse) -> User {
        // Persisted first: the old refresh token is already dead. If it cannot
        // be stored the session still works until the app exits.
        if let Err(e) = self.store.save(&tokens.refresh_token) {
            tracing::error!("could not store the session: {e}");
        }

        let user = tokens.user.sanitised(&self.base);

        // Token, refresh token and user change together: nobody may see one
        // account's token beside another's profile.
        let mut state = self.state();
        state.access = Some(AccessToken::new(
            tokens.access_token,
            tokens.expires_in,
            user.id.clone(),
        ));
        state.refresh = Some(tokens.refresh_token);
        state.user = Some(user.clone());
        drop(state);

        self.set_user(user.clone());

        user
    }

    fn set_user(&self, user: User) {
        let saved = serde_json::to_vec(&user)
            .ok()
            .map(|bytes| crate::fsx::write_private(&self.user_file, &bytes));

        if let Some(Err(e)) = saved {
            tracing::warn!("could not cache the profile: {e}");
        }

        self.state().user = Some(user);
    }

    /// Drop the local session. Caller holds `session_lock`.
    fn forget(&self) -> Option<String> {
        self.store.clear();
        let _ = std::fs::remove_file(&self.user_file);

        let mut state = self.state();
        state.epoch += 1;
        let refresh = state.refresh.take();
        state.access = None;
        state.user = None;
        state.pending = None;

        refresh
    }

    /// Always signs this device out; revoking on the server is best effort.
    pub async fn logout(&self) {
        let _session = self.session_lock.lock().await;

        if let Some(token) = self.forget() {
            self.revoke(&token).await;
        }
    }

    async fn revoke(&self, refresh_token: &str) {
        let body = json!({ "refreshToken": refresh_token });

        if let Err(e) = self.post::<Value>("/auth/revoke", &body).await {
            tracing::warn!("revoke failed: {e}");
        }
    }

    /// A usable access token. `rejected` is one the server just refused.
    async fn access_token(&self, rejected: Option<&str>) -> AppResult<String> {
        let usable = |state: &AuthState| {
            state
                .access
                .as_ref()
                .filter(|a| a.is_fresh() && Some(a.value.as_str()) != rejected)
                .map(|a| a.value.clone())
        };

        if let Some(token) = usable(&self.state()) {
            return Ok(token);
        }

        let _session = self.session_lock.lock().await;

        // Someone else may have refreshed while this caller waited.
        if let Some(token) = usable(&self.state()) {
            return Ok(token);
        }

        let refresh = self
            .state()
            .refresh
            .clone()
            .ok_or_else(AppError::unauthorized)?;
        let body = json!({
            "refreshToken": refresh,
            "client": client_info(&self.version),
        });

        let (status, text) = send(self.http.post(self.url("/auth/refresh")).json(&body)).await?;

        match decode::<TokenResponse>(status, &text) {
            Ok(tokens) => {
                let access = tokens.access_token.clone();
                self.adopt(tokens);
                Ok(access)
            }
            // Only a 401 `unauthorized` ends the session; being offline, rate
            // limited or a server fault keeps the token.
            Err(e) if status == StatusCode::UNAUTHORIZED && e.code == "unauthorized" => {
                self.forget();
                Err(AppError::new(
                    "unauthorized",
                    "Your session ended. Sign in again.",
                ))
            }
            Err(e) => Err(e),
        }
    }

    // -------------------------------------------------------------- Requests

    fn url(&self, path: &str) -> String {
        format!("{}{PREFIX}{path}", self.base)
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> AppResult<T> {
        let (status, text) = send(self.http.post(self.url(path)).json(body)).await?;

        decode(status, &text)
    }

    /// A bearer GET, retried once through a refresh.
    async fn get<T: DeserializeOwned>(&self, path: &str, cursor: Option<&str>) -> AppResult<T> {
        let mut url = Url::parse(&self.url(path)).map_err(|e| AppError::internal(e.to_string()))?;

        if let Some(cursor) = cursor {
            if cursor.len() > MAX_CURSOR {
                return Err(AppError::invalid("Bad page cursor."));
            }
            url.query_pairs_mut().append_pair("cursor", cursor);
        }

        let mut token = self.access_token(None).await?;
        let (mut status, mut text) = send(self.http.get(url.clone()).bearer_auth(&token)).await?;

        if status == StatusCode::UNAUTHORIZED {
            token = self.access_token(Some(&token)).await?;
            (status, text) = send(self.http.get(url).bearer_auth(&token)).await?;
        }

        decode(status, &text)
    }

    // ------------------------------------------------------------ Catalogue

    /// A URL under the prefix from separate path segments, so nothing in an id
    /// can change which route is asked for.
    fn route(&self, segments: &[&str], query: &[(&str, &str)]) -> AppResult<Url> {
        if segments
            .iter()
            .any(|s| s.is_empty() || *s == "." || *s == "..")
        {
            return Err(AppError::invalid("Bad request."));
        }
        let mut url = Url::parse(&self.url("")).map_err(|e| AppError::internal(e.to_string()))?;
        url.path_segments_mut()
            .map_err(|()| AppError::internal("base cannot have a path"))?
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }

        Ok(url)
    }

    /// A GET that works signed out and says who is asking when signed in. The
    /// flag says whether the answer is the signed-in member's.
    async fn open_get(&self, url: Url, timeout: Duration) -> AppResult<(reqwest::Response, bool)> {
        let send = |token: Option<&str>| {
            let request = self.http.get(url.clone()).timeout(timeout);
            match token {
                Some(token) => request.bearer_auth(token),
                None => request,
            }
            .send()
        };

        let token = match self.access_token(None).await {
            Ok(token) => Some(token),
            // No session, or the server just ended it: browse anonymously.
            Err(e) if e.code == "unauthorized" => None,
            Err(e) => return Err(e),
        };
        let mut response = send(token.as_deref()).await?;

        if response.status() == StatusCode::UNAUTHORIZED
            && let Some(old) = &token
        {
            let new = self.access_token(Some(old)).await?;
            response = send(Some(&new)).await?;
        }

        Ok((response, token.is_some()))
    }

    pub(crate) async fn catalogue<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> AppResult<(T, bool)> {
        let url = self.route(segments, query)?;
        let (response, signed) = self.open_get(url, Duration::from_secs(30)).await?;
        let status = response.status();
        let bytes = limited(response, MAX_JSON).await?;

        Ok((decode(status, &String::from_utf8_lossy(&bytes))?, signed))
    }

    /// A file from the API, refused past `max` bytes.
    pub(crate) async fn download(&self, segments: &[&str], max: u64) -> AppResult<Vec<u8>> {
        let url = self.route(segments, &[])?;
        let (response, _) = self.open_get(url, Duration::from_secs(180)).await?;
        let status = response.status();

        if !status.is_success() {
            let bytes = limited(response, MAX_JSON).await?;
            return match decode::<Value>(status, &String::from_utf8_lossy(&bytes)) {
                Err(e) => Err(e),
                Ok(_) => Err(AppError::new("server_error", "The download failed.")),
            };
        }

        limited(response, max).await
    }

    /// Become `user_id` without a browser. The refresh token names the account
    /// so a mock server can answer for the right one.
    #[cfg(test)]
    pub(crate) fn test_sign_in(&self, user_id: &str) {
        self.state().epoch += 1;
        self.adopt(TokenResponse {
            access_token: format!("access-{user_id}"),
            refresh_token: format!("refresh-{user_id}"),
            expires_in: 3600,
            user: User {
                id: user_id.to_string(),
                name: Some(user_id.to_string()),
                username: None,
                email: None,
                avatar: None,
                role: "USER".to_string(),
            },
        });
    }

    /// The signed-in member, if known. A stored session whose profile is not
    /// cached yet reads as `None`: nothing can be attributed to it.
    pub fn account_id(&self) -> Option<String> {
        let state = self.state();
        state.refresh.as_ref()?;
        state.user.as_ref().map(|u| u.id.clone())
    }

    /// An access token the server issued to `account`, or nothing.
    async fn token_for(&self, account: &str, rejected: Option<&str>) -> AppResult<String> {
        if self.account_id().as_deref() != Some(account) {
            return Err(AppError::account_changed());
        }

        let token = self.access_token(rejected).await?;

        match &self.state().access {
            Some(access) if access.value == token && access.owner == account => Ok(token),
            _ => Err(AppError::account_changed()),
        }
    }

    /// A bearer request on behalf of exactly `account`, retried once through a
    /// refresh. Fails without sending if the session belongs to anyone else.
    /// `path` is built by this crate, never by the webview.
    pub(crate) async fn request_as(
        &self,
        account: &str,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> AppResult<(u16, String)> {
        let mut url = Url::parse(&self.url(path)).map_err(|e| AppError::internal(e.to_string()))?;

        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }

        let build = |token: &str| {
            let request = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(token);

            match body {
                Some(body) => request.json(body),
                None => request,
            }
        };

        let mut token = self.token_for(account, None).await?;
        let (mut status, mut text) = send(build(&token)).await?;

        if status == StatusCode::UNAUTHORIZED {
            token = self.token_for(account, Some(&token)).await?;
            (status, text) = send(build(&token)).await?;
        }

        Ok((status.as_u16(), text))
    }

    pub async fn me(&self) -> AppResult<Me> {
        let epoch = self.state().epoch;
        let mut me: Me = self.get("/me", None).await?;
        me.user = me.user.sanitised(&self.base);

        let _session = self.session_lock.lock().await;

        // Not if a sign-out or another sign-in landed while in flight.
        let same_session = {
            let state = self.state();
            state.refresh.is_some() && state.epoch == epoch
        };

        if same_session {
            self.set_user(me.user.clone());
        }

        Ok(me)
    }

    pub async fn services(&self, cursor: Option<&str>) -> AppResult<HoldingPage> {
        self.get("/services", cursor).await
    }

    pub async fn licenses(&self, cursor: Option<&str>) -> AppResult<HoldingPage> {
        self.get("/licenses", cursor).await
    }
}

const MAX_JSON: u64 = 2 * 1024 * 1024;

/// The body, counted as it arrives (after any decompression).
async fn limited(mut response: reqwest::Response, max: u64) -> AppResult<Vec<u8>> {
    let mut body = Vec::new();

    while let Some(chunk) = response.chunk().await? {
        if (body.len() + chunk.len()) as u64 > max {
            return Err(AppError::new("server_error", "The response is too large."));
        }
        body.extend_from_slice(&chunk);
    }

    Ok(body)
}

async fn send(request: RequestBuilder) -> AppResult<(StatusCode, String)> {
    let response = request.send().await?;
    let status = response.status();

    Ok((status, response.text().await?))
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    code: String,
    #[serde(default)]
    message: String,
}

/// A 2xx body is the object itself; a failure is `{ error: { code, message } }`.
pub(crate) fn decode<T: DeserializeOwned>(status: StatusCode, text: &str) -> AppResult<T> {
    // A body that is not ours means something in front of Central answered.
    let unexpected = || {
        AppError::new(
            "server_error",
            format!("Unexpected response from the server ({}).", status.as_u16()),
        )
    };

    if status.is_success() {
        return serde_json::from_str(text).map_err(|e| {
            tracing::error!(
                "unreadable response: {:?} at column {}",
                e.classify(),
                e.column()
            );
            unexpected()
        });
    }

    let body: ErrorBody = serde_json::from_str(text).map_err(|_| unexpected())?;
    let message: String = body.error.message.chars().take(500).collect();

    Err(AppError::new(
        body.error.code,
        if message.is_empty() {
            "The request failed.".to_string()
        } else {
            message
        },
    ))
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
