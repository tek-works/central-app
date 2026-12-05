//! Engines: the native programs some tools bring along. They are not
//! sandboxed, so what keeps them honest is what runs: only a file whose hash
//! the signed manifest names, from a folder the app wrote itself.
//! See docs/engine-contract.md.

pub mod client;
#[cfg(windows)]
mod pipe_owner;
mod supervisor;
pub mod system;

#[cfg(all(test, unix))]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod fake_system;

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub use client::{Client, EngineEvent};
pub use supervisor::{Engines, Phase, Sink, Snapshot, Timing};

use crate::error::{AppError, AppResult};

/// Everything needed to run one tool's engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub tool_id: String,
    pub name: String,
    /// The installed copy.
    pub binary: PathBuf,
    /// What `binary` must hash to, and any other copy run in its place.
    pub sha256: String,
    pub data_dir: PathBuf,
    pub background: bool,
    /// The manifest offers capture setup.
    pub capture: bool,
}

impl Spec {
    pub fn token_file(&self) -> PathBuf {
        self.data_dir.join("token")
    }

    /// The arguments of `serve`, without `--exit-with-stdin`.
    pub fn serve_args(&self, endpoint: &str) -> Vec<String> {
        vec![
            "serve".to_string(),
            "--data-dir".to_string(),
            self.data_dir.to_string_lossy().into_owned(),
            "--endpoint".to_string(),
            endpoint.to_string(),
            "--token-file".to_string(),
            self.token_file().to_string_lossy().into_owned(),
        ]
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return Ok(hex(&hash.finalize()));
        }
        hash.update(&chunk[..n]);
    }
}

/// Before every start.
pub fn verify(path: &Path, sha256: &str) -> AppResult<()> {
    match file_sha256(path) {
        Ok(found) if found == sha256 => Ok(()),
        Ok(_) => Err(AppError::new(
            "bad_package",
            "The engine file has changed since it was installed. Reinstall the tool.",
        )),
        Err(_) => Err(AppError::new(
            "bad_package",
            "The engine file is missing. Reinstall the tool.",
        )),
    }
}

/// Create the data folder, owner only.
pub fn prepare_data_dir(dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }

    Ok(())
}

fn is_token(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The token of `data_dir`, if one was written.
pub fn read_token(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("token")).ok()?;
    let token = text.trim();
    is_token(token).then(|| token.to_string())
}

/// The token, writing one first if there is none. A running background engine
/// has already read it, so a good one is kept.
pub fn ensure_token(data_dir: &Path) -> AppResult<String> {
    if let Some(token) = read_token(data_dir) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                data_dir.join("token"),
                std::fs::Permissions::from_mode(0o600),
            )?;
        }
        return Ok(token);
    }
    let token = hex(&rand::random::<[u8; 32]>());
    crate::fsx::write_private(&data_dir.join("token"), token.as_bytes())?;

    Ok(token)
}

/// 16 hex characters that stand for a data folder.
fn short_name(data_dir: &Path) -> String {
    sha256_hex(data_dir.as_os_str().as_encoded_bytes())[..16].to_string()
}

#[cfg(windows)]
pub fn endpoint(data_dir: &Path, tool_id: &str) -> AppResult<String> {
    Ok(format!(
        r"\\.\pipe\tekworks-engine-{tool_id}-{}",
        short_name(data_dir)
    ))
}

/// `sun_path` holds 104 bytes on macOS and 108 on Linux.
#[cfg(not(windows))]
const MAX_SOCKET_PATH: usize = 100;

/// A socket in the data folder, or a short per-user path when that is too long.
#[cfg(not(windows))]
pub fn endpoint(data_dir: &Path, _tool_id: &str) -> AppResult<String> {
    let inside = data_dir.join("engine.sock");
    if inside.as_os_str().len() <= MAX_SOCKET_PATH {
        return Ok(inside.to_string_lossy().into_owned());
    }
    let name = format!("{}.sock", short_name(data_dir));
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .map(|h| h.join(".tekworks/run"))
        .filter(|d| d.join(&name).as_os_str().len() <= MAX_SOCKET_PATH);
    let dir = match home {
        Some(dir) => dir,
        None => PathBuf::from(format!("/tmp/tekworks-{}", owner(data_dir)?)),
    };
    private_runtime_dir(&dir, owner(data_dir)?)?;

    Ok(dir.join(name).to_string_lossy().into_owned())
}

#[cfg(unix)]
fn owner(path: &Path) -> AppResult<u32> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::metadata(path)?.uid())
}

/// A folder that is ours alone. `/tmp` is shared, so somebody else may have
/// made it first.
#[cfg(unix)]
fn private_runtime_dir(dir: &Path, uid: u32) -> AppResult<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let found = std::fs::symlink_metadata(dir)?;
    if !found.is_dir() || found.uid() != uid {
        return Err(AppError::internal("the engine's socket folder is not ours"));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;

    Ok(())
}

/// What the Windows login item points at: the registry value cannot hold the
/// whole command line. It only names what is meant to run; whether that may
/// run is judged by what is installed (`tools::start_from_launch_file`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchFile {
    pub tool_id: String,
    pub program: PathBuf,
    pub sha256: String,
}

/// Start a verified engine that outlives the caller.
pub(super) fn start_detached(spec: &Spec) -> AppResult<()> {
    verify(&spec.binary, &spec.sha256)?;
    let endpoint = endpoint(&spec.data_dir, &spec.tool_id)?;
    supervisor::detached(&spec.binary, &spec.serve_args(&endpoint))
        .spawn()
        .map_err(|e| AppError::internal(format!("start engine: {e}")))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_private_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data/x");
        prepare_data_dir(&data).unwrap();
        let first = ensure_token(&data).unwrap();
        assert!(is_token(&first));
        assert_eq!(ensure_token(&data).unwrap(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&data), 0o700);
            assert_eq!(mode(&data.join("token")), 0o600);
        }
        std::fs::write(data.join("token"), "short").unwrap();
        assert_ne!(ensure_token(&data).unwrap(), first);
    }

    #[test]
    fn a_changed_engine_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("engine");
        std::fs::write(&file, b"one").unwrap();
        let sha = sha256_hex(b"one");
        verify(&file, &sha).unwrap();
        std::fs::write(&file, b"two").unwrap();
        assert_eq!(verify(&file, &sha).unwrap_err().code, "bad_package");
        assert!(verify(&dir.path().join("none"), &sha).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn long_data_paths_get_a_short_socket() {
        let dir = tempfile::tempdir().unwrap();
        let near = dir.path().join("d");
        std::fs::create_dir_all(&near).unwrap();
        if near.as_os_str().len() < 80 {
            assert!(endpoint(&near, "x").unwrap().ends_with("d/engine.sock"));
        }
        let far = dir.path().join("a".repeat(120));
        std::fs::create_dir_all(&far).unwrap();
        let socket = endpoint(&far, "x").unwrap();
        assert!(socket.len() <= MAX_SOCKET_PATH, "{socket}");
        assert!(!socket.contains(&"a".repeat(120)));
        assert_eq!(endpoint(&far, "x").unwrap(), socket);
    }
}
