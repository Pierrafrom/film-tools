//! Dashboard state and key handling (spec 004 R6–R10), free of any
//! terminal so tests drive it with plain key events.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use crate::library::{Film, Library};
use crate::media::MediaInfo;
use crate::size_tree::{self, SortKey, TreeOptions};
use crate::subtitles::{FetchSubsHistory, SubtitleState, french_state};

const PAGE: usize = 10;
const DEFAULT_TREE_DEPTH: usize = 1;

/// One line of the film table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRef {
    /// `library.films[index]`.
    Film(usize),
    /// `library.unorganized[index]`.
    Unorganized(usize),
}

/// Table sort keys, cycled with `s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilmSort {
    /// A to Z.
    #[default]
    Title,
    /// Oldest first.
    Year,
    /// Biggest first.
    Size,
    /// Longest first.
    Duration,
    /// Most recently changed first.
    Changed,
}

impl FilmSort {
    const fn next(self) -> Self {
        match self {
            Self::Title => Self::Year,
            Self::Year => Self::Size,
            Self::Size => Self::Duration,
            Self::Duration => Self::Changed,
            Self::Changed => Self::Title,
        }
    }

    /// Name shown in the footer.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Year => "year",
            Self::Size => "size",
            Self::Duration => "duration",
            Self::Changed => "changed",
        }
    }
}

/// Table filters, cycled with `f`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    /// Everything.
    #[default]
    All,
    /// Films still needing French subtitles.
    MissingSubtitles,
    /// Films with no `.nfo`.
    NoNfo,
    /// Films with a flag, and unorganized entries.
    Flagged,
}

impl Filter {
    const fn next(self) -> Self {
        match self {
            Self::All => Self::MissingSubtitles,
            Self::MissingSubtitles => Self::NoNfo,
            Self::NoNfo => Self::Flagged,
            Self::Flagged => Self::All,
        }
    }

    /// Name shown in the footer.
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::MissingSubtitles => "missing fr subs",
            Self::NoNfo => "no nfo",
            Self::Flagged => "flagged",
        }
    }
}

/// Which screen is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The film table.
    #[default]
    Table,
    /// The size tree.
    Tree,
}

/// What the event loop must do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing beyond redrawing.
    None,
    /// Leave the dashboard.
    Quit,
    /// Open this folder in Explorer.
    Open(PathBuf),
    /// Run fetch-subs for this `Title (Year)`.
    FetchSubs(String),
    /// Scan the library again.
    Rescan,
    /// Run organize-films on the library (rename what just arrived).
    Organize,
    /// Run filmnfo for this `Title (Year)`, which has no `.nfo`.
    MakeNfo(String),
    /// Start Claude on the `/subs` skill for this `Title (Year)`, whose
    /// French subtitle search failed.
    AskClaude(String),
}

/// What a table line is sorted by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RowSortKey {
    is_unorganized: bool,
    title: String,
    year: u16,
    size: u64,
    duration: Option<u64>,
    modified: SystemTime,
}

/// The dashboard state.
#[derive(Debug, Clone)]
pub struct App {
    /// The scanned library.
    pub library: Library,
    media: HashMap<PathBuf, MediaInfo>,
    subtitles: Vec<SubtitleState>,
    /// Table sort key.
    pub sort: FilmSort,
    /// Table sort flipped.
    pub is_reversed: bool,
    /// Table filter.
    pub filter: Filter,
    /// Title search text.
    pub search: String,
    /// Keys go to the search text.
    pub is_searching: bool,
    /// Screen shown.
    pub mode: Mode,
    /// Tree view options.
    pub tree: TreeOptions,
    /// Selected line of the current screen.
    pub selected: usize,
    /// A one-line message for the footer (action results).
    pub message: Option<String>,
    /// Scroll position of the table or tree, kept between frames.
    pub table_state: TableState,
}

impl App {
    /// Create the dashboard state for a scanned library.
    pub fn new(
        library: Library,
        media: HashMap<PathBuf, MediaInfo>,
        history: &FetchSubsHistory,
    ) -> Self {
        let mut app = Self {
            library,
            media: HashMap::new(),
            subtitles: Vec::new(),
            sort: FilmSort::default(),
            is_reversed: false,
            filter: Filter::default(),
            search: String::new(),
            is_searching: false,
            mode: Mode::default(),
            tree: TreeOptions {
                depth: Some(DEFAULT_TREE_DEPTH),
                sort: SortKey::Size,
                is_folders_only: false,
            },
            selected: 0,
            message: None,
            table_state: TableState::default(),
        };
        app.replace(app.library.clone(), media, history);
        app
    }

    /// Swap in a fresh scan (rescan), keeping sort, filter and search.
    pub fn replace(
        &mut self,
        library: Library,
        media: HashMap<PathBuf, MediaInfo>,
        history: &FetchSubsHistory,
    ) {
        let before = self.selected_path();
        self.subtitles = library
            .films
            .iter()
            .map(|film| {
                let info = film.video().and_then(|video| media.get(video));
                french_state(film, info, history.get(&film.key()))
            })
            .collect();
        self.library = library;
        self.media = media;
        self.reselect(before);
    }

    /// The media facts of a film, if probed.
    pub fn media_of(&self, film: &Film) -> Option<&MediaInfo> {
        self.media.get(film.video()?)
    }

    /// The French subtitle state of `library.films[index]`.
    pub fn subtitle(&self, index: usize) -> &SubtitleState {
        self.subtitles.get(index).unwrap_or(&SubtitleState::Unknown)
    }

    fn matches(&self, row: RowRef) -> bool {
        let needle = self.search.to_lowercase();
        match row {
            RowRef::Film(index) => {
                let film = &self.library.films[index];
                let shown = match self.filter {
                    Filter::All => true,
                    Filter::MissingSubtitles => self.subtitle(index).is_missing(),
                    Filter::NoNfo => !film.has_nfo,
                    Filter::Flagged => !film.flags().is_empty(),
                };
                shown && film.title.to_lowercase().contains(&needle)
            }
            RowRef::Unorganized(index) => {
                matches!(self.filter, Filter::All | Filter::Flagged)
                    && self.library.unorganized[index]
                        .name
                        .to_lowercase()
                        .contains(&needle)
            }
        }
    }

    fn sort_key(&self, row: RowRef) -> RowSortKey {
        match row {
            RowRef::Film(index) => {
                let film = &self.library.films[index];
                RowSortKey {
                    is_unorganized: false,
                    title: film.title.to_lowercase(),
                    year: film.year,
                    size: film.size,
                    duration: self.media_of(film).and_then(|info| info.duration_seconds),
                    modified: film.modified,
                }
            }
            RowRef::Unorganized(index) => {
                let entry = &self.library.unorganized[index];
                RowSortKey {
                    is_unorganized: true,
                    title: entry.name.to_lowercase(),
                    year: 0,
                    size: entry.size,
                    duration: None,
                    modified: entry.modified,
                }
            }
        }
    }

    /// The table lines, filtered, searched and sorted. Unorganized entries
    /// and unknown durations stay last whatever the direction.
    pub fn rows(&self) -> Vec<RowRef> {
        let mut keyed: Vec<(RowSortKey, RowRef)> = (0..self.library.films.len())
            .map(RowRef::Film)
            .chain((0..self.library.unorganized.len()).map(RowRef::Unorganized))
            .filter(|row| self.matches(*row))
            .map(|row| (self.sort_key(row), row))
            .collect();
        keyed.sort_by(|(left, _), (right, _)| {
            let unknown_last = match self.sort {
                FilmSort::Duration => left.duration.is_none().cmp(&right.duration.is_none()),
                _ => Ordering::Equal,
            };
            let primary = match self.sort {
                FilmSort::Title => Ordering::Equal,
                FilmSort::Year => left.year.cmp(&right.year),
                FilmSort::Size => right.size.cmp(&left.size),
                FilmSort::Duration => right.duration.cmp(&left.duration),
                FilmSort::Changed => right.modified.cmp(&left.modified),
            }
            .then_with(|| left.title.cmp(&right.title));
            left.is_unorganized
                .cmp(&right.is_unorganized)
                .then(unknown_last)
                .then(if self.is_reversed {
                    primary.reverse()
                } else {
                    primary
                })
        });
        keyed.into_iter().map(|(_, row)| row).collect()
    }

    /// The number of lines of the current screen.
    pub fn line_count(&self) -> usize {
        match self.mode {
            Mode::Table => self.rows().len(),
            Mode::Tree => size_tree::rows(&self.library.tree, self.tree).len(),
        }
    }

    fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.line_count().saturating_sub(1));
    }

    fn move_selection(&mut self, down: bool, step: usize) {
        self.selected = if down {
            self.selected.saturating_add(step)
        } else {
            self.selected.saturating_sub(step)
        };
        self.clamp_selection();
    }

    fn selected_row(&self) -> Option<RowRef> {
        self.rows().get(self.selected).copied()
    }

    /// The folder of the selected table line: what the selection follows
    /// when the lines are re-sorted, filtered or rescanned.
    fn selected_path(&self) -> Option<PathBuf> {
        Some(match self.selected_row()? {
            RowRef::Film(index) => self.library.films[index].folder.clone(),
            RowRef::Unorganized(index) => self.library.unorganized[index].path.clone(),
        })
    }

    fn reselect(&mut self, path: Option<PathBuf>) {
        let found = path.and_then(|path| {
            self.rows().iter().position(|row| match *row {
                RowRef::Film(index) => self.library.films[index].folder == path,
                RowRef::Unorganized(index) => self.library.unorganized[index].path == path,
            })
        });
        match found {
            Some(index) if self.mode == Mode::Table => self.selected = index,
            _ => self.clamp_selection(),
        }
    }

    fn search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.is_searching = false,
            KeyCode::Esc => {
                self.is_searching = false;
                self.search.clear();
            }
            KeyCode::Backspace => {
                self.search.pop();
            }
            KeyCode::Char(character)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.search.push(character);
            }
            _ => {}
        }
    }

    /// Apply a key press; return what the event loop must do.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        self.message = None;
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Action::Quit;
        }
        if self.is_searching {
            let before = self.selected_path();
            self.search_key(key);
            self.reselect(before);
            return Action::None;
        }
        match (key.code, self.mode) {
            (KeyCode::Char('q') | KeyCode::Esc, _) => return Action::Quit,
            (KeyCode::Down | KeyCode::Char('j'), _) => self.move_selection(true, 1),
            (KeyCode::Up | KeyCode::Char('k'), _) => self.move_selection(false, 1),
            (KeyCode::PageDown, _) => self.move_selection(true, PAGE),
            (KeyCode::PageUp, _) => self.move_selection(false, PAGE),
            (KeyCode::Home, _) => self.selected = 0,
            (KeyCode::End, _) => self.move_selection(true, usize::MAX),
            (KeyCode::Char('t'), _) => {
                self.mode = if self.mode == Mode::Table {
                    Mode::Tree
                } else {
                    Mode::Table
                };
                self.selected = 0;
                self.table_state = TableState::default();
            }
            (KeyCode::Char('R'), _) => return Action::Rescan,
            (KeyCode::Char('O'), _) => return Action::Organize,
            (_, Mode::Table) => return self.table_key(key.code),
            (_, Mode::Tree) => self.tree_key(key.code),
        }
        Action::None
    }

    fn table_key(&mut self, code: KeyCode) -> Action {
        let before = self.selected_path();
        match code {
            KeyCode::Char('s') => self.sort = self.sort.next(),
            KeyCode::Char('r') => self.is_reversed = !self.is_reversed,
            KeyCode::Char('f') => self.filter = self.filter.next(),
            KeyCode::Char('/') => self.is_searching = true,
            KeyCode::Char('o') => {
                return match self.selected_row() {
                    Some(RowRef::Film(index)) => {
                        Action::Open(self.library.films[index].folder.clone())
                    }
                    Some(RowRef::Unorganized(index)) => {
                        Action::Open(self.library.unorganized[index].path.clone())
                    }
                    None => Action::None,
                };
            }
            KeyCode::Char('n') => {
                return match self.selected_row() {
                    Some(RowRef::Film(index)) if !self.library.films[index].has_nfo => {
                        Action::MakeNfo(self.library.films[index].key())
                    }
                    Some(RowRef::Film(_)) => {
                        self.message = Some("this film already has an .nfo".to_owned());
                        Action::None
                    }
                    Some(RowRef::Unorganized(_)) => {
                        self.message = Some("filmnfo needs an organized film".to_owned());
                        Action::None
                    }
                    None => Action::None,
                };
            }
            KeyCode::Char('c') => {
                return match self.selected_row() {
                    Some(RowRef::Film(index)) if self.subtitle(index).is_missing() => {
                        Action::AskClaude(self.library.films[index].key())
                    }
                    Some(_) => {
                        self.message = Some("no failed subtitle search for this line".to_owned());
                        Action::None
                    }
                    None => Action::None,
                };
            }
            KeyCode::Char('g') => {
                return match self.selected_row() {
                    Some(RowRef::Film(index)) => Action::FetchSubs(self.library.films[index].key()),
                    Some(RowRef::Unorganized(_)) => {
                        self.message = Some("fetch-subs needs an organized film".to_owned());
                        Action::None
                    }
                    None => Action::None,
                };
            }
            _ => {}
        }
        self.reselect(before);
        Action::None
    }

    fn tree_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('s') => self.tree.sort = self.tree.sort.next(),
            KeyCode::Char('d') => self.tree.is_folders_only = !self.tree.is_folders_only,
            KeyCode::Char('+') => self.tree.depth = self.tree.depth.map(|depth| depth + 1),
            KeyCode::Char('-') => {
                self.tree.depth = Some(
                    self.tree
                        .depth
                        .map_or(DEFAULT_TREE_DEPTH, |depth| depth.saturating_sub(1).max(1)),
                );
            }
            KeyCode::Char('*') => self.tree.depth = None,
            _ => {}
        }
        self.clamp_selection();
    }

    /// Total bytes of the films shown.
    pub fn shown_size(&self) -> u64 {
        self.rows()
            .iter()
            .map(|row| match row {
                RowRef::Film(index) => self.library.films[*index].size,
                RowRef::Unorganized(index) => self.library.unorganized[*index].size,
            })
            .sum()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::size_tree::Node;

    fn file(name: &str, size: u64) -> Node {
        Node {
            name: name.to_owned(),
            size,
            modified: SystemTime::UNIX_EPOCH,
            children: None,
        }
    }

    fn folder(name: &str, age: u64, children: Vec<Node>) -> Node {
        let size = children.iter().map(|child| child.size).sum();
        Node {
            name: name.to_owned(),
            size,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 - age),
            children: Some(children),
        }
    }

    /// A small library: Mandy (embedded), Le Doulos (French audio), The Raid
    /// (no nfo, missing subtitles), and an unorganized download.
    pub(crate) fn sample_app() -> App {
        let root = Path::new("C:/Films");
        let tree = folder(
            "C:/Films",
            0,
            vec![
                folder(
                    "Mandy (2018)",
                    5,
                    vec![
                        file("Mandy (2018).mkv", 8_000_000_000),
                        file("Mandy (2018).nfo", 1),
                    ],
                ),
                folder(
                    "Le Doulos (1962)",
                    50,
                    vec![
                        file("Le Doulos (1962).mkv", 4_000_000_000),
                        file("x.nfo", 1),
                    ],
                ),
                folder(
                    "The Raid (2011)",
                    1,
                    vec![file("The Raid (2011).mkv", 6_000_000_000)],
                ),
                folder(
                    "New.Film.2024.1080p",
                    0,
                    vec![file("film.mkv", 2_000_000_000)],
                ),
            ],
        );
        let library = Library::from_tree(root, tree);
        let info = |seconds, audio: &str, subtitles: &[&str]| MediaInfo {
            duration_seconds: Some(seconds),
            width: Some(1_920),
            height: Some(800),
            video_codec: Some("h264".to_owned()),
            audio_languages: vec![audio.to_owned()],
            subtitle_languages: subtitles.iter().map(|tag| (*tag).to_owned()).collect(),
        };
        let media = HashMap::from([
            (
                root.join("Mandy (2018)").join("Mandy (2018).mkv"),
                info(7_270, "eng", &["fre"]),
            ),
            (
                root.join("Le Doulos (1962)").join("Le Doulos (1962).mkv"),
                info(6_480, "fre", &[]),
            ),
            (
                root.join("The Raid (2011)").join("The Raid (2011).mkv"),
                info(6_060, "ind", &[]),
            ),
        ]);
        App::new(library, media, &FetchSubsHistory::default())
    }

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.handle_key(KeyEvent::from(code))
    }

    fn titles(app: &App) -> Vec<String> {
        app.rows()
            .into_iter()
            .map(|row| match row {
                RowRef::Film(index) => app.library.films[index].title.clone(),
                RowRef::Unorganized(index) => app.library.unorganized[index].name.clone(),
            })
            .collect()
    }

    #[test]
    fn sorts_by_title_then_cycles_keys_and_reverses() {
        let mut app = sample_app();
        assert_eq!(
            titles(&app),
            ["Le Doulos", "Mandy", "The Raid", "New.Film.2024.1080p"]
        );
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(app.sort, FilmSort::Year);
        assert_eq!(titles(&app)[0], "Le Doulos");
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(titles(&app)[0], "Mandy", "biggest first");
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(titles(&app)[0], "Le Doulos", "smallest first");
        press(&mut app, KeyCode::Char('r'));
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(titles(&app)[0], "Mandy", "longest first");
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(titles(&app)[0], "The Raid", "most recently changed first");
    }

    #[test]
    fn filters_cycle_and_search_narrows() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(titles(&app), ["The Raid"]);
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(titles(&app), ["The Raid"]);
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(titles(&app), ["The Raid", "New.Film.2024.1080p"]);
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('/'));
        for character in "MAN".chars() {
            press(&mut app, KeyCode::Char(character));
        }
        assert_eq!(
            press(&mut app, KeyCode::Char('q')),
            Action::None,
            "q is typed while searching"
        );
        press(&mut app, KeyCode::Backspace);
        assert_eq!(app.search, "MAN");
        press(&mut app, KeyCode::Enter);
        assert_eq!(titles(&app), ["Mandy"]);
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Esc);
        assert_eq!(titles(&app).len(), 4);
    }

    #[test]
    fn computes_subtitle_states() {
        let app = sample_app();
        let state = |title: &str| {
            let index = app
                .library
                .films
                .iter()
                .position(|film| film.title == title)
                .unwrap();
            app.subtitle(index).to_string()
        };
        assert_eq!(state("Mandy"), "embedded");
        assert_eq!(state("Le Doulos"), "fr audio");
        assert_eq!(state("The Raid"), "missing");
    }

    #[test]
    fn moves_the_selection_within_bounds() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected, 0);
        press(&mut app, KeyCode::End);
        assert_eq!(app.selected, 3);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected, 3);
        press(&mut app, KeyCode::PageUp);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.selected, 1);
        press(&mut app, KeyCode::Home);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn actions_target_the_selected_row() {
        let mut app = sample_app();
        assert_eq!(
            press(&mut app, KeyCode::Char('o')),
            Action::Open(PathBuf::from("C:/Films").join("Le Doulos (1962)"))
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('g')),
            Action::FetchSubs("Le Doulos (1962)".to_owned())
        );
        press(&mut app, KeyCode::End);
        assert_eq!(press(&mut app, KeyCode::Char('g')), Action::None);
        assert!(app.message.is_some());
        assert!(matches!(
            press(&mut app, KeyCode::Char('o')),
            Action::Open(_)
        ));
        assert_eq!(press(&mut app, KeyCode::Char('R')), Action::Rescan);
        assert_eq!(press(&mut app, KeyCode::Char('q')), Action::Quit);
    }

    #[test]
    fn organize_works_from_both_screens() {
        let mut app = sample_app();
        assert_eq!(press(&mut app, KeyCode::Char('O')), Action::Organize);
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(press(&mut app, KeyCode::Char('O')), Action::Organize);
    }

    #[test]
    fn nfo_is_offered_only_for_a_film_without_one() {
        let mut app = sample_app();
        let film = |app: &App, title: &str| {
            app.library
                .films
                .iter()
                .find(|film| film.title == title)
                .unwrap()
                .clone()
        };
        let (with, without) = (film(&app, "Le Doulos"), film(&app, "The Raid"));
        assert!(
            with.has_nfo && !without.has_nfo,
            "the sample has one of each"
        );
        let action = |app: &mut App, title: &str| {
            let position = app
                .rows()
                .iter()
                .position(|row| matches!(row, RowRef::Film(index) if app.library.films[*index].title == title))
                .unwrap();
            app.selected = position;
            press(app, KeyCode::Char('n'))
        };
        assert_eq!(
            action(&mut app, "The Raid"),
            Action::MakeNfo("The Raid (2011)".to_owned())
        );
        assert_eq!(action(&mut app, "Le Doulos"), Action::None);
        assert_eq!(
            app.message.as_deref(),
            Some("this film already has an .nfo")
        );
        app.selected = app.rows().len() - 1;
        assert_eq!(press(&mut app, KeyCode::Char('n')), Action::None);
        assert_eq!(
            app.message.as_deref(),
            Some("filmnfo needs an organized film")
        );
    }

    #[test]
    fn claude_is_offered_only_for_a_failed_subtitle_search() {
        let mut app = sample_app();
        // Le Doulos (French audio) needs nothing.
        assert_eq!(press(&mut app, KeyCode::Char('c')), Action::None);
        assert!(app.message.is_some());
        // The Raid is missing its French subtitles.
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(
            press(&mut app, KeyCode::Char('c')),
            Action::AskClaude("The Raid (2011)".to_owned())
        );
    }

    #[test]
    fn tree_mode_keys_change_the_tree_options() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.mode, Mode::Tree);
        assert_eq!(app.line_count(), 4);
        press(&mut app, KeyCode::Char('+'));
        assert_eq!(app.line_count(), 10);
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(app.line_count(), 4);
        press(&mut app, KeyCode::Char('-'));
        press(&mut app, KeyCode::Char('-'));
        assert_eq!(app.tree.depth, Some(1));
        press(&mut app, KeyCode::Char('*'));
        assert_eq!(app.tree.depth, None);
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(app.tree.sort, SortKey::Name);
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.mode, Mode::Table);
    }

    #[test]
    fn the_selection_follows_its_film_through_sorts_filters_and_searches() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        let selected = |app: &App| titles(app)[app.selected].clone();
        assert_eq!(selected(&app), "The Raid");
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(selected(&app), "The Raid");
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(selected(&app), "The Raid");
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(selected(&app), "The Raid");
        assert_eq!(
            press(&mut app, KeyCode::Char('g')),
            Action::None,
            "typed into the search"
        );
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            press(&mut app, KeyCode::Char('g')),
            Action::FetchSubs("The Raid (2011)".to_owned())
        );
    }

    #[test]
    fn unorganized_entries_and_unknown_lengths_stay_last() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(
            titles(&app).last().map(String::as_str),
            Some("New.Film.2024.1080p")
        );
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(
            titles(&app).last().map(String::as_str),
            Some("New.Film.2024.1080p")
        );
    }

    #[test]
    fn ctrl_c_quits_even_while_searching() {
        let mut app = sample_app();
        press(&mut app, KeyCode::Char('/'));
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(app.handle_key(ctrl_c), Action::Quit);
        assert_eq!(app.search, "");
    }

    #[test]
    fn sums_the_shown_sizes() {
        let mut app = sample_app();
        assert_eq!(app.shown_size(), 20_000_000_002);
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(app.shown_size(), 6_000_000_000);
    }
}
