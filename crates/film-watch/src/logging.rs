//! JSON lines logs (spec 003 R11, D5), plus readable console output for
//! the foreground commands.

use std::fs::{self, File};
use std::io::{self, IsTerminal as _};
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Size past which the log is moved to `.old` at start, so it never grows
/// without bound.
const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;

/// Where log lines go besides the JSON file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Console {
    /// Also print readable lines to standard error.
    Mirror,
    /// File only (the windowless service).
    Silent,
}

fn rotate(log: &Path) -> io::Result<()> {
    if fs::metadata(log).is_ok_and(|metadata| metadata.len() > MAX_LOG_BYTES) {
        fs::rename(log, log.with_extension("jsonl.old"))?;
    }
    Ok(())
}

/// Install the global subscriber writing JSON lines to `log`.
///
/// # Errors
///
/// The I/O error of creating the log folder or file.
pub fn init(log: &Path, console: Console) -> io::Result<()> {
    if let Some(folder) = log.parent() {
        fs::create_dir_all(folder)?;
    }
    rotate(log)?;
    let file = File::options().create(true).append(true).open(log)?;
    let json = tracing_subscriber::fmt::layer()
        .json()
        .with_current_span(false)
        .with_writer(Mutex::new(file))
        .with_filter(LevelFilter::INFO);
    let mirror = (console == Console::Mirror).then(|| {
        tracing_subscriber::fmt::layer()
            .compact()
            .with_target(false)
            .with_ansi(io::stderr().is_terminal())
            .with_writer(io::stderr)
            .with_filter(LevelFilter::INFO)
    });
    // A second init (tests) keeps the first subscriber: not an error.
    let _ = tracing_subscriber::registry()
        .with(json)
        .with(mirror)
        .try_init();
    Ok(())
}

/// Return the last `count` lines of the log, oldest first.
///
/// # Errors
///
/// The I/O error of reading the log.
pub fn last_lines(log: &Path, count: usize) -> io::Result<Vec<String>> {
    let text = fs::read_to_string(log)?;
    let lines: Vec<&str> = text.lines().collect();
    Ok(lines[lines.len().saturating_sub(count)..]
        .iter()
        .map(|line| (*line).to_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_lines() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("logs").join("film-watch.jsonl");
        init(&log, Console::Silent).unwrap();
        tracing::info!(entry = "New.Film.2024", "new pending entry");
        let lines = last_lines(&log, 5).unwrap();
        let record: serde_json::Value = serde_json::from_str(lines.last().unwrap()).unwrap();
        assert_eq!(record["fields"]["message"], "new pending entry");
        assert_eq!(record["fields"]["entry"], "New.Film.2024");
        assert_eq!(record["level"], "INFO");
    }

    #[test]
    fn moves_a_large_log_aside() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("film-watch.jsonl");
        let file = File::create(&log).unwrap();
        file.set_len(MAX_LOG_BYTES + 1).unwrap();
        drop(file);
        rotate(&log).unwrap();
        assert!(!log.exists());
        assert!(folder.path().join("film-watch.jsonl.old").exists());
    }

    #[test]
    fn keeps_the_last_lines() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("x.jsonl");
        fs::write(&log, "a\nb\nc\n").unwrap();
        assert_eq!(last_lines(&log, 2).unwrap(), ["b", "c"]);
    }
}
