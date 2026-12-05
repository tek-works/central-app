//! GitHub releases: updates of tools that name a repository, and engine
//! binaries. No credential is ever attached, the app builds every address
//! itself, and redirects are followed only to GitHub's download hosts.

use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use url::Url;

use super::manifest::{valid_asset, valid_repository};
use crate::error::{AppError, AppResult};

const MAX_RELEASE_JSON: u64 = 1024 * 1024;
pub const MAX_SIGNATURE: u64 = 4 * 1024;
const HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Where releases are. Fixed; tests point it at a local server.
#[derive(Debug, Clone)]
pub struct Source {
    api: String,
    downloads: String,
    /// Tests only: redirects may also stay on this plain-http origin.
    local: Option<String>,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            api: "https://api.github.com".to_string(),
            downloads: "https://github.com".to_string(),
            local: None,
        }
    }
}

impl Source {
    #[cfg(test)]
    pub fn at(base: &str) -> Self {
        Self {
            api: format!("{base}/gh-api"),
            downloads: format!("{base}/gh"),
            local: Some(base.to_string()),
        }
    }
}

/// An https address on one of GitHub's download hosts.
fn allowed(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|h| HOSTS.contains(&h))
}

#[derive(Debug, PartialEq)]
pub enum Latest {
    /// The ETag still matches.
    Unchanged,
    /// No release, or no repository.
    Nothing,
    Release {
        etag: Option<String>,
        /// The newest `<toolId>-<version>.twtool` with its signature.
        version: Option<Version>,
    },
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

/// The version a release offers `tool`: the package and signature assets must
/// both be there, and the tag must be `v<version>`, since addresses are built
/// from the version.
fn offered(release: &Release, tool: &str) -> Option<Version> {
    if release.draft || release.prerelease {
        return None;
    }
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    let package = package_name(tool, &version);
    let has = |wanted: &str| release.assets.iter().any(|a| a.name == wanted);

    (has(&package) && has(&format!("{package}.sig"))).then_some(version)
}

pub fn package_name(tool: &str, version: &Version) -> String {
    format!("{tool}-{version}.twtool")
}

pub struct Releases {
    source: Source,
    http: reqwest::Client,
}

fn too_large() -> AppError {
    AppError::new("bad_package", "The download is too large.")
}

fn unreachable_error() -> AppError {
    AppError::network("Could not reach GitHub. Check your connection.")
}

fn status_error(status: u16) -> AppError {
    match status {
        403 | 429 => AppError::new(
            "rate_limited",
            "GitHub is limiting requests from this address. Try again later.",
        ),
        404 => AppError::new("not_found", "GitHub has no such release file."),
        _ => AppError::new("server_error", format!("GitHub answered {status}.")),
    }
}

async fn body(mut response: reqwest::Response, max: u64) -> AppResult<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > max) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::network("The download was interrupted."))?
    {
        if (out.len() + chunk.len()) as u64 > max {
            return Err(too_large());
        }
        out.extend_from_slice(&chunk);
    }

    Ok(out)
}

impl Releases {
    pub fn new(source: Source, app_version: &str) -> AppResult<Self> {
        crate::api::install_tls();
        let local = source.local.clone();
        let http = reqwest::Client::builder()
            .user_agent(format!("TekWorks-App/{app_version}"))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                let ours = local
                    .as_deref()
                    .is_some_and(|l| attempt.url().origin().ascii_serialization() == l);
                if attempt.previous().len() < 5 && (allowed(attempt.url()) || ours) {
                    attempt.follow()
                } else {
                    attempt.error("redirected away from GitHub")
                }
            }))
            .build()
            .map_err(|e| AppError::internal(format!("http client: {e}")))?;

        Ok(Self { source, http })
    }

    /// The latest release of `repository`, as far as `tool` is concerned.
    pub async fn latest(
        &self,
        repository: &str,
        tool: &str,
        etag: Option<&str>,
    ) -> AppResult<Latest> {
        if !valid_repository(repository) {
            return Err(AppError::invalid("Bad repository."));
        }
        let url = format!("{}/repos/{repository}/releases/latest", self.source.api);
        let mut request = self
            .http
            .get(url)
            .header("accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(30));
        if let Some(etag) = etag {
            request = request.header("if-none-match", etag);
        }
        let response = request.send().await.map_err(|_| unreachable_error())?;
        let status = response.status().as_u16();
        match status {
            200 => {}
            304 => return Ok(Latest::Unchanged),
            404 => return Ok(Latest::Nothing),
            _ => return Err(status_error(status)),
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.len() <= 200)
            .map(str::to_string);
        let bytes = body(response, MAX_RELEASE_JSON).await?;
        let release: Release = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::new("server_error", "GitHub's answer was not readable."))?;

        Ok(Latest::Release {
            version: offered(&release, tool),
            etag,
        })
    }

    /// A file of release `v<version>`, refused past `max` bytes.
    pub async fn asset(
        &self,
        repository: &str,
        version: &Version,
        name: &str,
        max: u64,
    ) -> AppResult<Vec<u8>> {
        if !valid_repository(repository) || !valid_asset(name) {
            return Err(AppError::invalid("Bad release file."));
        }
        let url = format!(
            "{}/{repository}/releases/download/v{version}/{name}",
            self.source.downloads
        );
        let response = self
            .http
            .get(url)
            .header("accept", "application/octet-stream")
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|e| {
                tracing::warn!("release download: {}", e.without_url());
                unreachable_error()
            })?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(status_error(status));
        }

        body(response, max).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_stay_on_github() {
        let ok = |u: &str| allowed(&Url::parse(u).unwrap());
        assert!(ok("https://github.com/a/b"));
        assert!(ok("https://objects.githubusercontent.com/x"));
        assert!(ok("https://release-assets.githubusercontent.com/x"));
        for bad in [
            "http://github.com/a",
            "https://raw.githubusercontent.com/a",
            "https://github.com.evil.example/a",
            "https://evil.example/github.com",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_release_must_carry_both_files_under_its_own_tag() {
        let release = |tag: &str, names: &[&str]| Release {
            tag_name: tag.to_string(),
            draft: false,
            prerelease: false,
            assets: names
                .iter()
                .map(|n| Asset {
                    name: n.to_string(),
                })
                .collect(),
        };
        let both = ["tw-1.2.0.twtool", "tw-1.2.0.twtool.sig"];
        assert_eq!(
            offered(&release("v1.2.0", &both), "tw"),
            Some(Version::new(1, 2, 0))
        );
        assert_eq!(offered(&release("v1.3.0", &both), "tw"), None);
        assert_eq!(offered(&release("1.2.0", &both), "tw"), None);
        assert_eq!(offered(&release("v1.2.0", &both[..1]), "tw"), None);
        assert_eq!(offered(&release("v1.2.0", &both), "other"), None);
        let mut draft = release("v1.2.0", &both);
        draft.draft = true;
        assert_eq!(offered(&draft, "tw"), None);
    }
}
