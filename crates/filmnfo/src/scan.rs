//! Find the films of a library that still need an `.nfo` (spec 005 D3, D4).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const COLLECTION_SUFFIX: &str = " (Collection)";
const VIDEO_EXTENSIONS: [&str; 8] = ["mkv", "mp4", "avi", "m4v", "mov", "wmv", "mpg", "ts"];

/// One film folder of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilmFolder {
    /// Title from the folder name.
    pub title: String,
    /// Year from the folder name.
    pub year: u16,
    /// The film's folder.
    pub folder: PathBuf,
    /// The single video of the folder, when there is exactly one.
    pub video: Option<PathBuf>,
    /// Whether the folder holds any `.nfo` already.
    pub has_nfo: bool,
}

impl FilmFolder {
    /// The `Title (Year)` label.
    pub fn key(&self) -> String {
        format!("{} ({})", self.title, self.year)
    }

    /// Where the Kodi file goes: next to the video, named after it.
    pub fn nfo_path(&self) -> Option<PathBuf> {
        Some(self.video.as_ref()?.with_extension("nfo"))
    }
}

/// Parse `Title (Year)`; `None` for any other folder name.
pub fn parse_film_name(name: &str) -> Option<(String, u16)> {
    let body = name.strip_suffix(')')?;
    let (title, year) = body.rsplit_once(" (")?;
    if title.trim().is_empty() || year.len() != 4 || !year.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some((title.trim().to_owned(), year.parse().ok()?))
}

fn has_extension(path: &Path, wanted: &[&str]) -> bool {
    path.extension().is_some_and(|extension| {
        wanted
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate))
    })
}

fn film_folder(folder: &Path) -> Option<FilmFolder> {
    let (title, year) = parse_film_name(&folder.file_name()?.to_string_lossy())?;
    let files: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .collect();
    let mut videos = files
        .iter()
        .filter(|path| has_extension(path, &VIDEO_EXTENSIONS));
    let video = match (videos.next(), videos.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    };
    Some(FilmFolder {
        title,
        year,
        folder: folder.to_path_buf(),
        video,
        has_nfo: files.iter().any(|path| has_extension(path, &["nfo"])),
    })
}

fn subfolders(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    Ok(found)
}

/// List every film folder of `root`, entering `… (Collection)` folders.
///
/// # Errors
///
/// The I/O error of reading `root`.
pub fn scan(root: &Path) -> io::Result<Vec<FilmFolder>> {
    let mut films = Vec::new();
    for entry in subfolders(root)? {
        let is_collection = entry
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(COLLECTION_SUFFIX));
        if is_collection {
            films.extend(
                subfolders(&entry)?
                    .iter()
                    .filter_map(|member| film_folder(member)),
            );
        } else {
            films.extend(film_folder(&entry));
        }
    }
    Ok(films)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    #[test]
    fn parses_title_and_year() {
        assert_eq!(
            parse_film_name("Drive (2011)"),
            Some(("Drive".to_owned(), 2011))
        );
        assert_eq!(
            parse_film_name("Mr. Nobody (Extended) (2009)"),
            Some(("Mr. Nobody (Extended)".to_owned(), 2009))
        );
        assert_eq!(parse_film_name("Drive"), None);
        assert_eq!(parse_film_name("Drive (20xx)"), None);
        assert_eq!(parse_film_name(" (2011)"), None);
    }

    #[test]
    fn finds_films_flags_and_collections() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("Drive (2011)/Drive (2011) [1080p].mkv"));
        touch(&root.path().join("Mandy (2018)/Mandy (2018).mkv"));
        touch(&root.path().join("Mandy (2018)/Mandy (2018).NFO"));
        touch(&root.path().join("Two Videos (2000)/a.mkv"));
        touch(&root.path().join("Two Videos (2000)/b.mp4"));
        touch(
            &root
                .path()
                .join("Saga (Collection)/Part (2001)/Part (2001).mkv"),
        );
        touch(&root.path().join("not a film/x.mkv"));
        let films = scan(root.path()).unwrap();
        let keys: Vec<String> = films.iter().map(FilmFolder::key).collect();
        assert_eq!(
            keys,
            [
                "Drive (2011)",
                "Mandy (2018)",
                "Part (2001)",
                "Two Videos (2000)"
            ]
        );
        assert!(!films[0].has_nfo);
        assert!(films[1].has_nfo, "any .nfo counts, whatever the case");
        assert!(films[3].video.is_none(), "two videos: skipped");
        assert_eq!(
            films[0].nfo_path().unwrap(),
            root.path().join("Drive (2011)/Drive (2011) [1080p].nfo")
        );
    }

    #[test]
    fn an_unreadable_library_is_an_error() {
        assert!(scan(Path::new("definitely/not/here")).is_err());
    }
}
