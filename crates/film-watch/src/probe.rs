//! Is a download finished? Detect files another process still holds open.

use std::fs;
use std::path::Path;

/// Answers whether any file under a path is held open by another process.
pub trait LockProbe {
    /// Tell whether a file under `path` (a file or a folder) is locked.
    fn is_locked(&self, path: &Path) -> bool;
}

/// The real probe: opens every file with no sharing allowed, which fails
/// while a downloader or Kodi keeps it open (Windows sharing violation).
/// On other systems files are never reported locked.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileLockProbe;

#[cfg(windows)]
fn is_file_locked(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;

    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION: another process
    // has the file open, or a region of it locked.
    const HELD_ELSEWHERE: [i32; 2] = [32, 33];
    match fs::OpenOptions::new().read(true).share_mode(0).open(path) {
        Ok(_) => false,
        Err(error) => error
            .raw_os_error()
            .is_some_and(|code| HELD_ELSEWHERE.contains(&code)),
    }
}

#[cfg(not(windows))]
fn is_file_locked(_path: &Path) -> bool {
    false
}

fn any_locked(path: &Path) -> bool {
    // symlink_metadata: never follow links or junctions out of the library.
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    if metadata.is_file() {
        return is_file_locked(path);
    }
    if !metadata.is_dir() {
        return false;
    }
    // A folder that cannot be listed may still be in use: wait for it.
    fs::read_dir(path).map_or(true, |entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| any_locked(&entry.path()))
    })
}

impl LockProbe for FileLockProbe {
    fn is_locked(&self, path: &Path) -> bool {
        any_locked(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_files_are_free() {
        let folder = tempfile::tempdir().unwrap();
        let film = folder.path().join("Some.Film.2001");
        fs::create_dir(&film).unwrap();
        fs::write(film.join("a.mkv"), b"data").unwrap();
        assert!(!FileLockProbe.is_locked(&film));
        assert!(!FileLockProbe.is_locked(&folder.path().join("missing")));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_without_sharing_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = tempfile::tempdir().unwrap();
        let film = folder.path().join("Some.Film.2001");
        fs::create_dir_all(film.join("CD1")).unwrap();
        let video = film.join("CD1").join("a.mkv");
        fs::write(&video, b"data").unwrap();
        let holder = fs::OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(&video)
            .unwrap();
        assert!(FileLockProbe.is_locked(&film));
        drop(holder);
        assert!(!FileLockProbe.is_locked(&film));
    }
}
