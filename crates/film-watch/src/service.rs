//! The watching logic, free of threads and real time: paths in, runs out
//! (spec 003 R2–R11). [`crate::watcher`] feeds it filesystem events and
//! clock ticks.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::entry::{is_pending, scan_pending, top_level_name};
use crate::notifier::Notifier;
use crate::probe::LockProbe;
use crate::runner::{Organizer, RunError, RunOutcome};
use crate::tracker::Tracker;

const NOTIFICATION_TITLE: &str = "film-watch";

/// What a run handled and how it ended.
#[derive(Debug)]
pub struct RunReport {
    /// The ready entries the run was started for.
    pub entries: Vec<String>,
    /// The organize-films outcome, or why it could not start.
    pub outcome: Result<RunOutcome, RunError>,
    /// The entries still pending afterwards, parked until a new event (R8).
    pub skipped: Vec<String>,
}

impl RunReport {
    /// Tell whether organize-films ran and succeeded.
    pub fn is_success(&self) -> bool {
        self.outcome.as_ref().is_ok_and(RunOutcome::is_success)
    }
}

/// Watches one library: tracks pending entries, runs the organizer when
/// some are ready, and notifies the user.
#[derive(Debug)]
pub struct Service<P, O, N> {
    library: PathBuf,
    tracker: Tracker,
    probe: P,
    organizer: O,
    notifier: N,
    is_dry_run: bool,
}

impl<P: LockProbe, O: Organizer, N: Notifier> Service<P, O, N> {
    /// Create a service for `library`.
    pub fn new(library: &Path, tracker: Tracker, probe: P, organizer: O, notifier: N) -> Self {
        Self {
            library: library.to_path_buf(),
            tracker,
            probe,
            organizer,
            notifier,
            is_dry_run: false,
        }
    }

    /// Log and notify what would run instead of running it (R9).
    #[must_use]
    pub fn dry_run(mut self) -> Self {
        self.is_dry_run = true;
        self
    }

    /// The organizer, for tests that inspect what it recorded.
    #[cfg(test)]
    pub(crate) const fn organizer(&self) -> &O {
        &self.organizer
    }

    /// Queue the pending entries in the library that are not tracked yet:
    /// at start (R3), and after the watcher lost events. Parked entries
    /// stay parked (R8).
    ///
    /// # Errors
    ///
    /// The I/O error of reading the library folder.
    pub fn scan(&mut self, now: Instant) -> std::io::Result<()> {
        for name in scan_pending(&self.library)? {
            if !self.tracker.is_tracked(&name) {
                tracing::info!(entry = %name, "pending entry found by a scan");
                self.tracker.touch(&name, now);
            }
        }
        Ok(())
    }

    /// Record a filesystem event on `path` (R1, R2).
    pub fn on_path(&mut self, path: &Path, now: Instant) {
        let Some(name) = top_level_name(&self.library, path) else {
            return;
        };
        if !is_pending(&name) {
            return;
        }
        if self.library.join(&name).exists() {
            if !self.tracker.is_tracked(&name) {
                tracing::info!(entry = %name, "new pending entry");
            }
            self.tracker.touch(&name, now);
        } else if self.tracker.is_tracked(&name) {
            tracing::info!(entry = %name, "pending entry gone");
            self.tracker.forget(&name);
        }
    }

    /// Run the organizer if entries are ready; return what happened (R4–R7).
    pub fn tick(&mut self, now: Instant) -> Option<RunReport> {
        let mut ready = Vec::new();
        for name in self.tracker.due(now) {
            let path = self.library.join(&name);
            if !path.exists() {
                tracing::info!(entry = %name, "pending entry gone");
                self.tracker.forget(&name);
            } else if self.probe.is_locked(&path) {
                tracing::info!(entry = %name, "still locked, waiting another quiet period");
                self.tracker.touch(&name, now);
            } else {
                ready.push(name);
            }
        }
        if ready.is_empty() {
            return None;
        }
        Some(self.run(ready))
    }

    /// Run the organizer now for every pending entry that is not locked,
    /// without waiting for a quiet period (R13). `None` if there is none.
    ///
    /// # Errors
    ///
    /// The I/O error of reading the library folder.
    pub fn run_now(&mut self) -> std::io::Result<Option<RunReport>> {
        let ready: Vec<String> = scan_pending(&self.library)?
            .into_iter()
            .filter(|name| !self.probe.is_locked(&self.library.join(name)))
            .collect();
        if ready.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.run(ready)))
    }

    fn run(&mut self, entries: Vec<String>) -> RunReport {
        if self.is_dry_run {
            tracing::info!(entries = ?entries, "dry run: organize-films not started");
            self.notifier.notify(
                NOTIFICATION_TITLE,
                &format!("Would organize: {}", entries.join(", ")),
            );
            for name in &entries {
                self.tracker.park(name, Instant::now());
            }
            let outcome = Ok(RunOutcome {
                status: crate::runner::RunStatus::NotRun,
                duration: std::time::Duration::ZERO,
                output_tail: String::new(),
            });
            return RunReport {
                entries,
                outcome,
                skipped: Vec::new(),
            };
        }
        tracing::info!(entries = ?entries, "starting organize-films");
        let outcome = self.organizer.organize();
        let skipped = self.settle(&entries);
        let report = RunReport {
            entries,
            outcome,
            skipped,
        };
        log_report(&report);
        self.notifier
            .notify(NOTIFICATION_TITLE, &notification_body(&report));
        report
    }

    /// Forget the entries organize-films moved away; park those it left (R8).
    fn settle(&mut self, entries: &[String]) -> Vec<String> {
        let mut skipped = Vec::new();
        for name in entries {
            if self.library.join(name).exists() {
                self.tracker.park(name, Instant::now());
                skipped.push(name.clone());
            } else {
                self.tracker.forget(name);
            }
        }
        skipped
    }
}

fn log_report(report: &RunReport) {
    match &report.outcome {
        Ok(outcome) => tracing::info!(
            entries = ?report.entries,
            skipped = ?report.skipped,
            status = %outcome.status,
            duration_ms = u64::try_from(outcome.duration.as_millis()).unwrap_or(u64::MAX),
            output_tail = %outcome.output_tail,
            "organize-films finished"
        ),
        Err(error) => {
            tracing::error!(entries = ?report.entries, %error, "organize-films could not start");
        }
    }
}

/// Build the notification text of a run (R10).
pub fn notification_body(report: &RunReport) -> String {
    let organized: Vec<&str> = report
        .entries
        .iter()
        .filter(|name| !report.skipped.contains(name))
        .map(String::as_str)
        .collect();
    let mut body = match &report.outcome {
        Err(error) => format!("organize-films could not start: {error}"),
        Ok(outcome) if !outcome.is_success() => format!(
            "organize-films failed ({}); see %LOCALAPPDATA%\\film-watch\\logs",
            outcome.status
        ),
        Ok(_) if organized.is_empty() => "Nothing organized".to_owned(),
        Ok(_) => format!("Organized: {}", organized.join(", ")),
    };
    if !report.skipped.is_empty() {
        body.push_str("\nLeft as is: ");
        body.push_str(&report.skipped.join(", "));
    }
    body
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::fs;
    use std::time::Duration;

    use super::*;
    use crate::runner::RunStatus;

    const QUIET: Duration = Duration::from_secs(120);

    /// Locks the entries named in it.
    #[derive(Default)]
    struct FakeProbe(RefCell<BTreeSet<String>>);

    impl LockProbe for FakeProbe {
        fn is_locked(&self, path: &Path) -> bool {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            self.0.borrow().contains(&name)
        }
    }

    /// Renames the given entries into organized folders, then exits with `code`.
    struct FakeOrganizer {
        library: PathBuf,
        organizes: Vec<(&'static str, &'static str)>,
        code: i32,
        runs: Cell<usize>,
    }

    impl Organizer for FakeOrganizer {
        fn organize(&self) -> Result<RunOutcome, RunError> {
            self.runs.set(self.runs.get() + 1);
            for (from, to) in &self.organizes {
                fs::rename(self.library.join(from), self.library.join(to)).unwrap();
            }
            Ok(RunOutcome {
                status: if self.code == 0 {
                    RunStatus::Success
                } else {
                    RunStatus::Failed(self.code)
                },
                duration: Duration::ZERO,
                output_tail: "done".into(),
            })
        }
    }

    #[derive(Default)]
    struct FakeNotifier(RefCell<Vec<String>>);

    impl Notifier for FakeNotifier {
        fn notify(&self, _title: &str, body: &str) {
            self.0.borrow_mut().push(body.to_owned());
        }
    }

    struct Fixture {
        library: tempfile::TempDir,
        start: Instant,
    }

    impl Fixture {
        fn new(entries: &[&str]) -> Self {
            let library = tempfile::tempdir().unwrap();
            for name in entries {
                fs::create_dir(library.path().join(name)).unwrap();
            }
            Self {
                library,
                start: Instant::now(),
            }
        }

        fn at(&self, seconds: u64) -> Instant {
            self.start + Duration::from_secs(seconds)
        }

        fn service(
            &self,
            organizes: Vec<(&'static str, &'static str)>,
            code: i32,
        ) -> Service<FakeProbe, FakeOrganizer, FakeNotifier> {
            let fake = FakeOrganizer {
                library: self.library.path().to_path_buf(),
                organizes,
                code,
                runs: Cell::new(0),
            };
            Service::new(
                self.library.path(),
                Tracker::new(QUIET),
                FakeProbe::default(),
                fake,
                FakeNotifier::default(),
            )
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.library.path().join(relative)
        }
    }

    const DOWNLOAD: &str = "New.Film.2024.1080p";

    #[test]
    fn runs_once_after_the_quiet_period() {
        let fixture = Fixture::new(&[DOWNLOAD, "Old Film (1999)"]);
        let mut service = fixture.service(vec![(DOWNLOAD, "New Film (2024)")], 0);
        service.on_path(&fixture.path(DOWNLOAD).join("a.mkv"), fixture.at(0));
        service.on_path(&fixture.path("Old Film (1999)").join("Subs"), fixture.at(0));
        assert!(service.tick(fixture.at(119)).is_none());
        let report = service.tick(fixture.at(120)).unwrap();
        assert_eq!(report.entries, [DOWNLOAD]);
        assert!(report.is_success());
        assert!(service.tick(fixture.at(1_000)).is_none());
        assert_eq!(service.organizer().runs.get(), 1);
        assert_eq!(
            *service.notifier.0.borrow(),
            ["Organized: New.Film.2024.1080p"]
        );
    }

    #[test]
    fn waits_while_a_file_is_locked() {
        let fixture = Fixture::new(&[DOWNLOAD]);
        let mut service = fixture.service(vec![(DOWNLOAD, "New Film (2024)")], 0);
        service.probe.0.borrow_mut().insert(DOWNLOAD.to_owned());
        service.on_path(&fixture.path(DOWNLOAD), fixture.at(0));
        assert!(service.tick(fixture.at(120)).is_none());
        service.probe.0.borrow_mut().clear();
        assert!(service.tick(fixture.at(200)).is_none());
        assert!(service.tick(fixture.at(240)).is_some());
    }

    #[test]
    fn parks_an_entry_organize_films_left_alone() {
        let fixture = Fixture::new(&["No year here"]);
        let mut service = fixture.service(Vec::new(), 0);
        service.on_path(&fixture.path("No year here"), fixture.at(0));
        let report = service.tick(fixture.at(120)).unwrap();
        assert_eq!(report.skipped, ["No year here"]);
        assert!(service.tick(fixture.at(10_000)).is_none());
        service.on_path(
            &fixture.path("No year here").join("renamed.mkv"),
            fixture.at(10_000),
        );
        assert!(service.tick(fixture.at(10_120)).is_some());
        assert_eq!(
            service.notifier.0.borrow()[0],
            "Nothing organized\nLeft as is: No year here"
        );
    }

    #[test]
    fn forgets_a_deleted_download() {
        let fixture = Fixture::new(&[DOWNLOAD]);
        let mut service = fixture.service(Vec::new(), 0);
        service.on_path(&fixture.path(DOWNLOAD), fixture.at(0));
        fs::remove_dir(fixture.path(DOWNLOAD)).unwrap();
        service.on_path(&fixture.path(DOWNLOAD), fixture.at(1));
        assert!(service.tick(fixture.at(500)).is_none());
        assert_eq!(service.organizer().runs.get(), 0);
    }

    #[test]
    fn queues_entries_present_at_start() {
        let fixture = Fixture::new(&[DOWNLOAD, "Done (2001)"]);
        let mut service = fixture.service(vec![(DOWNLOAD, "New Film (2024)")], 0);
        service.scan(fixture.at(0)).unwrap();
        assert_eq!(service.tick(fixture.at(120)).unwrap().entries, [DOWNLOAD]);
    }

    #[test]
    fn reports_a_failed_run() {
        let fixture = Fixture::new(&[DOWNLOAD]);
        let mut service = fixture.service(vec![(DOWNLOAD, "New Film (2024)")], 1);
        service.on_path(&fixture.path(DOWNLOAD), fixture.at(0));
        let report = service.tick(fixture.at(120)).unwrap();
        assert!(!report.is_success());
        assert!(service.notifier.0.borrow()[0].starts_with("organize-films failed (exit 1)"));
    }

    #[test]
    fn a_dry_run_runs_nothing() {
        let fixture = Fixture::new(&[DOWNLOAD]);
        let mut service = fixture
            .service(vec![(DOWNLOAD, "New Film (2024)")], 0)
            .dry_run();
        service.on_path(&fixture.path(DOWNLOAD), fixture.at(0));
        assert!(service.tick(fixture.at(120)).is_some());
        assert_eq!(service.organizer().runs.get(), 0);
        assert_eq!(
            *service.notifier.0.borrow(),
            ["Would organize: New.Film.2024.1080p"]
        );
        assert!(service.tick(fixture.at(1_000)).is_none());
    }

    #[test]
    fn run_now_skips_locked_entries_and_needs_no_wait() {
        let fixture = Fixture::new(&[DOWNLOAD, "Other.2001"]);
        let mut service = fixture.service(vec![(DOWNLOAD, "New Film (2024)")], 0);
        service.probe.0.borrow_mut().insert("Other.2001".to_owned());
        assert_eq!(service.run_now().unwrap().unwrap().entries, [DOWNLOAD]);
        service.probe.0.borrow_mut().clear();
        fs::remove_dir(fixture.path("Other.2001")).unwrap();
        assert!(service.run_now().unwrap().is_none());
    }

    #[test]
    fn describes_a_start_failure() {
        let report = RunReport {
            entries: vec!["A".into()],
            outcome: Err(RunError::EmptyCommand),
            skipped: Vec::new(),
        };
        assert_eq!(
            notification_body(&report),
            "organize-films could not start: the organize command is empty"
        );
        assert!(!report.is_success());
    }
}
