//! The event loop: filesystem events and clock ticks into a [`Service`]
//! (spec 003 R1, N1).

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use thiserror::Error;

use crate::notifier::Notifier;
use crate::probe::LockProbe;
use crate::runner::Organizer;
use crate::service::{RunReport, Service};

/// Why watching stopped.
#[derive(Debug, Error)]
pub enum WatchError {
    /// The filesystem watcher could not start.
    #[error("cannot watch the library: {0}")]
    Notify(#[from] notify::Error),
    /// The library folder could not be read.
    #[error("cannot read the library: {0}")]
    Io(#[from] std::io::Error),
    /// The library folder disappeared (drive unplugged, folder renamed).
    #[error("the library folder is gone")]
    LibraryGone,
}

/// Watch `library` until it disappears or `on_report` breaks, waking at
/// least every `tick` to check the quiet periods.
///
/// Reading a file (a player) is no change: only creations, modifications
/// and removals restart a quiet period.
///
/// # Errors
///
/// [`WatchError`] when the watcher cannot start or the library is gone.
pub fn watch<P, O, N>(
    service: &mut Service<P, O, N>,
    library: &Path,
    tick: Duration,
    mut on_report: impl FnMut(&RunReport) -> ControlFlow<()>,
) -> Result<(), WatchError>
where
    P: LockProbe,
    O: Organizer,
    N: Notifier,
{
    let (sender, events) = mpsc::channel();
    let config = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut watcher = RecommendedWatcher::new(sender, config)?;
    watcher.watch(library, RecursiveMode::Recursive)?;
    tracing::info!(library = %library.display(), "watching");
    service.scan(Instant::now())?;
    loop {
        match events.recv_timeout(tick) {
            Ok(event) => handle(service, event),
            Err(RecvTimeoutError::Timeout) => {
                if !library.is_dir() {
                    return Err(WatchError::LibraryGone);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err(WatchError::LibraryGone),
        }
        if let Some(report) = service.tick(Instant::now())
            && on_report(&report).is_break()
        {
            return Ok(());
        }
    }
}

/// Feed one watcher message to the service; rescan when events were lost.
fn handle<P, O, N>(service: &mut Service<P, O, N>, event: notify::Result<Event>)
where
    P: LockProbe,
    O: Organizer,
    N: Notifier,
{
    let now = Instant::now();
    match event {
        Ok(event) if event.need_rescan() => rescan(service, now),
        Ok(event) => {
            for path in &event.paths {
                service.on_path(path, now);
            }
        }
        Err(error) => {
            tracing::warn!(%error, "watch error, rescanning the library");
            rescan(service, now);
        }
    }
}

fn rescan<P, O, N>(service: &mut Service<P, O, N>, now: Instant)
where
    P: LockProbe,
    O: Organizer,
    N: Notifier,
{
    if let Err(error) = service.scan(now) {
        tracing::warn!(%error, "rescan failed");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use std::thread;

    use super::*;
    use crate::runner::{RunError, RunOutcome};
    use crate::tracker::Tracker;

    const QUIET: Duration = Duration::from_millis(400);
    const TICK: Duration = Duration::from_millis(50);

    struct Unlocked;

    impl LockProbe for Unlocked {
        fn is_locked(&self, _path: &Path) -> bool {
            false
        }
    }

    struct Recorder(RefCell<Vec<Instant>>);

    impl Organizer for Recorder {
        fn organize(&self) -> Result<RunOutcome, RunError> {
            self.0.borrow_mut().push(Instant::now());
            Ok(RunOutcome {
                status: crate::runner::RunStatus::Success,
                duration: Duration::ZERO,
                output_tail: String::new(),
            })
        }
    }

    struct Silent;

    impl Notifier for Silent {
        fn notify(&self, _title: &str, _body: &str) {}
    }

    #[test]
    fn a_new_download_runs_the_organizer_after_it_stops_changing() {
        let library = tempfile::tempdir().unwrap();
        fs::create_dir(library.path().join("Organized (2001)")).unwrap();
        let mut service = Service::new(
            library.path(),
            Tracker::new(QUIET),
            Unlocked,
            Recorder(RefCell::new(Vec::new())),
            Silent,
        );
        let download = library.path().join("New.Film.2024.1080p");
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            fs::create_dir(&download).unwrap();
            let mut last_write = Instant::now();
            for chunk in 0..3 {
                thread::sleep(Duration::from_millis(150));
                fs::write(download.join("film.mkv"), vec![0_u8; 1_000 * (chunk + 1)]).unwrap();
                last_write = Instant::now();
            }
            last_write
        });
        let started = Instant::now();
        let mut entries = Vec::new();
        watch(&mut service, library.path(), TICK, |report| {
            entries.clone_from(&report.entries);
            ControlFlow::Break(())
        })
        .unwrap();
        let last_write = writer.join().unwrap();
        assert_eq!(entries, ["New.Film.2024.1080p"]);
        let run_at = service_run_time(&service);
        assert!(
            run_at >= last_write + QUIET,
            "ran before the quiet period ended"
        );
        assert!(run_at < started + Duration::from_secs(10));
    }

    fn service_run_time(service: &Service<Unlocked, Recorder, Silent>) -> Instant {
        service.organizer().0.borrow()[0]
    }

    /// Writes into the entry it was run for, as organize-films cleaning junk
    /// out of a folder it then skips.
    struct Toucher(PathBuf, RefCell<usize>);

    impl Organizer for Toucher {
        fn organize(&self) -> Result<RunOutcome, RunError> {
            *self.1.borrow_mut() += 1;
            fs::write(self.0.join("junk.txt"), b"x").unwrap();
            thread::sleep(Duration::from_millis(200));
            Ok(RunOutcome {
                status: crate::runner::RunStatus::Success,
                duration: Duration::ZERO,
                output_tail: String::new(),
            })
        }
    }

    #[test]
    fn events_caused_by_a_run_do_not_retry_a_skipped_entry() {
        let parent = tempfile::tempdir().unwrap();
        let library = parent.path().join("Films");
        let skipped = library.join("No year here");
        fs::create_dir_all(&skipped).unwrap();
        let mut service = Service::new(
            &library,
            Tracker::new(QUIET),
            Unlocked,
            Toucher(skipped, RefCell::new(0)),
            Silent,
        );
        let doomed = library.clone();
        // Long enough for a wrongly re-queued entry to run a second time.
        let remover = thread::spawn(move || {
            thread::sleep(QUIET * 4);
            fs::remove_dir_all(&doomed).unwrap();
        });
        let mut runs = 0;
        let result = watch(&mut service, &library, TICK, |_| {
            runs += 1;
            ControlFlow::Continue(())
        });
        remover.join().unwrap();
        assert!(matches!(result, Err(WatchError::LibraryGone)));
        assert_eq!(runs, 1);
    }

    #[test]
    fn stops_when_the_library_disappears() {
        let parent = tempfile::tempdir().unwrap();
        let library = parent.path().join("Films");
        fs::create_dir(&library).unwrap();
        let mut service = Service::new(
            &library,
            Tracker::new(QUIET),
            Unlocked,
            Recorder(RefCell::new(Vec::new())),
            Silent,
        );
        let doomed = library.clone();
        let remover = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            fs::remove_dir(&doomed).unwrap();
        });
        let result = watch(&mut service, &library, TICK, |_| ControlFlow::Continue(()));
        remover.join().unwrap();
        assert!(matches!(result, Err(WatchError::LibraryGone)));
    }
}
