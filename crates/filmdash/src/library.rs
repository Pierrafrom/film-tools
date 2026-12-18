//! The films of the library, read from one scan of its size tree
//! (spec 004 R1–R4).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::size_tree::{self, Node};

const VIDEO_EXTENSIONS: [&str; 11] = [
    "mkv", "mp4", "avi", "m4v", "mov", "wmv", "ts", "m2ts", "webm", "mpg", "mpeg",
];
const COLLECTION_SUFFIX: &str = " (Collection)";
const SUBS_FOLDER: &str = "Subs";
const FRENCH_SRT_SUFFIX: &str = ".fr.srt";
const NFO_EXTENSION: &str = "nfo";
/// Names organize-films ignores everywhere (compared case-insensitively).
const IGNORED_NAMES: [&str; 4] = [
    "thumbs.db",
    "desktop.ini",
    "$recycle.bin",
    "system volume information",
];
const YEAR_DIGITS: usize = 4;

/// A film folder `Title (Year)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Film {
    /// Title, as in the folder name.
    pub title: String,
    /// Release year.
    pub year: u16,
    /// The film folder.
    pub folder: PathBuf,
    /// The collection folder holding it, if any.
    pub collection: Option<String>,
    /// Video files directly in the folder.
    pub videos: Vec<PathBuf>,
    /// Total bytes of the folder.
    pub size: u64,
    /// When the folder last changed.
    pub modified: SystemTime,
    /// A `.nfo` file sits next to the video.
    pub has_nfo: bool,
    /// `Subs/` holds a French `.srt`.
    pub has_french_srt: bool,
    /// Another folder has the same title and year.
    pub is_duplicate: bool,
}

/// Something wrong with a film folder (R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// No video file.
    NoVideo,
    /// More than one video file.
    MultipleVideos,
    /// No `.nfo` file.
    NoNfo,
    /// The same film is in another folder.
    Duplicate,
}

impl Flag {
    /// Short label for the table.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NoVideo => "no video",
            Self::MultipleVideos => "several videos",
            Self::NoNfo => "no nfo",
            Self::Duplicate => "duplicate",
        }
    }
}

impl Film {
    /// The folder name and fetch-subs film key, `Title (Year)`.
    pub fn key(&self) -> String {
        format!("{} ({})", self.title, self.year)
    }

    /// The video to probe: the only one, else the biggest is unknown so none.
    pub fn video(&self) -> Option<&Path> {
        match self.videos.as_slice() {
            [video] => Some(video),
            _ => None,
        }
    }

    /// Everything wrong with this film.
    pub fn flags(&self) -> Vec<Flag> {
        let mut flags = Vec::new();
        match self.videos.len() {
            0 => flags.push(Flag::NoVideo),
            1 => {}
            _ => flags.push(Flag::MultipleVideos),
        }
        if !self.has_nfo {
            flags.push(Flag::NoNfo);
        }
        if self.is_duplicate {
            flags.push(Flag::Duplicate);
        }
        flags
    }
}

/// A root entry that is not in an organized form (R4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unorganized {
    /// Its name.
    pub name: String,
    /// Its path.
    pub path: PathBuf,
    /// Total bytes.
    pub size: u64,
    /// Last change.
    pub modified: SystemTime,
}

/// A scanned library.
#[derive(Debug, Clone)]
pub struct Library {
    /// The library folder.
    pub root: PathBuf,
    /// Its size tree.
    pub tree: Node,
    /// The films, in folder order.
    pub films: Vec<Film>,
    /// Root entries not organized.
    pub unorganized: Vec<Unorganized>,
}

/// Split `Title (Year)` into its parts.
///
/// # Examples
///
/// ```
/// use filmdash::library::parse_film_name;
///
/// assert_eq!(parse_film_name("2046 (2004)"), Some(("2046".to_owned(), 2004)));
/// assert_eq!(parse_film_name("The.Raid.2011.1080p"), None);
/// ```
pub fn parse_film_name(name: &str) -> Option<(String, u16)> {
    let (title, rest) = name.rsplit_once(" (")?;
    let year = rest.strip_suffix(')')?;
    if title.trim().is_empty()
        || year.len() != YEAR_DIGITS
        || !year.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some((title.to_owned(), year.parse().ok()?))
}

fn is_ignored(name: &str) -> bool {
    name.starts_with('.') || IGNORED_NAMES.contains(&name.to_lowercase().as_str())
}

fn extension_is(name: &str, wanted: &[&str]) -> bool {
    Path::new(name).extension().is_some_and(|extension| {
        wanted
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate))
    })
}

fn film_from(node: &Node, folder: PathBuf, collection: Option<&str>) -> Option<Film> {
    let (title, year) = parse_film_name(&node.name)?;
    let children = node.children.as_deref().unwrap_or_default();
    let files = || children.iter().filter(|child| !child.is_folder());
    let videos = files()
        .filter(|child| extension_is(&child.name, &VIDEO_EXTENSIONS))
        .map(|child| folder.join(&child.name))
        .collect();
    let has_nfo = files().any(|child| extension_is(&child.name, &[NFO_EXTENSION]));
    let has_french_srt = children
        .iter()
        .filter(|child| child.name.eq_ignore_ascii_case(SUBS_FOLDER))
        .flat_map(|subs| subs.children.as_deref().unwrap_or_default())
        .any(|subtitle| subtitle.name.to_lowercase().ends_with(FRENCH_SRT_SUFFIX));
    Some(Film {
        title,
        year,
        folder,
        collection: collection.map(str::to_owned),
        videos,
        size: node.size,
        modified: node.modified,
        has_nfo,
        has_french_srt,
        is_duplicate: false,
    })
}

fn mark_duplicates(films: &mut [Film]) {
    let mut counts: HashMap<(String, u16), usize> = HashMap::new();
    for film in films.iter() {
        *counts
            .entry((film.title.to_lowercase(), film.year))
            .or_default() += 1;
    }
    for film in films.iter_mut() {
        film.is_duplicate = counts[&(film.title.to_lowercase(), film.year)] > 1;
    }
}

impl Library {
    /// Build the film list from an already scanned tree of `root`.
    pub fn from_tree(root: &Path, tree: Node) -> Self {
        let mut films = Vec::new();
        let mut unorganized = Vec::new();
        for entry in tree.children.as_deref().unwrap_or_default() {
            if is_ignored(&entry.name) {
                continue;
            }
            let path = root.join(&entry.name);
            if let Some(collection) = entry
                .name
                .strip_suffix(COLLECTION_SUFFIX)
                .filter(|_| entry.is_folder())
            {
                for member in entry.children.as_deref().unwrap_or_default() {
                    if member.is_folder()
                        && let Some(film) =
                            film_from(member, path.join(&member.name), Some(collection))
                    {
                        films.push(film);
                    }
                }
            } else if let Some(film) = entry
                .is_folder()
                .then(|| film_from(entry, path.clone(), None))
                .flatten()
            {
                films.push(film);
            } else {
                unorganized.push(Unorganized {
                    name: entry.name.clone(),
                    path,
                    size: entry.size,
                    modified: entry.modified,
                });
            }
        }
        mark_duplicates(&mut films);
        Self {
            root: root.to_path_buf(),
            tree,
            films,
            unorganized,
        }
    }

    /// Scan the library folder.
    ///
    /// # Errors
    ///
    /// The I/O error of reading the library folder.
    pub fn scan(root: &Path) -> io::Result<Self> {
        Ok(Self::from_tree(root, size_tree::scan(root)?))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn make(root: &Path, files: &[&str]) {
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"data").unwrap();
        }
    }

    fn sample() -> (tempfile::TempDir, Library) {
        let root = tempfile::tempdir().unwrap();
        make(
            root.path(),
            &[
                "Mandy (2018)/Mandy (2018) [1080p].mkv",
                "Mandy (2018)/Mandy (2018).nfo",
                "Mandy (2018)/Subs/Mandy (2018).fr.srt",
                "Police Story (Collection)/Police Story (1985)/a.mkv",
                "Police Story (Collection)/Police Story (1985)/b.mp4",
                "Police Story (Collection)/notes.txt",
                "Empty (2001)/readme.txt",
                "Again (1990)/x.avi",
                "Old (Collection)/Again (1990)/y.avi",
                "New.Film.2024.1080p/film.mkv",
                "desktop.ini",
            ],
        );
        let library = Library::scan(root.path()).unwrap();
        (root, library)
    }

    fn film<'a>(library: &'a Library, key: &str) -> &'a Film {
        library.films.iter().find(|film| film.key() == key).unwrap()
    }

    #[test]
    fn lists_films_at_the_root_and_in_collections() {
        let (_root, library) = sample();
        let mut keys: Vec<String> = library.films.iter().map(Film::key).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "Again (1990)",
                "Again (1990)",
                "Empty (2001)",
                "Mandy (2018)",
                "Police Story (1985)"
            ]
        );
        assert_eq!(
            film(&library, "Police Story (1985)").collection.as_deref(),
            Some("Police Story")
        );
    }

    #[test]
    fn reads_videos_nfo_and_french_subtitles() {
        let (_root, library) = sample();
        let mandy = film(&library, "Mandy (2018)");
        assert_eq!(mandy.videos.len(), 1);
        assert!(mandy.has_nfo && mandy.has_french_srt);
        assert_eq!(mandy.size, 12);
        assert_eq!(mandy.flags(), Vec::<Flag>::new());
        assert!(mandy.video().is_some());
    }

    #[test]
    fn flags_problems() {
        let (_root, library) = sample();
        assert_eq!(
            film(&library, "Empty (2001)").flags(),
            [Flag::NoVideo, Flag::NoNfo]
        );
        let police = film(&library, "Police Story (1985)");
        assert_eq!(police.flags(), [Flag::MultipleVideos, Flag::NoNfo]);
        assert!(police.video().is_none());
        assert!(
            film(&library, "Again (1990)")
                .flags()
                .contains(&Flag::Duplicate)
        );
        assert_eq!(Flag::Duplicate.label(), "duplicate");
    }

    #[test]
    fn lists_unorganized_root_entries_but_not_ignored_ones() {
        let (_root, library) = sample();
        let names: Vec<&str> = library
            .unorganized
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["New.Film.2024.1080p"]);
    }

    #[test]
    fn parses_only_organized_names() {
        assert_eq!(
            parse_film_name("Léon Morin, Priest (1961)"),
            Some(("Léon Morin, Priest".to_owned(), 1961))
        );
        for name in ["Film (201)", " (2001)", "Film (Collection)", "Film 2001"] {
            assert_eq!(parse_film_name(name), None, "{name}");
        }
    }
}
