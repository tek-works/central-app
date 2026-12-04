//! The Console: installing `twc`, the command line client, and running it. See
//! docs/contract.md, Console.
//!
//! The rules:
//! - Only the binary installed here is ever run, with arguments split from the
//!   typed line. No shell is involved.
//! - Nothing is made executable before its signature is checked with the app's
//!   release key, and the signature must name that file and that version.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use url::Url;

use crate::error::{AppError, AppResult};
use crate::signature::TrustedKey;

const RELEASES_API: &str = "https://api.github.com/repos/tek-works/central-cli/releases/latest";
const DOWNLOADS: &str = "https://github.com/tek-works/central-cli/releases/download";

const MAX_RELEASE_JSON: u64 = 1024 * 1024;
const MAX_SIGNATURE: u64 = 4 * 1024;
const MAX_BINARY: u64 = 100 * 1024 * 1024;

const MAX_LINE: usize = 4096;
const MAX_ARGS: usize = 64;
const MAX_OUTPUT: usize = 1024 * 1024;
/// Past this a line is passed on in pieces.
const MAX_PENDING: usize = 8 * 1024;
/// A sign-in waits ten minutes for the browser.
const RUN_LIMIT: Duration = Duration::from_secs(11 * 60);
/// For output still in the pipes once the program has ended.
const DRAIN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStatus {
    /// There is a `twc` build for this computer.
    pub supported: bool,
    pub installed: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleResult {
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConsoleOutput {
    pub stream: Stream,
    pub text: String,
}

/// Where releases are. Fixed; tests point it at a local server.
struct Source {
    latest: String,
    downloads: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Installed {
    version: String,
}

/// The release asset for a computer, if one is built for it.
pub fn asset_name(os: &str, arch: &str, version: &str) -> Option<String> {
    let suffix = match (os, arch) {
        ("linux", "x86_64") => "linux-x86_64",
        ("windows", "x86_64") => "windows-x86_64.exe",
        ("macos", "x86_64" | "aarch64") => "macos-universal",
        _ => return None,
    };

    Some(format!("twc-{version}-{suffix}"))
}

fn here(version: &str) -> Option<String> {
    asset_name(std::env::consts::OS, std::env::consts::ARCH, version)
}

fn no_release() -> AppError {
    AppError::new("no_release", "No release of twc has been published yet.")
}

fn unsupported() -> AppError {
    AppError::new("incompatible", "There is no twc build for this computer.")
}

fn bad_signature() -> AppError {
    AppError::new(
        "bad_signature",
        "The download is not signed by TekWorks, so it was not installed.",
    )
}

fn install_failed(message: &str) -> AppError {
    AppError::new("install_failed", message)
}

/// `vMAJOR.MINOR.PATCH`, a stable release only.
fn stable_version(tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix('v')?).ok()?;

    (version.pre.is_empty() && version.build.is_empty()).then_some(version)
}

/// The signed comment `tauri signer sign --app-version` writes is tab
/// separated `key:value` fields. Both fields must be there and match: the key
/// also signs the app itself, which must not pass for `twc`.
fn signed_for(comment: &str, file: &str, version: &str) -> bool {
    let field = |name: &str| {
        let mut values = comment.split('\t').filter_map(|f| f.strip_prefix(name));
        let first = values.next();
        first.filter(|_| values.next().is_none())
    };

    field("file:") == Some(file) && field("version:") == Some(version)
}

/// https on GitHub's own hosts, which is where release downloads go.
fn github_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| h == "github.com" || h.ends_with(".githubusercontent.com"))
}

/// Split a typed line into arguments. Not a shell: only quotes group, and a
/// backslash escapes only a quote, a backslash or a space.
pub fn split_args(line: &str) -> AppResult<Vec<String>> {
    if line.len() > MAX_LINE {
        return Err(AppError::invalid("That line is too long."));
    }
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return Err(AppError::invalid("A command is one line of ordinary text."));
    }

    let mut args = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            // Nothing is special between single quotes.
            '\\' if quote != Some('\'') => {
                let next = chars.next_if(|n| matches!(n, '"' | '\'' | '\\' | ' '));
                word.get_or_insert_default().push(next.unwrap_or('\\'));
            }
            '"' | '\'' if quote.is_none() => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            c if quote == Some(c) => quote = None,
            ' ' | '\t' if quote.is_none() => args.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }

    if quote.is_some() {
        return Err(AppError::invalid("A quote is not closed."));
    }
    args.extend(word);

    // Typing the program's name is natural.
    if args.first().is_some_and(|a| a == "twc") {
        args.remove(0);
    } else if args.is_empty() {
        return Err(AppError::invalid("Type a command, or help."));
    }
    if args.len() > MAX_ARGS {
        return Err(AppError::invalid("Too many words."));
    }

    Ok(args)
}

/// Terminal escapes and other control characters are dropped.
fn clean(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// How much of `pending` can be passed on now: whole lines, or all of a line
/// that has grown long, without cutting a character in half.
fn ready(pending: &[u8]) -> usize {
    if let Some(end) = pending.iter().rposition(|&b| b == b'\n') {
        return end + 1;
    }
    if pending.len() < MAX_PENDING {
        return 0;
    }

    match std::str::from_utf8(pending) {
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        _ => pending.len(),
    }
}

async fn pump(
    mut from: impl AsyncRead + Unpin,
    stream: Stream,
    to: mpsc::Sender<(Stream, Vec<u8>)>,
) {
    let mut pending = Vec::new();
    let mut chunk = [0u8; 4096];

    loop {
        let n = match from.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&chunk[..n]);
        let take = ready(&pending);
        if take > 0
            && to
                .send((stream, pending.drain(..take).collect()))
                .await
                .is_err()
        {
            return;
        }
    }

    if !pending.is_empty() {
        let _ = to.send((stream, pending)).await;
    }
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).kill_on_drop(true);

    // No console window flashing up behind the app.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    command
}

pub struct Console {
    dir: PathBuf,
    key: Option<TrustedKey>,
    source: Source,
    http: reqwest::Client,
    installing: tokio::sync::Mutex<()>,
    /// Stops the command that is running; present while one is.
    running: Mutex<Option<Option<oneshot::Sender<()>>>>,
}

/// Frees the one running slot however the run ends.
struct Slot<'a>(&'a Console);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Console {
    /// `dir` is the Console's own directory in the app's data. `public_key` is
    /// the app's release key.
    pub fn new(dir: PathBuf, public_key: Option<&str>, app_version: &str) -> AppResult<Self> {
        Self::with_source(
            dir,
            public_key,
            app_version,
            Source {
                latest: RELEASES_API.to_string(),
                downloads: DOWNLOADS.to_string(),
            },
        )
    }

    fn with_source(
        dir: PathBuf,
        public_key: Option<&str>,
        app_version: &str,
        source: Source,
    ) -> AppResult<Self> {
        crate::api::install_tls();

        // No credential is ever attached to this client.
        let http = reqwest::Client::builder()
            .user_agent(format!("TekWorks-App/{app_version}"))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() < 5 && github_redirect(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|e| AppError::internal(format!("http client: {e}")))?;

        Ok(Self {
            dir,
            key: public_key.and_then(TrustedKey::parse),
            source,
            http,
            installing: Default::default(),
            running: Default::default(),
        })
    }

    fn binary(&self) -> PathBuf {
        self.dir
            .join(format!("twc{}", std::env::consts::EXE_SUFFIX))
    }

    fn record(&self) -> PathBuf {
        self.dir.join("installed.json")
    }

    fn installed(&self) -> Option<Version> {
        let text = std::fs::read_to_string(self.record()).ok()?;
        let installed: Installed = serde_json::from_str(&text).ok()?;

        self.binary()
            .is_file()
            .then(|| Version::parse(&installed.version).ok())
            .flatten()
    }

    pub fn status(&self) -> ConsoleStatus {
        let version = self.installed().map(|v| v.to_string());

        ConsoleStatus {
            supported: here("0.0.0").is_some(),
            installed: version.is_some(),
            version,
        }
    }

    async fn fetch(&self, url: &str, max: u64, missing: AppError) -> AppResult<Vec<u8>> {
        let mut response = self
            .http
            .get(url)
            .header(
                "accept",
                "application/vnd.github+json, application/octet-stream",
            )
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|e| {
                tracing::warn!("twc download: {}", e.without_url());
                AppError::network("Could not reach GitHub. Check your connection.")
            })?;
        let status = response.status().as_u16();

        match status {
            200 => {}
            404 => return Err(missing),
            403 | 429 => {
                return Err(AppError::new(
                    "rate_limited",
                    "GitHub is limiting requests from this address. Try again later.",
                ));
            }
            _ => {
                return Err(AppError::new(
                    "server_error",
                    format!("GitHub answered {status}."),
                ));
            }
        }

        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AppError::network("The download was interrupted."))?
        {
            if (body.len() + chunk.len()) as u64 > max {
                return Err(AppError::new("server_error", "The download is too large."));
            }
            body.extend_from_slice(&chunk);
        }

        Ok(body)
    }

    /// Install the latest stable release, unless that or a newer one is here.
    pub async fn install(&self) -> AppResult<ConsoleStatus> {
        let key = self
            .key
            .as_ref()
            .ok_or_else(|| install_failed("This build has no release key to check twc with."))?;
        if here("0.0.0").is_none() {
            return Err(unsupported());
        }
        let _one = self.installing.lock().await;

        let body = self
            .fetch(&self.source.latest, MAX_RELEASE_JSON, no_release())
            .await?;
        let release: Release = serde_json::from_slice(&body)
            .map_err(|_| AppError::new("server_error", "GitHub's answer was not readable."))?;
        let version = stable_version(&release.tag_name)
            .filter(|_| !release.draft && !release.prerelease)
            .ok_or_else(no_release)?;

        if self.installed().is_some_and(|have| have >= version) {
            return Ok(self.status());
        }

        let name = here(&version.to_string()).ok_or_else(unsupported)?;
        let has = |wanted: &str| release.assets.iter().any(|a| a.name == wanted);
        let signature_name = format!("{name}.sig");
        if !has(&name) || !has(&signature_name) {
            return Err(AppError::new(
                "incompatible",
                "The latest release has no twc build for this computer.",
            ));
        }

        let from = format!("{}/v{version}", self.source.downloads);
        let signature = self
            .fetch(
                &format!("{from}/{signature_name}"),
                MAX_SIGNATURE,
                no_release(),
            )
            .await?;
        let signature = String::from_utf8(signature).map_err(|_| bad_signature())?;
        let bytes = self
            .fetch(&format!("{from}/{name}"), MAX_BINARY, no_release())
            .await?;

        let comment = key.verify(&bytes, &signature).ok_or_else(bad_signature)?;
        if !signed_for(&comment, &name, &version.to_string()) {
            return Err(bad_signature());
        }

        self.place(&bytes, &version.to_string()).await?;

        Ok(self.status())
    }

    /// Put verified bytes in place: written apart, tried, then renamed over the
    /// old one, so a failure leaves what was there.
    async fn place(&self, bytes: &[u8], version: &str) -> AppResult<()> {
        std::fs::create_dir_all(&self.dir)?;
        let staged = self
            .dir
            .join(format!("twc-new{}", std::env::consts::EXE_SUFFIX));
        let _ = std::fs::remove_file(&staged);

        let placed = async {
            std::fs::write(&staged, bytes)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            }

            let output = tokio::time::timeout(
                Duration::from_secs(20),
                command(&staged).arg("--version").output(),
            )
            .await;
            let runs = matches!(
                output,
                Ok(Ok(o)) if o.status.success()
                    && String::from_utf8_lossy(&o.stdout).trim() == format!("twc {version}")
            );
            if !runs {
                return Err(install_failed(
                    "The downloaded twc does not run on this computer, so it was not installed.",
                ));
            }

            std::fs::rename(&staged, self.binary()).map_err(|e| {
                tracing::warn!("could not replace twc: {e}");
                install_failed("Could not replace twc. Stop the running command and try again.")
            })?;

            let record = serde_json::to_vec(&Installed {
                version: version.to_string(),
            })?;
            crate::fsx::write_private(&self.record(), &record)?;

            Ok(())
        }
        .await;

        let _ = std::fs::remove_file(&staged);

        placed
    }

    /// Stop the running command, if any.
    pub fn cancel(&self) {
        let sender = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            .and_then(Option::take);

        if let Some(sender) = sender {
            let _ = sender.send(());
        }
    }

    /// Run the installed `twc` with the words of `line`.
    pub async fn run(
        &self,
        line: &str,
        output: impl Fn(ConsoleOutput),
    ) -> AppResult<ConsoleResult> {
        self.run_for(line, RUN_LIMIT, output).await
    }

    async fn run_for(
        &self,
        line: &str,
        limit: Duration,
        output: impl Fn(ConsoleOutput),
    ) -> AppResult<ConsoleResult> {
        let args = split_args(line)?;
        if self.installed().is_none() {
            return Err(AppError::new("not_found", "twc is not installed."));
        }

        let (stop, mut stopped) = oneshot::channel();
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if running.is_some() {
                return Err(AppError::new("busy", "A command is already running."));
            }
            *running = Some(Some(stop));
        }
        let _slot = Slot(self);

        let mut child = command(&self.binary())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                tracing::warn!("could not start twc: {e}");
                AppError::new(
                    "internal",
                    "twc could not be started. Try installing it again.",
                )
            })?;

        let (sender, mut chunks) = mpsc::channel(16);
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(pump(stdout, Stream::Stdout, sender.clone()));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(pump(stderr, Stream::Stderr, sender.clone()));
        }
        drop(sender);

        let mut result = ConsoleResult {
            exit_code: None,
            cancelled: false,
            timed_out: false,
            truncated: false,
        };
        let mut sent = 0;
        let mut pass = |(stream, bytes): (Stream, Vec<u8>), truncated: &mut bool| {
            sent += bytes.len();
            if sent > MAX_OUTPUT {
                *truncated = true;
                return;
            }
            output(ConsoleOutput {
                stream,
                text: clean(&bytes),
            });
        };

        let deadline = tokio::time::sleep(limit);
        tokio::pin!(deadline);
        let mut open = true;

        let status = loop {
            tokio::select! {
                chunk = chunks.recv(), if open => match chunk {
                    Some(chunk) => {
                        pass(chunk, &mut result.truncated);
                        if result.truncated {
                            let _ = child.start_kill();
                        }
                    }
                    None => open = false,
                },
                status = child.wait() => break status.ok(),
                _ = &mut stopped, if !result.cancelled => {
                    result.cancelled = true;
                    let _ = child.start_kill();
                }
                () = &mut deadline, if !result.timed_out => {
                    result.timed_out = true;
                    let _ = child.start_kill();
                }
            }
        };

        // What is still in the pipes. Bounded: something the program started
        // may hold them open.
        let _ = tokio::time::timeout(DRAIN, async {
            while let Some(chunk) = chunks.recv().await {
                pass(chunk, &mut result.truncated);
            }
        })
        .await;

        if !(result.cancelled || result.timed_out) {
            result.exit_code = status.and_then(|s| s.code());
        }

        Ok(result)
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod tests;
