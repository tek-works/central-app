//! Updates: the catalogue and, for a tool that names a repository, its GitHub
//! releases. The newest compatible of the two wins, and GitHub's package goes
//! through exactly the checks the catalogue's does. The catalogue can take a
//! release back: a tool it no longer has, or a version it lists as withdrawn,
//! is refused from anywhere. What it last said is remembered.

use std::time::{SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::catalogue::{self, Access};
use super::manifest::Manifest;
use super::releases::{Latest, MAX_SIGNATURE, package_name};
use super::running::UpdateMode;
use super::{
    Entry, InstallPlan, InstalledTool, ToolEvent, Tools, not_installed, package, random_id,
};
use crate::error::{AppError, AppResult};

/// An automatic check does not ask GitHub again within this.
const RECHECK_AFTER: u64 = 10 * 60;

/// What is remembered about a tool's releases.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Releases {
    pub etag: Option<String>,
    /// The newest release seen whose package passed every check.
    pub usable: Option<String>,
    /// Unix seconds.
    pub checked: Option<u64>,
    /// The app version `etag` was judged by: a newer app judges again.
    pub app: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Errors by which the catalogue says it no longer has a tool.
fn is_gone(error: &AppError) -> bool {
    matches!(error.code.as_str(), "not_found" | "delisted" | "gone")
}

pub(super) fn withdrawn_error() -> AppError {
    AppError::new("not_found", "That version was withdrawn.")
}

fn newest<'a>(versions: impl Iterator<Item = &'a str>) -> Option<(Version, &'a str)> {
    versions
        .filter_map(|v| Some((Version::parse(v).ok()?, v)))
        .max_by(|a, b| a.0.cmp(&b.0))
}

impl Tools {
    /// Whether GitHub releases of an installed tool may be used. A premium
    /// tool takes a signed-in member the catalogue last said is entitled.
    fn github_allowed(&self, entry: &Entry) -> bool {
        entry.manifest.repository.is_some()
            && !entry.delisted
            && !entry.lapsed
            && (entry.access == Access::Free || (entry.entitled && self.api.account_id().is_some()))
    }

    /// The usable GitHub release of an installed tool, if it may be used.
    pub(super) fn released(&self, entry: &Entry) -> Option<String> {
        entry
            .github
            .usable
            .clone()
            .filter(|v| self.github_allowed(entry) && !entry.withdrawn.contains(v))
    }

    /// The version to offer as an update, if any.
    pub(super) fn offered_update(&self, entry: &Entry) -> Option<String> {
        if entry.dev_source.is_some() || entry.delisted {
            return None;
        }
        let released = self.released(entry);
        newest(
            [&entry.update_version, &released]
                .into_iter()
                .filter_map(|v| v.as_deref())
                .filter(|v| !entry.withdrawn.contains(*v)),
        )
        .filter(|(v, _)| *v > entry.manifest.version)
        .map(|(_, text)| text.to_string())
    }

    /// Refuse a version the catalogue took back, as far as it has said.
    pub(super) fn refuse_withdrawn(&self, id: &str, version: &Version) -> AppResult<()> {
        let installed = self.installed();
        match installed.tools.get(id) {
            Some(entry) if entry.delisted || entry.withdrawn.contains(&version.to_string()) => {
                Err(withdrawn_error())
            }
            _ => Ok(()),
        }
    }

    /// Remember what the catalogue says about an installed tool. An error
    /// that is no answer changes nothing. Returns whether the member's right to
    /// it changed. The caller holds `changes`.
    pub(super) fn remember(
        &self,
        id: &str,
        answer: &AppResult<(catalogue::Detail, bool)>,
    ) -> AppResult<bool> {
        if !self.installed().tools.contains_key(id) || answer.as_ref().is_err_and(|e| !is_gone(e)) {
            return Ok(false);
        }
        let app = self.app_version.to_string();
        self.commit(|state| {
            let Some(entry) = state.tools.get_mut(id) else {
                return false;
            };
            let Ok((detail, signed)) = answer else {
                entry.delisted = true;
                entry.update_version = None;
                return false;
            };
            let current = entry.manifest.version.to_string();
            let summary = &detail.summary;
            entry.delisted = false;
            entry.withdrawn = detail
                .withdrawn_versions
                .iter()
                .flatten()
                .cloned()
                .collect();
            entry.update_version = detail
                .versions
                .iter()
                .chain([&summary.latest])
                .filter(|v| catalogue::runs_here(v, &app))
                .filter(|v| catalogue::newer(&v.version, &current))
                .filter(|v| !entry.withdrawn.contains(&v.version))
                .max_by_key(|v| Version::parse(&v.version).ok())
                .map(|v| v.version.clone());
            entry.access = summary.access;
            entry.entitled = *signed && summary.entitled;
            let was = entry.lapsed;
            // Only an answer about the signed-in member changes this:
            // browsing signed out says nothing about anybody.
            if summary.access == Access::Free || summary.entitled {
                entry.lapsed = false;
            } else if *signed {
                entry.lapsed = true;
            }
            was != entry.lapsed
        })
    }

    /// Fetch and check the package of a GitHub release. The manifest must be
    /// this tool at this version from this repository.
    async fn github_package(
        &self,
        repository: &str,
        id: &str,
        version: &Version,
    ) -> AppResult<Vec<u8>> {
        let name = package_name(id, version);
        let signature = self
            .releases
            .asset(repository, version, &format!("{name}.sig"), MAX_SIGNATURE)
            .await?;
        let bytes = self
            .releases
            .asset(repository, version, &name, package::MAX_PACKED)
            .await?;
        let signature = String::from_utf8(signature)
            .map_err(|_| AppError::new("bad_signature", "The signature is not readable."))?;
        self.check_signature(&bytes, signature.trim(), "")?;

        Ok(bytes)
    }

    fn staged_from_github(
        &self,
        bytes: &[u8],
        repository: &str,
        id: &str,
        version: &Version,
    ) -> AppResult<(Manifest, std::path::PathBuf, u64)> {
        let staged = self.root.join("staging").join(random_id());
        let (manifest, size) = package::unpack(bytes, &staged)?;
        if manifest.id != id
            || manifest.version != *version
            || manifest.repository.as_deref() != Some(repository)
        {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(AppError::new(
                "bad_package",
                "The release holds a different tool or version, or names another repository.",
            ));
        }

        Ok((manifest, staged, size))
    }

    /// Whether the release's package can be offered here. `Ok(false)`: it
    /// cannot and will not; an error: ask again another time.
    async fn usable(&self, repository: &str, id: &str, version: &Version) -> AppResult<bool> {
        let checked = match self.github_package(repository, id, version).await {
            Ok(bytes) => self.staged_from_github(&bytes, repository, id, version),
            Err(e) => Err(e),
        };
        match checked {
            Ok((manifest, staged, _)) => {
                let _ = std::fs::remove_dir_all(staged);
                Ok(manifest.min_app_version <= self.app_version
                    && manifest.engine.as_ref().is_none_or(|e| e.here().is_some()))
            }
            Err(e) if matches!(e.code.as_str(), "bad_package" | "bad_signature") => {
                tracing::warn!("release {version} of {id} was refused: {}", e.message);
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    async fn check_github(&self, id: &str, entry: &Entry) -> AppResult<Releases> {
        let Some(repository) = entry.manifest.repository.as_deref() else {
            return Ok(Releases::default());
        };
        let mut known = entry.github.clone();
        let app = self.app_version.to_string();
        if known.app != app {
            known.etag = None;
        }
        let latest = self
            .releases
            .latest(repository, id, known.etag.as_deref())
            .await?;
        match latest {
            Latest::Unchanged => {}
            Latest::Nothing => {
                known.etag = None;
                known.usable = None;
            }
            Latest::Release { etag, version } => {
                known.usable = match version {
                    Some(v) if v > entry.manifest.version => {
                        let seen = known.usable.as_deref() == Some(v.to_string().as_str());
                        (seen || self.usable(repository, id, &v).await?).then(|| v.to_string())
                    }
                    _ => None,
                };
                known.etag = etag;
            }
        }
        known.app = app;
        known.checked = Some(now());

        Ok(known)
    }

    /// Ask the catalogue and GitHub about everything installed: newer versions,
    /// what was withdrawn, and whether premium tools are still the member's to
    /// use. `manual`: the member asked, so every repository is asked now.
    pub async fn check_updates(&self, manual: bool) -> AppResult<Vec<InstalledTool>> {
        let _one = self.checking.lock().await;
        let ids: Vec<String> = self
            .installed()
            .tools
            .iter()
            .filter(|(_, e)| e.dev_source.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        let mut answers = Vec::new();
        let mut failed = None;

        for id in &ids {
            match catalogue::tool(&self.api, id).await {
                Err(e) if !is_gone(&e) => {
                    failed = Some(e);
                    break;
                }
                answer => answers.push((id.clone(), answer)),
            }
        }
        // First, so that what was withdrawn is not asked for or installed.
        {
            let _change = self.changes.lock().await;
            for (id, answer) in &answers {
                if self.remember(id, answer)?
                    && let Err(e) = self.reconcile(id).await
                {
                    tracing::warn!("engine of {id}: {e}");
                }
            }
        }

        let checked: Vec<(String, Entry)> = self
            .installed()
            .tools
            .iter()
            .filter(|(_, e)| e.dev_source.is_none() && self.github_allowed(e))
            .map(|(id, e)| (id.clone(), e.clone()))
            .collect();
        let mut releases = Vec::new();
        for (id, entry) in &checked {
            let due = manual
                || (entry.updates != UpdateMode::Off
                    && entry
                        .github
                        .checked
                        .is_none_or(|at| now().saturating_sub(at) >= RECHECK_AFTER));
            if !due {
                continue;
            }
            match self.check_github(id, entry).await {
                Ok(known) => releases.push((id.clone(), entry.folder.clone(), known)),
                Err(e) => {
                    tracing::warn!("could not check the releases of {id}: {}", e.message);
                    failed.get_or_insert(e);
                }
            }
        }
        {
            let _change = self.changes.lock().await;
            self.commit(|state| {
                for (id, folder, known) in &releases {
                    // Not if it was replaced while GitHub was being asked.
                    if let Some(entry) = state.tools.get_mut(id)
                        && entry.folder == *folder
                    {
                        entry.github = known.clone();
                    }
                }
            })?;
        }

        self.act_on_updates().await;
        self.emit(ToolEvent::Changed);

        match failed {
            Some(e) => Err(e),
            None => Ok(self.list()),
        }
    }

    /// Install or announce what each tool's setting says to.
    async fn act_on_updates(&self) {
        let offered: Vec<(String, Entry, String)> = self
            .installed()
            .tools
            .iter()
            .filter(|(_, e)| e.updates != UpdateMode::Off)
            .filter_map(|(id, e)| Some((id.clone(), e.clone(), self.offered_update(e)?)))
            .collect();

        for (id, entry, version) in offered {
            // Not under the member's hands: an open page would be lost.
            let open = self.sessions().values().any(|s| s.tool_id == id);
            if entry.updates == UpdateMode::Install && !open {
                match self.install_unasked(&id, &version).await {
                    Ok(true) => {
                        let title = format!("{} was updated", entry.manifest.name);
                        let body = format!("Version {version} is installed.");
                        if let Err(e) = self.hub.record_note(&title, &body) {
                            tracing::warn!("could not note an update: {e}");
                        }
                        continue;
                    }
                    // It asks for more: the member decides.
                    Ok(false) => {}
                    Err(e) => {
                        tracing::warn!("could not update {id}: {}", e.message);
                        continue;
                    }
                }
            } else if entry.updates == UpdateMode::Install {
                continue;
            }
            if entry.notified.as_deref() == Some(version.as_str()) {
                continue;
            }
            let title = format!("{} {version} is available", entry.manifest.name);
            let noted = self
                .hub
                .record_note(&title, "Update it from the tool's page.")
                .and_then(|()| {
                    self.commit(|s| {
                        if let Some(entry) = s.tools.get_mut(&id) {
                            entry.notified = Some(version.clone());
                        }
                    })
                });
            if let Err(e) = noted {
                tracing::warn!("could not announce an update: {e}");
            }
        }
    }

    /// `Ok(false)`: it needs the member's approval.
    async fn install_unasked(&self, id: &str, version: &str) -> AppResult<bool> {
        let plan = self.prepare(id, Some(version)).await?;
        if plan.needs_approval {
            self.cancel(&plan.plan_id);
            return Ok(false);
        }
        let permissions: Vec<_> = plan.permissions.iter().map(|p| p.id).collect();
        self.confirm(&plan.plan_id, &permissions).await?;

        Ok(true)
    }

    /// The same plan from a GitHub release of an installed tool.
    pub(super) async fn prepare_release(&self, id: &str, version: &str) -> AppResult<InstallPlan> {
        let entry = self
            .installed()
            .tools
            .get(id)
            .cloned()
            .ok_or_else(not_installed)?;
        let repository = entry
            .manifest
            .repository
            .clone()
            .ok_or_else(|| AppError::new("not_found", "That version is not published."))?;
        let version =
            Version::parse(version).map_err(|_| AppError::invalid("That is not a version."))?;
        self.refuse_downgrade(id, &version)?;
        self.refuse_withdrawn(id, &version)?;
        if entry.lapsed || (entry.access != Access::Free && !self.github_allowed(&entry)) {
            return Err(AppError::new(
                "forbidden",
                "This is a premium tool and your account does not include it.",
            ));
        }
        let bytes = self.github_package(&repository, id, &version).await?;
        let (manifest, staged, size) =
            self.staged_from_github(&bytes, &repository, id, &version)?;

        self.plan(manifest, staged, size, entry.access, None)
    }
}
