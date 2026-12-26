use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{Result, error::io_error};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Write beside the destination, flush and sync, then atomically replace it.
/// The prior destination is preserved as `<name>.bak` before replacement.
pub fn write(path: &Path, contents: &[u8]) -> Result<()> {
    write_validated(path, contents, |_| Ok(()))
}

/// Write and sync a sibling temp file, validate it, preserve the previous
/// destination as `<name>.bak`, and replace the destination.
pub fn write_validated(
    path: &Path,
    contents: &[u8],
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    let temp = temporary_path(path);
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| io_error(&temp, e))?;
        file.write_all(contents).map_err(|e| io_error(&temp, e))?;
        file.sync_all().map_err(|e| io_error(&temp, e))?;
        drop(file);
        validate(&temp)?;
        if path.exists() {
            let backup = backup_path(path);
            if backup.exists() {
                fs::remove_file(&backup).map_err(|e| io_error(&backup, e))?;
            }
            fs::copy(path, &backup).map_err(|e| io_error(&backup, e))?;
            if let Ok(backup_file) = fs::File::open(&backup) {
                let _ = backup_file.sync_all();
            }
        }
        replace(&temp, path).map_err(|e| io_error(path, e))?;
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn temporary_path(path: &Path) -> PathBuf {
    let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{}.{}.tmp", std::process::id(), id))
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.bak",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}

#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(rename_error) if to.exists() => {
            let backup = backup_path(to);
            if !backup.is_file() {
                return Err(rename_error);
            }
            fs::remove_file(to)?;
            match fs::rename(from, to) {
                Ok(()) => Ok(()),
                Err(final_error) => {
                    // Keep the previous destination available if the replacement fails.
                    if fs::copy(&backup, to).is_err() {
                        return Err(final_error);
                    }
                    Err(final_error)
                }
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaces_and_preserves_original() {
        let dir = std::env::temp_dir().join(format!("rustbat-atomic-{}", std::process::id()));
        let path = dir.join("state.txt");
        let _ = fs::remove_dir_all(&dir);
        write(&path, b"first").unwrap();
        write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read(backup_path(&path)).unwrap(), b"first");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn overwrites_existing_file_without_leaving_temp_file() {
        let dir =
            std::env::temp_dir().join(format!("rustbat-atomic-overwrite-{}", std::process::id()));
        let path = dir.join("state.txt");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"old bytes").unwrap();

        write(&path, b"new bytes").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new bytes");
        assert_eq!(
            fs::read_dir(&dir)
                .unwrap()
                .filter_map(std::result::Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
                .count(),
            0
        );
        let _ = fs::remove_dir_all(dir);
    }
}
