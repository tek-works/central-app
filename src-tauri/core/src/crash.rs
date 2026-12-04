//! What a panic leaves behind: a plain-text block in `crash.log`, kept on the
//! device and never sent anywhere.

use std::io::Write;
use std::path::Path;

/// Past this size the file is truncated before the next report.
pub const MAX_BYTES: u64 = 256 * 1024;

pub fn format_report(version: &str, when: &str, location: &str, message: &str) -> String {
    format!(
        "--- panic ---\nversion: {version}\ntime: {when}\nat: {location}\nmessage: {message}\n\n"
    )
}

pub fn append(path: &Path, report: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }

    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
    let mut options = std::fs::OpenOptions::new();
    options.create(true);

    if too_big {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }

    options.open(path)?.write_all(report.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_append_and_an_oversized_file_is_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("crash.log");

        append(&file, "a\n").unwrap();
        append(&file, "b\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a\nb\n");

        std::fs::write(&file, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        append(&file, &format_report("1", "t", "x.rs:1", "boom")).unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .starts_with("--- panic")
        );
    }
}
