//! The command line (spec 005 R5, R7).

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::plan::{Chooser, NeverChoose, Options, Report, run_all};
use crate::scan::{FilmFolder, scan};
use crate::tmdb::{Candidate, Credentials, DEFAULT_BASE_URL, Tmdb};

const KEY_ENV_VAR: &str = "TMDB_API_KEY";
const LIBRARY_ENV_VAR: &str = "ORGANIZE_FILMS_LIBRARY";
/// Points the client at another server: used by the tests.
const URL_ENV_VAR: &str = "FILMNFO_TMDB_URL";
const PLOT_PREVIEW_CHARS: usize = 90;
const MISSING_KEY_HELP: &str = "TMDB_API_KEY is not set. Create a free account on themoviedb.org, \
    copy the API key from Settings > API, then run: \
    [Environment]::SetEnvironmentVariable('TMDB_API_KEY', '<key>', 'User') and open a new terminal.";

/// Write Kodi .nfo files for a film library from TMDB.
#[derive(Debug, Parser)]
#[command(
    version,
    after_help = "Examples:\n  filmnfo --dry-run                      preview the whole library\n  filmnfo --film \"Drive (2011)\"          one film\n  filmnfo --yes                          write the unambiguous ones without asking\n  filmnfo --film \"Hard Boiled (1992)\" --tmdb 11782   settle an ambiguous film by its TMDB id"
)]
struct Cli {
    /// The library folder (default: `$ORGANIZE_FILMS_LIBRARY`, else the current folder).
    library: Option<PathBuf>,
    /// Only this film, as `Title (Year)`.
    #[arg(long)]
    film: Option<String>,
    /// Use this TMDB id for the film instead of searching (needs `--film`).
    #[arg(long, requires = "film")]
    tmdb: Option<u64>,
    /// Look the films up and show what would be written, write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Write without asking; ambiguous films are skipped, never guessed.
    #[arg(long)]
    yes: bool,
    /// Preferred metadata language.
    #[arg(long, default_value = "fr-FR")]
    language: String,
}

/// Exit codes of spec R7.
enum Outcome {
    Success,
    Incomplete,
    Usage,
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Success => Self::from(0),
            Outcome::Incomplete => Self::from(1),
            Outcome::Usage => Self::from(2),
        }
    }
}

/// Turn the user's answer to a numbered list into an index.
fn parse_choice(line: &str, count: usize) -> Option<usize> {
    let number: usize = line.trim().parse().ok()?;
    (1..=count).contains(&number).then(|| number - 1)
}

fn is_yes(line: &str) -> bool {
    matches!(
        line.trim().to_lowercase().as_str(),
        "y" | "yes" | "o" | "oui"
    )
}

fn read_line() -> Option<String> {
    let mut line = String::new();
    io::stdin()
        .lock()
        .read_line(&mut line)
        .ok()
        .filter(|read| *read > 0)?;
    Some(line)
}

/// Asks on the terminal.
struct TerminalChooser;

impl Chooser for TerminalChooser {
    fn choose(&mut self, film: &FilmFolder, candidates: &[Candidate]) -> Option<usize> {
        if !io::stdin().is_terminal() {
            return None;
        }
        let mut out = io::stdout().lock();
        writeln!(out, "Which film is {}?", film.key()).ok()?;
        for (index, candidate) in candidates.iter().enumerate() {
            let year = candidate
                .year
                .map_or_else(|| "?".to_owned(), |year| year.to_string());
            let plot: String = candidate
                .overview
                .chars()
                .take(PLOT_PREVIEW_CHARS)
                .collect();
            writeln!(
                out,
                "  {}) {} ({year}) tmdb {} {plot}",
                index + 1,
                candidate.title,
                candidate.id
            )
            .ok()?;
        }
        write!(out, "Number, or Enter to skip: ").ok()?;
        out.flush().ok()?;
        drop(out);
        parse_choice(&read_line()?, candidates.len())
    }
}

fn confirm(count: usize) -> bool {
    if !io::stdin().is_terminal() {
        let _ = writeln!(
            io::stdout(),
            "not a terminal: use --yes to write {count} file(s)"
        );
        return false;
    }
    let _ = write!(io::stdout(), "Write {count} file(s)? [y/N] ");
    let _ = io::stdout().flush();
    read_line().is_some_and(|answer| is_yes(&answer))
}

fn library_root(argument: Option<&Path>) -> Result<PathBuf> {
    let root = match argument {
        Some(path) => path.to_path_buf(),
        None => std::env::var_os(LIBRARY_ENV_VAR).map_or_else(|| PathBuf::from("."), PathBuf::from),
    };
    if !root.is_dir() {
        bail!("the library {} is not a folder", root.display());
    }
    Ok(root)
}

fn select_films(root: &Path, wanted: Option<&str>) -> Result<Vec<FilmFolder>> {
    let mut films = scan(root).with_context(|| format!("cannot read {}", root.display()))?;
    if let Some(wanted) = wanted {
        films.retain(|film| film.key().eq_ignore_ascii_case(wanted.trim()));
        if films.is_empty() {
            bail!("no film folder named {wanted:?} in {}", root.display());
        }
    }
    Ok(films)
}

fn execute(cli: &Cli) -> Result<Report> {
    let credentials = std::env::var(KEY_ENV_VAR)
        .ok()
        .and_then(|value| Credentials::parse(&value))
        .context(MISSING_KEY_HELP)?;
    let root = library_root(cli.library.as_deref())?;
    let films = select_films(&root, cli.film.as_deref())?;
    let base_url = std::env::var(URL_ENV_VAR).unwrap_or_else(|_| DEFAULT_BASE_URL.to_owned());
    let database = Tmdb::new(&base_url, credentials);
    let options = Options {
        is_dry_run: cli.dry_run,
        assume_yes: cli.yes,
        language: cli.language.clone(),
        tmdb_id: cli.tmdb,
    };
    let mut terminal_chooser = TerminalChooser;
    let mut no_chooser = NeverChoose;
    let chooser: &mut dyn Chooser = if cli.yes {
        &mut no_chooser
    } else {
        &mut terminal_chooser
    };
    Ok(run_all(
        &database,
        &films,
        &options,
        chooser,
        &mut confirm,
        &mut io::stdout().lock(),
    )?)
}

/// Run `filmnfo` with the process arguments; return its exit code.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok(report) if report.is_clean() => Outcome::Success.into(),
        Ok(_) => Outcome::Incomplete.into(),
        Err(error) => {
            let _ = writeln!(io::stderr(), "error: {error:#}");
            Outcome::Usage.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_numbered_choice() {
        assert_eq!(parse_choice("2\n", 3), Some(1));
        assert_eq!(parse_choice(" 1 ", 3), Some(0));
        assert_eq!(parse_choice("4", 3), None);
        assert_eq!(parse_choice("0", 3), None);
        assert_eq!(parse_choice("", 3), None);
        assert_eq!(parse_choice("x", 3), None);
    }

    #[test]
    fn accepts_english_and_french_yes() {
        for yes in ["y", "YES", " o ", "oui"] {
            assert!(is_yes(yes), "{yes}");
        }
        for no in ["", "n", "no", "non"] {
            assert!(!is_yes(no), "{no}");
        }
    }

    #[test]
    fn selects_one_film_case_insensitively_and_rejects_an_unknown_one() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("Drive (2011)")).unwrap();
        std::fs::create_dir_all(root.path().join("Mandy (2018)")).unwrap();
        assert_eq!(
            select_films(root.path(), Some("drive (2011)"))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(select_films(root.path(), None).unwrap().len(), 2);
        assert!(select_films(root.path(), Some("Nope (1999)")).is_err());
    }

    #[test]
    fn a_missing_library_is_an_error() {
        assert!(library_root(Some(Path::new("definitely/not/here"))).is_err());
    }
}
