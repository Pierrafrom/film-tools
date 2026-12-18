//! Which top-level entries of the library are work for organize-films (spec 003 D1).

use std::fs;
use std::io;
use std::path::{Component, Path};

/// Names organize-films ignores everywhere (compared case-insensitively).
const IGNORED_NAMES: [&str; 4] = [
    "thumbs.db",
    "desktop.ini",
    "$recycle.bin",
    "system volume information",
];
const COLLECTION_MARKER: &str = "Collection";
const YEAR_DIGITS: usize = 4;

/// Tell whether `name` is already in an organized form: `Title (Year)`,
/// or a `… (Collection)` folder.
fn is_organized(name: &str) -> bool {
    let Some((title, rest)) = name.rsplit_once(" (") else {
        return false;
    };
    let Some(inside) = rest.strip_suffix(')') else {
        return false;
    };
    let is_year = inside.len() == YEAR_DIGITS && inside.bytes().all(|byte| byte.is_ascii_digit());
    !title.trim().is_empty() && (is_year || inside == COLLECTION_MARKER)
}

fn is_ignored(name: &str) -> bool {
    name.starts_with('.') || IGNORED_NAMES.contains(&name.to_lowercase().as_str())
}

/// Tell whether a top-level entry is waiting to be organized: not in an
/// organized form and not one of the names organize-films ignores.
///
/// # Examples
///
/// ```
/// use film_watch::entry::is_pending;
///
/// assert!(is_pending("The.Raid.2011.1080p.BluRay.x264-GROUP"));
/// assert!(!is_pending("The Raid (2011)"));
/// assert!(!is_pending("Infernal Affairs (Collection)"));
/// ```
pub fn is_pending(name: &str) -> bool {
    !is_organized(name) && !is_ignored(name)
}

/// Return the name of the top-level library entry `path` belongs to, or
/// `None` for the library itself or a path outside it.
pub fn top_level_name(library: &Path, path: &Path) -> Option<String> {
    match path.strip_prefix(library).ok()?.components().next()? {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    }
}

/// List the pending top-level entries of the library, sorted by name.
///
/// # Errors
///
/// The I/O error of reading the library folder.
pub fn scan_pending(library: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(library)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if is_pending(&name) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organized_names_are_not_pending() {
        for name in [
            "13 Assassins (2010)",
            "Dear Zachary - A Letter to a Son About His Father (2008)",
            "Léon Morin, Priest (1961)",
            "2046 (2004)",
            "Police Story (Collection)",
        ] {
            assert!(!is_pending(name), "{name}");
        }
    }

    #[test]
    fn release_names_and_loose_files_are_pending() {
        for name in [
            "The.Act.Of.Killing.2012.1080p.BluRay.x264-GROUP",
            "Mandy (2018) [1080p]",
            "Hard Boiled 1992 720p",
            "movie.2001.mkv",
            "Film (2001",
            " (2001)",
            "Something (Collector)",
        ] {
            assert!(is_pending(name), "{name}");
        }
    }

    #[test]
    fn ignored_names_are_not_pending() {
        for name in [
            ".partial",
            "Thumbs.db",
            "desktop.ini",
            "$RECYCLE.BIN",
            "System Volume Information",
        ] {
            assert!(!is_pending(name), "{name}");
        }
    }

    #[test]
    fn maps_a_path_to_its_top_level_entry() {
        let library = Path::new("C:/Films");
        let deep = library.join("Some.Film.2001").join("CD1").join("a.mkv");
        assert_eq!(
            top_level_name(library, &deep).as_deref(),
            Some("Some.Film.2001")
        );
        assert_eq!(top_level_name(library, library), None);
        assert_eq!(top_level_name(library, Path::new("D:/Other/x")), None);
    }

    #[test]
    fn scans_only_pending_entries() {
        let library = tempfile::tempdir().unwrap();
        for folder in ["The Raid (2011)", "New.Film.2024.1080p", "Box (Collection)"] {
            fs::create_dir(library.path().join(folder)).unwrap();
        }
        fs::write(library.path().join("loose.2001.mkv"), b"x").unwrap();
        fs::write(library.path().join("desktop.ini"), b"x").unwrap();
        assert_eq!(
            scan_pending(library.path()).unwrap(),
            ["New.Film.2024.1080p", "loose.2001.mkv"]
        );
    }
}
