//! `tool.json` and the permissions it may ask for. See docs/tools-contract.md.

use std::collections::{BTreeMap, BTreeSet};

use semver::Version;
use serde::{Deserialize, Serialize};

pub use crate::catalogue::valid_tool_id;
use crate::data::{self, Declaration};
use crate::error::{AppError, AppResult};
pub use crate::permission::{Permission, PermissionInfo, describe};

/// The data type monitor results are stored as. The app adds it, with its own
/// wording, to every tool that may run monitors: it knows what is in them.
pub const MONITOR_TYPE: &str = "monitor-results";
const MONITOR_TYPE_NAME: &str = "Monitor results";
const MONITOR_TYPE_DESCRIPTION: &str = "Each scheduled check this tool runs: its name, kind and \
     target, the time, whether it answered, how long it took and any error message.";
const HEARTBEAT_SEC: u32 = 300;

pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataType {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataDecl {
    pub declaration_version: u32,
    #[serde(default)]
    pub types: Vec<DataType>,
    #[serde(default)]
    pub web: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionPoint {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionRange {
    pub min: Version,
    pub below: Version,
}

impl VersionRange {
    pub fn contains(&self, version: &Version) -> bool {
        *version >= self.min && *version < self.below
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Addon {
    pub target: String,
    pub target_versions: VersionRange,
    pub entry: String,
    #[serde(default)]
    pub uses: Vec<String>,
}

/// One published engine binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetAsset {
    pub asset: String,
    pub sha256: String,
    pub size: u64,
}

/// The native program that belongs to a tool. See docs/engine-contract.md.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineDecl {
    pub protocol: u32,
    /// Offers the optional capture setup.
    pub capture: bool,
    pub targets: BTreeMap<String, TargetAsset>,
}

pub const TARGETS: [&str; 5] = [
    "linux-x86_64",
    "linux-aarch64",
    "windows-x86_64",
    "macos-x86_64",
    "macos-aarch64",
];
pub const MAX_ENGINE_BYTES: u64 = 64 * 1024 * 1024;
pub const ENGINE_PROTOCOL: u32 = 1;

/// This computer's target, if engines are built for it at all.
pub fn current_target() -> Option<&'static str> {
    let wanted = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);

    TARGETS.into_iter().find(|t| *t == wanted)
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`, and a name every system can hold.
pub fn valid_asset(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.ends_with('.')
}

/// GitHub's `owner/name`. It becomes part of download addresses.
pub fn valid_repository(value: &str) -> bool {
    let Some((owner, name)) = value.split_once('/') else {
        return false;
    };
    let owner_ok = (1..=39).contains(&owner.len())
        && !owner.starts_with('-')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = (1..=100).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));

    owner_ok && name_ok
}

impl EngineDecl {
    fn validate(&self) -> AppResult<()> {
        if self.protocol != ENGINE_PROTOCOL {
            return Err(AppError::new(
                "incompatible",
                "This tool needs a newer version of TekWorks Central.",
            ));
        }
        let sha =
            |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if self.targets.is_empty()
            || !self.targets.iter().all(|(target, a)| {
                TARGETS.contains(&target.as_str())
                    && valid_asset(&a.asset)
                    && sha(&a.sha256)
                    && (1..=MAX_ENGINE_BYTES).contains(&a.size)
            })
        {
            return Err(bad("bad engine targets"));
        }

        Ok(())
    }

    /// The binary for this computer.
    pub fn here(&self) -> Option<&TargetAsset> {
        self.targets.get(current_target()?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub summary: String,
    pub author: String,
    pub min_app_version: Version,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// `group` or `group/sub-group`: where the sidebar lists the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    pub data: DataDecl,
    #[serde(default)]
    pub extension_points: Vec<ExtensionPoint>,
    #[serde(default)]
    pub addon: Option<Addon>,
    /// `owner/name` on GitHub: where updates are also looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineDecl>,
}

fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= max
        && !value
            .chars()
            // No control characters, and nothing that reorders what is read in
            // a permission prompt.
            .any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
}

/// `ui/...` with a given ending, in the form package paths take.
fn entry_path(path: &str, ending: &str) -> bool {
    path.starts_with("ui/") && path.ends_with(ending) && super::package::valid_path(path)
}

/// One or two parts of `a-z`, `0-9` and `-`, so the app can word them itself.
fn category(value: &str) -> bool {
    let part = |p: &str| {
        (1..=32).contains(&p.len())
            && !p.starts_with('-')
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };

    value.split('/').count() <= 2 && value.split('/').all(part)
}

fn distinct<'a>(ids: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> AppResult<Self> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(bad("tool.json is too large"));
        }
        let manifest: Self =
            serde_json::from_slice(bytes).map_err(|e| bad(&format!("tool.json: {e}")))?;
        manifest.validate()?;

        Ok(manifest)
    }

    pub fn validate(&self) -> AppResult<()> {
        if self.manifest_version != 1 {
            return Err(AppError::new(
                "incompatible",
                "This tool needs a newer version of TekWorks Central.",
            ));
        }
        if !valid_tool_id(&self.id) {
            return Err(bad("bad id"));
        }
        if !text(&self.name, 60) || !text(&self.summary, 160) || !text(&self.author, 60) {
            return Err(bad("bad name, summary or author"));
        }
        if self.category.as_deref().is_some_and(|c| !category(c)) {
            return Err(bad("category is `group` or `group/sub-group`"));
        }
        // Plain MAJOR.MINOR.PATCH, as the catalogue and add-on ranges use.
        if !self.version.pre.is_empty() || !self.version.build.is_empty() {
            return Err(bad("version is MAJOR.MINOR.PATCH"));
        }
        let mut permissions = BTreeSet::new();
        if !self.permissions.iter().all(|p| permissions.insert(p)) {
            return Err(bad("a permission is listed twice"));
        }

        if self
            .repository
            .as_deref()
            .is_some_and(|r| !valid_repository(r))
        {
            return Err(bad("repository is `owner/name`"));
        }
        if self.engine.is_some() != self.permissions.contains(&Permission::Engine) {
            return Err(bad(
                "the engine permission goes with `engine`, and only with it",
            ));
        }
        if let Some(engine) = &self.engine {
            if self.addon.is_some() {
                return Err(bad("an add-on has no engine"));
            }
            if self.repository.is_none() {
                return Err(bad("a tool with an engine names its repository"));
            }
            engine.validate()?;
        }

        if self.data.declaration_version == 0 {
            return Err(bad("declarationVersion starts at 1"));
        }
        // One slot is kept for the app's monitor results type.
        if self.data.types.len() > 18 {
            return Err(bad("more than 18 data types"));
        }
        for t in &self.data.types {
            if !data::valid_id(&t.id) || t.id == data::ALERTS || t.id == MONITOR_TYPE {
                return Err(bad("bad or reserved data type id"));
            }
            if !text(&t.name, 60) || !text(&t.description, 300) {
                return Err(bad("bad data type name or description"));
            }
        }
        if !distinct(self.data.types.iter().map(|t| &t.id)) {
            return Err(bad("duplicate data type"));
        }

        if self.extension_points.len() > 32
            || !self
                .extension_points
                .iter()
                .all(|p| data::valid_id(&p.id) && text(&p.description, 200))
            || !distinct(self.extension_points.iter().map(|p| &p.id))
        {
            return Err(bad("bad extension points"));
        }

        match &self.addon {
            None => {
                if !self
                    .entry
                    .as_deref()
                    .is_some_and(|e| entry_path(e, ".html"))
                {
                    return Err(bad("entry is an .html file under ui/"));
                }
            }
            Some(addon) => {
                // An add-on runs inside its target and shares its data.
                if self.entry.is_some()
                    || !self.extension_points.is_empty()
                    || !self.data.types.is_empty()
                    || self.data.web
                {
                    return Err(bad(
                        "an add-on has no entry, data types or extension points",
                    ));
                }
                if !valid_tool_id(&addon.target) || addon.target == self.id {
                    return Err(bad("bad add-on target"));
                }
                if addon.target_versions.min >= addon.target_versions.below {
                    return Err(bad("empty target version range"));
                }
                if !entry_path(&addon.entry, ".js") {
                    return Err(bad("the add-on entry is a .js file under ui/"));
                }
                if addon.uses.len() > 32
                    || !addon.uses.iter().all(|u| data::valid_id(u))
                    || !distinct(addon.uses.iter())
                {
                    return Err(bad("bad add-on uses"));
                }
            }
        }

        Ok(())
    }

    pub fn permission_set(&self) -> BTreeSet<Permission> {
        self.permissions.iter().copied().collect()
    }

    /// What the data layer is told about an installed tool. `None` for an
    /// add-on, which has no data of its own.
    pub fn declaration(&self) -> Option<Declaration> {
        if self.addon.is_some() {
            return None;
        }

        let web = self.data.web;
        let has = |p| self.permissions.contains(&p);
        let data_type = |id: &str, name: &str, description: &str| data::DataType {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            syncable: web,
        };
        let mut data_types: Vec<data::DataType> = self
            .data
            .types
            .iter()
            .map(|t| data_type(&t.id, &t.name, &t.description))
            .collect();
        if has(Permission::Monitors) {
            data_types.push(data_type(
                MONITOR_TYPE,
                MONITOR_TYPE_NAME,
                MONITOR_TYPE_DESCRIPTION,
            ));
        }
        let web_alerts = web && (has(Permission::Notifications) || has(Permission::Monitors));

        Some(Declaration {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.summary.clone(),
            declaration_version: self.data.declaration_version,
            data_types,
            web_alerts,
            heartbeat_sec: (web && has(Permission::Monitors)).then_some(HEARTBEAT_SEC),
            sample: false,
        })
    }
}

fn bad(what: &str) -> AppError {
    AppError::new("bad_package", format!("This package is not valid: {what}."))
}
