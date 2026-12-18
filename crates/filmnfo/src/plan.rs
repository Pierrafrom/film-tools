//! Plan, preview and write the `.nfo` files of a set of films (spec 005
//! R2, R4, R6, R8, D6).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::matching::{Match, choose, details_with_fallback};
use crate::nfo::MovieDetails;
use crate::scan::FilmFolder;
use crate::tmdb::{Candidate, MovieDatabase, TmdbError};

/// What the user asked for.
#[derive(Debug, Clone)]
pub struct Options {
    /// Preview only: write nothing.
    pub is_dry_run: bool,
    /// Write without asking (ambiguous matches are still skipped).
    pub assume_yes: bool,
    /// Preferred metadata language, e.g. `fr-FR`.
    pub language: String,
    /// Use this TMDB id for the (single) film instead of searching.
    pub tmdb_id: Option<u64>,
}

/// Resolves an ambiguous match, usually by asking the user.
pub trait Chooser {
    /// The index of the right candidate, or `None` to skip the film.
    fn choose(&mut self, film: &FilmFolder, candidates: &[Candidate]) -> Option<usize>;
}

/// A chooser that never picks: used with `--yes` and without a terminal.
#[derive(Debug, Default, Clone, Copy)]
pub struct NeverChoose;

impl Chooser for NeverChoose {
    fn choose(&mut self, _film: &FilmFolder, _candidates: &[Candidate]) -> Option<usize> {
        None
    }
}

/// One file to write.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The film it belongs to.
    pub film: FilmFolder,
    /// Where it goes.
    pub path: PathBuf,
    /// What it says.
    pub details: MovieDetails,
}

/// The counters of a run (spec R6, R7).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Files written.
    pub written: usize,
    /// Films that already had an `.nfo`.
    pub already: usize,
    /// Films skipped: ambiguous, unmatched, no single video, declined.
    pub skipped: usize,
    /// Films that failed (network, I/O).
    pub failed: usize,
}

impl Report {
    /// Whether every film was written or already fine (exit code 0).
    pub fn is_clean(&self) -> bool {
        self.skipped == 0 && self.failed == 0
    }
}

enum Step {
    Plan(Box<Plan>),
    Already,
    Skip(&'static str),
}

/// The TMDB id to use, or the reason the film is skipped.
fn pick_id(
    database: &dyn MovieDatabase,
    film: &FilmFolder,
    options: &Options,
    chooser: &mut dyn Chooser,
) -> Result<Result<u64, &'static str>, TmdbError> {
    if let Some(id) = options.tmdb_id {
        return Ok(Ok(id));
    }
    let found = database.search(&film.title, film.year, &options.language)?;
    Ok(match choose(&film.title, film.year, found) {
        Match::Exact(candidate) => Ok(candidate.id),
        Match::NotFound => Err("no match on TMDB"),
        Match::Ambiguous(candidates) => match chooser.choose(film, &candidates) {
            Some(index) if index < candidates.len() => Ok(candidates[index].id),
            _ if options.assume_yes => Err("ambiguous: several films fit, --yes never guesses"),
            _ => Err("ambiguous: several films fit, none chosen"),
        },
    })
}

fn plan_one(
    database: &dyn MovieDatabase,
    film: &FilmFolder,
    options: &Options,
    chooser: &mut dyn Chooser,
) -> Result<Step, TmdbError> {
    if film.has_nfo {
        return Ok(Step::Already);
    }
    let Some(path) = film.nfo_path() else {
        return Ok(Step::Skip("no single video in the folder"));
    };
    let id = match pick_id(database, film, options, chooser)? {
        Ok(id) => id,
        Err(reason) => return Ok(Step::Skip(reason)),
    };
    let details = details_with_fallback(database, id, &options.language)?;
    Ok(Step::Plan(Box::new(Plan {
        film: film.clone(),
        path,
        details,
    })))
}

/// Look every film up and return what would be written, printing one line
/// per film.
///
/// # Errors
///
/// An I/O error writing to `out`.
pub fn plan_all(
    database: &dyn MovieDatabase,
    films: &[FilmFolder],
    options: &Options,
    chooser: &mut dyn Chooser,
    out: &mut dyn Write,
) -> io::Result<(Vec<Plan>, Report)> {
    let mut plans = Vec::new();
    let mut report = Report::default();
    for film in films {
        match plan_one(database, film, options, chooser) {
            Ok(Step::Plan(plan)) => {
                let date = plan.details.premiered.as_deref().unwrap_or("no date");
                writeln!(
                    out,
                    "write  {}  <- TMDB {} \"{}\" ({date})",
                    plan.path.display(),
                    plan.details.tmdb_id,
                    plan.details.title
                )?;
                plans.push(*plan);
            }
            Ok(Step::Already) => {
                report.already += 1;
                writeln!(out, "skip   {}: has nfo", film.key())?;
            }
            Ok(Step::Skip(reason)) => {
                report.skipped += 1;
                writeln!(out, "skip   {}: {reason}", film.key())?;
            }
            Err(error @ TmdbError::InvalidKey) => {
                writeln!(out, "error  {}: {error}", film.key())?;
                // The same key fails for every film: stop instead of repeating it.
                report.failed += 1;
                break;
            }
            Err(error) => {
                report.failed += 1;
                writeln!(out, "error  {}: {error}", film.key())?;
            }
        }
    }
    Ok((plans, report))
}

/// Create `path` (failing if it exists) and fill it. A file this call
/// created but could not finish is removed, so a half-written `.nfo` never
/// makes later runs skip the film as "has nfo".
fn create_then_write(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut created = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = fill(&mut created);
    if result.is_err() {
        drop(created);
        let _ = fs::remove_file(path);
    }
    result
}

/// Write the planned files, never over an existing one (R4).
///
/// # Errors
///
/// An I/O error writing to `out`.
pub fn write_all(plans: &[Plan], report: &mut Report, out: &mut dyn Write) -> io::Result<()> {
    for plan in plans {
        let result = create_then_write(&plan.path, |file| {
            file.write_all(plan.details.to_nfo().as_bytes())
        });
        match result {
            Ok(()) => {
                report.written += 1;
                writeln!(out, "wrote  {}", plan.path.display())?;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                report.skipped += 1;
                writeln!(out, "skip   {}: appeared meanwhile", plan.film.key())?;
            }
            Err(error) => {
                report.failed += 1;
                writeln!(out, "error  {}: {error}", plan.film.key())?;
            }
        }
    }
    Ok(())
}

/// The whole run: plan, preview, confirm, write, summarize.
///
/// `confirm` receives the number of files and answers whether to write.
///
/// # Errors
///
/// An I/O error writing to `out`.
pub fn run_all(
    database: &dyn MovieDatabase,
    films: &[FilmFolder],
    options: &Options,
    chooser: &mut dyn Chooser,
    confirm: &mut dyn FnMut(usize) -> bool,
    out: &mut dyn Write,
) -> io::Result<Report> {
    let (plans, mut report) = plan_all(database, films, options, chooser, out)?;
    if plans.is_empty() {
        // nothing to write
    } else if options.is_dry_run {
        writeln!(
            out,
            "dry run: {} file(s) would be written, nothing was",
            plans.len()
        )?;
    } else if options.assume_yes || confirm(plans.len()) {
        write_all(&plans, &mut report, out)?;
    } else {
        report.skipped += plans.len();
        writeln!(out, "nothing written")?;
    }
    writeln!(
        out,
        "{} written, {} already had an nfo, {} skipped, {} failed",
        report.written, report.already, report.skipped, report.failed
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::scan::scan;

    struct FakeDatabase;

    impl MovieDatabase for FakeDatabase {
        fn search(
            &self,
            title: &str,
            _year: u16,
            _language: &str,
        ) -> Result<Vec<Candidate>, TmdbError> {
            let candidate = |id: u64, year: u16| Candidate {
                id,
                title: title.to_owned(),
                original_title: None,
                year: Some(year),
                overview: String::new(),
            };
            Ok(match title {
                "Drive" => vec![candidate(1, 2011)],
                "Twin" => vec![candidate(2, 2000), candidate(3, 2000)],
                "Broken" => return Err(TmdbError::Status(500)),
                _ => vec![],
            })
        }

        fn details(&self, id: u64, _language: &str) -> Result<MovieDetails, TmdbError> {
            Ok(MovieDetails {
                tmdb_id: id,
                title: format!("Film {id}"),
                plot: Some("p".to_owned()),
                tagline: Some("t".to_owned()),
                ..MovieDetails::default()
            })
        }
    }

    struct Pick(Option<usize>);

    impl Chooser for Pick {
        fn choose(&mut self, _film: &FilmFolder, _candidates: &[Candidate]) -> Option<usize> {
            self.0
        }
    }

    fn library() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for (folder, video, nfo) in [
            ("Drive (2011)", "Drive (2011).mkv", false),
            ("Twin (2000)", "Twin (2000).mkv", false),
            ("Nowhere (1999)", "Nowhere (1999).mkv", false),
            ("Broken (2005)", "Broken (2005).mkv", false),
            ("Done (2001)", "Done (2001).mkv", true),
        ] {
            let dir = root.path().join(folder);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(video), b"v").unwrap();
            if nfo {
                fs::write(dir.join("Done (2001).nfo"), b"scene").unwrap();
            }
        }
        root
    }

    fn options(is_dry_run: bool, assume_yes: bool) -> Options {
        Options {
            is_dry_run,
            assume_yes,
            language: "fr-FR".to_owned(),
            tmdb_id: None,
        }
    }

    fn run(
        root: &Path,
        options: &Options,
        chooser: &mut dyn Chooser,
        answer: bool,
    ) -> (Report, String) {
        let films = scan(root).unwrap();
        let mut out = Vec::new();
        let report = run_all(
            &FakeDatabase,
            &films,
            options,
            chooser,
            &mut |_| answer,
            &mut out,
        )
        .unwrap();
        (report, String::from_utf8(out).unwrap())
    }

    #[test]
    fn writes_exact_matches_and_skips_the_rest_with_yes() {
        let root = library();
        let (report, text) = run(root.path(), &options(false, true), &mut NeverChoose, false);
        assert_eq!(
            report,
            Report {
                written: 1,
                already: 1,
                skipped: 2,
                failed: 1
            }
        );
        assert!(!report.is_clean());
        assert!(
            text.contains("skip   Twin (2000): ambiguous: several films fit, --yes never guesses"),
            "{text}"
        );
        assert!(
            text.contains("skip   Nowhere (1999): no match on TMDB"),
            "{text}"
        );
        assert!(
            text.contains("error  Broken (2005): TMDB answered HTTP 500"),
            "{text}"
        );
        assert!(text.contains("skip   Done (2001): has nfo"), "{text}");
        let written =
            fs::read_to_string(root.path().join("Drive (2011)/Drive (2011).nfo")).unwrap();
        assert!(written.contains("<uniqueid type=\"tmdb\" default=\"true\">1</uniqueid>"));
        assert_eq!(
            fs::read(root.path().join("Done (2001)/Done (2001).nfo")).unwrap(),
            b"scene"
        );
    }

    #[test]
    fn the_user_can_resolve_an_ambiguous_film() {
        let root = library();
        let (report, _) = run(
            root.path(),
            &options(false, false),
            &mut Pick(Some(1)),
            true,
        );
        assert_eq!(report.written, 2);
        let twin = fs::read_to_string(root.path().join("Twin (2000)/Twin (2000).nfo")).unwrap();
        assert!(
            twin.contains(">3</uniqueid>"),
            "the second candidate was chosen"
        );
    }

    #[test]
    fn a_given_tmdb_id_settles_an_ambiguous_film_without_searching() {
        let root = library();
        let films: Vec<FilmFolder> = scan(root.path())
            .unwrap()
            .into_iter()
            .filter(|film| film.title == "Twin")
            .collect();
        let chosen = Options {
            tmdb_id: Some(3),
            ..options(false, true)
        };
        let mut out = Vec::new();
        let report = run_all(
            &FakeDatabase,
            &films,
            &chosen,
            &mut NeverChoose,
            &mut |_| true,
            &mut out,
        )
        .unwrap();
        assert_eq!(report.written, 1);
        let twin = fs::read_to_string(root.path().join("Twin (2000)/Twin (2000).nfo")).unwrap();
        assert!(twin.contains("default=\"true\">3</uniqueid>"), "{twin}");
    }

    #[test]
    fn a_choice_out_of_range_skips_the_film() {
        let root = library();
        let (report, _) = run(root.path(), &options(false, true), &mut Pick(Some(9)), true);
        assert_eq!(report.written, 1);
    }

    #[test]
    fn a_failed_write_leaves_no_truncated_file_and_an_existing_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.nfo");
        let failed = create_then_write(&path, |_| Err(io::Error::other("disk full")));
        assert!(failed.is_err());
        assert!(!path.exists(), "the half-written file is removed");
        fs::write(&path, b"mine").unwrap();
        let refused = create_then_write(&path, |_| Ok(())).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(&path).unwrap(),
            b"mine",
            "a file we did not create is never removed"
        );
    }

    #[test]
    fn a_dry_run_previews_without_writing() {
        let root = library();
        let (report, text) = run(root.path(), &options(true, true), &mut NeverChoose, true);
        assert_eq!(report.written, 0);
        assert!(text.contains("write  "), "{text}");
        assert!(
            text.contains("dry run: 1 file(s) would be written, nothing was"),
            "{text}"
        );
        assert!(!root.path().join("Drive (2011)/Drive (2011).nfo").exists());
    }

    #[test]
    fn declining_the_confirmation_writes_nothing_and_counts_the_files_skipped() {
        let root = library();
        let (report, text) = run(root.path(), &options(false, false), &mut NeverChoose, false);
        assert_eq!((report.written, report.skipped), (0, 3));
        assert!(text.contains("nothing written"), "{text}");
        assert!(!root.path().join("Drive (2011)/Drive (2011).nfo").exists());
    }

    #[test]
    fn never_overwrites_a_file_that_appeared_after_the_preview() {
        let root = library();
        let films = scan(root.path()).unwrap();
        let mut out = Vec::new();
        let (plans, mut report) = plan_all(
            &FakeDatabase,
            &films,
            &options(false, true),
            &mut NeverChoose,
            &mut out,
        )
        .unwrap();
        fs::write(&plans[0].path, b"mine").unwrap();
        write_all(&plans, &mut report, &mut out).unwrap();
        assert_eq!(fs::read(&plans[0].path).unwrap(), b"mine");
        assert_eq!(report.written, 0);
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("appeared meanwhile")
        );
    }
}
