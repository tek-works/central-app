//! User preferences. One JSON file; every field always present on the wire.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub ui_scale: f64,
    pub reduce_motion: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub remember_window: bool,
    pub native_decorations: bool,
    pub always_on_top: bool,
    pub sidebar_collapsed: bool,
    /// Tool groups folded in the sidebar.
    pub sidebar_closed_groups: Vec<String>,
    pub auto_check_updates: bool,
    pub auto_install_updates: bool,
    pub update_channel: UpdateChannel,
    pub logging: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            ui_scale: 1.0,
            reduce_motion: false,
            close_to_tray: false,
            start_minimized: false,
            remember_window: true,
            native_decorations: false,
            always_on_top: false,
            sidebar_collapsed: false,
            sidebar_closed_groups: Vec::new(),
            auto_check_updates: true,
            auto_install_updates: false,
            update_channel: UpdateChannel::Stable,
            logging: true,
        }
    }
}

pub const MIN_SCALE: f64 = 0.8;
pub const MAX_SCALE: f64 = 1.5;
const MAX_CLOSED_GROUPS: usize = 100;
const MAX_GROUP_ID: usize = 80;

impl Settings {
    fn clamped(mut self) -> Self {
        self.ui_scale = self.ui_scale.clamp(MIN_SCALE, MAX_SCALE);
        self.sidebar_closed_groups
            .retain(|g| g.len() <= MAX_GROUP_ID);
        // The newest are at the end: those are the ones to keep.
        let over = self
            .sidebar_closed_groups
            .len()
            .saturating_sub(MAX_CLOSED_GROUPS);
        self.sidebar_closed_groups.drain(..over);
        self
    }

    fn to_map(&self) -> AppResult<Map<String, Value>> {
        match serde_json::to_value(self)? {
            Value::Object(map) => Ok(map),
            _ => Err(AppError::internal("settings are not an object")),
        }
    }

    /// Apply a partial object. Unknown keys and wrong types refuse the whole
    /// patch; an out-of-range `uiScale` is clamped.
    pub fn patched(&self, patch: &Value) -> AppResult<Self> {
        let patch = patch
            .as_object()
            .ok_or_else(|| AppError::invalid("A settings patch is an object."))?;
        let mut map = self.to_map()?;

        for (key, value) in patch {
            let slot = map
                .get_mut(key)
                .ok_or_else(|| AppError::invalid(format!("Unknown setting: {key}")))?;
            *slot = value.clone();
        }

        serde_json::from_value::<Self>(Value::Object(map))
            .map(Self::clamped)
            .map_err(|_| AppError::invalid("A setting has the wrong type or value."))
    }

    /// Read a stored file field by field: one bad or missing value costs that
    /// field its default, not the whole file.
    fn lenient(text: &str) -> Self {
        let mut current = Self::default();

        let Ok(Value::Object(stored)) = serde_json::from_str(text) else {
            return current;
        };

        for (key, value) in stored {
            let one = Value::Object(Map::from_iter([(key, value)]));

            if let Ok(next) = current.patched(&one) {
                current = next;
            }
        }

        current
    }
}

pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsStore {
    pub fn load(path: PathBuf) -> Self {
        let current = std::fs::read_to_string(&path)
            .map(|t| Settings::lenient(&t))
            .unwrap_or_default();

        Self {
            path,
            current: Mutex::new(current),
        }
    }

    pub fn get(&self) -> Settings {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn patch(&self, patch: &Value) -> AppResult<Settings> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let next = current.patched(patch)?;

        self.save(&next)?;
        *current = next.clone();

        Ok(next)
    }

    pub fn reset(&self) -> AppResult<Settings> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let next = Settings::default();

        self.save(&next)?;
        *current = next.clone();

        Ok(next)
    }

    fn save(&self, settings: &Settings) -> AppResult<()> {
        let bytes = serde_json::to_vec_pretty(settings)?;
        crate::fsx::write_private(&self.path, &bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_closed_groups_are_kept() {
        let groups: Vec<String> = (0..150).map(|i| format!("g{i}")).collect();
        let settings = Settings::default()
            .patched(&serde_json::json!({ "sidebarClosedGroups": groups }))
            .unwrap();

        assert_eq!(settings.sidebar_closed_groups.len(), 100);
        assert_eq!(settings.sidebar_closed_groups[0], "g50");
        assert_eq!(settings.sidebar_closed_groups[99], "g149");
    }
    use serde_json::json;

    #[test]
    fn the_wire_shape_matches_the_contract() {
        assert_eq!(
            serde_json::to_value(Settings::default()).unwrap(),
            json!({
                "theme": "dark", "uiScale": 1.0, "reduceMotion": false,
                "closeToTray": false, "startMinimized": false,
                "rememberWindow": true, "nativeDecorations": false,
                "alwaysOnTop": false, "sidebarCollapsed": false,
                "sidebarClosedGroups": [],
                "autoCheckUpdates": true, "autoInstallUpdates": false,
                "updateChannel": "stable", "logging": true
            })
        );
    }

    #[test]
    fn patches_persist_clamp_and_refuse_nonsense() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::load(path.clone());

        let next = store
            .patch(&json!({ "uiScale": 9, "theme": "light" }))
            .unwrap();
        assert_eq!(next.ui_scale, MAX_SCALE);
        assert_eq!(SettingsStore::load(path.clone()).get(), next);

        for bad in [
            json!({ "nope": 1 }),
            json!({ "theme": "neon" }),
            json!({ "logging": "yes" }),
            json!({ "uiScale": null }),
            json!([1]),
            json!({ "closeToTray": true, "nope": 1 }),
        ] {
            assert_eq!(store.patch(&bad).unwrap_err().code, "invalid_request");
        }
        assert_eq!(store.get(), next);

        assert_eq!(store.reset().unwrap(), Settings::default());
    }

    #[test]
    fn a_bad_field_in_the_file_costs_only_that_field() {
        let s = Settings::lenient(r#"{"theme":"neon","uiScale":0.1,"closeToTray":true,"old":"x"}"#);

        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.ui_scale, MIN_SCALE);
        assert!(s.close_to_tray);
        assert_eq!(Settings::lenient("garbage"), Settings::default());
    }
}
