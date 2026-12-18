//! Running organize-films (spec 003 R6, R9, R11).

use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;

/// Lines of the command output kept for the log.
const OUTPUT_TAIL_LINES: usize = 20;

/// Longest organize-films run (its after-apply hook runs fetch-subs, which
/// can take long) before it is killed.
const RUN_TIMEOUT: Duration = Duration::from_hours(6);
const WAIT_POLL: Duration = Duration::from_millis(200);
/// How long to wait for the output once the process ended: a grandchild
/// (the fetch-subs hook) may keep the pipe open.
const OUTPUT_GRACE: Duration = Duration::from_secs(5);
/// `CREATE_NO_WINDOW`: the windowless service must not pop up consoles.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How organize-films ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    /// Exit code 0.
    Success,
    /// A non-zero exit code.
    Failed(i32),
    /// Ended with no exit code (killed from outside).
    Killed,
    /// Killed by film-watch after the run timeout.
    TimedOut,
    /// Not started (dry run).
    NotRun,
}

impl RunStatus {
    /// Tell whether the run succeeded or nothing ran.
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Success | Self::NotRun)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Success => formatter.write_str("success"),
            Self::Failed(code) => write!(formatter, "exit {code}"),
            Self::Killed => formatter.write_str("killed"),
            Self::TimedOut => formatter.write_str("timed out"),
            Self::NotRun => formatter.write_str("not run"),
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// How the process ended.
    pub status: RunStatus,
    /// How long it took.
    pub duration: Duration,
    /// The last lines of its standard output and error.
    pub output_tail: String,
}

impl RunOutcome {
    /// Tell whether organize-films reported success (or nothing ran).
    pub const fn is_success(&self) -> bool {
        self.status.is_success()
    }
}

/// Why organize-films could not be started.
#[derive(Debug, Error)]
pub enum RunError {
    /// The command line is empty.
    #[error("the organize command is empty")]
    EmptyCommand,
    /// The program could not be started (not on PATH, not executable).
    #[error("cannot start `{program}`: {source}")]
    Spawn {
        /// The program name or path.
        program: String,
        /// The underlying error.
        source: std::io::Error,
    },
}

/// Runs organize-films on the library.
pub trait Organizer {
    /// Run once and wait for the end.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the process cannot be started.
    fn organize(&self) -> Result<RunOutcome, RunError>;
}

/// Split a command line on spaces, keeping double-quoted parts together
/// (`"C:\Program Files\x.exe" --flag`).
pub fn split_command(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_part = false;
    for character in line.chars() {
        match character {
            '"' => {
                in_quotes = !in_quotes;
                has_part = true;
            }
            ' ' | '\t' if !in_quotes => {
                if has_part {
                    parts.push(std::mem::take(&mut current));
                    has_part = false;
                }
            }
            other => {
                current.push(other);
                has_part = true;
            }
        }
    }
    if has_part {
        parts.push(current);
    }
    parts
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Runs the organize command as a child process: `<command> --yes <library>`.
#[derive(Debug, Clone)]
pub struct ProcessOrganizer {
    command: Vec<String>,
    library: PathBuf,
    timeout: Duration,
}

/// Wait for `child` up to `timeout`, killing it past that.
fn wait_with_timeout(child: &mut Child, timeout: Duration) -> RunStatus {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(0) => RunStatus::Success,
                    Some(code) => RunStatus::Failed(code),
                    None => RunStatus::Killed,
                };
            }
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return RunStatus::TimedOut;
            }
            Ok(None) => thread::sleep(WAIT_POLL),
            Err(error) => {
                tracing::error!(%error, "cannot wait for organize-films");
                return RunStatus::Killed;
            }
        }
    }
}

impl ProcessOrganizer {
    /// Create a runner for `command_line` (split with [`split_command`]).
    ///
    /// # Errors
    ///
    /// [`RunError::EmptyCommand`] for an empty command line.
    pub fn new(command_line: &str, library: &Path) -> Result<Self, RunError> {
        let command = split_command(command_line);
        if command.is_empty() {
            return Err(RunError::EmptyCommand);
        }
        Ok(Self {
            command,
            library: library.to_path_buf(),
            timeout: RUN_TIMEOUT,
        })
    }

    /// Kill the run after `timeout` instead of the default six hours.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Return the full command line run, for logs and dry runs.
    pub fn describe(&self) -> String {
        format!(
            "{} --yes {}",
            self.command.join(" "),
            self.library.display()
        )
    }
}

impl Organizer for ProcessOrganizer {
    fn organize(&self) -> Result<RunOutcome, RunError> {
        let (program, arguments) = self.command.split_first().ok_or(RunError::EmptyCommand)?;
        let spawn_error = |source| RunError::Spawn {
            program: program.clone(),
            source,
        };
        let started = Instant::now();
        // One pipe for both streams keeps their lines in order.
        let (mut reader, writer) = std::io::pipe().map_err(spawn_error)?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            .arg("--yes")
            .arg(&self.library)
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(spawn_error)?)
            .stderr(writer);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(spawn_error)?;
        // The command holds the pipe's write ends: drop it so the reader sees
        // the end of the output when the process exits.
        drop(command);
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = reader.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
        let status = wait_with_timeout(&mut child, self.timeout);
        let bytes = output.recv_timeout(OUTPUT_GRACE).unwrap_or_default();
        Ok(RunOutcome {
            status,
            duration: started.elapsed(),
            output_tail: tail(&String::from_utf8_lossy(&bytes), OUTPUT_TAIL_LINES),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_command_lines_with_quotes() {
        assert_eq!(split_command("organize-films"), ["organize-films"]);
        assert_eq!(
            split_command(r#""C:\Program Files\uv\uv.exe" run  organize-films"#),
            [r"C:\Program Files\uv\uv.exe", "run", "organize-films"]
        );
        assert_eq!(split_command(r#"x """#), ["x", ""]);
        assert_eq!(split_command("   "), Vec::<String>::new());
    }

    #[test]
    fn keeps_the_last_lines_of_output() {
        assert_eq!(tail("a\nb\nc\n", 2), "b\nc");
        assert_eq!(tail("a", 5), "a");
    }

    #[test]
    fn rejects_an_empty_command() {
        assert!(matches!(
            ProcessOrganizer::new(" ", Path::new("C:/Films")),
            Err(RunError::EmptyCommand)
        ));
    }

    #[test]
    fn describes_the_command_run() {
        let organizer = ProcessOrganizer::new("organize-films", Path::new("C:/Films")).unwrap();
        assert_eq!(organizer.describe(), "organize-films --yes C:/Films");
    }

    #[test]
    fn reports_a_missing_program() {
        let organizer =
            ProcessOrganizer::new("film-watch-no-such-program", Path::new(".")).unwrap();
        assert!(matches!(organizer.organize(), Err(RunError::Spawn { .. })));
    }

    #[cfg(windows)]
    #[test]
    fn runs_the_command_with_yes_and_the_library() {
        let organizer = ProcessOrganizer::new("cmd /c echo", Path::new("C:/Films")).unwrap();
        let outcome = organizer.organize().unwrap();
        assert!(outcome.is_success());
        assert_eq!(outcome.output_tail.trim(), "--yes C:/Films");
    }

    #[test]
    fn a_dry_run_outcome_counts_as_success() {
        let outcome = RunOutcome {
            status: RunStatus::NotRun,
            duration: Duration::ZERO,
            output_tail: String::new(),
        };
        assert!(outcome.is_success());
        assert!(!RunStatus::Killed.is_success());
        assert_eq!(RunStatus::Failed(3).to_string(), "exit 3");
    }

    #[cfg(windows)]
    #[test]
    fn reports_a_failure_and_its_output() {
        let organizer =
            ProcessOrganizer::new("cmd /c echo oops && exit 4", Path::new("x")).unwrap();
        let outcome = organizer.organize().unwrap();
        assert_eq!(outcome.status, RunStatus::Failed(4));
        assert!(outcome.output_tail.contains("oops"));
    }

    #[cfg(windows)]
    #[test]
    fn kills_a_run_past_the_timeout() {
        let organizer = ProcessOrganizer::new("cmd /c ping -n 30 127.0.0.1 & rem", Path::new("x"))
            .unwrap()
            .with_timeout(Duration::from_millis(300));
        let started = Instant::now();
        assert_eq!(organizer.organize().unwrap().status, RunStatus::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
