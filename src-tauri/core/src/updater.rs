//! The two inputs of an update check (where, and which key must have signed it)
//! and the parts of the check that need no Tauri. Neither input is a setting.
//! Downloading and verifying the signature is the Tauri plugin's job.

use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::settings::UpdateChannel;
use crate::signature::{TrustedKey, comment_field};

pub const NO_KEY: &str =
    "This build has no update signing key, so it cannot install updates itself.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current_version: String,
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub date: Option<String>,
    pub can_install: bool,
    pub reason: Option<String>,
    /// The notice for this version was closed.
    pub dismissed: bool,
    pub auto: AutoUpdate,
}

/// What automatic installing is doing about the offered version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoUpdate {
    /// Off, or nothing to install: the member installs it.
    #[default]
    None,
    /// It is being installed and the app will restart.
    Installing,
    /// Tried already and it did not take effect; not tried again.
    Blocked,
}

impl UpdateStatus {
    pub fn none(current: &str, can_install: bool, reason: Option<String>) -> Self {
        Self {
            current_version: current.to_string(),
            available: false,
            version: None,
            notes: None,
            date: None,
            can_install,
            reason,
            dismissed: false,
            auto: AutoUpdate::None,
        }
    }
}

pub fn channel_file(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "latest.json",
        UpdateChannel::Beta => "latest-beta.json",
    }
}

/// `built` is the build-time `TEKWORKS_UPDATER_ENDPOINT`. In it, `{{channel}}`
/// is replaced, or a trailing `latest.json` follows the channel.
pub fn endpoint(base: &str, built: Option<&str>, channel: UpdateChannel) -> String {
    let file = channel_file(channel);

    let Some(built) = built.map(str::trim).filter(|b| !b.is_empty()) else {
        return format!("{base}/api/app/v1/updates/{file}");
    };

    if built.contains("{{channel}}") {
        let name = match channel {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Beta => "beta",
        };
        return built.replace("{{channel}}", name);
    }

    match built.strip_suffix("latest.json") {
        Some(stem) => format!("{stem}{file}"),
        None => built.to_string(),
    }
}

/// The compiled key, if it is a usable minisign public key in Tauri's form: the
/// base64 of a two-line minisign public key file.
pub fn public_key(raw: Option<&str>) -> Option<String> {
    let text: String = raw?.chars().filter(|c| !c.is_whitespace()).collect();
    let engine = base64::engine::general_purpose::STANDARD;
    let file = String::from_utf8(engine.decode(&text).ok()?).ok()?;
    let line = file
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))?;
    let key = engine.decode(line).ok()?;

    (key.len() == 42 && key.starts_with(b"Ed")).then_some(text)
}

/// The release key signs more than the app (`twc` too), so a good signature is
/// not enough: its signed comment must name a bundle of this app, of a kind
/// this install takes (`endings`, such as `.AppImage`), at `version`.
///
/// The names are what the release signs (docs/releasing.md): the product name
/// with its space (or `-`), then `_<version>_…`; the macOS archive has no more
/// than the product name.
pub fn signed_for_app(
    bytes: &[u8],
    signature: &str,
    public_key: &str,
    version: &str,
    endings: &[&str],
) -> bool {
    TrustedKey::parse(public_key)
        .and_then(|key| key.verify(bytes, signature))
        .is_some_and(|comment| app_bundle(&comment, version, endings))
}

fn app_bundle(comment: &str, version: &str, endings: &[&str]) -> bool {
    const PRODUCT: &str = "TekWorks-Central";
    let Some(file) = comment_field(comment, "file:") else {
        return false;
    };
    let file = file.replace(' ', "-");
    let ours = file.strip_prefix(PRODUCT).is_some_and(|rest| {
        // The macOS updater archive carries no version in its name.
        rest == ".app.tar.gz" || rest.starts_with(&format!("_{version}_"))
    });

    ours && endings.iter().any(|e| file.ends_with(e))
        && comment_field(comment, "version:") == Some(version)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| semver::Version::parse(v.trim().trim_start_matches('v')).ok();

    matches!((parse(candidate), parse(current)), (Some(a), Some(b)) if a > b)
}

/// The part of a static manifest readable without verifying anything.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
}

impl Manifest {
    pub fn status(&self, current: &str, reason: &str) -> UpdateStatus {
        if !is_newer(&self.version, current) {
            return UpdateStatus::none(current, false, Some(reason.to_string()));
        }

        UpdateStatus {
            current_version: current.to_string(),
            available: true,
            version: Some(self.version.trim_start_matches('v').to_string()),
            notes: self.notes.clone(),
            date: self.pub_date.clone(),
            can_install: false,
            reason: Some(reason.to_string()),
            dismissed: false,
            auto: AutoUpdate::None,
        }
    }
}

/// Read the manifest. `Ok(None)` is a 404: no release is published.
pub async fn fetch_manifest(http: &reqwest::Client, url: &str) -> AppResult<Option<Manifest>> {
    let response = http
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    let status = response.status();

    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }

    if !status.is_success() {
        return Err(AppError::new(
            "server_error",
            format!("The update server answered {status}."),
        ));
    }

    response
        .json()
        .await
        .map(Some)
        .map_err(|_| AppError::new("server_error", "The update manifest is not readable."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = include_str!("../../updater.pub");

    #[test]
    fn the_endpoint_follows_the_channel() {
        let base = "https://c.example";

        assert_eq!(
            endpoint(base, None, UpdateChannel::Stable),
            "https://c.example/api/app/v1/updates/latest.json"
        );
        assert_eq!(
            endpoint(base, Some(""), UpdateChannel::Beta),
            "https://c.example/api/app/v1/updates/latest-beta.json"
        );
        assert_eq!(
            endpoint(
                base,
                Some("https://d.example/latest.json"),
                UpdateChannel::Beta
            ),
            "https://d.example/latest-beta.json"
        );
        assert_eq!(
            endpoint(
                base,
                Some("https://d.example/{{channel}}.json"),
                UpdateChannel::Beta
            ),
            "https://d.example/beta.json"
        );
    }

    #[test]
    fn the_committed_key_is_valid_and_junk_is_not() {
        assert!(public_key(Some(KEY)).is_some());
        assert_eq!(public_key(None), None);
        assert_eq!(public_key(Some("")), None);
        assert_eq!(public_key(Some("bm90IGEga2V5")), None);
        assert_eq!(public_key(Some(&KEY.trim()[..40])), None);
    }

    #[test]
    fn only_a_bundle_of_this_app_passes_as_an_update() {
        let comment = |file: &str, v: &str| format!("timestamp:1\tfile:{file}\tversion:{v}");
        let ok = |file: &str, ending: &str| app_bundle(&comment(file, "0.2.0"), "0.2.0", &[ending]);

        assert!(ok("TekWorks Central_0.2.0_amd64.AppImage", ".AppImage"));
        assert!(ok("TekWorks-Central_0.2.0_amd64.deb", ".deb"));
        assert!(ok("TekWorks Central_0.2.0_x64-setup.exe", "-setup.exe"));
        assert!(ok("TekWorks Central.app.tar.gz", ".app.tar.gz"));
        assert!(ok(
            "TekWorks-Central_0.2.0_universal.app.tar.gz",
            ".app.tar.gz"
        ));

        // twc, signed with the same key.
        assert!(!ok("twc-0.2.0-linux-x86_64", ".AppImage"));
        assert!(!ok("twc-0.2.0-windows-x86_64.exe", ".exe"));
        // Another kind of install, version or product.
        assert!(!ok("TekWorks Central_0.2.0_amd64.deb", ".AppImage"));
        assert!(!ok("TekWorks Central_0.1.0_amd64.deb", ".deb"));
        assert!(!ok("TekWorks Central Extra.app.tar.gz", ".app.tar.gz"));
        assert!(!ok("Other_0.2.0_amd64.deb", ".deb"));
        assert!(!app_bundle(
            &comment("TekWorks Central_0.2.0_amd64.deb", "0.3.0"),
            "0.2.0",
            &[".deb"]
        ));
        assert!(!app_bundle(
            "timestamp:1\tversion:0.2.0",
            "0.2.0",
            &[".deb"]
        ));
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("junk", "0.1.0"));
    }

    #[test]
    fn a_manifest_without_a_key_is_reported_but_not_installable() {
        let m = Manifest {
            version: "9.0.0".into(),
            notes: Some("n".into()),
            pub_date: None,
        };
        let s = m.status("0.1.0", NO_KEY);

        assert!(s.available && !s.can_install);
        assert_eq!(s.reason.as_deref(), Some(NO_KEY));
        assert!(!m.status("9.0.0", NO_KEY).available);
    }
}
