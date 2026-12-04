//! The `.twtool` package: its signature, and unpacking it.
//!
//! The order is fixed: the signature is checked over the bytes as received
//! before anything reads them as a zip. Everything in the archive is still
//! treated as hostile afterwards.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use base64::Engine as _;
use minisign_verify::{PublicKey, Signature};

use super::manifest::{MAX_MANIFEST_BYTES, Manifest};
use crate::error::{AppError, AppResult};

pub const MAX_PACKED: u64 = 20 * 1024 * 1024;
pub const MAX_UNPACKED: u64 = 60 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 2000;
const MAX_PATH: usize = 200;
const MAX_DEPTH: usize = 12;
const MAX_ICON: u64 = 256 * 1024;

fn bad(what: impl std::fmt::Display) -> AppError {
    AppError::new("bad_package", format!("This package is not valid: {what}."))
}

fn bad_signature() -> AppError {
    AppError::new(
        "bad_signature",
        "The package is not signed by TekWorks, so it was not installed.",
    )
}

// ------------------------------------------------------------------ Signature

/// The TekWorks tools key.
pub struct ToolsKey(PublicKey);

impl ToolsKey {
    /// From the form `tauri signer` writes: the base64 of a minisign public key
    /// file.
    pub fn parse(raw: &str) -> Option<Self> {
        let text = crate::updater::public_key(Some(raw))?;
        let file = base64::engine::general_purpose::STANDARD
            .decode(text)
            .ok()?;
        PublicKey::decode(std::str::from_utf8(&file).ok()?)
            .ok()
            .map(Self)
    }

    /// `signature` is the base64 of a minisign signature file, as
    /// `tauri signer sign` writes it.
    pub fn verify(&self, bytes: &[u8], signature: &str) -> AppResult<()> {
        let compact: String = signature.chars().filter(|c| !c.is_whitespace()).collect();
        let file = base64::engine::general_purpose::STANDARD
            .decode(compact)
            .map_err(|_| bad_signature())?;
        let file = std::str::from_utf8(&file).map_err(|_| bad_signature())?;
        let signature = Signature::decode(file).map_err(|_| bad_signature())?;

        // Prehashed signatures only.
        self.0
            .verify(bytes, &signature, false)
            .map_err(|_| bad_signature())
    }
}

// ------------------------------------------------------------------ Paths

/// A relative path as a package may name one, on every platform: printable
/// ASCII, `/` separated, and no component that any system would read as
/// something else.
pub fn valid_path(path: &str) -> bool {
    let component = |c: &str| {
        let stem = c.split('.').next().unwrap_or("").to_ascii_lowercase();
        let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit());

        !c.is_empty()
            && c != "."
            && c != ".."
            && !c.ends_with(['.', ' '])
            && !c.starts_with(' ')
            && !device
    };

    !path.is_empty()
        && path.len() <= MAX_PATH
        && path.split('/').count() <= MAX_DEPTH
        && path
            .bytes()
            .all(|b| (b' '..=b'~').contains(&b) && !b"<>:\"|?*\\%#".contains(&b))
        && path.split('/').all(component)
}

/// Only the manifest, the icon and the UI folder belong in a package.
fn expected(path: &str) -> bool {
    path == "tool.json" || path == "icon.png" || path == "ui" || path.starts_with("ui/")
}

/// Refuses names that would land on one another on a case-insensitive system,
/// including a file where another entry needs a folder.
#[derive(Default)]
pub(super) struct Names {
    files: BTreeSet<String>,
    /// Lower case to the one spelling used.
    folders: BTreeMap<String, String>,
}

impl Names {
    pub(super) fn add(&mut self, path: &str, folder: bool) -> AppResult<()> {
        if !valid_path(path) || !expected(path) {
            return Err(bad(format!("it contains the path {path:?}")));
        }
        let lower = path.to_ascii_lowercase();
        let clash = || bad(format!("two entries collide at {path:?}"));

        for (i, _) in path.match_indices('/') {
            self.folder(&path[..i]).ok_or_else(clash)?;
        }
        if folder {
            self.folder(path).ok_or_else(clash)?;
        } else if self.folders.contains_key(&lower) || !self.files.insert(lower) {
            return Err(clash());
        }

        Ok(())
    }

    /// Two spellings of one folder are one folder to Windows and macOS.
    fn folder(&mut self, path: &str) -> Option<()> {
        let lower = path.to_ascii_lowercase();
        if self.files.contains(&lower) {
            return None;
        }
        let spelled = self
            .folders
            .entry(lower)
            .or_insert_with(|| path.to_string());

        (spelled == path).then_some(())
    }
}

// ------------------------------------------------------------------ Unpacking

/// The entry count the archive itself states, to catch entries the zip reader
/// folds together because they share a name.
fn stated_entries(bytes: &[u8]) -> Option<usize> {
    let tail = bytes.len().saturating_sub(22 + 0xffff);
    let at = bytes[tail..].windows(4).rposition(|w| w == b"PK\x05\x06")? + tail;
    let count = bytes.get(at + 10..at + 12)?;

    Some(usize::from(u16::from_le_bytes([count[0], count[1]])))
}

/// Unpack into `into`, which must not exist yet, and read the manifest. On
/// any error the folder is removed.
pub fn unpack(bytes: &[u8], into: &Path) -> AppResult<(Manifest, u64)> {
    if bytes.len() as u64 > MAX_PACKED {
        return Err(bad("it is larger than 20 MiB"));
    }
    private_dir(into, false)?;

    let done = extract(bytes, into).and_then(|size| Ok((read_manifest(into)?, size)));
    if done.is_err() {
        let _ = fs::remove_dir_all(into);
    }

    done
}

fn private_dir(path: &Path, recursive: bool) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Copy one entry, counting what really comes out rather than what is claimed.
fn write_file(from: &mut impl Read, into: &Path, path: &str, budget: u64) -> AppResult<u64> {
    let target = into.join(path);
    if let Some(parent) = target.parent() {
        private_dir(parent, true)?;
    }

    let mut options = fs::OpenOptions::new();
    // Never through or over something already there.
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&target)?;
    let mut chunk = [0u8; 64 * 1024];
    let mut written = 0u64;

    loop {
        let n = from.read(&mut chunk).map_err(|_| bad("it is damaged"))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > budget {
            return Err(bad("it unpacks to more than 60 MiB"));
        }
        file.write_all(&chunk[..n])?;
    }
    file.sync_all()?;

    Ok(written)
}

fn extract(bytes: &[u8], into: &Path) -> AppResult<u64> {
    let stated = stated_entries(bytes).ok_or_else(|| bad("it is not a zip file"))?;
    if stated > MAX_ENTRIES {
        return Err(bad("it has more than 2000 entries"));
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("it is not a zip file"))?;
    if zip.len() != stated {
        return Err(bad("it names an entry twice"));
    }

    let mut names = Names::default();
    let mut total = 0u64;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|_| bad("an entry cannot be read (encrypted or damaged)"))?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| bad("an entry name is not text"))?
            .to_string();
        let folder = name.ends_with('/');
        let path = name.strip_suffix('/').unwrap_or(&name);

        // The file type bits: only plain files and folders.
        let kind = entry.unix_mode().map_or(0, |m| m & 0o170_000);
        if !matches!(kind, 0 | 0o100_000 | 0o040_000) || (kind == 0o040_000) && !folder {
            return Err(bad(format!("{path:?} is a link or a special file")));
        }
        names.add(path, folder)?;

        if folder {
            private_dir(&into.join(path), true)?;
            continue;
        }
        let limit = match path {
            "tool.json" => MAX_MANIFEST_BYTES,
            "icon.png" => MAX_ICON,
            _ => MAX_UNPACKED,
        };
        let written = write_file(&mut entry, into, path, limit.min(MAX_UNPACKED - total))?;
        total += written;
    }

    Ok(total)
}

/// The manifest of an unpacked folder, and the files it names.
pub fn read_manifest(dir: &Path) -> AppResult<Manifest> {
    let bytes = fs::read(dir.join("tool.json")).map_err(|_| bad("there is no tool.json"))?;
    let manifest = Manifest::parse(&bytes)?;
    let entry = manifest
        .addon
        .as_ref()
        .map(|a| a.entry.as_str())
        .or(manifest.entry.as_deref());

    if !entry.is_some_and(|e| dir.join(e).is_file()) {
        return Err(bad("the entry file is missing"));
    }

    Ok(manifest)
}

/// Developer mode: copy an unpacked folder under the same rules as a package.
/// Only the manifest, icon and `ui/` are taken; anything else in the author's
/// folder (sources, `.git`) is left alone.
#[cfg(any(test, debug_assertions))]
pub fn copy_folder(from: &Path, into: &Path) -> AppResult<(Manifest, u64)> {
    struct Walk<'a> {
        into: &'a Path,
        names: Names,
        entries: usize,
        total: u64,
    }

    impl Walk<'_> {
        fn visit(&mut self, source: &Path, path: &str) -> AppResult<()> {
            let meta = fs::symlink_metadata(source)?;
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(bad("it has more than 2000 entries"));
            }
            if meta.is_dir() {
                self.names.add(path, true)?;
                private_dir(&self.into.join(path), true)?;
                for child in fs::read_dir(source)? {
                    let child = child?;
                    let name = child
                        .file_name()
                        .into_string()
                        .map_err(|_| bad("a file name is not text"))?;
                    self.visit(&child.path(), &format!("{path}/{name}"))?;
                }
            } else if meta.is_file() {
                self.names.add(path, false)?;
                let mut file = fs::File::open(source)?;
                self.total += write_file(&mut file, self.into, path, MAX_UNPACKED - self.total)?;
            } else {
                return Err(bad(format!("{path:?} is a link or a special file")));
            }
            Ok(())
        }
    }

    private_dir(into, false)?;
    let mut walk = Walk {
        into,
        names: Names::default(),
        entries: 0,
        total: 0,
    };
    let done = (|| {
        for name in ["tool.json", "icon.png", "ui"] {
            let source = from.join(name);
            if fs::symlink_metadata(&source).is_ok() {
                walk.visit(&source, name)?;
            }
        }
        Ok((read_manifest(into)?, walk.total))
    })();
    if done.is_err() {
        let _ = fs::remove_dir_all(into);
    }

    done
}
