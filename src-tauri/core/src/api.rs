//! The only thing that talks to Central, for the app and the command line
//! client alike.
//!
//! Tokens are attached, rotated and stored here. Refresh tokens rotate and
//! reuse revokes the whole family, so every path that changes the session goes
//! through `session_lock`: one refresh at a time, and a sign-out cannot be
//! undone by a refresh that was already in flight. A client that runs several
//! processes ([`Identity::multi_process`]) holds a file lock as well, and
//! rereads the stored session after taking it.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(feature = "app")]
use reqwest::Method;
use reqwest::{RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::auth::{
    AccessToken, AuthState, AuthStatus, Pending, PendingLogin, PollResult, PollStatus, client_info,
    pkce,
};
use crate::error::{AppError, AppResult};
use crate::models::{DeviceStart, HoldingPage, Me, NotificationPage, TokenResponse, User};
use crate::secure::{APP_SERVICE, SecureStore, Slot};

const PREFIX: &str = "/api/app/v1";
const MAX_CURSOR: usize = 512;
/// The server answers `slow_down` to polls under about 4s apart.
const MIN_POLL_GAP: Duration = Duration::from_millis(4500);

/// Which TekWorks client this is. Each signs in as its own device and keeps its
/// own session: refresh tokens rotate, so two programs must never share one.
#[derive(Debug, Clone, Copy)]
pub struct Identity {
    /// The `User-Agent` product.
    pub agent: &'static str,
    /// Credential store service, and the data directory name.
    pub service: &'static str,
    /// Put before the host name on the approval screen.
    pub program: Option<&'static str>,
    /// Several processes may use the stored session at once, each short lived.
    pub multi_process: bool,
}

impl Identity {
    pub const APP: Self = Self {
        agent: "TekWorks-App",
        service: APP_SERVICE,
        program: None,
        multi_process: false,
    };

    /// `twc`.
    pub const CLI: Self = Self {
        agent: "TekWorks-CLI",
        service: "net.tekworks.cli",
        program: Some("twc"),
        multi_process: true,
    };
}

/// What a multi-process client keeps besides the refresh token.
struct Shared {
    lock: PathBuf,
    /// So that one command does not cost one rotation.
    access: SecureStore,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAccess {
    token: String,
    /// Unix seconds.
    expires_at: u64,
    owner: String,
}

/// Held around every change to the session.
struct SessionGuard<'a> {
    _local: tokio::sync::MutexGuard<'a, ()>,
    /// Unlocked when dropped.
    _file: Option<File>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub struct ApiClient {
    http: reqwest::Client,
    identity: Identity,
    shared: Option<Shared>,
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
    client_for(Identity::APP, version)
}

/// TLS needs naming once per process, before the first client.
pub(crate) fn install_tls() {
    // Name the TLS provider rather than rely on there being exactly one. `ring`
    // is what the updater plugin builds with; it is deprecated for lacking
    // post-quantum key exchange, and the alternative (aws-lc) needs a C and
    // CMake toolchain on every target.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn client_for(identity: Identity, version: &str) -> AppResult<reqwest::Client> {
    install_tls();

    reqwest::Client::builder()
        .user_agent(format!("{}/{version}", identity.agent))
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::internal(format!("http client: {e}")))
}

impl ApiClient {
    /// The desktop app's client. See [`Self::for_identity`].
    pub fn new(base: &str, version: &str, data_dir: &Path) -> AppResult<Self> {
        Self::for_identity(Identity::APP, base, version, data_dir)
    }

    /// `base` must come from [`crate::base`]. Restores the stored session
    /// without touching the network.
    pub fn for_identity(
        identity: Identity,
        base: &str,
        version: &str,
        data_dir: &Path,
    ) -> AppResult<Self> {
        let store = SecureStore::slot(identity.service, Slot::Refresh, data_dir, base);
        let shared = identity.multi_process.then(|| Shared {
            lock: data_dir.join("session.lock"),
            access: SecureStore::slot(identity.service, Slot::Access, data_dir, base),
        });
        let user_file = data_dir.join(match crate::base::scope(base) {
            Some(scope) => format!("user-{scope}.json"),
            None => "user.json".to_string(),
        });

        let refresh = store.load();
        let user = refresh.as_ref().and_then(|_| read_user(&user_file));
        let access = refresh
            .as_ref()
            .and_then(|_| read_access(&shared.as_ref()?.access));

        Ok(Self {
            http: client_for(identity, version)?,
            identity,
            shared,
            base: base.to_string(),
            version: version.to_string(),
            store,
            user_file,
            state: Mutex::new(AuthState {
                access,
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

    async fn lock_session(&self) -> AppResult<SessionGuard<'_>> {
        let local = self.session_lock.lock().await;
        let file = match &self.shared {
            Some(shared) => {
                let path = shared.lock.clone();
                // Waiting for another process blocks a thread.
                let file = tokio::task::spawn_blocking(move || lock_file(&path))
                    .await
                    .map_err(|e| AppError::internal(format!("session lock: {e}")))??;
                self.reload();
                Some(file)
            }
            None => None,
        };

        Ok(SessionGuard {
            _local: local,
            _file: file,
        })
    }

    /// Take up what another process stored: it may have rotated the refresh
    /// token, and presenting the old one would revoke the sign-in.
    fn reload(&self) {
        let Some(shared) = &self.shared else { return };
        let refresh = self.store.load();
        let access = refresh.as_ref().and_then(|_| read_access(&shared.access));

        if self.state().refresh == refresh {
            return;
        }

        let user = refresh.as_ref().and_then(|_| read_user(&self.user_file));
        let mut state = self.state();
        state.epoch += 1;
        state.refresh = refresh;
        state.access = access;
        state.user = user;
    }

    // ----------------------------------------------------------- Device flow

    /// Start a login, discarding any earlier one.
    pub async fn login_start(&self) -> AppResult<PendingLogin> {
        self.state().pending = None;

        let (verifier, challenge) = pkce();
        let body = json!({
            "codeChallenge": challenge,
            "client": client_info(&self.version, self.identity.program),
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

        let _session = match self.lock_session().await {
            Ok(guard) => guard,
            Err(e) => {
                self.revoke(&tokens.refresh_token).await;
                return Err(e);
            }
        };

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
        if let Some(shared) = &self.shared {
            shared.access.clear();
        }

        // Persisted first: the old refresh token is already dead. If it cannot
        // be stored the session still works until the app exits.
        if let Err(e) = self.store.save(&tokens.refresh_token) {
            tracing::error!("could not store the session: {e}");
        }

        let user = tokens.user.sanitised(&self.base);

        if let Some(shared) = &self.shared {
            let stored = StoredAccess {
                token: tokens.access_token.clone(),
                expires_at: unix_now().saturating_add(tokens.expires_in.min(86_400)),
                owner: user.id.clone(),
            };
            let saved = serde_json::to_string(&stored)
                .map_err(AppError::from)
                .and_then(|json| shared.access.save(&json));
            if let Err(e) = saved {
                tracing::warn!("could not cache the access token: {e}");
            }
        }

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
        if let Some(shared) = &self.shared {
            shared.access.clear();
        }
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
        // Signs out even if the lock cannot be had.
        let _session = self.lock_session().await;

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

        let _session = self.lock_session().await?;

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
            "client": client_info(&self.version, self.identity.program),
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
    #[cfg(feature = "app")]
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
    #[cfg(all(test, feature = "app"))]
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
    #[cfg(feature = "app")]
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
    #[cfg(feature = "app")]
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

        let Ok(_session) = self.lock_session().await else {
            return Ok(me);
        };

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

    pub async fn notifications(&self, cursor: Option<&str>) -> AppResult<NotificationPage> {
        self.get("/notifications", cursor).await
    }

    /// Mark the member's notifications read; `None` is all of them. Returns how
    /// many are left unread.
    pub async fn mark_notifications_read(&self, ids: Option<&[String]>) -> AppResult<u64> {
        #[derive(Deserialize)]
        struct Left {
            unread: u64,
        }

        let body = match ids {
            Some(ids) if ids.is_empty() || ids.len() > 100 => {
                return Err(AppError::invalid("Between 1 and 100 notifications."));
            }
            Some(ids) => json!({ "ids": ids }),
            None => json!({ "all": true }),
        };

        let url = self.url("/notifications/read");
        let mut token = self.access_token(None).await?;
        let post = |token: &str| self.http.post(&url).bearer_auth(token).json(&body);
        let (mut status, mut text) = send(post(&token)).await?;

        if status == StatusCode::UNAUTHORIZED {
            token = self.access_token(Some(&token)).await?;
            (status, text) = send(post(&token)).await?;
        }

        Ok(decode::<Left>(status, &text)?.unread)
    }
}

fn read_user(path: &Path) -> Option<User> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn read_access(store: &SecureStore) -> Option<AccessToken> {
    let stored: StoredAccess = serde_json::from_str(&store.load()?).ok()?;
    let left = stored.expires_at.saturating_sub(unix_now());

    (left > 0).then(|| AccessToken::new(stored.token, left, stored.owner))
}

fn lock_file(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }

    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let file = options.open(path)?;
    file.lock()?;

    Ok(file)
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
