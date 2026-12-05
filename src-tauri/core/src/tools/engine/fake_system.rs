//! A system for tests: nothing is installed anywhere, calls are recorded.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::Spec;
use super::system::{CapturePrompt, CaptureState, System, capture_prompt};
use crate::error::{AppError, AppResult};

#[derive(Default)]
pub struct FakeSystem {
    /// Login items: tool id and the program each runs.
    pub logins: Mutex<BTreeMap<String, PathBuf>>,
    /// Where `capture_setup` puts the copy.
    pub capture_dir: Mutex<Option<PathBuf>>,
    pub refuse_login: Mutex<bool>,
    /// Tools whose login item was asked to stop.
    pub stopped: Mutex<Vec<String>>,
}

impl System for FakeSystem {
    fn login_exists(&self, tool_id: &str) -> bool {
        self.logins.lock().unwrap().contains_key(tool_id)
    }

    fn login_set(&self, spec: &Spec, program: &Path, _endpoint: &str) -> AppResult<()> {
        if *self.refuse_login.lock().unwrap() {
            return Err(AppError::internal("no service manager"));
        }
        self.logins
            .lock()
            .unwrap()
            .insert(spec.tool_id.clone(), program.to_path_buf());
        Ok(())
    }

    fn login_remove(&self, tool_id: &str) -> AppResult<()> {
        self.logins.lock().unwrap().remove(tool_id);
        Ok(())
    }

    fn login_start(&self, _tool_id: &str) -> bool {
        false
    }

    fn login_stop(&self, tool_id: &str) {
        self.stopped.lock().unwrap().push(tool_id.to_string());
    }

    fn capture_state(&self, tool_id: &str, sha256: &str) -> CaptureState {
        match self.capture_binary(tool_id) {
            None => CaptureState::None,
            Some(copy) if super::file_sha256(&copy).is_ok_and(|s| s == sha256) => {
                CaptureState::Current
            }
            Some(_) => CaptureState::Outdated,
        }
    }

    fn capture_installed(&self, tool_id: &str) -> bool {
        self.capture_binary(tool_id).is_some()
    }

    fn capture_binary(&self, tool_id: &str) -> Option<PathBuf> {
        let copy = self.capture_dir.lock().unwrap().clone()?.join(tool_id);
        copy.is_file().then_some(copy)
    }

    fn capture_prompt(&self, tool_id: &str, name: &str) -> CapturePrompt {
        capture_prompt(tool_id, name, "linux")
    }

    fn capture_setup(&self, spec: &Spec) -> AppResult<()> {
        let dir = self.capture_dir.lock().unwrap().clone();
        let dir = dir.ok_or_else(|| AppError::new("cancelled", "Cancelled."))?;
        std::fs::copy(&spec.binary, dir.join(&spec.tool_id))?;
        Ok(())
    }

    fn capture_remove(&self, tool_id: &str) -> AppResult<()> {
        if let Some(copy) = self.capture_binary(tool_id) {
            std::fs::remove_file(copy)?;
        }
        Ok(())
    }
}
