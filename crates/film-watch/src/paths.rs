//! Where film-watch keeps its files, and the one-watcher-at-a-time lock.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

const APP_FOLDER: &str = "film-watch";
const LOG_FILE: &str = "film-watch.jsonl";
const LOCK_FILE: &str = "watch.lock";

/// Return `%LOCALAPPDATA%\film-watch` (the temp folder if unset).
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(APP_FOLDER)
}

/// Return the JSON lines log file path (spec 003 D5).
pub fn log_file(data: &Path) -> PathBuf {
    data.join("logs").join(LOG_FILE)
}

/// Proof that this process is the only watcher; released on drop.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Take the lock in `data`, or `None` when another watcher holds it.
    ///
    /// # Errors
    ///
    /// The I/O error of creating or locking the lock file.
    pub fn acquire(data: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(data)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_instance_holds_the_lock() {
        let data = tempfile::tempdir().unwrap();
        let first = InstanceLock::acquire(data.path()).unwrap();
        assert!(first.is_some());
        assert!(InstanceLock::acquire(data.path()).unwrap().is_none());
        drop(first);
        assert!(InstanceLock::acquire(data.path()).unwrap().is_some());
    }

    #[test]
    fn the_log_file_lives_under_logs() {
        assert!(log_file(Path::new("data")).ends_with("logs/film-watch.jsonl"));
        assert!(data_dir().ends_with(APP_FOLDER));
    }
}
